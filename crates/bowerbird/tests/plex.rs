//! #2769: `plex_test` against a stand-in Plex.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use axum::response::IntoResponse as _;
use bowerbird::events::{Outlets, PlexServer};
use bowerbird_core::id::{PlexServerId, UserId};
use bowerbird_core::store::Store;
use bowerbird_core::{CallContext, Caller, EventBus, Registry};
use bowerbird_http::HttpClient;
use bowerbird_http::testing::{Answer, Call, REFUSING, replay};
use serde_json::json;
use tokio::sync::watch;

/// One stand-in plays a server per path: Plex, a Jellyfin given as a Plex, and one that
/// answers an error; a wrong token is refused at every path. Mutations: `reach` reading any
/// JSON as Plex (`wrong_app` reads `ready`); the token not sent (every set one reads
/// `refused`).
#[tokio::test]
async fn a_test_reads_each_plex_in_the_client_state_words() {
    const TOKEN: &str = "made-up-token";
    let paths: Arc<Mutex<Vec<String>>> = Arc::default();
    let answer = {
        let paths = Arc::clone(&paths);
        move |call: &Call| {
            paths.lock().unwrap().push(call.path.clone());
            let token = (call.headers.get("x-plex-token")).and_then(|value| value.to_str().ok());
            if token != Some(TOKEN) {
                return Answer::Made(StatusCode::UNAUTHORIZED.into_response());
            }
            match call.path.as_str() {
                "/plex/" => Answer::Recorded("plex/root.json".into(), StatusCode::OK),
                "/jellyfin/" => {
                    Answer::Recorded("jellyfin/System/Info.json".into(), StatusCode::OK)
                }
                _ => Answer::Made(StatusCode::INTERNAL_SERVER_ERROR.into_response()),
            }
        }
    };
    let fixtures =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/events/hand-written");
    let base = replay(fixtures, answer).await.unwrap();

    let (_secrets_dir, secrets) =
        bowerbird_secrets::testing::secrets_with(&[("good", TOKEN), ("bad", "wrong-token")]);
    let server = |url: String, token: &str| json!({ "url": url, "token": token });
    let servers: BTreeMap<PlexServerId, PlexServer> = serde_json::from_value(json!({
        "ready": server(format!("{base}/plex"), "good"),
        "refused": server(format!("{base}/plex"), "bad"),
        "erring": server(format!("{base}/broken"), "good"),
        "closed": server(format!("http://{REFUSING}"), "good"),
        "jellyfin": server(format!("{base}/jellyfin"), "good"),
        "unset": server(format!("{base}/plex"), "never-set"),
    }))
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(
        dir.path().join("bowerbird.db"),
        &[bowerbird::events::TABLES],
    )
    .unwrap();
    let outlets = Outlets::new(
        watch::channel(Arc::default()).1,
        watch::channel(Arc::new(servers)).1,
        store.clone(),
        EventBus::default(),
        HttpClient::new().unwrap(),
        secrets,
    );
    let mut registry = Registry::default();
    bowerbird::events::register(&mut registry, &store, &outlets).unwrap();
    let context = CallContext {
        caller: Caller::User(UserId::generate()),
    };

    let tested = registry
        .call(context, "plex_test", json!({}))
        .await
        .unwrap();
    assert_eq!(
        tested,
        json!({"servers": {
            "ready": "ready",
            "refused": "refused",
            "erring": "down",
            "closed": "down",
            "jellyfin": "wrong_app",
            "unset": null,
        }})
    );
    let mut paths = paths.lock().unwrap().clone();
    paths.sort();
    assert_eq!(
        paths,
        ["/broken/", "/jellyfin/", "/plex/", "/plex/"],
        "one call per server whose token is set, at its own address"
    );
}
