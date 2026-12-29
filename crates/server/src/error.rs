//! A refusal or a failure, in words that say what to do next.

use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value};

pub type Result<T> = std::result::Result<T, Error>;

/// Why a request failed inside: it goes to the log, never to who asked.
#[derive(Clone)]
pub struct Cause(pub String);

#[derive(Debug)]
pub struct Error {
    status: StatusCode,
    body: Map<String, Value>,
    cause: Option<String>,
    retry: Option<i64>,
}

impl Error {
    pub fn new(status: StatusCode, message: impl Into<String>) -> Self {
        let body = Map::from_iter([("error".to_owned(), Value::String(message.into()))]);
        Self { status, body, cause: None, retry: None }
    }

    /// Adds what the caller needs to go on, such as the latest version.
    pub fn with(mut self, name: &str, value: impl Into<Value>) -> Self {
        self.body.insert(name.to_owned(), value.into());
        self
    }

    pub fn internal(cause: impl std::fmt::Display) -> Self {
        let full = |cause: &str| cause.contains("No space left on device") || cause.contains("database or disk is full");
        if full(&cause.to_string()) {
            let mut error = Self::new(StatusCode::INSUFFICIENT_STORAGE, "the server has no room left: tell whoever runs it");
            error.cause = Some(cause.to_string());
            return error;
        }
        let mut error = Self::new(StatusCode::INTERNAL_SERVER_ERROR, "the server failed: try again, and if it goes on look at its log");
        error.cause = Some(cause.to_string());
        error
    }

    pub fn bad(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }

    pub fn unauthorized() -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "send a key as \"Authorization: Bearer <key>\", sign in, or open a share link again")
    }

    pub fn forbidden() -> Self {
        Self::new(StatusCode::FORBIDDEN, "your role does not allow this: ask an admin for a key that does")
    }

    pub fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "there is nothing here for you: check the address")
    }

    pub fn limited(seconds: i64) -> Self {
        let mut error = Self::new(StatusCode::TOO_MANY_REQUESTS, format!("too many wrong keys from your address: wait {seconds} s"));
        error.retry = Some(seconds);
        error
    }
}

impl<E: std::error::Error> From<E> for Error {
    fn from(error: E) -> Self {
        Self::internal(error)
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let mut response = crate::http::json(self.status, &self.body);
        if let Some(seconds) = self.retry {
            response.headers_mut().insert(header::RETRY_AFTER, seconds.into());
        }
        if let Some(cause) = self.cause {
            response.extensions_mut().insert(Cause(cause));
        }
        response
    }
}
