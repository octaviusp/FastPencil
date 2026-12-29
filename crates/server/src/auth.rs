//! Who asks, and what they may do: keys, sessions and share cookies, known by their SHA-256.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};

use axum::extract::{Path, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use rusqlite::{Connection, OptionalExtension as _, params};
use serde::{Deserialize, Serialize};

use crate::db::{Db, lock};
use crate::error::{Error, Result};
use crate::http::{self, Peer, Who};
use crate::live::Cut;
use crate::{App, secret};

pub const SESSION: &str = "fp_session";
pub const SHARE: &str = "fp_share_";
pub const MONTH: i64 = 30 * 86_400;
const ENV_NAME: &str = "admin";
/// The name of who asks, percent-encoded. It proves nothing, so only an open server goes by it.
const NAME: &str = "x-fastpencil-name";
const MINUTE: i64 = 60_000;
const TRIES: u32 = 10;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Role {
    Share,
    View,
    Edit,
    Admin,
}

impl Role {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Share => "share",
            Self::View => "view",
            Self::Edit => "edit",
            Self::Admin => "admin",
        }
    }

    const fn number(number: i64) -> Self {
        match number {
            3 => Self::Admin,
            2 => Self::Edit,
            _ => Self::View,
        }
    }

    fn of_key(name: &str) -> Option<Self> {
        [Self::View, Self::Edit, Self::Admin].into_iter().find(|role| role.name() == name)
    }
}

/// What a right comes from: taking it away ends what it had open.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Owner {
    Env,
    Key(String),
    Share(String),
    /// Nobody in particular, on an open server.
    Open,
}

#[derive(Clone, Debug)]
pub struct Caller {
    pub role: Role,
    pub name: String,
    pub owner: Owner,
    pub session: Option<secret::Hash>,
    /// When the right ends by itself, in ms since 1970.
    pub expires: Option<i64>,
}

/// Wrong keys counted for each address, a minute at a time.
#[derive(Default)]
pub struct Limiter(Mutex<HashMap<IpAddr, (i64, u32)>>);

impl Limiter {
    /// Judged and counted at once, so that many tries at once learn no more than ten. A right key
    /// always opens: behind one address can be a whole office, and one of them have an old key.
    fn judge(&self, address: IpAddr, failed: bool, now: i64) -> Result<()> {
        if !failed {
            return Ok(());
        }
        let mut all = lock(&self.0);
        if all.len() >= 10_000 {
            all.retain(|_, (since, _)| now - *since < MINUTE);
            if all.len() >= 100_000 {
                all.clear();
            }
        }
        let (since, count) = all.get(&address).copied().filter(|(since, _)| now - since < MINUTE).unwrap_or((now, 0));
        if count >= TRIES {
            return Err(Error::limited(((since + MINUTE - now) + 999) / 1000));
        }
        all.insert(address, (since, count + 1));
        Ok(())
    }
}

/// `scheme://host[:port]` as a browser writes an `Origin`.
pub fn origin(url: &str) -> std::result::Result<String, String> {
    let wrong = || format!("FASTPENCIL_URL is \"{url}\": write only the origin people open, such as https://design.example.com");
    let (scheme, rest) = url.split_once("://").ok_or_else(wrong)?;
    let scheme = scheme.to_ascii_lowercase();
    let host = rest.strip_suffix('/').unwrap_or(rest).to_ascii_lowercase();
    let port = match scheme.as_str() {
        "http" => ":80",
        "https" => ":443",
        _ => return Err(wrong()),
    };
    if host.is_empty() || host.contains(|c: char| "/?#@".contains(c) || c.is_whitespace() || !c.is_ascii()) {
        return Err(wrong());
    }
    Ok(format!("{scheme}://{}", host.strip_suffix(port).unwrap_or(&host)))
}

pub fn has_admin(db: &Db) -> Result<bool> {
    db.read(|db| Ok(db.query_row("SELECT EXISTS (SELECT 1 FROM keys WHERE role = ?1)", [Role::Admin as i64], |row| row.get(0))?))
}

fn cookies(headers: &HeaderMap) -> impl Iterator<Item = (&str, &str)> {
    let all = headers.get_all(header::COOKIE).iter().filter_map(|value| value.to_str().ok());
    all.flat_map(|line| line.split(';')).filter_map(|pair| pair.trim().split_once('='))
}

pub fn cookie(app: &App, name: &str, value: &str, seconds: i64) -> String {
    let secure = if app.origin.starts_with("https:") { "; Secure" } else { "" };
    format!("{name}={value}; Max-Age={seconds}; HttpOnly; SameSite=Lax; Path=/{secure}")
}

