//! FastPencil online: one server and one folder that keep designs, versions and keys, and tell who
//! watches. It never reads a design. `PROTOCOL.md` is the contract.

mod auth;
mod backup;
mod blobs;
mod config;
mod db;
mod designs;
mod error;
mod http;
mod live;
mod secret;
mod web;

use std::fs::File;
use std::io::ErrorKind;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hyper::service::Service as _;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, watch};
use tokio::task::{JoinHandle, JoinSet};

pub use backup::backup;
pub use config::{Clock, Config, Log};

/// What every request shares.
struct App {
    config: Config,
    /// The origin of `config.url`, which a browser's writes must come from.
    origin: String,
    /// The SHA-256 of the admin key of the environment.
    admin: Option<secret::Hash>,
    db: db::Db,
    hub: Arc<live::Hub>,
    web: web::Web,
    limiter: auth::Limiter,
    /// One collection at a time.
    collecting: Mutex<()>,
    /// Held while this server runs: two on one folder would remove each other's uploads.
    _alone: File,
}

impl App {
    /// Runs what reads or writes the disk off the threads that answer.
    async fn run<T: Send + 'static>(self: &Arc<Self>, work: impl FnOnce(&Self) -> error::Result<T> + Send + 'static) -> error::Result<T> {
        let app = Arc::clone(self);
        tokio::task::spawn_blocking(move || work(&app)).await?
    }

    /// What can be wrong before the folder is opened: said at once, and not after a wait for it.
    fn checked(config: &Config) -> Result<Checked, String> {
        let origin = auth::origin(&config.url)?;
        let admin = match &config.admin_key {
            Some(key) if key.chars().count() < 32 => return Err("FASTPENCIL_ADMIN_KEY is too short: use 32 characters or more, such as from `openssl rand -base64 33`".into()),
            Some(key) => Some(secret::sha256(key.as_bytes())),
            None => None,
        };
        let data = &config.data;
        let failed = |error: std::io::Error| format!("cannot write in {}: {error}", data.display());
        blobs::prepare(data).map_err(failed)?;
        let alone = File::create(data.join("server.lock")).map_err(failed)?;
        let web = web::Web::read(&config.web).map_err(|error| format!("cannot read {}: {error}", config.web.display()))?;
        Ok(Checked { origin, admin, web, alone })
    }

    /// Opens the folder, which `alone` holds by now.
    fn open(config: Config, Checked { origin, admin, web, alone }: Checked) -> Result<Self, String> {
        let data = &config.data;
        let why = |error: error::Error| format!("cannot open the database in {}: {error:?}", data.display());
        let db = db::Db::open(data).map_err(why)?;
        if admin.is_none() && !config.open && !auth::has_admin(&db).map_err(why)? {
            return Err("there is no admin key: set FASTPENCIL_ADMIN_KEY to 32 characters or more, sign in with it and make one".into());
        }
        blobs::recover(data, &db, config.clock.now()).map_err(why)?;
        let hub = Arc::new(live::Hub::new(&config));
        Ok(Self { config, origin, admin, db, hub, web, limiter: auth::Limiter::default(), collecting: Mutex::default(), _alone: alone })
    }

    /// Removes what nothing uses any more.
    async fn collect(self: &Arc<Self>) {
        if let Err(error) = self.run(blobs::collect).await {
            (self.config.log)(&serde_json::json!({"at": self.config.clock.now(), "task": "collect", "cause": format!("{error:?}")}).to_string());
        }
    }
}

struct Checked {
    origin: String,
    admin: Option<secret::Hash>,
    web: web::Web,
    alone: File,
}

/// What answers, once the folder is open.
type Door = watch::Receiver<Option<axum::Router>>;

/// A running server.
pub struct Server {
    pub addr: SocketAddr,
    app: Arc<App>,
    stopping: watch::Sender<bool>,
    accepting: JoinSet<()>,
    chores: [JoinHandle<()>; 2],
}

