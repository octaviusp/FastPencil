//! Designs, their versions and their share links. A version is a manifest, never changed after.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Path, Query, Request, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use rusqlite::{Connection, OptionalExtension as _, Row, Transaction, params};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::auth::{self, Owner, Role};
use crate::error::{Error, Result};
use crate::http::{self, body};
use crate::live::Cut;
use crate::{App, secret};

const PAGES: usize = 1000;
const MEDIA: usize = 10_000;
const TYPES: [&str; 6] = ["image/png", "image/jpeg", "image/gif", "image/webp", "video/mp4", "video/quicktime"];
/// How long a share may still read what was the latest.
pub const OVERLAP: i64 = 60_000;

pub const FIG: i64 = 0;
pub const PICTURE: i64 = 1;
pub const PACK: i64 = 2;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    fig: Fig,
    media: Vec<Media>,
    pages: Vec<Sheet>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Fig {
    hash: String,
    size: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Media {
    name: String,
    hash: String,
    size: u64,
    r#type: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sheet {
    id: String,
    name: String,
    pack: String,
    size: u64,
    layers: u64,
}

impl Manifest {
    /// Every blob named: its hash, its size, its kind and its type.
    fn blobs(&self) -> impl Iterator<Item = (&str, u64, i64, Option<&str>)> {
        let fig = std::iter::once((self.fig.hash.as_str(), self.fig.size, FIG, None));
        let media = self.media.iter().map(|m| (m.hash.as_str(), m.size, PICTURE, Some(m.r#type.as_str())));
        let pages = self.pages.iter().map(|p| (p.pack.as_str(), p.size, PACK, None));
        fig.chain(media).chain(pages)
    }

    /// What can be told of a manifest without looking at what is kept.
    fn check(&self) -> Result<()> {
        if self.pages.len() > PAGES || self.media.len() > MEDIA {
            return Err(Error::bad(format!("a design has {PAGES} pages and {MEDIA} media at most")));
        }
        if let Some((hash, ..)) = self.blobs().find(|(hash, ..)| !secret::is_hash(hash)) {
            return Err(Error::bad(format!("\"{}\" is not a SHA-256 in 64 lower hex digits", hash.chars().take(80).collect::<String>())));
        }
        self.media.iter().try_for_each(|m| short("a media name", &m.name))?;
        self.pages.iter().try_for_each(|p| short("a page name", &p.name).and_then(|()| short("a page id", &p.id)))?;
        match self.media.iter().find(|m| !TYPES.contains(&m.r#type.as_str())) {
            Some(_) => Err(Error::bad(format!("the type of a media is one of {}", TYPES.join(" ")))),
            None => Ok(()),
        }
    }

    /// That every blob is here and is as large as said.
    fn check_blobs(&self, db: &Connection) -> Result<()> {
        let mut find = db.prepare_cached("SELECT size FROM blobs WHERE hash = ?1")?;
        for (hash, size, ..) in self.blobs() {
            let kept: Option<i64> = find.query_row([hash], |row| row.get(0)).optional()?;
            let kept = kept.ok_or_else(|| Error::bad(format!("blob {hash} is not here: PUT it, then send the version again")))?;
            if u64::try_from(kept).ok() != Some(size) {
                return Err(Error::bad(format!("blob {hash} has {kept} bytes, not {size}: send its true size")));
            }
        }
        Ok(())
    }
}

/// At most 200 characters and none that control.
pub fn short(what: &str, text: &str) -> Result<()> {
    if text.chars().count() > 200 || text.chars().any(char::is_control) {
        return Err(Error::bad(format!("{what} is at most 200 characters, without control characters")));
    }
    Ok(())
}

/// A short text that is not empty.
pub fn named(what: &str, text: &str) -> Result<()> {
    if text.is_empty() {
        return Err(Error::bad(format!("give a {what}")));
    }
    short(what, text)
}

#[derive(Serialize)]
struct Design {
    id: String,
    name: String,
    folder: String,
    version: i64,
    updated: i64,
    by: String,
    /// Who made its first version.
    author: String,
}

const DESIGN: &str = "id, name, folder, version, updated, by";
/// Those, and who made it.
const TOLD: &str = "id, name, folder, version, updated, by, (SELECT first.by FROM versions first WHERE first.design = designs.id AND first.version = 1)";

fn row(row: &Row) -> rusqlite::Result<Design> {
    Ok(Design { id: row.get(0)?, name: row.get(1)?, folder: row.get(2)?, version: row.get(3)?, updated: row.get(4)?, by: row.get(5)?, author: row.get::<_, Option<String>>(6)?.unwrap_or_default() })
}

/// A design that is not deleted.
fn find(db: &Connection, id: &str) -> Result<Design> {
    let mut find = db.prepare_cached(&format!("SELECT {TOLD} FROM designs WHERE id = ?1 AND deleted IS NULL"))?;
    find.query_row([id], row).optional()?.ok_or_else(Error::not_found)
}

/// Refuses a folder and name that another design has, and says which.
fn free(db: &Connection, folder: &str, name: &str, but: &str) -> Result<()> {
    let mut find = db.prepare_cached("SELECT id FROM designs WHERE folder = ?1 AND name = ?2 AND deleted IS NULL AND id <> ?3")?;
    let taken: Option<String> = find.query_row([folder, name, but], |row| row.get(0)).optional()?;
    match taken {
        Some(id) => Err(Error::new(StatusCode::CONFLICT, format!("\"{name}\" is taken in that folder: publish to the design that has it, or use another name")).with("id", id)),
        None => Ok(()),
    }
}

/// Writes a version and what it names.
fn keep(db: &Transaction, design: &Design, who: &str, text: &str, manifest: &Manifest) -> Result<()> {
    db.prepare_cached("INSERT INTO versions (design, version, at, by, who, manifest) VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?
        .execute(params![design.id, design.version, design.updated, design.by, who, text])?;
    let mut refer = db.prepare_cached(
        "INSERT INTO refs (design, hash, last, kind, type) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (design, hash) DO UPDATE SET last = excluded.last, kind = excluded.kind, type = excluded.type",
    )?;
    for (hash, _, kind, media) in manifest.blobs() {
        refer.execute(params![design.id, hash, design.version, kind, media])?;
    }
    Ok(())
}

pub async fn list(State(app): State<Arc<App>>, Query(query): Query<HashMap<String, String>>, request: Request) -> Result<Response> {
    let (parts, _) = request.into_parts();
    auth::require(&app, &parts, Role::View, None).await?;
    let all = app
        .run(move |app| {
            app.db.read(|db| {
                let sql = format!(
                    "SELECT {TOLD} FROM designs WHERE deleted IS NULL AND (?1 IS NULL OR folder = ?1) AND (?2 IS NULL OR name = ?2) ORDER BY updated DESC, id"
                );
                let mut find = db.prepare_cached(&sql)?;
                let rows = find.query_map(params![query.get("folder"), query.get("name")], row)?;
                Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
            })
        })
        .await?;
    Ok(http::json(StatusCode::OK, &serde_json::json!({ "designs": all })))
}

#[derive(Deserialize)]
struct New {
    name: String,
    folder: String,
    manifest: Manifest,
    #[serde(default)]
    who: Option<String>,
}

pub async fn create(State(app): State<Arc<App>>, request: Request) -> Result<Response> {
    let (parts, sent) = request.into_parts();
    let caller = auth::require(&app, &parts, Role::Edit, None).await?;
    let New { name, folder, manifest, who } = body(&app, sent).await?;
    named("name", &name)?;
    short("a folder", &folder)?;
    let who = who.unwrap_or_default();
    short("who", &who)?;
    manifest.check()?;
    let text = serde_json::to_string(&manifest)?;
    let id = secret::id()?;
    let made = app
        .run(move |app| {
            app.db.write(|db| {
                free(db, &folder, &name, "")?;
                manifest.check_blobs(db)?;
                let design = Design { id, name, folder, version: 1, updated: app.config.clock.now(), by: caller.name.clone(), author: caller.name };
                db.execute(
                    &format!("INSERT INTO designs ({DESIGN}) VALUES (?1, ?2, ?3, ?4, ?5, ?6)"),
                    params![design.id, design.name, design.folder, design.version, design.updated, design.by],
                )?;
                keep(db, &design, &who, &text, &manifest)?;
                Ok(design)
            })
        })
        .await?;
    Ok(http::json(StatusCode::CREATED, &made))
}

#[derive(Serialize)]
struct Shown {
    #[serde(flatten)]
    design: Design,
    manifest: Box<RawValue>,
}

pub async fn show(State(app): State<Arc<App>>, Path(id): Path<String>, Query(query): Query<HashMap<String, String>>, request: Request) -> Result<Response> {
    let (parts, _) = request.into_parts();
    let caller = auth::require(&app, &parts, Role::Share, Some(&id)).await?;
    let asked = number(&query, "version")?;
    let shown = app
        .run(move |app| {
            app.db.read(|db| {
                let mut design = find(db, &id)?;
                let wanted = asked.unwrap_or(design.version);
                if caller.role == Role::Share && wanted != design.version && !was_latest_since(db, &id, wanted, app.config.clock.now() - OVERLAP)? {
                    return Err(Error::not_found());
                }
                let mut get = db.prepare_cached("SELECT at, by, manifest FROM versions WHERE design = ?1 AND version = ?2")?;
                let got: Option<(i64, String, String)> = get.query_row(params![id, wanted], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).optional()?;
                let (at, by, manifest) = got.ok_or_else(Error::not_found)?;
                (design.version, design.updated, design.by) = (wanted, at, by);
                Ok(Shown { design, manifest: RawValue::from_string(manifest)? })
            })
        })
        .await?;
    Ok(http::json(StatusCode::OK, &shown))
}

/// Whether `version` was still the latest after `since`: the one that followed it came later.
pub fn was_latest_since(db: &Connection, design: &str, version: i64, since: i64) -> Result<bool> {
    let mut find = db.prepare_cached("SELECT at FROM versions WHERE design = ?1 AND version = ?2")?;
    let followed: Option<i64> = find.query_row(params![design, version.saturating_add(1)], |row| row.get(0)).optional()?;
    Ok(followed.is_some_and(|at| at > since))
}

fn number(query: &HashMap<String, String>, name: &str) -> Result<Option<i64>> {
    let parse = |text: &String| text.parse().map_err(|_| Error::bad(format!("?{name}= takes a number")));
    query.get(name).map(parse).transpose()
}

#[derive(Deserialize)]
struct Change {
    name: Option<String>,
    folder: Option<String>,
}

pub async fn change(State(app): State<Arc<App>>, Path(id): Path<String>, request: Request) -> Result<Response> {
    let (parts, sent) = request.into_parts();
    auth::require(&app, &parts, Role::Edit, Some(&id)).await?;
    let Change { name, folder } = body(&app, sent).await?;
    name.as_deref().map_or(Ok(()), |name| named("name", name))?;
    folder.as_deref().map_or(Ok(()), |folder| short("a folder", folder))?;
    let changed = app
        .run(move |app| {
            app.db.write(|db| {
                let mut design = find(db, &id)?;
                design.name = name.unwrap_or(design.name);
                design.folder = folder.unwrap_or(design.folder);
                free(db, &design.folder, &design.name, &id)?;
                db.execute("UPDATE designs SET name = ?2, folder = ?3 WHERE id = ?1", params![id, design.name, design.folder])?;
                Ok(design)
            })
        })
        .await?;
    Ok(http::json(StatusCode::OK, &changed))
}

pub async fn remove(State(app): State<Arc<App>>, Path(id): Path<String>, request: Request) -> Result<Response> {
    let (parts, _) = request.into_parts();
    auth::require(&app, &parts, Role::Admin, Some(&id)).await?;
    app.run(move |app| {
        app.db.write_then(
            |db| match db.execute("UPDATE designs SET deleted = ?2 WHERE id = ?1 AND deleted IS NULL", params![id, app.config.clock.now()])? {
                0 => Err(Error::not_found()),
                _ => Ok(()),
            },
            |()| app.hub.cut(Cut::Design(id.clone())),
        )
    })
    .await?;
    Ok(http::done())
}

pub async fn restore(State(app): State<Arc<App>>, Path(id): Path<String>, request: Request) -> Result<Response> {
    let (parts, _) = request.into_parts();
    auth::require(&app, &parts, Role::Admin, Some(&id)).await?;
    let back = app
        .run(move |app| {
            app.db.write(|db| {
                let since = app.config.clock.now() - crate::config::millis(app.config.trash);
                let sql = format!("SELECT {TOLD} FROM designs WHERE id = ?1 AND (deleted IS NULL OR deleted > ?2)");
                let design = db.query_row(&sql, params![id, since], row).optional()?.ok_or_else(Error::not_found)?;
                free(db, &design.folder, &design.name, &id)?;
                db.execute("UPDATE designs SET deleted = NULL WHERE id = ?1", [&id])?;
                Ok(design)
            })
        })
        .await?;
    Ok(http::json(StatusCode::OK, &back))
}

#[derive(Serialize)]
struct Version {
    version: i64,
    at: i64,
    by: String,
    who: String,
}

pub async fn versions(State(app): State<Arc<App>>, Path(id): Path<String>, Query(query): Query<HashMap<String, String>>, request: Request) -> Result<Response> {
    let (parts, _) = request.into_parts();
    auth::require(&app, &parts, Role::View, Some(&id)).await?;
    let before = number(&query, "before")?.unwrap_or(i64::MAX);
    let all = app
        .run(move |app| {
            app.db.read(|db| {
                find(db, &id)?;
                let mut list = db.prepare_cached("SELECT version, at, by, who FROM versions WHERE design = ?1 AND version < ?2 ORDER BY version DESC LIMIT 200")?;
                let rows = list.query_map(params![id, before], |row| Ok(Version { version: row.get(0)?, at: row.get(1)?, by: row.get(2)?, who: row.get(3)? }))?;
                Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
            })
        })
        .await?;
    Ok(http::json(StatusCode::OK, &serde_json::json!({ "versions": all })))
}

#[derive(Deserialize)]
struct Next {
    base: i64,
    /// The design's hash in that version: after a backup is restored, a number is not enough.
    #[serde(default)]
    fig: Option<String>,
    manifest: Manifest,
    #[serde(default)]
    who: Option<String>,
    #[serde(default)]
    layers: Vec<String>,
}

/// Compare-and-set on the latest version: of those who publish from one base, one does.
pub async fn publish(State(app): State<Arc<App>>, Path(id): Path<String>, request: Request) -> Result<Response> {
    let (parts, sent) = request.into_parts();
    let caller = auth::require(&app, &parts, Role::Edit, Some(&id)).await?;
    let Next { base, fig, manifest, who, layers } = body(&app, sent).await?;
    let who = who.unwrap_or_default();
    short("who", &who)?;
    if layers.len() > MEDIA || layers.iter().any(|layer| layer.len() > 64) {
        return Err(Error::bad(format!("layers are {MEDIA} ids at most, of 64 characters each")));
    }
    manifest.check()?;
    let text = serde_json::to_string(&manifest)?;
    let (version, made) = app
        .run(move |app| {
            app.db.write_then(
                |db| {
                    // The body can take minutes to come, and the key end meanwhile.
                    auth::still(db, &caller)?;
                    let mut design = find(db, &id)?;
                    let mut same = db.prepare_cached("SELECT json_extract(manifest, '$.fig.hash') = ?3 FROM versions WHERE design = ?1 AND version = ?2")?;
                    let same = fig.as_ref().map_or(Ok(true), |fig| same.query_row(params![id, design.version, fig], |row| row.get(0)))?;
                    if base != design.version || !same {
                        let told = format!("the design is at version {}: take it, redo your change and send it with that base", design.version);
                        return Err(Error::new(StatusCode::CONFLICT, told).with("version", design.version));
                    }
                    let mut latest = db.prepare_cached("SELECT manifest = ?3 FROM versions WHERE design = ?1 AND version = ?2")?;
                    if latest.query_row(params![id, design.version, text], |row| row.get(0))? {
                        return Ok((design.version, false));
                    }
                    manifest.check_blobs(db)?;
                    (design.version, design.updated, design.by) = (design.version + 1, app.config.clock.now(), caller.name.clone());
                    db.prepare_cached("UPDATE designs SET version = ?2, updated = ?3, by = ?4 WHERE id = ?1")?
                        .execute(params![id, design.version, design.updated, design.by])?;
                    keep(db, &design, &who, &text, &manifest)?;
                    Ok((design.version, true))
                },
                // Told while nothing else is written, so that watchers hear versions in order.
                |&(version, made)| {
                    if made {
                        app.hub.version(&id, version, &caller.name, &who, &layers);
                    }
                },
            )
        })
        .await?;
    let status = if made { StatusCode::CREATED } else { StatusCode::OK };
    Ok(http::json(status, &serde_json::json!({ "version": version })))
}

pub async fn share(State(app): State<Arc<App>>, Path(design): Path<String>, request: Request) -> Result<Response> {
    let (parts, _) = request.into_parts();
    let caller = auth::require(&app, &parts, Role::Edit, Some(&design)).await?;
    let (id, token) = (secret::id()?, secret::token()?);
    let url = format!("{}/s/{token}", app.origin);
    let made = serde_json::json!({"id": id, "url": url});
    app.run(move |app| {
        app.db.write(|db| {
            find(db, &design)?;
            db.execute(
                "INSERT INTO shares (id, design, hash, at, by) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id, design, secret::sha256(token.as_bytes()), app.config.clock.now(), caller.name],
            )?;
            Ok(())
        })
    })
    .await?;
    Ok(http::json(StatusCode::CREATED, &made))
}

#[derive(Serialize)]
struct Link {
    id: String,
    at: i64,
    by: String,
}

pub async fn shares(State(app): State<Arc<App>>, Path(design): Path<String>, request: Request) -> Result<Response> {
    let (parts, _) = request.into_parts();
    auth::require(&app, &parts, Role::Edit, Some(&design)).await?;
    let all = app
        .run(move |app| {
            app.db.read(|db| {
                find(db, &design)?;
                let mut list = db.prepare_cached("SELECT id, at, by FROM shares WHERE design = ?1 ORDER BY at, id")?;
                let rows = list.query_map([&design], |row| Ok(Link { id: row.get(0)?, at: row.get(1)?, by: row.get(2)? }))?;
                Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
            })
        })
        .await?;
    Ok(http::json(StatusCode::OK, &serde_json::json!({ "shares": all })))
}

pub async fn unshare(State(app): State<Arc<App>>, Path((design, share)): Path<(String, String)>, request: Request) -> Result<Response> {
    let (parts, _) = request.into_parts();
    auth::require(&app, &parts, Role::Edit, Some(&design)).await?;
    app.run(move |app| {
        app.db.write_then(
            |db| {
                find(db, &design)?;
                match db.execute("DELETE FROM shares WHERE id = ?1 AND design = ?2", [&share, &design])? {
                    0 => Err(Error::not_found()),
                    _ => Ok(()),
                }
            },
            |()| app.hub.cut(Cut::Owner(Owner::Share(share.clone()))),
        )
    })
    .await?;
    Ok(http::done())
}

/// A share link: gives the browser the cookie and sends it to the design.
pub async fn open_share(State(app): State<Arc<App>>, Path(token): Path<String>) -> Result<Response> {
    let hash = secret::sha256(token.as_bytes());
    let design: Option<String> = app
        .run(move |app| {
            app.db.read(|db| {
                let mut find = db.prepare_cached("SELECT d.id FROM shares s JOIN designs d ON d.id = s.design WHERE s.hash = ?1 AND d.deleted IS NULL")?;
                Ok(find.query_row([hash], |row| row.get(0)).optional()?)
            })
        })
        .await?;
    let design = design.ok_or_else(|| Error::new(StatusCode::NOT_FOUND, "this link no longer opens anything: ask for a new one"))?;
    let cookie = auth::cookie(&app, &format!("{}{design}", auth::SHARE), &token, auth::MONTH);
    let headers = [(header::LOCATION, format!("/d/{design}")), (header::SET_COOKIE, cookie), (header::CACHE_CONTROL, "no-store".to_owned())];
    Ok((StatusCode::SEE_OTHER, headers).into_response())
}
