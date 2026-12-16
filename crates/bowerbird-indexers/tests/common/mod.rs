//! A form sign-in's Indexer against a site of the test's own.
#![allow(dead_code, reason = "each test file uses part of it")]

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use axum::Router;
use axum::response::Response;
use bowerbird_core::id::{IndexerId, TrackerScriptId};
use bowerbird_http::HttpClient;
use bowerbird_indexers::{IndexerScripts, Indexers, TABLES, Tracker, TrackerScript};
use bowerbird_script::{ScriptHost, ScriptLimits};
use bowerbird_secrets::Secrets;
use bowerbird_store::Store;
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

/// Indexer `id` running built-in `script` at `url`, with [`USERNAME`] and [`PASSWORD`].
pub fn indexers(script: &str, id: &IndexerId, url: &str) -> (Indexers, TempDir) {
    let (dir, _) =
        bowerbird_secrets::testing::secrets_with(&[("username", USERNAME), ("password", PASSWORD)]);
    let (indexers, _) = open(script, id, url, dir.path());
    (indexers, dir)
}

/// [`indexers`] over the Secrets and Store `dir` already holds, as a start would open them,
/// with its Secrets.
pub fn open(script: &str, id: &IndexerId, url: &str, dir: &Path) -> (Indexers, Secrets) {
    open_trackers(script, &[(id.clone(), json!({"url": url}))], dir)
}

/// [`open`] with a Tracker for each of `trackers`, its `site` fields over the defaults there.
pub fn open_trackers(
    script: &str,
    trackers: &[(IndexerId, Value)],
    dir: &Path,
) -> (Indexers, Secrets) {
    let secrets = Secrets::open(&dir.join("key"), &dir.join("secrets")).unwrap();
    let items = trackers.iter().map(|(id, fields)| {
        let mut item = json!({
            "script": script, "searching": {"max_pages": 1},
            "rate_limit": {"calls": "6000/m", "burst": 100},
            "site": {"access": {"username": "username", "password": "password"}},
        });
        let site = item["site"].as_object_mut().unwrap();
        site.extend(fields.as_object().unwrap().clone());
        let tracker: Tracker = serde_json::from_value(item).unwrap();
        (id.clone(), tracker)
    });
    let items: BTreeMap<IndexerId, Tracker> = items.collect();
    let mut host = ScriptHost::new(ScriptLimits::default());
    bowerbird_indexers::register_host_functions(host.engine_mut());
    let none: BTreeMap<TrackerScriptId, TrackerScript> = BTreeMap::new();
    let http = HttpClient::new().unwrap();
    let indexers = Indexers::new(
        watch::channel(Arc::new(items)).1,
        IndexerScripts::new(watch::channel(Arc::new(none)).1),
        Arc::new(host),
        http,
        secrets.clone(),
        Store::open(dir.join("bowerbird.db"), &[TABLES]).unwrap(),
        Arc::new(|| None),
    );
    (indexers, secrets)
}