pub fn address(app: &App, parts: &Parts) -> IpAddr {
    let peer = parts.extensions.get::<Peer>().map_or(IpAddr::from([0, 0, 0, 0]), |peer| peer.0);
    if !app.config.proxy {
        return peer;
    }
    let forwarded = parts.headers.get_all("x-forwarded-for").iter().next_back().and_then(|value| value.to_str().ok());
    forwarded.and_then(|list| list.rsplit(',').next()?.trim().parse().ok()).unwrap_or(peer)
}

/// The key a secret is, of the environment or of the database.
fn key(app: &App, db: &Connection, hash: &secret::Hash) -> Result<Option<Caller>> {
    if app.admin.as_ref() == Some(hash) {
        return Ok(Some(Caller { role: Role::Admin, name: ENV_NAME.into(), owner: Owner::Env, session: None, expires: None }));
    }
    let found = db.prepare_cached("SELECT id, name, role FROM keys WHERE hash = ?1")?.query_row([hash], |row| {
        Ok(Caller { role: Role::number(row.get(2)?), name: row.get(1)?, owner: Owner::Key(row.get(0)?), session: None, expires: None })
    });
    Ok(found.optional()?)
}

fn session(app: &App, db: &Connection, hash: secret::Hash) -> Result<Option<Caller>> {
    let found = db
        .prepare_cached("SELECT s.env, s.expires, k.id, k.name, k.role FROM sessions s LEFT JOIN keys k ON k.id = s.key WHERE s.hash = ?1 AND s.expires > ?2")?
        .query_row(params![hash, app.config.clock.now()], |row| {
            Ok((row.get::<_, Option<secret::Hash>>(0)?, row.get::<_, i64>(1)?, row.get::<_, Option<String>>(2)?, row.get::<_, Option<String>>(3)?, row.get::<_, Option<i64>>(4)?))
        })
        .optional()?;
    let Some((env, expires, id, name, role)) = found else { return Ok(None) };
    let (role, name, owner) = match (env, id, name, role) {
        // A session of the environment's key lasts while that key is the one set.
        (Some(env), ..) if app.admin == Some(env) => (Role::Admin, ENV_NAME.to_owned(), Owner::Env),
        (None, Some(id), Some(name), Some(role)) => (Role::number(role), name, Owner::Key(id)),
        _ => return Ok(None),
    };
    Ok(Some(Caller { role, name, owner, session: Some(hash), expires: Some(expires) }))
}

/// The share cookies that open something: `(design, share id)`.
fn shares(db: &Connection, headers: &HeaderMap) -> Result<Vec<(String, String)>> {
    let mut open = Vec::new();
    let mut find = db.prepare_cached("SELECT s.id FROM shares s JOIN designs d ON d.id = s.design WHERE s.hash = ?1 AND s.design = ?2 AND d.deleted IS NULL")?;
    for (name, token) in cookies(headers).filter(|(name, _)| name.starts_with(SHARE)).take(64) {
        let design = name.trim_start_matches(SHARE);
        let id = find.query_row(params![secret::sha256(token.as_bytes()), design], |row| row.get(0)).optional()?;
        open.extend(id.map(|id| (design.to_owned(), id)));
    }
    Ok(open)
}

/// Whether the key a caller came with is still one.
pub fn still(db: &Connection, caller: &Caller) -> Result<()> {
    let Owner::Key(id) = &caller.owner else { return Ok(()) };
    db.prepare_cached("SELECT 1 FROM keys WHERE id = ?1")?.query_row([id], |_| Ok(())).optional()?.ok_or_else(Error::unauthorized)
}

/// Says who asks and refuses what their role does not allow. `design` is the one the address
/// names: a share of another is told there is nothing there.
pub async fn require(app: &Arc<App>, parts: &Parts, role: Role, design: Option<&str>) -> Result<Caller> {
    let caller = identify(app, parts, design).await?;
    if let (Some(who), false) = (parts.extensions.get::<Who>(), caller.role == Role::Share) {
        let _ = who.0.set(caller.name.clone());
    }
    let by_cookie = caller.session.is_some() || caller.role == Role::Share;
    // With nothing to know a browser by, any page a person visits could write here in their name: a
    // browser says where a write comes from, and a program sends no origin.
    let by_nothing = caller.owner == Owner::Open && parts.headers.contains_key(header::ORIGIN);
    if (by_cookie || by_nothing) && !matches!(parts.method, Method::GET | Method::HEAD) {
        same_origin(app, &parts.headers)?;
    }
    if caller.role < role {
        return Err(Error::forbidden());
    }
    Ok(caller)
}

