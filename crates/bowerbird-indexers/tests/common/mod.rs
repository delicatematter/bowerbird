//! A form sign-in's Indexer against a site of the test's own.
#![allow(dead_code, reason = "each test file uses part of it")]

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use axum::Router;
use axum::response::Response;
use bowerbird_core::id::{AdapterId, IndexerId};
use bowerbird_core::store::Store;
use bowerbird_http::HttpClient;
use bowerbird_indexers::script::{ScriptHost, ScriptLimits};
use bowerbird_indexers::{Adapter, Adapters, Indexers, TABLES, Tracker};
use bowerbird_secrets::Secrets;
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

/// Indexer `id` running built-in `adapter` at `url`, with [`USERNAME`] and [`PASSWORD`].
pub fn indexers(adapter: &str, id: &IndexerId, url: &str) -> (Indexers, TempDir) {
    let (dir, _) =
        bowerbird_secrets::testing::secrets_with(&[("username", USERNAME), ("password", PASSWORD)]);
    let (indexers, _) = open(adapter, id, url, dir.path());
    (indexers, dir)
}

/// [`indexers`] over the Secrets and Store `dir` already holds, as a start would open them,
/// with its Secrets.
pub fn open(adapter: &str, id: &IndexerId, url: &str, dir: &Path) -> (Indexers, Secrets) {
    open_trackers(adapter, &[(id.clone(), json!({"url": url}))], dir)
}

/// [`open`] with a Tracker for each of `trackers`, its `site` fields over the defaults there.
pub fn open_trackers(
    adapter: &str,
    trackers: &[(IndexerId, Value)],
    dir: &Path,
) -> (Indexers, Secrets) {
    let secrets = Secrets::open(&dir.join("key"), &dir.join("secrets")).unwrap();
    let items = trackers.iter().map(|(id, fields)| {
        let mut item = json!({
            "adapter": adapter, "searching": {"result_pages_per_search": 1},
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
    let none: BTreeMap<AdapterId, Adapter> = BTreeMap::new();
    let http = HttpClient::new().unwrap();
    let indexers = Indexers::new(
        watch::channel(Arc::new(items)).1,
        Adapters::new(watch::channel(Arc::new(none)).1),
        Arc::new(host),
        http,
        secrets.clone(),
        Store::open(dir.join("bowerbird.db"), &[TABLES]).unwrap(),
        Arc::new(|| None),
    );
    (indexers, secrets)
}
