//! #2133: films from TMDB and shows from TheTVDB through a relay, chosen per kind. The
//! stand-in relay passes calls on to stand-in upstreams with its own key, as the real one
//! does, and keeps every request it saw.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::http::{HeaderMap, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use bowerbird_core::{CallContext, Caller};
use bowerbird_http::testing::{Answer, replay};
use bowerbird_tvdb::testing::{KEY, TOKEN};
use serde_json::{Value, json};

/// The instance's own TMDB key.
const OWN_TMDB_KEY: &str = "made-up-own-tmdb-key";
/// The key the stand-in relay holds for TMDB.
const RELAY_TMDB_KEY: &str = "made-up-relay-tmdb-key";
const ABOUT: &[u8] = include_bytes!("../tests/fixtures/relay/about.json");

async fn call(app: &crate::App, name: &str, input: Value) -> Result<Value, String> {
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    app.registry
        .call(context, name, input)
        .await
        .map_err(|error| format!("{error:?}"))
}

async fn ok(app: &crate::App, name: &str, input: Value) -> Value {
    call(app, name, input)
        .await
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

async fn save(app: &crate::App, input: Value) {
    let saved = ok(app, "settings_save", input).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
}

const FILM: fn() -> Value = || json!({"kind": "film", "tmdb_id": 438631});
const SHOW: fn() -> Value = || json!({"kind": "show", "tvdb_id": 900001});

/// A TMDB answering any call with a key from the recorded film; every key it got, in order.
async fn tmdb() -> (String, Arc<Mutex<Vec<String>>>) {
    let keys = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&keys);
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../bowerbird-tmdb/tests/fixtures");
    let url = replay(dir, move |call| {
        let Some(key) = call.query.get("api_key") else {
            return Answer::Made(StatusCode::UNAUTHORIZED.into_response());
        };
        seen.lock().expect("keys").push(key.clone());
        match call.path.as_str() {
            "/movie/438631" => Answer::Recorded("movie_438631.json".to_owned(), StatusCode::OK),
            _ => Answer::Made(StatusCode::NOT_FOUND.into_response()),
        }
    })
    .await
    .expect("replay");
    (url, keys)
}

struct StandInRelay {
    url: String,
    seen: Arc<Mutex<Vec<String>>>,
    refusing: Arc<AtomicBool>,
}

impl StandInRelay {
    fn seen(&self) -> Vec<String> {
        self.seen.lock().expect("seen").clone()
    }

    fn refuse(&self) {
        self.refusing.store(true, Ordering::SeqCst);
    }
}

/// Passes `/tmdb/…` to `tmdb` with its own key and `/tvdb/…` to `tvdb` with its own token;
/// while refusing, answers 429 with Retry-After.
async fn relay(tmdb: &str, tvdb: &str) -> StandInRelay {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let refusing = Arc::new(AtomicBool::new(false));
    let (tmdb, tvdb) = (tmdb.to_owned(), tvdb.to_owned());
    let state = (Arc::clone(&seen), Arc::clone(&refusing));
    let app = Router::new().fallback(
        move |method: Method, uri: Uri, headers: HeaderMap, body: Bytes| {
            let (seen, refusing) = state.clone();
            let (tmdb, tvdb) = (tmdb.clone(), tvdb.clone());
            async move {
                let body = String::from_utf8_lossy(&body);
                seen.lock()
                    .expect("seen")
                    .push(format!("{method} {uri} {headers:?} {body}"));
                if refusing.load(Ordering::SeqCst) {
                    return (
                        StatusCode::TOO_MANY_REQUESTS,
                        [(header::RETRY_AFTER, "120")],
                    )
                        .into_response();
                }
                pass(&uri, &tmdb, &tvdb).await
            }
        },
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("address"));
    tokio::spawn(async move { axum::serve(listener, app).await });
    StandInRelay {
        url,
        seen,
        refusing,
    }
}

async fn pass(uri: &Uri, tmdb: &str, tvdb: &str) -> Response {
    let query = uri
        .query()
        .map(|query| format!("{query}&"))
        .unwrap_or_default();
    let path = uri.path();
    let client = reqwest::Client::new();
    let request = if path == "/about" {
        return ([(header::CONTENT_TYPE, "application/json")], ABOUT).into_response();
    } else if let Some(rest) = path.strip_prefix("/tmdb") {
        client.get(format!("{tmdb}{rest}?{query}api_key={RELAY_TMDB_KEY}"))
    } else if let Some(rest) = path.strip_prefix("/tvdb") {
        client
            .get(format!("{tvdb}{rest}?{query}"))
            .bearer_auth(TOKEN)
    } else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let answer = request.send().await.expect("the upstream answers");
    let status = StatusCode::from_u16(answer.status().as_u16()).expect("status");
    let body = answer.bytes().await.expect("body");
    (status, [(header::CONTENT_TYPE, "application/json")], body).into_response()
}

async fn app(dir: &std::path::Path, tmdb: &str, tvdb: &str) -> crate::App {
    crate::folders::Folders::under(dir);
    let sources = crate::SourceConstants {
        tmdb_url: Some(tmdb.to_owned()),
        tvdb_url: Some(tvdb.to_owned()),
        ..Default::default()
    };
    crate::app_with_sources(dir, sources)
}

fn metadata_unavailable(warnings: &Value) -> Vec<Value> {
    (warnings["items"].as_array().cloned().unwrap_or_default())
        .into_iter()
        .filter(|warning| warning["kind"] == "metadata_unavailable")
        .collect()
}