fn same_origin(app: &App, headers: &HeaderMap) -> Result<()> {
    if headers.get(header::ORIGIN).is_some_and(|origin| origin.as_bytes() == app.origin.as_bytes()) {
        return Ok(());
    }
    Err(Error::new(StatusCode::FORBIDDEN, format!("this request does not come from {}: open the page there", app.origin)))
}

/// The name in a header, which may have any letter.
fn given_name(headers: &HeaderMap) -> Result<Option<String>> {
    let Some(sent) = headers.get(NAME) else { return Ok(None) };
    let wrong = || Error::bad("X-Fastpencil-Name is a name in UTF-8, percent-encoded");
    let mut bytes = Vec::new();
    let mut rest = sent.as_bytes();
    while let [first, after @ ..] = rest {
        rest = after;
        if *first != b'%' {
            bytes.push(*first);
            continue;
        }
        let digits = after.get(..2).and_then(|two| std::str::from_utf8(two).ok()).ok_or_else(wrong)?;
        bytes.push(u8::from_str_radix(digits, 16).map_err(|_| wrong())?);
        rest = &after[2..];
    }
    let name = String::from_utf8(bytes).map_err(|_| wrong())?.trim().to_owned();
    crate::designs::named("name", &name)?;
    Ok(Some(name))
}

/// Who comes to an open server with no key. The address asked for must be its own: else a page
/// elsewhere, whose name was made to lead here, would read it as its own.
fn anyone(app: &App, headers: &HeaderMap) -> Result<Caller> {
    let host = headers.get(header::HOST).and_then(|host| host.to_str().ok()).unwrap_or_default().to_ascii_lowercase();
    if app.origin.split_once("://").is_none_or(|(_, own)| own != host) {
        return Err(Error::new(StatusCode::MISDIRECTED_REQUEST, format!("this server is {}: use that address", app.origin)));
    }
    Ok(Caller { role: Role::Edit, name: given_name(headers)?.unwrap_or_else(|| "Guest".into()), owner: Owner::Open, session: None, expires: None })
}

async fn identify(app: &Arc<App>, parts: &Parts, design: Option<&str>) -> Result<Caller> {
    let headers = parts.headers.clone();
    let design = design.map(str::to_owned);
    // Another scheme is some proxy's own, not a key: the cookies still say who this is.
    let bearer = headers.get(header::AUTHORIZATION).and_then(|sent| sent.to_str().ok()?.strip_prefix("Bearer "));
    if let Some(sent) = bearer {
        let hash = secret::sha256(sent.trim().as_bytes());
        let address = address(app, parts);
        let found = app.run(move |app| app.db.read(|db| key(app, db, &hash))).await?;
        app.limiter.judge(address, found.is_none(), app.config.clock.now())?;
        let mut caller = found.ok_or_else(Error::unauthorized)?;
        if app.config.open {
            caller.name = given_name(&headers)?.unwrap_or(caller.name);
        }
        return Ok(caller);
    }
    app.run(move |app| {
        app.db.read(|db| {
            if let Some((_, token)) = cookies(&headers).find(|(name, _)| *name == SESSION)
                && let Some(caller) = session(app, db, secret::sha256(token.as_bytes()))?
            {
                return Ok(caller);
            }
            if app.config.open {
                return anyone(app, &headers);
            }
            let open = shares(db, &headers)?;
            let here = open.iter().find(|(shared, _)| design.as_ref().is_none_or(|design| design == shared));
            match here {
                Some((_, id)) => Ok(Caller { role: Role::Share, name: "Guest".into(), owner: Owner::Share(id.clone()), session: None, expires: None }),
                None if open.is_empty() => Err(Error::unauthorized()),
                None => Err(Error::not_found()),
            }
        })
    })
    .await
}

#[derive(Deserialize)]
struct Login {
    key: String,
}

