//! Jellyfin: takes the two library refresh calls and remembers them, served back at
//! `GET /debug/calls` so a test or a person can see what Bowerbird announced.

use std::sync::{Arc, Mutex, MutexGuard};

use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::routing::{get, post};
use serde::Serialize;
use serde_json::Value;

use crate::not_found::not_found;

/// Where the recorded calls are served, oldest first.
pub const JELLYFIN_CALLS_PATH: &str = "/debug/calls";

#[derive(Debug, Clone, Serialize)]
pub struct JellyfinCall {
    /// `/Library/Media/Updated` or `/Library/Refresh`.
    pub path: String,
    /// The JSON body; null for none.
    pub body: Value,
}

#[derive(Clone, Default)]
pub(crate) struct JellyfinStub {
    calls: Arc<Mutex<Vec<JellyfinCall>>>,
}

impl JellyfinStub {
    pub(crate) fn router(&self) -> Router {
        Router::new()
            .route("/Library/Media/Updated", post(record))
            .route("/Library/Refresh", post(record))
            .route(JELLYFIN_CALLS_PATH, get(calls))
            .fallback(not_found)
            .with_state(self.clone())
    }

    fn calls(&self) -> MutexGuard<'_, Vec<JellyfinCall>> {
        #[allow(
            clippy::expect_used,
            reason = "nothing panics while holding the lock; if it did, the stub is broken"
        )]
        self.calls.lock().expect("calls lock")
    }
}

/// Any key will do, but there must be one, as Jellyfin's own check would want.
async fn record(
    State(stub): State<JellyfinStub>,
    uri: Uri,
    headers: HeaderMap,
    body: String,
) -> StatusCode {
    let keyed = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("MediaBrowser ") && value.contains("Token=\""));
    if !keyed {
        return StatusCode::UNAUTHORIZED;
    }
    let body = if body.is_empty() {
        Value::Null
    } else {
        match serde_json::from_str(&body) {
            Ok(body) => body,
            Err(_) => return StatusCode::BAD_REQUEST,
        }
    };
    stub.calls().push(JellyfinCall {
        path: uri.path().to_owned(),
        body,
    });
    StatusCode::NO_CONTENT
}

async fn calls(State(stub): State<JellyfinStub>) -> Json<Vec<JellyfinCall>> {
    Json(stub.calls().clone())
}
