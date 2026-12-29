//! The bytes, each under the SHA-256 of what was sent: written beside its place, synced, then
//! renamed, and removed only a day after nothing names it.

use std::fs::File;
use std::io;
use std::path::{Path as FilePath, PathBuf};
use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use rusqlite::{OptionalExtension as _, params};
use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _, AsyncWriteExt as _};

use crate::auth::{self, Role};
use crate::config::millis;
use crate::db::{Db, lock};
use crate::error::{Error, Result};
use crate::http::{self, Pieces, body};
use crate::{App, designs, secret};

const DIR: &str = "blobs";
const ASKED: usize = 10_000;

/// Where a blob is: `blobs/ab/abcdef…`. The hash has been checked.
pub fn place(data: &FilePath, hash: &str) -> PathBuf {
    data.join(DIR).join(hash.get(..2).unwrap_or_default()).join(hash)
}

fn sync_dir(dir: &FilePath) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

/// Makes the 256 folders at once, so that no upload has to.
pub fn prepare(data: &FilePath) -> io::Result<()> {
    let blobs = data.join(DIR);
    for first in 0..=255u8 {
        std::fs::create_dir_all(blobs.join(secret::hex(&[first])))?;
    }
    sync_dir(&blobs)?;
    sync_dir(data)
}

/// After a stop: uploads cut short are removed. A whole blob the database does not know, as after
/// a crash between its rename and its row, gets its day of grace. Nothing else is removed here,
/// so a database that was lost or old costs no blob at once.
pub fn recover(data: &FilePath, db: &Db, now: i64) -> Result<()> {
    let mut found = Vec::new();
    for folder in std::fs::read_dir(data.join(DIR))? {
        let folder = folder?;
        // Whatever else was left here, such as a .DS_Store, is let be.
        if !folder.file_type()?.is_dir() {
            continue;
        }
        for entry in std::fs::read_dir(folder.path())? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with(".part") {
                std::fs::remove_file(entry.path())?;
            } else if secret::is_hash(&name) {
                found.push((name, entry.metadata()?.len()));
            }
        }
    }
    db.write(|db| {
        let mut adopt = db.prepare_cached("INSERT OR IGNORE INTO blobs (hash, size, seen) VALUES (?1, ?2, ?3)")?;
        for (hash, size) in found {
            adopt.execute(params![hash, i64::try_from(size).unwrap_or(i64::MAX), now])?;
        }
        Ok(())
    })
}

/// Purges what was deleted long ago, sessions that ended, and blobs nothing names.
pub fn collect(app: &App) -> Result<()> {
    let _turn = lock(&app.collecting);
    // A backup under way still copies them.
    let held = File::create(app.config.data.join("collect.lock"))?;
    if held.try_lock().is_err() {
        return Ok(());
    }
    let now = app.config.clock.now();
    app.db.write_then(
        |db| {
            db.execute("DELETE FROM designs WHERE deleted <= ?1", [now - millis(app.config.trash)])?;
            db.execute("DELETE FROM sessions WHERE expires <= ?1", [now])?;
            let mut dead = db.prepare_cached("DELETE FROM blobs WHERE seen < ?1 AND NOT EXISTS (SELECT 1 FROM refs WHERE refs.hash = blobs.hash) RETURNING hash")?;
            let rows = dead.query_map([now - millis(app.config.blob_grace)], |row| row.get::<_, String>(0))?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        },
        // Still the only writer: no upload of the same bytes can slip in between.
        |dead| {
            for hash in dead {
                let _ = std::fs::remove_file(place(&app.config.data, hash));
            }
        },
    )?;
    Ok(())
}

#[derive(Deserialize)]
struct Asked {
    hashes: Vec<String>,
}

