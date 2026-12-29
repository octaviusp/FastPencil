//! Who watches each design, and what they are told. No listener has a queue of its own: versions
//! share one short ring a design, and `here` is only its latest state. So one who reads slowly
//! misses what is old, holds no memory and holds nobody up.

use std::collections::{BTreeMap, HashMap};
use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::{Path, Request, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use rusqlite::{OptionalExtension as _, params};
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, broadcast, mpsc, watch as latest};
use tokio::time::Instant;

use crate::auth::{self, Caller, Owner, Role};
use crate::db::lock;
use crate::error::{Error, Result};
use crate::http::{self, Kill};
use crate::{App, Config, designs, secret};

const KEPT: usize = 16;

/// A right that is gone: what it had open ends.
#[derive(Clone, Debug)]
pub enum Cut {
    Owner(Owner),
    Session(secret::Hash),
    Design(String),
    Shutdown,
}

impl Cut {
    fn ends(&self, design: &str, owner: &Owner, session: Option<secret::Hash>) -> bool {
        match self {
            Self::Owner(gone) => owner == gone,
            Self::Session(gone) => session == Some(*gone),
            Self::Design(gone) => gone == design,
            Self::Shutdown => true,
        }
    }
}

#[derive(Clone, Serialize)]
struct Person {
    id: String,
    name: String,
    role: &'static str,
    page: Option<String>,
    x: Option<f64>,
    y: Option<f64>,
    #[serde(skip)]
    owner: Owner,
    #[serde(skip)]
    session: Option<secret::Hash>,
    #[serde(skip)]
    heard: Instant,
}

fn frame(event: &str, data: &impl Serialize) -> Bytes {
    let data = serde_json::to_string(data).unwrap_or_else(|_| "null".into());
    Bytes::from(format!("event: {event}\ndata: {data}\n\n"))
}

fn here_frame(people: &BTreeMap<String, Person>) -> Bytes {
    frame("here", &serde_json::json!({ "people": people.values().collect::<Vec<_>>() }))
}

fn version_frame(version: i64, by: &str, who: &str, layers: &[String]) -> Bytes {
    frame("version", &serde_json::json!({"version": version, "by": by, "who": who, "layers": layers}))
}

struct Room {
    versions: broadcast::Sender<(i64, Bytes)>,
    here: latest::Sender<Bytes>,
    people: BTreeMap<String, Person>,
    watchers: usize,
    /// Those of them who came by a share link.
    guests: usize,
    changed: bool,
}

impl Default for Room {
    fn default() -> Self {
        let here = latest::Sender::new(here_frame(&BTreeMap::new()));
        Self { versions: broadcast::Sender::new(KEPT), here, people: BTreeMap::new(), watchers: 0, guests: 0, changed: false }
    }
}

pub struct Hub {
    rooms: Mutex<HashMap<String, Room>>,
    cuts: broadcast::Sender<Cut>,
    wake: Notify,
    gap: Duration,
    presence: Duration,
    watchers: usize,
}

impl Hub {
    pub fn new(config: &Config) -> Self {
        let (gap, presence, watchers) = (config.gap, config.presence, config.watchers);
        Self { rooms: Mutex::default(), cuts: broadcast::Sender::new(256), wake: Notify::new(), gap, presence, watchers }
    }

    pub fn cut(&self, cut: Cut) {
        for (design, room) in lock(&self.rooms).iter_mut() {
            let before = room.people.len();
            room.people.retain(|_, one| !cut.ends(design, &one.owner, one.session));
            room.changed |= room.people.len() != before;
        }
        let _ = self.cuts.send(cut);
        self.wake.notify_one();
    }

    pub fn version(&self, design: &str, version: i64, by: &str, who: &str, layers: &[String]) {
        if let Some(room) = lock(&self.rooms).get(design) {
            let _ = room.versions.send((version, version_frame(version, by, who, layers)));
        }
    }

    /// Sends what changed to each room and forgets who was not heard of. Returns when the next
    /// one will be forgotten.
    fn flush(&self) -> Option<Instant> {
        let now = Instant::now();
        let mut next: Option<Instant> = None;
        lock(&self.rooms).retain(|_, room| {
            let before = room.people.len();
            room.people.retain(|_, one| now < one.heard + self.presence);
            if room.changed || room.people.len() != before {
                room.changed = false;
                let _ = room.here.send_replace(here_frame(&room.people));
            }
            let first = room.people.values().map(|one| one.heard + self.presence).min();
            next = [next, first].into_iter().flatten().min();
            room.watchers > 0 || !room.people.is_empty()
        });
        next
    }

