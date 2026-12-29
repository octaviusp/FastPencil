//! The routes, what every answer carries, the log, and how bodies are read.

use std::net::IpAddr;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, BodyDataStream, Bytes};
use axum::extract::{MatchedPath, Request, State};
use axum::http::{HeaderName, HeaderValue, Method, StatusCode, header};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse as _, Response};
use axum::routing::{delete, get, post, put};
use futures_util::StreamExt as _;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::sync::Notify;
use tokio::time::Instant;

use crate::error::{Cause, Error, Result};
use crate::{App, auth, blobs, designs, live, web};

const JSON_LIMIT: u64 = 8 << 20;
/// What someone not yet known may send.
pub const SMALL: u64 = 4096;
/// A body slower than this, past the patience given at first, is given up.
const SLOWEST: u64 = 4096;
const POLICY: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' blob: data:; \
    media-src 'self' blob:; connect-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'";

/// The address a connection comes from.
#[derive(Clone, Copy)]
pub struct Peer(pub IpAddr);

/// Closes the connection a request came on.
#[derive(Clone)]
pub struct Kill(pub Arc<Notify>);

/// Who the log says asked: set once the key is known.
#[derive(Clone, Default)]
pub struct Who(pub Arc<OnceLock<String>>);

pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/api/login", post(auth::login))
        .route("/api/logout", post(auth::logout))
        .route("/api/me", get(auth::me))
        .route("/api/keys", get(auth::keys).post(auth::make_key))
        .route("/api/keys/{key}", delete(auth::remove_key))
        .route("/api/designs", get(designs::list).post(designs::create))
        .route("/api/designs/{id}", get(designs::show).patch(designs::change).delete(designs::remove))
        .route("/api/designs/{id}/restore", post(designs::restore))
        .route("/api/designs/{id}/versions", get(designs::versions).post(designs::publish))
        .route("/api/designs/{id}/blobs/{hash}", get(blobs::fetch))
        .route("/api/designs/{id}/shares", get(designs::shares).post(designs::share))
        .route("/api/designs/{id}/shares/{share}", delete(designs::unshare))
        .route("/api/designs/{id}/live", get(live::watch))
        .route("/api/designs/{id}/here", post(live::here))
        .route("/api/missing", post(blobs::missing))
        .route("/api/blobs/{hash}", put(blobs::store))
        .route("/s/{token}", get(designs::open_share))
        .route("/", get(web::page))
        .route("/d/{id}", get(web::page))
        .route("/assets/{*name}", get(web::asset))
        .route("/sw.js", get(web::worker))
        .fallback(async || Error::not_found())
        .layer(from_fn_with_state(Arc::clone(&app), around))
        .with_state(app)
}

async fn health(State(app): State<Arc<App>>) -> Result<Response> {
    app.run(|app| app.db.read(|db| Ok(db.query_row("SELECT count(*) FROM keys", [], |_| Ok(()))?))).await?;
    Ok(json(StatusCode::OK, &serde_json::json!({"ok": true, "version": env!("CARGO_PKG_VERSION")})))
}

/// The answer of a server that waits for another to leave the folder.
pub fn waiting(health: bool) -> Response {
    if health {
        return json(StatusCode::OK, &serde_json::json!({"ok": true, "version": env!("CARGO_PKG_VERSION"), "waiting": true}));
    }
    json(StatusCode::SERVICE_UNAVAILABLE, &serde_json::json!({"error": "the server is being replaced by a new version: try again in a moment"}))
}

