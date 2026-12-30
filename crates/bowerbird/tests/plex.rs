//! A Plex server as a Sink and `plex_test`, against a stand-in Plex.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::http::{StatusCode, Uri};
use axum::response::IntoResponse as _;
use bowerbird::events::{Outlets, PlexServer};
use bowerbird_core::id::{PlexServerId, UserId};
use bowerbird_core::store::Store;
use bowerbird_core::{CallContext, Caller, ConfigKind as _, EventBus, Registry};
use bowerbird_http::HttpClient;
use bowerbird_http::testing::{Answer, Call, REFUSING, replay};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::sink_rig::start;

/// A Plex whose films section is in `/media/films` and `/media/more`, whose shows are in
/// `/media/shows`, and whose third section never held a file; records each rescan asked of it.
async fn fake_plex() -> (String, Arc<Mutex<Vec<String>>>) {
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let record = {
        let asked = Arc::clone(&asked);
        move |uri: Uri| async move {
            if uri.path() == "/library/sections" {
                let section = |key: &str, changed: i64, paths: &[&str]| {
                    let at: Vec<Value> = paths.iter().map(|path| json!({"path": path})).collect();
                    json!({"key": key, "contentChangedAt": changed, "Location": at})
                };
                let sections = [
                    section("1", 40, &["/media/films", "/media/more"]),
                    section("2", 41, &["/media/shows"]),
                    section("3", -1, &["/media/empty"]),
                    // Its key is no id, so it is passed over.
                    section("../4", -1, &["/media/odd"]),
                ];
                return json!({"MediaContainer": {"Directory": sections}}).to_string();
            }
            asked.lock().unwrap().push(uri.to_string());
            String::new()
        }
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, Router::new().fallback(record)).await });
    (url, asked)
}

#[tokio::test]
async fn plex_rescans_the_changed_folders_in_the_sections_that_hold_them() {
    let many: Vec<String> = (0..101)
        .map(|n| format!("/pool/films/Film {n}/Film {n}.mkv"))
        .collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let film = "/library/sections/1/refresh";
    let cases: [(&str, &[&str], &[&str]); 6] = [
        (
            "a folder as Plex sees it, in its section",
            &[
                "/pool/films/Up (2009)/Up.mkv",
                "/pool/shows/Up/Season 01/Up S01E01.mkv",
            ],
            &[
                "/library/sections/1/refresh?path=%2Fmedia%2Ffilms%2FUp+%282009%29",
                "/library/sections/2/refresh?path=%2Fmedia%2Fshows%2FUp%2FSeason+01",
            ],
        ),
        (
            "a section's second folder",
            &["/pool/more/Up/Up.mkv"],
            &["/library/sections/1/refresh?path=%2Fmedia%2Fmore%2FUp"],
        ),
        (
            "a folder no section holds",
            &["/pool/filmstrips/Up/Up.mkv"],
            &[],
        ),
        (
            "a section that never held a file is scanned whole",
            &["/pool/empty/Up/Up.mkv"],
            &["/library/sections/3/refresh"],
        ),
        (
            "a section whose key is no id",
            &["/pool/odd/Up/Up.mkv"],
            &[],
        ),
        ("more than 100 folders", &many, &[film]),
    ];
    for (case, placed, expected) in cases {
        let (url, asked) = fake_plex().await;
        let mappings = json!([{"path_in_bowerbird": "/pool", "path_in_plex": "/media"}]);
        let rig = start(
            PlexServer::KEY,
            json!({"url": url, "path_mappings": mappings}),
        )
        .await;
        rig.place(placed).await;
        let status = rig
            .status_when(|status| status["sent_at"].is_string())
            .await;
        assert_eq!(status["failing"], Value::Null, "{case}: {status:#}");
        assert_eq!(*asked.lock().unwrap(), expected, "{case}");
    }
}

#[tokio::test]
async fn a_folder_under_a_wrong_mapping_is_sent_once_the_mapping_is_corrected() {
    let (url, asked) = fake_plex().await;
    let server = |films: &str| {
        let mappings = json!([{"path_in_bowerbird": "/pool/films", "path_in_plex": films},
                              {"path_in_bowerbird": "/pool", "path_in_plex": "/media"}]);
        json!({"url": url, "path_mappings": mappings})
    };
    let rig = start(PlexServer::KEY, server("/data/wrong")).await;
    // Another entry's folder is sent as ever.
    rig.place(&["/pool/shows/Up/Season 01/Up S01E01.mkv"]).await;
    let sent = rig
        .status_when(|status| status["sent_at"].is_string())
        .await;
    assert_eq!(sent["failing"], Value::Null, "{sent:#}");
    asked.lock().unwrap().clear();

    rig.place(&["/pool/films/Up (2009)/Up.mkv"]).await;
    let failing = rig
        .status_when(|status| status["failing"].is_string())
        .await;
    assert_eq!(failing["cursor"], sent["cursor"], "the change is kept");
    assert!(asked.lock().unwrap().is_empty());

    rig.save(server("/media/films"));
    rig.status_when(|status| status["failing"].is_null()).await;
    assert_eq!(
        *asked.lock().unwrap(),
        ["/library/sections/1/refresh?path=%2Fmedia%2Ffilms%2FUp+%282009%29"]
    );
}

/// One stand-in plays a server per path: Plex, a Jellyfin given as a Plex, and one that
/// answers an error; a wrong token is refused at every path.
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
                "/plex/library/sections" => Answer::Made(
                    json!({"MediaContainer": {"Directory": [
                        {"key": "1", "Location": [{"path": "/media/films"}]},
                    ]}})
                    .to_string()
                    .into_response(),
                ),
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
    let mapped = |plex: &str| {
        let mut server = server(format!("{base}/plex"), "good");
        server["path_mappings"] = json!([{"path_in_bowerbird": "/pool", "path_in_plex": plex}]);
        server
    };
    let servers: BTreeMap<PlexServerId, PlexServer> = serde_json::from_value(json!({
        "ready": server(format!("{base}/plex"), "good"),
        "above_a_library": mapped("/media"),
        "in_a_library": mapped("/media/films/new"),
        "in_no_library": mapped("/media/film"),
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
            "above_a_library": "ready",
            "in_a_library": "ready",
            "in_no_library": "wrong_path",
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
        [
            "/broken/",
            "/jellyfin/",
            "/plex/",
            "/plex/",
            "/plex/",
            "/plex/",
            "/plex/",
            "/plex/library/sections",
            "/plex/library/sections",
            "/plex/library/sections"
        ],
        "one call per server whose token is set, at its own address, and one more with mappings"
    );
}