    /// Runs for the life of the server. It wakes only when somebody moved or is due to go, and
    /// tells a design's watchers at most once a `gap`.
    pub async fn tick(&self) {
        loop {
            let next = self.flush();
            tokio::time::sleep(self.gap).await;
            let due = async {
                match next {
                    Some(when) => tokio::time::sleep_until(when).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                () = self.wake.notified() => {}
                () = due => {}
            }
        }
    }

    /// Takes a place in a design's room, and says who is there now.
    fn join(self: &Arc<Self>, design: &str, guest: bool) -> Result<(Seat, Bytes)> {
        let mut rooms = lock(&self.rooms);
        let room = rooms.entry(design.to_owned()).or_default();
        if room.watchers >= self.watchers || guest && room.guests >= guests_most(self.watchers) {
            return Err(Error::new(StatusCode::TOO_MANY_REQUESTS, format!("{} already watch this design: try again later", self.watchers)));
        }
        room.watchers += 1;
        room.guests += usize::from(guest);
        let seat = Seat { hub: Arc::clone(self), guest, design: design.to_owned(), versions: room.versions.subscribe(), here: room.here.subscribe() };
        Ok((seat, here_frame(&room.people)))
    }
}

/// Of the places in a room, those that guests may take: a link that got around leaves room for
/// whoever has a key.
const fn guests_most(all: usize) -> usize {
    all.div_ceil(2)
}

/// One watcher's place in a room, given up when dropped.
struct Seat {
    hub: Arc<Hub>,
    guest: bool,
    design: String,
    versions: broadcast::Receiver<(i64, Bytes)>,
    here: latest::Receiver<Bytes>,
}

impl Drop for Seat {
    fn drop(&mut self) {
        if let Some(room) = lock(&self.hub.rooms).get_mut(&self.design) {
            room.watchers = room.watchers.saturating_sub(1);
            room.guests = room.guests.saturating_sub(usize::from(self.guest));
        }
        self.hub.wake.notify_one();
    }
}

struct Listener {
    seat: Seat,
    cuts: broadcast::Receiver<Cut>,
    caller: Caller,
    /// The latest version this one was told.
    told: i64,
    beat: Duration,
    stall: Duration,
}

impl Listener {
    /// Until the right to watch ends.
    async fn ended(cuts: &mut broadcast::Receiver<Cut>, design: &str, caller: &Caller, left: Option<Duration>) {
        let over = async {
            match left {
                Some(left) => tokio::time::sleep(left).await,
                None => std::future::pending().await,
            }
        };
        let cut = async {
            // Too many cuts to have heard them all ends it too: coming back asks again.
            while cuts.recv().await.is_ok_and(|cut| !cut.ends(design, &caller.owner, caller.session)) {}
        };
        tokio::select! { () = over => {} () = cut => {} }
    }