/// The headers every answer has, errors in JSON, and one line of log.
async fn around(State(app): State<Arc<App>>, mut request: Request, next: Next) -> Response {
    let started = Instant::now();
    let method = request.method().clone();
    // The template, never the path: a path can hold a share's token.
    let route = request.extensions().get::<MatchedPath>().map_or_else(|| "*".to_owned(), |path| path.as_str().to_owned());
    let who = Who::default();
    request.extensions_mut().insert(who.clone());
    let mut response = next.run(request).await;

    let status = response.status();
    let is_json = response.headers().get(header::CONTENT_TYPE).is_some_and(|kind| kind == "application/json");
    if (status.is_client_error() || status.is_server_error()) && !is_json {
        // What the router refuses by itself answers in words too.
        let mut told = Error::new(status, format!("{}: check the method and the address", status.canonical_reason().unwrap_or("refused"))).into_response();
        for allow in response.headers().get_all(header::ALLOW) {
            told.headers_mut().append(header::ALLOW, allow.clone());
        }
        response = told;
    }
    let headers = response.headers_mut();
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    headers.insert(HeaderName::from_static("x-robots-tag"), HeaderValue::from_static("noindex"));
    headers.entry(header::CONTENT_SECURITY_POLICY).or_insert(HeaderValue::from_static(POLICY));

    let quiet = route == "/health" || (method == Method::GET && route == "/api/designs/{id}/blobs/{hash}");
    if !quiet || status.is_server_error() {
        let mut line = serde_json::json!({
            "at": app.config.clock.now(), "method": method.as_str(), "route": route, "status": status.as_u16(),
            "ms": u64::try_from(started.elapsed().as_micros()).unwrap_or(0) as f64 / 1000.0,
            "key": who.0.get().map_or("guest", String::as_str),
        });
        if let (Some(cause), Some(line)) = (response.extensions().get::<Cause>(), line.as_object_mut()) {
            line.insert("cause".into(), cause.0.clone().into());
        }
        (app.config.log)(&line.to_string());
    }
    response
}

pub fn json<T: Serialize + ?Sized>(status: StatusCode, value: &T) -> Response {
    let (status, body) = match serde_json::to_vec(value) {
        Ok(body) => (status, body),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, br#"{"error":"the server could not write its answer"}"#.to_vec()),
    };
    let headers = [(header::CONTENT_TYPE, "application/json"), (header::CACHE_CONTROL, "no-store")];
    (status, headers, body).into_response()
}

pub fn done() -> Response {
    StatusCode::NO_CONTENT.into_response()
}

/// A body read piece by piece, giving up on one that is too large, silent or too slow.
pub struct Pieces {
    stream: BodyDataStream,
    started: Instant,
    patience: Duration,
    limit: u64,
    pub size: u64,
}

impl Pieces {
    pub fn new(body: Body, limit: u64, patience: Duration) -> Self {
        Self { stream: body.into_data_stream(), started: Instant::now(), patience, limit, size: 0 }
    }

    pub async fn next(&mut self) -> Result<Option<Bytes>> {
        let paced = self.started + self.patience + Duration::from_secs(self.size / SLOWEST);
        let until = paced.min(Instant::now() + self.patience);
        let next = tokio::time::timeout_at(until, self.stream.next()).await;
        let next = next.map_err(|_| Error::new(StatusCode::REQUEST_TIMEOUT, "the body came too slowly: send it again"))?;
        let Some(piece) = next else { return Ok(None) };
        let piece = piece.map_err(|_| Error::bad("the body stopped before its end: send it again"))?;
        self.size = self.size.saturating_add(piece.len() as u64);
        if self.size > self.limit {
            return Err(Error::new(StatusCode::PAYLOAD_TOO_LARGE, format!("the body is over {} bytes: send less", self.limit)));
        }
        Ok(Some(piece))
    }
}

/// A JSON body of 8 MB at most.
pub async fn body<T: DeserializeOwned>(app: &App, body: Body) -> Result<T> {
    body_within(app, body, JSON_LIMIT).await
}

pub async fn body_within<T: DeserializeOwned>(app: &App, body: Body, limit: u64) -> Result<T> {
    let mut pieces = Pieces::new(body, limit, app.config.patience);
    let mut all = Vec::new();
    while let Some(piece) = pieces.next().await? {
        all.extend_from_slice(&piece);
    }
    serde_json::from_slice(&all).map_err(|error| Error::bad(format!("the body is not the JSON this takes: {error}")))
}