#[tokio::test]
async fn a_film_and_a_show_through_the_relay_read_as_direct_and_no_key_reaches_it() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, tmdb_keys) = tmdb().await;
    let tvdb = bowerbird_tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    let app = app(dir.path(), &tmdb, &tvdb).await;

    let own = json!({
        "secrets": {"tmdb.api_key": OWN_TMDB_KEY, "tvdb.api_key": KEY},
        "values": {"tmdb.api_key": "tmdb.api_key", "tvdb.api_key": "tvdb.api_key",
            "metadata.films": "tmdb", "metadata.shows": "skyhook"},
    });
    save(&app, own).await;
    let direct_film = ok(&app, "title_lookup", FILM()).await;
    let direct_show = ok(&app, "title_lookup", SHOW()).await;
    assert!(relay.seen().is_empty(), "{:?}", relay.seen());

    let about = ok(&app, "relay_about", json!({})).await;
    assert_eq!(about["upstreams"], json!([]), "no address, no call");
    let relayed = json!({"values": {"metadata.films": "relay", "metadata.shows": "relay",
        "relay.addresses": [relay.url]}});
    save(&app, relayed).await;
    let film = ok(&app, "title_lookup", FILM()).await;
    let show = ok(&app, "title_lookup", SHOW()).await;
    assert_eq!(film["title"], direct_film["title"]);
    assert_eq!(show["title"], direct_show["title"]);
    let about = ok(&app, "relay_about", json!({})).await;
    assert_eq!(about["upstreams"][0]["name"], "tmdb", "{about}");

    let seen = relay.seen();
    assert!(
        seen.iter()
            .any(|request| request.contains("/tmdb/movie/438631"))
    );
    assert!(
        seen.iter()
            .any(|request| request.contains("/tvdb/series/900001"))
    );
    for request in &seen {
        for secret in [OWN_TMDB_KEY, KEY, TOKEN, "/login"] {
            assert!(
                !request.contains(secret),
                "{secret} reached the relay: {request}"
            );
        }
    }
    let keys = tmdb_keys.lock().expect("keys").clone();
    assert_eq!(
        keys,
        [OWN_TMDB_KEY, RELAY_TMDB_KEY],
        "TMDB once direct, once relayed"
    );
}

#[tokio::test]
async fn a_refusing_relay_waits_its_retry_after_then_the_next_then_the_own_key() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, tmdb_keys) = tmdb().await;
    let tvdb = bowerbird_tvdb::testing::serve().await;
    let first = relay(&tmdb, &tvdb).await;
    let second = relay(&tmdb, &tvdb).await;
    let app = app(dir.path(), &tmdb, &tvdb).await;
    let films = dir.path().join("films");
    std::fs::create_dir_all(&films).expect("folder");
    let library = json!({"kind": "library", "id": "library", "item": {"media_paths": [
        {"id": "films", "path": films, "placement": [{"kind": "film"}]},
    ], "default_for_films": "films", "default_for_shows": "films"}});
    save(&app, json!({"config": [library]})).await;

    save(&app, json!({"values": {"metadata.films": "relay"}})).await;
    let unset = call(&app, "title_lookup", FILM())
        .await
        .expect_err("no address");
    assert!(unset.contains("relay.addresses"), "{unset}");

    first.refuse();
    let addresses = json!({"values": {"relay.addresses": [first.url, second.url]}});
    save(&app, addresses).await;
    let looked = ok(&app, "title_lookup", FILM()).await;
    let added = ok(
        &app,
        "want_add",
        json!({"kind": "film", "name": looked["title"]["name"],
        "ids": looked["title"]["ids"], "profile_id": "4k"}),
    )
    .await;
    let matched = json!({"want_id": added["id"], "tmdb_id": 438631});
    let matched = ok(&app, "want_match", matched).await;
    assert_eq!(matched["want"]["matched"], true, "{matched}");
    assert_eq!(
        first.seen().len(),
        1,
        "asked once, then left for its Retry-After"
    );
    assert!(!second.seen().is_empty(), "the second address answered");

    second.refuse();
    let title_id = matched["want"]["title"]["id"].clone();
    let name = matched["want"]["title"]["name"].clone();
    for _ in 0..2 {
        let refresh = json!({"title_id": title_id});
        call(&app, "title_refresh", refresh)
            .await
            .expect_err("no relay answers");
    }
    let held = ok(&app, "title_get", json!({"title_id": title_id})).await;
    assert_eq!(held["title"]["name"], name, "stored data stays: {held}");
    let warnings = metadata_unavailable(&ok(&app, "warning_list", json!({})).await);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(warnings[0]["metadata_source"], "relay");
    assert_eq!(first.seen().len(), 1, "still waiting out its Retry-After");
    assert!(
        tmdb_keys
            .lock()
            .expect("keys")
            .iter()
            .all(|key| key == RELAY_TMDB_KEY)
    );

    let own = json!({"secrets": {"tmdb.api_key": OWN_TMDB_KEY},
        "values": {"tmdb.api_key": "tmdb.api_key"}});
    save(&app, own).await;
    ok(&app, "title_refresh", json!({"title_id": title_id})).await;
    assert_eq!(
        tmdb_keys.lock().expect("keys").last().map(String::as_str),
        Some(OWN_TMDB_KEY),
        "the own key is used while no relay answers"
    );
    let warnings = metadata_unavailable(&ok(&app, "warning_list", json!({})).await);
    assert!(warnings.is_empty(), "an answer closes it: {warnings:?}");
}