pub async fn missing(State(app): State<Arc<App>>, request: Request) -> Result<Response> {
    let (parts, sent) = request.into_parts();
    auth::require(&app, &parts, Role::Edit, None).await?;
    let Asked { hashes } = body(&app, sent).await?;
    if hashes.len() > ASKED || !hashes.iter().all(|hash| secret::is_hash(hash)) {
        return Err(Error::bad(format!("ask about {ASKED} hashes at most, each a SHA-256 in 64 lower hex digits")));
    }
    let missing = app
        .run(move |app| {
            app.db.write(|db| {
                // Saying a blob is here starts its day again: the version that names it is coming.
                let mut touch = db.prepare_cached("UPDATE blobs SET seen = ?2 WHERE hash = ?1")?;
                let now = app.config.clock.now();
                let mut missing = Vec::new();
                for hash in hashes {
                    if touch.execute(params![hash, now])? == 0 || !place(&app.config.data, &hash).is_file() {
                        missing.push(hash);
                    }
                }
                Ok(missing)
            })
        })
        .await?;
    Ok(http::json(StatusCode::OK, &serde_json::json!({ "missing": missing })))
}

/// A file that is removed unless it is renamed: whatever ends an upload leaves nothing.
struct Part(PathBuf);

impl Drop for Part {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub async fn store(State(app): State<Arc<App>>, Path(hash): Path<String>, request: Request) -> Result<Response> {
    let (parts, sent) = request.into_parts();
    auth::require(&app, &parts, Role::Edit, None).await?;
    if !secret::is_hash(&hash) {
        return Err(Error::bad("a blob is named by its SHA-256 in 64 lower hex digits"));
    }
    let max = app.config.max_blob;
    let announced = parts.headers.get(header::CONTENT_LENGTH).and_then(|length| length.to_str().ok()?.parse::<u64>().ok());
    if announced.is_some_and(|length| length > max) {
        return Err(Error::new(StatusCode::PAYLOAD_TOO_LARGE, format!("a blob is at most {max} bytes: send less")));
    }
    let to = place(&app.config.data, &hash);
    let part = Part(to.with_file_name(format!("{hash}.{}.part", secret::id()?)));
    let mut file = tokio::fs::File::create_new(&part.0).await?;
    let mut hasher = Sha256::new();
    let mut pieces = Pieces::new(sent, max, app.config.patience);
    while let Some(piece) = pieces.next().await? {
        hasher.update(&piece);
        file.write_all(&piece).await?;
    }
    if secret::hex(&hasher.finalize()) != hash {
        return Err(Error::bad("the bytes do not have that SHA-256: send them again under their own"));
    }
    file.flush().await?;
    file.sync_all().await?;
    let size = i64::try_from(pieces.size).map_err(Error::internal)?;
    let was = app
        .run(move |app| {
            app.db.write(|db| {
                let known = db.query_row("SELECT 1 FROM blobs WHERE hash = ?1", [&hash], |_| Ok(())).optional()?;
                let was = known.is_some() && to.is_file();
                std::fs::rename(&part.0, &to)?;
                sync_dir(to.parent().unwrap_or(&app.config.data))?;
                db.execute(
                    "INSERT INTO blobs (hash, size, seen) VALUES (?1, ?2, ?3) ON CONFLICT (hash) DO UPDATE SET size = excluded.size, seen = excluded.seen",
                    params![hash, size, app.config.clock.now()],
                )?;
                Ok(was)
            })
        })
        .await?;
    Ok(if was { StatusCode::OK } else { StatusCode::CREATED }.into_response())
}

/// What one `Range` asks of `size` bytes: the first and the last, `Err` when none of them exist,
/// and nothing for what is answered whole.
fn range(header: &str, size: u64) -> Option<std::result::Result<(u64, u64), ()>> {
    let (from, to) = header.strip_prefix("bytes=")?.split_once('-')?;
    let number = |text: &str| text.bytes().all(|b| b.is_ascii_digit()).then(|| text.parse::<u64>().ok()).flatten();
    let end = size.saturating_sub(1);
    let (first, last) = match (from.is_empty(), to.is_empty()) {
        (false, true) => (number(from)?, end),
        (false, false) => {
            let (from, to) = (number(from)?, number(to)?);
            if to < from {
                return None;
            }
            (from, to.min(end))
        }
        (true, false) => match number(to)? {
            0 => return Some(Err(())),
            count => (size.saturating_sub(count), end),
        },
        (true, true) => return None,
    };
    Some(if first < size { Ok((first, last)) } else { Err(()) })
}

struct Kind {
    kind: i64,
    media: Option<String>,
}

pub async fn fetch(State(app): State<Arc<App>>, Path((design, hash)): Path<(String, String)>, request: Request) -> Result<Response> {
    let (parts, _) = request.into_parts();
    let caller = auth::require(&app, &parts, Role::Share, Some(&design)).await?;
    let wanted = hash.clone();
    let kind = app
        .run(move |app| {
            app.db.read(|db| {
                let mut find = db.prepare_cached(
                    "SELECT r.kind, r.type, r.last, d.version FROM refs r JOIN designs d ON d.id = r.design WHERE r.design = ?1 AND r.hash = ?2 AND d.deleted IS NULL",
                )?;
                let found: Option<(Kind, i64, i64)> =
                    find.query_row([&design, &wanted], |row| Ok((Kind { kind: row.get(0)?, media: row.get(1)? }, row.get(2)?, row.get(3)?))).optional()?;
                let (kind, last, latest) = found.ok_or_else(Error::not_found)?;
                // A link is to look: the design itself is for those with a key.
                if caller.role == Role::Share && kind.kind == designs::FIG {
                    return Err(Error::not_found());
                }
                if caller.role == Role::Share && last != latest && !designs::was_latest_since(db, &design, last, app.config.clock.now() - designs::OVERLAP)? {
                    return Err(Error::not_found());
                }
                Ok(kind)
            })
        })
        .await?;
    send(&app, &hash, &kind, &parts.headers).await
}

async fn send(app: &App, hash: &str, kind: &Kind, asked: &HeaderMap) -> Result<Response> {
    let tag = format!("\"{hash}\"");
    let mut headers = HeaderMap::new();
    let mut set = |name: header::HeaderName, value: &str| -> Result<()> {
        headers.insert(name, HeaderValue::from_str(value)?);
        Ok(())
    };
    set(header::ETAG, &tag)?;
    set(header::CACHE_CONTROL, "private, max-age=31536000, immutable")?;
    set(header::ACCEPT_RANGES, "bytes")?;
    // Whatever was uploaded, a browser runs none of it.
    set(header::CONTENT_SECURITY_POLICY, "default-src 'none'; sandbox")?;
    set(header::CONTENT_TYPE, kind.media.as_deref().unwrap_or("application/octet-stream"))?;
    match kind.kind {
        designs::PACK => set(header::CONTENT_ENCODING, "gzip")?,
        designs::PICTURE => {}
        _ => set(header::CONTENT_DISPOSITION, "attachment")?,
    }
    let text = |name: header::HeaderName| asked.get(name).and_then(|value| value.to_str().ok());
    if text(header::IF_NONE_MATCH).is_some_and(|known| known.split(',').any(|one| one.trim() == tag || one.trim() == "*")) {
        return Ok((StatusCode::NOT_MODIFIED, headers).into_response());
    }
    let mut file = tokio::fs::File::open(place(&app.config.data, hash)).await?;
    let size = file.metadata().await?.len();
    let asked_range = text(header::RANGE).filter(|_| text(header::IF_RANGE).is_none_or(|known| known == tag)).and_then(|sent| range(sent, size));
    let (status, first, length) = match asked_range {
        Some(Err(())) => {
            let mut refused = Error::new(StatusCode::RANGE_NOT_SATISFIABLE, "the range is past the end of the blob: ask within it").into_response();
            refused.headers_mut().insert(header::CONTENT_RANGE, HeaderValue::from_str(&format!("bytes */{size}"))?);
            return Ok(refused);
        }
        Some(Ok((first, last))) => {
            headers.insert(header::CONTENT_RANGE, HeaderValue::from_str(&format!("bytes {first}-{last}/{size}"))?);
            (StatusCode::PARTIAL_CONTENT, first, last - first + 1)
        }
        None => (StatusCode::OK, 0, size),
    };
    file.seek(io::SeekFrom::Start(first)).await?;
    headers.insert(header::CONTENT_LENGTH, length.into());
    let pieces = futures_util::stream::try_unfold(file.take(length), |mut file| async move {
        let mut piece = vec![0; 64 << 10];
        let read = file.read(&mut piece).await?;
        piece.truncate(read);
        Ok::<_, io::Error>((read > 0).then(|| (Bytes::from(piece), file)))
    });
    Ok((status, headers, Body::from_stream(pieces)).into_response())
}
