//! A form sign-in's Tracker against a site of the test's own.
#![allow(dead_code, reason = "each test program uses part of it")]
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use axum::Router;
use axum::response::Response;
use bowerbird_core::id::TrackerId;
use bowerbird_core::store::Store;
use bowerbird_http::HttpClient;
use bowerbird_secrets::Secrets;
use bowerbird_trackers::script::{ScriptHost, ScriptLimits};
use bowerbird_trackers::{Adapters, TABLES, Tracker, Trackers};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::watch;

pub const USERNAME: &str = "placeholder-user";
pub const PASSWORD: &str = "placeholder password";

/// Unwinds the connection's task, so hyper closes the socket without an answer. No panic
/// hook runs.
pub fn drop_connection() -> Response {
    std::panic::resume_unwind(Box::new("the connection drops"))
}

/// `app` served on a port of its own: its URL.
pub async fn serve(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

/// Tracker `id` running shipped `adapter` at `url`, with [`USERNAME`] and [`PASSWORD`].
pub fn trackers(adapter: &str, id: &TrackerId, url: &str) -> (Trackers, TempDir) {
    let (dir, _) =
        bowerbird_secrets::testing::secrets_with(&[("username", USERNAME), ("password", PASSWORD)]);
    let (trackers, _) = open(adapter, id, url, dir.path());
    (trackers, dir)
}

/// [`trackers`] over the Secrets and Store `dir` already holds, as a start would open them,
/// with its Secrets.
pub fn open(adapter: &str, id: &TrackerId, url: &str, dir: &Path) -> (Trackers, Secrets) {
    open_trackers(adapter, &[(id.clone(), json!({"url": url}))], dir)
}

/// [`open`] with a Tracker for each of `trackers`, its fields over the defaults there.
pub fn open_trackers(
    adapter: &str,
    trackers: &[(TrackerId, Value)],
    dir: &Path,
) -> (Trackers, Secrets) {
    let secrets = Secrets::open(&dir.join("key"), &dir.join("secrets")).unwrap();
    let items = trackers.iter().map(|(id, fields)| {
        let mut item = json!({
            "adapter": adapter, "pages_per_search": 1,
            "rate_limit": {"calls": "6000/m", "at_once": 100},
            "username": "username", "password": "password",
        });
        let own = item.as_object_mut().unwrap();
        own.extend(fields.as_object().unwrap().clone());
        let tracker: Tracker = serde_json::from_value(item).unwrap();
        (id.clone(), tracker)
    });
    let items: BTreeMap<TrackerId, Tracker> = items.collect();
    let mut host = ScriptHost::new(ScriptLimits::default());
    bowerbird_trackers::register_host_functions(host.engine_mut());
    let http = HttpClient::new().unwrap();
    let trackers = Trackers::new(
        watch::channel(Arc::new(items)).1,
        Adapters::new(watch::channel(Arc::new(bowerbird_trackers::shipped().clone())).1),
        Arc::new(host),
        http,
        secrets.clone(),
        Store::open(dir.join("bowerbird.db"), &[TABLES]).unwrap(),
        Arc::new(|| None),
    );
    (trackers, secrets)
}