impl Server {
    pub async fn start(config: Config) -> Result<Self, String> {
        let (listen, patience) = (config.listen, config.patience);
        let checked = App::checked(&config)?;
        let listener = bind(listen).await.map_err(|error| format!("cannot listen on {listen}: {error}"))?;
        let addr = listener.local_addr().map_err(|error| error.to_string())?;
        let (stopping, stopped) = watch::channel(false);
        let (opened, door) = watch::channel(None);
        let mut accepting = JoinSet::new();
        // Until here a port that is taken or a wrong setting has ended it. From here on it answers.
        let mut listener = Some((listener, door, stopped));
        let until = tokio::time::Instant::now() + config.relief;
        while let Err(error) = checked.alone.try_lock() {
            if tokio::time::Instant::now() >= until {
                return Err(format!("another server is using {}: {error}", config.data.display()));
            }
            if let Some((listener, door, stopped)) = listener.take() {
                (config.log)(&serde_json::json!({"at": config.clock.now(), "task": "relief", "cause": "another server has the folder: this one goes on when it stops"}).to_string());
                accepting.spawn(accept(door, patience, listener, stopped));
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let app = Arc::new(tokio::task::spawn_blocking(|| App::open(config, checked)).await.map_err(|error| error.to_string())??);
        let _ = opened.send(Some(http::router(Arc::clone(&app))));
        if let Some((listener, door, stopped)) = listener {
            accepting.spawn(accept(door, patience, listener, stopped));
        }
        let hub = Arc::clone(&app.hub);
        let sweeper = Arc::clone(&app);
        let collecting = tokio::spawn(async move {
            loop {
                sweeper.collect().await;
                tokio::time::sleep(sweeper.config.collect_every).await;
            }
        });
        let chores = [tokio::spawn(async move { hub.tick().await }), collecting];
        Ok(Self { addr, app, stopping, accepting, chores })
    }

    /// Collects now, instead of at the next turn.
    pub async fn collect(&self) {
        self.app.collect().await;
    }

    /// Ends the live streams, lets what is being answered finish, and returns within 5 s.
    pub async fn stop(mut self) {
        self.app.hub.cut(live::Cut::Shutdown);
        let _ = self.stopping.send(true);
        self.accepting.join_next().await;
        for chore in self.chores {
            chore.abort();
            let _ = chore.await;
        }
        // Work already on the disk's threads ends before the folder is let go of.
        let patience = tokio::time::Instant::now() + Duration::from_millis(500);
        while Arc::strong_count(&self.app) > 1 && tokio::time::Instant::now() < patience {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }
}

/// `[::]` takes IPv4 too: in a container `localhost` is often `::1`, and whoever checks its health asks there.
/// Where there is no IPv6 it is `0.0.0.0`.
async fn bind(listen: SocketAddr) -> std::io::Result<TcpListener> {
    match TcpListener::bind(listen).await {
        Err(error) if listen.ip() == Ipv6Addr::UNSPECIFIED && error.kind() != ErrorKind::AddrInUse => {
            TcpListener::bind((Ipv4Addr::UNSPECIFIED, listen.port())).await.map_err(|_| error)
        }
        bound => bound,
    }
}

async fn accept(door: Door, patience: Duration, listener: TcpListener, mut stopped: watch::Receiver<bool>) {
    let mut open = JoinSet::new();
    loop {
        tokio::select! {
            _ = stopped.changed() => break,
            Some(_) = open.join_next() => {}
            accepted = listener.accept() => match accepted {
                Ok((stream, peer)) => {
                    open.spawn(connection(stream, peer, door.clone(), patience, stopped.clone()));
                }
                // Out of files, most likely: wait for some to be closed.
                Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
            },
        }
    }
    drop(listener);
    let finished = async { while open.join_next().await.is_some() {} };
    if tokio::time::timeout(Duration::from_secs(4), finished).await.is_err() {
        open.shutdown().await;
    }
}

/// What answers a request. While another server has the folder this one is healthy, so that the other
/// is stopped, and all else waits for that.
async fn answering(mut door: Door, health: bool, patience: Duration) -> axum::Router {
    if let Some(router) = door.borrow().clone() {
        return router;
    }
    if !health && let Ok(Ok(router)) = tokio::time::timeout(patience, door.wait_for(Option::is_some)).await {
        return router.clone().unwrap_or_default();
    }
    axum::Router::new().fallback(async move || http::waiting(health))
}

async fn connection(stream: TcpStream, peer: SocketAddr, door: Door, patience: Duration, mut stopped: watch::Receiver<bool>) {
    let _ = stream.set_nodelay(true);
    let kill = Arc::new(Notify::new());
    let (from, closer) = (http::Peer(peer.ip().to_canonical()), http::Kill(Arc::clone(&kill)));
    let service = hyper::service::service_fn(move |mut request: hyper::Request<hyper::body::Incoming>| {
        request.extensions_mut().insert(from);
        request.extensions_mut().insert(closer.clone());
        let answering = answering(door.clone(), request.uri().path() == "/health", patience);
        async move { TowerToHyperService::new(answering.await).call(request).await }
    });
    let serving = hyper::server::conn::http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(patience)
        .serve_connection(TokioIo::new(stream), service);
    tokio::pin!(serving);
    let mut told = false;
    loop {
        tokio::select! {
            _ = serving.as_mut() => break,
            // A live stream nobody takes, or whose right is gone: the connection goes with it.
            () = kill.notified() => break,
            _ = stopped.changed(), if !told => {
                told = true;
                serving.as_mut().graceful_shutdown();
            }
        }
    }
}