pub async fn login(State(app): State<Arc<App>>, request: Request) -> Result<Response> {
    let (parts, body) = request.into_parts();
    // A page elsewhere must not sign a person in with a key of its own.
    if parts.headers.contains_key(header::ORIGIN) {
        same_origin(&app, &parts.headers)?;
    }
    let address = address(&app, &parts);
    let sent: Login = http::body_within(&app, body, http::SMALL).await?;
    let hash = secret::sha256(sent.key.as_bytes());
    let found = app.run(move |app| app.db.read(|db| key(app, db, &hash))).await?;
    app.limiter.judge(address, found.is_none(), app.config.clock.now())?;
    let caller = found.ok_or_else(|| Error::new(StatusCode::UNAUTHORIZED, "that key is not one of this server: ask an admin for one"))?;
    if let Some(who) = parts.extensions.get::<Who>() {
        let _ = who.0.set(caller.name.clone());
    }
    let token = secret::token()?;
    let (kept, expires) = (secret::sha256(token.as_bytes()), app.config.clock.now() + MONTH * 1000);
    app.run(move |app| {
        app.db.write(|db| {
            let (key, env) = match &caller.owner {
                Owner::Key(id) => (Some(id), None),
                _ => (None, app.admin),
            };
            db.execute("INSERT INTO sessions (hash, key, env, expires) VALUES (?1, ?2, ?3, ?4)", params![kept, key, env, expires])?;
            Ok(())
        })
    })
    .await?;
    Ok((StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie(&app, SESSION, &token, MONTH))]).into_response())
}

pub async fn logout(State(app): State<Arc<App>>, request: Request) -> Result<Response> {
    let (parts, _) = request.into_parts();
    let caller = require(&app, &parts, Role::Share, None).await?;
    if caller.role == Role::Share {
        return Err(Error::forbidden());
    }
    let hash = caller.session.ok_or_else(|| Error::bad("there is no session to end: this is for a browser that signed in"))?;
    app.run(move |app| {
        app.db.write_then(
            |db| Ok(db.execute("DELETE FROM sessions WHERE hash = ?1", [hash])?),
            |_| app.hub.cut(Cut::Session(hash)),
        )
    })
    .await?;
    Ok((StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie(&app, SESSION, "", 0))]).into_response())
}

pub async fn me(State(app): State<Arc<App>>, request: Request) -> Result<Response> {
    let (parts, _) = request.into_parts();
    let caller = require(&app, &parts, Role::Share, None).await?;
    let mut told = serde_json::json!({"name": caller.name, "role": caller.role.name()});
    if app.config.open {
        told["open"] = true.into();
    }
    Ok(http::json(StatusCode::OK, &told))
}

#[derive(Serialize)]
struct Listed {
    id: String,
    name: String,
    role: &'static str,
    at: i64,
}

pub async fn keys(State(app): State<Arc<App>>, request: Request) -> Result<Response> {
    let (parts, _) = request.into_parts();
    require(&app, &parts, Role::Admin, None).await?;
    let all = app
        .run(|app| {
            app.db.read(|db| {
                let mut find = db.prepare_cached("SELECT id, name, role, at FROM keys ORDER BY at, id")?;
                let rows = find.query_map([], |row| Ok(Listed { id: row.get(0)?, name: row.get(1)?, role: Role::number(row.get(2)?).name(), at: row.get(3)? }))?;
                Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
            })
        })
        .await?;
    Ok(http::json(StatusCode::OK, &serde_json::json!({ "keys": all })))
}

#[derive(Deserialize)]
struct NewKey {
    name: String,
    role: String,
}

pub async fn make_key(State(app): State<Arc<App>>, request: Request) -> Result<Response> {
    let (parts, body) = request.into_parts();
    require(&app, &parts, Role::Admin, None).await?;
    let NewKey { name, role } = http::body(&app, body).await?;
    crate::designs::named("name", &name)?;
    let role = Role::of_key(&role).ok_or_else(|| Error::bad("role is one of view, edit and admin"))?;
    let (id, secret) = (secret::id()?, format!("fp_{}", secret::token()?));
    let made = serde_json::json!({"id": id, "name": name, "role": role.name(), "key": secret});
    app.run(move |app| {
        app.db.write(|db| {
            let hash = secret::sha256(secret.as_bytes());
            db.execute("INSERT INTO keys (id, name, role, hash, at) VALUES (?1, ?2, ?3, ?4, ?5)", params![id, name, role as i64, hash, app.config.clock.now()])?;
            Ok(())
        })
    })
    .await?;
    Ok(http::json(StatusCode::CREATED, &made))
}

pub async fn remove_key(State(app): State<Arc<App>>, Path(id): Path<String>, request: Request) -> Result<Response> {
    let (parts, _) = request.into_parts();
    require(&app, &parts, Role::Admin, None).await?;
    app.run(move |app| {
        app.db.write_then(
            // Its sessions go with it, by the foreign key.
            |db| match db.execute("DELETE FROM keys WHERE id = ?1", [&id])? {
                0 => Err(Error::not_found()),
                _ => Ok(()),
            },
            |()| app.hub.cut(Cut::Owner(Owner::Key(id.clone()))),
        )
    })
    .await?;
    Ok(http::done())
}