    /// Tells what happens until the watcher leaves, stops taking it or loses the right. Returns
    /// whether the connection must be closed by us.
    async fn run(mut self, out: mpsc::Sender<Bytes>, first: Bytes, left: Option<Duration>) -> bool {
        let Seat { versions, here, design, .. } = &mut self.seat;
        let ended = Self::ended(&mut self.cuts, design, &self.caller, left);
        tokio::pin!(ended);
        let mut beat = tokio::time::interval_at(Instant::now() + self.beat, self.beat);
        beat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut next = first;
        loop {
            tokio::select! {
                biased;
                () = &mut ended => return true,
                sent = tokio::time::timeout(self.stall, out.send(next)) => match sent {
                    Ok(Ok(())) => {}
                    Ok(Err(_)) => return false,
                    Err(_) => return true,
                },
            }
            next = loop {
                tokio::select! {
                    biased;
                    () = &mut ended => return true,
                    () = out.closed() => return false,
                    event = versions.recv() => match event {
                        Ok((version, event)) if version > self.told => {
                            self.told = version;
                            break event;
                        }
                        Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                        Err(broadcast::error::RecvError::Closed) => return true,
                    },
                    changed = here.changed() => match changed {
                        Ok(()) => break here.borrow_and_update().clone(),
                        Err(_) => return true,
                    },
                    _ = beat.tick() => break Bytes::from_static(b": beat\n\n"),
                }
            };
        }
    }
}

pub async fn watch(State(app): State<Arc<App>>, Path(design): Path<String>, request: Request) -> Result<Response> {
    let (parts, _) = request.into_parts();
    // Listening for cuts before asking who this is: none can fall between.
    let cuts = app.hub.cuts.subscribe();
    let caller = auth::require(&app, &parts, Role::Share, Some(&design)).await?;
    // Seated before the latest is read: a version made meanwhile is in the ring.
    let (seat, people) = app.hub.join(&design, caller.role == Role::Share)?;
    let id = design.clone();
    let (version, by, who): (i64, String, String) = app
        .run(move |app| {
            app.db.read(|db| {
                let mut find = db.prepare_cached(
                    "SELECT v.version, v.by, v.who FROM designs d JOIN versions v ON v.design = d.id AND v.version = d.version WHERE d.id = ?1 AND d.deleted IS NULL",
                )?;
                find.query_row(params![id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).optional()?.ok_or_else(Error::not_found)
            })
        })
        .await?;
    let mut first = b"retry: 1000\n\n".to_vec();
    first.extend_from_slice(&version_frame(version, &by, &who, &[]));
    first.extend_from_slice(&people);
    let left = caller.expires.map(|expires| Duration::from_millis(u64::try_from(expires - app.config.clock.now()).unwrap_or(0)));
    let listener = Listener { seat, cuts, caller, told: version, beat: app.config.beat, stall: app.config.stall };
    let (out, taken) = mpsc::channel(1);
    let kill = parts.extensions.get::<Kill>().cloned();
    tokio::spawn(async move {
        if listener.run(out, first.into(), left).await {
            // A moment for a reader to take the end; one that does not is cut.
            tokio::time::sleep(Duration::from_secs(1)).await;
            if let Some(kill) = kill {
                kill.0.notify_one();
            }
        }
    });
    let events = futures_util::stream::unfold(taken, |mut taken| async move { taken.recv().await.map(|event| (Ok::<_, Infallible>(event), taken)) });
    let headers = [
        (header::CONTENT_TYPE, "text/event-stream"),
        (header::CACHE_CONTROL, "no-store"),
        (header::CONNECTION, "close"),
        (header::HeaderName::from_static("x-accel-buffering"), "no"),
    ];
    Ok((headers, Body::from_stream(events)).into_response())
}

#[derive(Deserialize)]
struct Here {
    id: String,
    name: Option<String>,
    page: Option<String>,
    x: Option<f64>,
    y: Option<f64>,
    #[serde(default)]
    gone: bool,
}

pub async fn here(State(app): State<Arc<App>>, Path(design): Path<String>, request: Request) -> Result<Response> {
    let (parts, sent) = request.into_parts();
    let caller = auth::require(&app, &parts, Role::Share, Some(&design)).await?;
    let Here { id, name, page, x, y, gone } = http::body_within(&app, sent, http::SMALL).await?;
    if !(8..=32).contains(&id.len()) || !id.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(Error::bad("id is 8 to 32 characters that the tab made up"));
    }
    let name = match (&caller.owner, name) {
        (Owner::Share(_), Some(name)) if !name.is_empty() => {
            if name.chars().count() > 40 {
                return Err(Error::bad("a name is at most 40 characters"));
            }
            designs::short("a name", &name)?;
            name
        }
        _ => caller.name.clone(),
    };
    page.as_deref().map_or(Ok(()), |page| designs::short("a page id", page))?;
    let checked = design.clone();
    app.run(move |app| {
        app.db.read(|db| {
            let found = db.query_row("SELECT 1 FROM designs WHERE id = ?1 AND deleted IS NULL", [&checked], |_| Ok(())).optional()?;
            found.ok_or_else(Error::not_found)
        })
    })
    .await?;

    let mut rooms = lock(&app.hub.rooms);
    let room = rooms.entry(design).or_default();
    // Others see the id, so only the one who took it may move it or say it left.
    if room.people.get(&id).is_some_and(|one| one.owner != caller.owner) {
        return Err(Error::new(StatusCode::CONFLICT, "that id is in use by another: make a new one"));
    }
    if gone {
        room.changed |= room.people.remove(&id).is_some();
    } else {
        let guest = matches!(caller.owner, Owner::Share(_));
        let guests = room.people.values().filter(|one| matches!(one.owner, Owner::Share(_))).count();
        let full = room.people.len() >= app.config.watchers || guest && guests >= guests_most(app.config.watchers);
        if full && !room.people.contains_key(&id) {
            return Err(Error::new(StatusCode::TOO_MANY_REQUESTS, format!("{} are already on this design: try again later", app.config.watchers)));
        }
        let role = caller.role.name();
        let one = Person { id: id.clone(), name, role, page, x, y, owner: caller.owner, session: caller.session, heard: Instant::now() };
        // Being heard of again is not news unless something changed.
        let same = room.people.get(&id).is_some_and(|old| (&old.name, old.role, &old.page, old.x, old.y) == (&one.name, one.role, &one.page, one.x, one.y));
        room.changed |= !same;
        room.people.insert(id, one);
    }
    drop(rooms);
    app.hub.wake.notify_one();
    Ok(http::done())
}
