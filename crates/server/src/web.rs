//! The page and its files: read and packed once at start. Only those names exist.

use std::collections::HashMap;
use std::io::{self, Write as _};
use std::path::Path as FilePath;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use flate2::{Compression, write::GzEncoder};

use crate::App;
use crate::error::{Error, Result};
use crate::secret;

const PAGE: &str = "index.html";
const NO_PAGE: &[u8] = b"<!doctype html><title>FastPencil</title><p>This server has no web page: put one in FASTPENCIL_WEB and start it again.\n";

struct Asset {
    plain: Bytes,
    packed: Option<Bytes>,
    tag: String,
    kind: &'static str,
}

pub struct Web(HashMap<String, Asset>);

fn kind(name: &str) -> &'static str {
    match name.rsplit_once('.').map_or("", |(_, end)| end) {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "wasm" => "application/wasm",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn pack(name: &str, bytes: Vec<u8>) -> io::Result<Asset> {
    let mut gzip = GzEncoder::new(Vec::new(), Compression::best());
    gzip.write_all(&bytes)?;
    let packed = gzip.finish()?;
    let tag = secret::hex(secret::sha256(&bytes).get(..16).unwrap_or_default());
    let packed = (packed.len() < bytes.len()).then(|| Bytes::from(packed));
    Ok(Asset { plain: bytes.into(), packed, tag, kind: kind(name) })
}

fn walk(dir: &FilePath, under: &str, depth: u8, all: &mut HashMap<String, Asset>) -> io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        let Some(own) = path.file_name().and_then(|name| name.to_str()) else { continue };
        let name = format!("{under}/{own}");
        if path.is_dir() && depth < 8 {
            walk(&path, &name, depth + 1, all)?;
        } else if path.is_file() {
            let asset = pack(&name, std::fs::read(&path)?)?;
            all.insert(name, asset);
        }
    }
    Ok(())
}

impl Web {
    pub fn read(dir: &FilePath) -> io::Result<Self> {
        let mut all = HashMap::new();
        if dir.join("assets").is_dir() {
            walk(&dir.join("assets"), "assets", 0, &mut all)?;
        }
        let page = match std::fs::read(dir.join(PAGE)) {
            Ok(page) => page,
            Err(error) if error.kind() == io::ErrorKind::NotFound => NO_PAGE.to_vec(),
            Err(error) => return Err(error),
        };
        all.insert(PAGE.to_owned(), pack(PAGE, page)?);
        Ok(Self(all))
    }

    fn answer(&self, name: &str, asked: &HeaderMap) -> Result<Response> {
        let asset = self.0.get(name).ok_or_else(Error::not_found)?;
        let text = |name: header::HeaderName| asked.get(name).and_then(|value| value.to_str().ok()).unwrap_or_default();
        let takes_gzip = text(header::ACCEPT_ENCODING).split(',').any(|one| {
            let (coding, weight) = one.split_once(';').unwrap_or((one, ""));
            coding.trim() == "gzip" && weight.trim() != "q=0"
        });
        let packed = asset.packed.as_ref().filter(|_| takes_gzip);
        let tag = format!("\"{}{}\"", asset.tag, if packed.is_some() { "-gz" } else { "" });
        let headers = [(header::ETAG, tag.clone()), (header::CACHE_CONTROL, "no-cache".to_owned()), (header::VARY, "Accept-Encoding".to_owned())];
        if text(header::IF_NONE_MATCH).split(',').any(|one| one.trim().trim_start_matches("W/") == tag) {
            return Ok((StatusCode::NOT_MODIFIED, headers).into_response());
        }
        let kind = [(header::CONTENT_TYPE, asset.kind)];
        Ok(match packed {
            Some(packed) => (headers, kind, [(header::CONTENT_ENCODING, "gzip")], packed.clone()).into_response(),
            None => (headers, kind, asset.plain.clone()).into_response(),
        })
    }
}

pub async fn page(State(app): State<Arc<App>>, asked: HeaderMap) -> Result<Response> {
    app.web.answer(PAGE, &asked)
}

pub async fn asset(State(app): State<Arc<App>>, Path(name): Path<String>, asked: HeaderMap) -> Result<Response> {
    app.web.answer(&format!("assets/{name}"), &asked)
}

/// Where the app that was at this address before FastPencil had its service worker: a browser that still has it asks here.
pub async fn worker(State(app): State<Arc<App>>, asked: HeaderMap) -> Result<Response> {
    app.web.answer("assets/sw.js", &asked)
}
