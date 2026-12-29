//! What a server is started with. The clocks and intervals are settable, so tests need not wait.

use std::io::Write as _;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Milliseconds since 1970, which a test can move forward.
#[derive(Clone, Default)]
pub struct Clock(Arc<AtomicI64>);

impl Clock {
    pub fn now(&self) -> i64 {
        let real = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, millis);
        real.saturating_add(self.0.load(Ordering::Relaxed))
    }

    pub fn advance(&self, by: Duration) {
        self.0.fetch_add(millis(by), Ordering::Relaxed);
    }
}

pub(crate) fn millis(duration: Duration) -> i64 {
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}

/// Where the log lines go: one JSON object each.
pub type Log = Arc<dyn Fn(&str) + Send + Sync>;

#[derive(Clone)]
pub struct Config {
    pub data: PathBuf,
    pub web: PathBuf,
    pub listen: SocketAddr,
    /// The public origin, such as `https://design.example.com`.
    pub url: String,
    pub admin_key: Option<String>,
    /// Whoever reaches the server may come in and edit, under the name they give: for one that only
    /// a network of people who trust each other reaches, such as a VPN.
    pub open: bool,
    /// Whether the last of `X-Forwarded-For` is who calls.
    pub proxy: bool,
    pub max_blob: u64,
    pub clock: Clock,
    pub log: Log,
    /// Between the comment lines of a live stream.
    pub beat: Duration,
    /// The least time between two `here` events of a design.
    pub gap: Duration,
    /// How long one not heard of stays.
    pub presence: Duration,
    /// How long a live stream may take nothing before its connection is closed.
    pub stall: Duration,
    /// To send the headers of a request, and the longest silence in a body.
    pub patience: Duration,
    /// How long to wait for another server to leave the folder. Whoever puts a new version in place
    /// of the old one starts it first, and stops the old one once the new one is healthy.
    pub relief: Duration,
    /// How many may watch one design, or be on it.
    pub watchers: usize,
    /// Between two collections of what is no longer used.
    pub collect_every: Duration,
    /// How long a blob that no version names is kept.
    pub blob_grace: Duration,
    /// How long a deleted design can be brought back.
    pub trash: Duration,
}

impl Config {
    pub fn new(data: PathBuf, url: String) -> Self {
        Self {
            data,
            web: "/web".into(),
            listen: ([0, 0, 0, 0], 8080).into(),
            url,
            admin_key: None,
            open: false,
            proxy: false,
            max_blob: 100 << 20,
            clock: Clock::default(),
            // Not `println!`, which panics when nobody reads any more, and a panic ends the server.
            log: Arc::new(|line| {
                let _ = writeln!(std::io::stdout(), "{line}");
            }),
            beat: Duration::from_secs(15),
            gap: Duration::from_millis(50),
            presence: Duration::from_secs(30),
            stall: Duration::from_secs(60),
            patience: Duration::from_secs(30),
            relief: Duration::from_secs(300),
            watchers: 500,
            collect_every: Duration::from_secs(3600),
            blob_grace: Duration::from_secs(86_400),
            trash: Duration::from_secs(30 * 86_400),
        }
    }
}
