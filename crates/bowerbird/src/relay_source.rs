//! #2133: films from TMDB and shows from TheTVDB through a relay, chosen per kind. The
//! stand-in relay passes calls on to stand-in upstreams with its own key, as the real one
//! does, and keeps every request it saw.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Bytes;
use axum::http::{HeaderMap, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use bowerbird_core::{CallContext, Caller};
use bowerbird_http::testing::{Answer, replay};
use bowerbird_tvdb::testing::{KEY, TOKEN};
use serde_json::{Value, json};

/// The instance's own TMDB key.
pub(crate) const OWN_TMDB_KEY: &str = "made-up-own-tmdb-key";
/// An own TMDB key TMDB refuses.
const REFUSED_TMDB_KEY: &str = "made-up-refused-tmdb-key";
/// The key the stand-in relay holds for TMDB.
pub(crate) const RELAY_TMDB_KEY: &str = "made-up-relay-tmdb-key";
const ABOUT: &[u8] = include_bytes!("../tests/fixtures/relay/about.json");

pub(crate) async fn call(app: &crate::App, name: &str, input: Value) -> Result<Value, String> {
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    app.registry
        .call(context, name, input)
        .await
        .map_err(|error| format!("{error:?}"))
}

pub(crate) async fn ok(app: &crate::App, name: &str, input: Value) -> Value {
    call(app, name, input)
        .await
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

pub(crate) async fn save(app: &crate::App, input: Value) {
    let saved = ok(app, "settings_save", input).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
}

const FILM: fn() -> Value = || json!({"kind": "film", "tmdb_id": 438631});
const SHOW: fn() -> Value = || json!({"kind": "show", "tvdb_id": 900001});

/// A TMDB answering any call with a key from the recorded film; every key it got, in order.
pub(crate) async fn tmdb() -> (String, Arc<Mutex<Vec<String>>>) {
    let keys = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&keys);
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../bowerbird-tmdb/tests/fixtures");
    let url = replay(dir, move |call| {
        let Some(key) = call.query.get("api_key") else {
            return Answer::Made(StatusCode::UNAUTHORIZED.into_response());
        };
        seen.lock().expect("keys").push(key.clone());
        if key == REFUSED_TMDB_KEY {
            return Answer::Made(StatusCode::UNAUTHORIZED.into_response());
        }
        match call.path.as_str() {
            "/movie/438631" => Answer::Recorded("movie_438631.json".to_owned(), StatusCode::OK),
            _ => Answer::Made((StatusCode::NOT_FOUND, TMDB_NOT_FOUND).into_response()),
        }
    })
    .await
    .expect("replay");
    (url, keys)
}

/// A refusal bowerbird-relay makes itself (its `Relay::refuse`): a status, the body
/// `{"error": reason}`, and Retry-After when waiting helps.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RelayRefusal(
    pub(crate) StatusCode,
    pub(crate) &'static str,
    pub(crate) Option<&'static str>,
);

const UNKNOWN_PATH: RelayRefusal = RelayRefusal(StatusCode::NOT_FOUND, "unknown_path", None);
pub(crate) const QUERY: RelayRefusal = RelayRefusal(StatusCode::NOT_FOUND, "query", None);
const CLIENT_LIMIT: RelayRefusal =
    RelayRefusal(StatusCode::TOO_MANY_REQUESTS, "client_limit", Some("120"));

const SEARCH_BUDGET: RelayRefusal =
    RelayRefusal(StatusCode::SERVICE_UNAVAILABLE, "search_budget", Some("30"));
/// delicatematter/bowerbird-relay#14.
const CLIENT_TOO_OLD: RelayRefusal =
    RelayRefusal(StatusCode::UPGRADE_REQUIRED, "client_too_old", None);

/// Every refusal bowerbird-relay makes, as its `relay.rs` answers them. It answers `method`
/// only to a call Bowerbird never makes.
const REFUSALS: [RelayRefusal; 14] = [
    SEARCH_BUDGET,
    CLIENT_TOO_OLD,
    UNKNOWN_PATH,
    QUERY,
    RelayRefusal(StatusCode::METHOD_NOT_ALLOWED, "method", None),
    CLIENT_LIMIT,
    RelayRefusal(StatusCode::TOO_MANY_REQUESTS, "address_limit", Some("120")),
    RelayRefusal(
        StatusCode::SERVICE_UNAVAILABLE,
        "upstream_budget",
        Some("1"),
    ),
    RelayRefusal(
        StatusCode::SERVICE_UNAVAILABLE,
        "egress_soft_cap",
        Some("86400"),
    ),
    RelayRefusal(
        StatusCode::SERVICE_UNAVAILABLE,
        "egress_hard_cap",
        Some("86400"),
    ),
    RelayRefusal(StatusCode::BAD_GATEWAY, "upstream_error", None),
    RelayRefusal(StatusCode::BAD_GATEWAY, "key_in_answer", None),
    RelayRefusal(StatusCode::BAD_GATEWAY, "too_large", None),
    RelayRefusal(StatusCode::GATEWAY_TIMEOUT, "upstream_timeout", None),
];

impl IntoResponse for RelayRefusal {
    fn into_response(self) -> Response {
        let RelayRefusal(status, reason, retry_after) = self;
        let mut response = (
            status,
            [(header::CONTENT_TYPE, "application/json")],
            json!({"error": reason}).to_string(),
        )
            .into_response();
        if let Some(wait) = retry_after {
            let wait = header::HeaderValue::from_static(wait);
            response.headers_mut().insert(header::RETRY_AFTER, wait);
        }
        response
    }
}

/// TMDB's own 404, as it answers an id it does not have.
const TMDB_NOT_FOUND: &str = r#"{"success":false,"status_code":34,"status_message":"The resource you requested could not be found."}"#;

pub(crate) struct StandInRelay {
    pub(crate) url: String,
    seen: Arc<Mutex<Vec<(Instant, String)>>>,
    refusal: Arc<Mutex<Option<RelayRefusal>>>,
    /// What `/about` answers; `None` is a 404, as from a relay with no such path.
    about: Arc<Mutex<Option<Value>>>,
    /// Answers every call, `/about` too, as an edge in front of the relay would.
    edge: Arc<Mutex<Option<EdgePage>>>,
}

/// A status and body from in front of the relay.
type EdgePage = (StatusCode, &'static str);

/// A firewall's block page, as an edge serves one.
const BLOCKED: EdgePage = (
    StatusCode::FORBIDDEN,
    "<!DOCTYPE html><html><head><title>Access denied</title></head><body>Blocked.</body></html>",
);

/// A bare 502, as a proxy in front of a relay that is down answers.
const DOWN: EdgePage = (StatusCode::BAD_GATEWAY, "");

impl StandInRelay {
    /// Every call but those for the config document.
    pub(crate) fn seen(&self) -> Vec<String> {
        let relayed = self.relayed();
        relayed.into_iter().map(|(_, request)| request).collect()
    }

    /// [`Self::seen`] with when each came.
    fn relayed(&self) -> Vec<(Instant, String)> {
        let seen = self.seen.lock().expect("seen");
        (seen.iter())
            .filter(|(_, request)| !request.starts_with("GET /about"))
            .cloned()
            .collect()
    }

    /// Calls for the config document.
    fn documents_asked(&self) -> usize {
        let seen = self.seen.lock().expect("seen");
        (seen.iter())
            .filter(|(_, request)| request.starts_with("GET /about"))
            .count()
    }

    pub(crate) fn refuse(&self, refusal: RelayRefusal) {
        *self.refusal.lock().expect("refusal") = Some(refusal);
    }

    /// Refuses nothing, and no edge answers in front of it.
    pub(crate) fn answer(&self) {
        *self.refusal.lock().expect("refusal") = None;
        *self.edge.lock().expect("edge") = None;
    }

    fn behind(&self, edge: EdgePage) {
        *self.edge.lock().expect("edge") = Some(edge);
    }

    /// `/about` answers `document`, merged over the recorded one's credit.
    pub(crate) fn serve(&self, document: Value) {
        let mut about: Value = serde_json::from_slice(ABOUT).expect("about");
        let (Value::Object(about_fields), Value::Object(fields)) = (&mut about, document) else {
            panic!("documents are objects");
        };
        about_fields.extend(fields);
        *self.about.lock().expect("about") = Some(about);
    }
}

/// Passes `/tmdb/…` to `tmdb` with its own key and `/tvdb/…` to `tvdb` with its own token,
/// and serves its own paths from the fixtures; while refusing, answers every call but
/// `/about` with the refusal.
pub(crate) async fn relay(tmdb: &str, tvdb: &str) -> StandInRelay {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let refusal = Arc::new(Mutex::new(None::<RelayRefusal>));
    let about = Arc::new(Mutex::new(Some(
        serde_json::from_slice::<Value>(ABOUT).expect("about"),
    )));
    let edge = Arc::new(Mutex::new(None::<EdgePage>));
    let (tmdb, tvdb) = (tmdb.to_owned(), tvdb.to_owned());
    let state = (
        Arc::clone(&seen),
        Arc::clone(&refusal),
        Arc::clone(&about),
        Arc::clone(&edge),
    );
    let app = Router::new().fallback(
        move |method: Method, uri: Uri, headers: HeaderMap, body: Bytes| {
            let (seen, refusal, about, edge) = state.clone();
            let (tmdb, tvdb) = (tmdb.clone(), tvdb.clone());
            async move {
                let body = String::from_utf8_lossy(&body);
                seen.lock()
                    .expect("seen")
                    .push((Instant::now(), format!("{method} {uri} {headers:?} {body}")));
                if let Some((status, page)) = *edge.lock().expect("edge") {
                    return (status, [(header::CONTENT_TYPE, "text/html")], page).into_response();
                }
                let refusal = *refusal.lock().expect("refusal");
                match refusal {
                    _ if uri.path() == "/about" => match about.lock().expect("about").clone() {
                        Some(about) => axum::Json(about).into_response(),
                        None => StatusCode::NOT_FOUND.into_response(),
                    },
                    Some(refusal) => refusal.into_response(),
                    None => match crate::relay_format::own_answer(&uri, &headers) {
                        Some(own) => own,
                        None => pass(&uri, &tmdb, &tvdb).await,
                    },
                }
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
        refusal,
        about,
        edge,
    }
}

async fn pass(uri: &Uri, tmdb: &str, tvdb: &str) -> Response {
    let query = uri
        .query()
        .map(|query| format!("{query}&"))
        .unwrap_or_default();
    let path = uri.path();
    let client = reqwest::Client::new();
    let request = if let Some(rest) = path.strip_prefix("/tmdb") {
        client.get(format!("{tmdb}{rest}?{query}api_key={RELAY_TMDB_KEY}"))
    } else if let Some(rest) = path.strip_prefix("/tvdb") {
        client
            .get(format!("{tvdb}{rest}?{query}"))
            .bearer_auth(TOKEN)
    } else {
        return UNKNOWN_PATH.into_response();
    };
    let answer = request.send().await.expect("the upstream answers");
    let status = StatusCode::from_u16(answer.status().as_u16()).expect("status");
    let body = answer.bytes().await.expect("body");
    (status, [(header::CONTENT_TYPE, "application/json")], body).into_response()
}

pub(crate) async fn app(dir: &std::path::Path, tmdb: &str, tvdb: &str) -> crate::App {
    crate::folders::Folders::under(dir);
    let sources = crate::SourceConstants {
        tmdb_url: Some(tmdb.to_owned()),
        tvdb_url: Some(tvdb.to_owned()),
        ..Default::default()
    };
    crate::app_with_sources(dir, sources)
}

/// [`app`] whose relay addresses read the time off `clock`, Unix seconds.
pub(crate) async fn app_at(
    dir: &std::path::Path,
    tmdb: &str,
    tvdb: &str,
    clock: &Arc<AtomicI64>,
) -> crate::App {
    crate::folders::Folders::under(dir);
    let clock = Arc::clone(clock);
    let sources = crate::SourceConstants {
        tmdb_url: Some(tmdb.to_owned()),
        tvdb_url: Some(tvdb.to_owned()),
        relay_clock: Some(Arc::new(move || clock.load(Ordering::SeqCst))),
        ..Default::default()
    };
    crate::app_with_sources(dir, sources)
}

fn metadata_unavailable(warnings: &Value) -> Vec<Value> {
    of_kind(warnings, "metadata_unavailable")
}

fn of_kind(warnings: &Value, kind: &str) -> Vec<Value> {
    (warnings["items"].as_array().cloned().unwrap_or_default())
        .into_iter()
        .filter(|warning| warning["kind"] == kind)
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

    first.refuse(CLIENT_LIMIT);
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

    second.refuse(CLIENT_LIMIT);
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

#[tokio::test]
async fn each_refusal_of_the_relays_own_goes_on_to_the_next_address() {
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_tvdb::testing::serve().await;
    for refusal in REFUSALS {
        let dir = tempfile::tempdir().expect("temp dir");
        let (first, second) = (relay(&tmdb, &tvdb).await, relay(&tmdb, &tvdb).await);
        first.refuse(refusal);
        let app = app(dir.path(), &tmdb, &tvdb).await;
        let relayed = json!({"values": {"metadata.films": "relay",
            "relay.addresses": [first.url, second.url]}});
        save(&app, relayed).await;
        let film = call(&app, "title_lookup", FILM())
            .await
            .unwrap_or_else(|error| panic!("{refusal:?}: {error}"));
        assert_eq!(film["title"]["ids"]["tmdb_id"], 438631, "{refusal:?}");
        assert_eq!(first.seen().len(), 1, "{refusal:?}: asked once");
        let warnings = metadata_unavailable(&ok(&app, "warning_list", json!({})).await);
        assert!(warnings.is_empty(), "{refusal:?}: {warnings:?}");
    }
}

/// #2152: a relay with TMDB switched off answers 404 `unknown_path`, which is not TMDB
/// saying a film does not exist.
#[tokio::test]
async fn a_relay_that_does_not_serve_tmdb_is_unavailable_never_not_found() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, tmdb_keys) = tmdb().await;
    let tvdb = bowerbird_tvdb::testing::serve().await;
    let (refusing, serving) = (relay(&tmdb, &tvdb).await, relay(&tmdb, &tvdb).await);
    refusing.refuse(UNKNOWN_PATH);
    let app = app(dir.path(), &tmdb, &tvdb).await;
    let relayed = json!({"values": {"metadata.films": "relay",
        "relay.addresses": [refusing.url]}});
    save(&app, relayed).await;

    let search = json!({"kind": "film", "name": "Made Up Film", "year": 2001});
    let searched = call(&app, "title_search", search)
        .await
        .expect_err("no source answers");
    let looked = call(&app, "title_lookup", FILM())
        .await
        .expect_err("no source answers");
    let host = refusing.url.trim_start_matches("http://");
    for (failed, path) in [(&searched, "/search/movie"), (&looked, "/movie/438631")] {
        assert!(!failed.contains("NotFound"), "{failed}");
        assert!(!failed.contains("name and year"), "{failed}");
        let said = format!("{host} does not serve TMDB {path}");
        assert!(failed.contains(&said), "{failed}");
    }
    let warnings = metadata_unavailable(&ok(&app, "warning_list", json!({})).await);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(warnings[0]["metadata_source"], "relay");
    let message = warnings[0]["message"].as_str().unwrap_or_default();
    assert!(message.contains(host), "{message}");
    assert!(message.contains("does not serve TMDB"), "{message}");

    let own = json!({"secrets": {"tmdb.api_key": OWN_TMDB_KEY},
        "values": {"tmdb.api_key": "tmdb.api_key"}});
    save(&app, own).await;
    ok(&app, "title_lookup", FILM()).await;
    let last_key = || tmdb_keys.lock().expect("keys").last().cloned();
    assert_eq!(last_key().as_deref(), Some(OWN_TMDB_KEY), "the own key");
    let warnings = metadata_unavailable(&ok(&app, "warning_list", json!({})).await);
    assert!(warnings.is_empty(), "an answer closes it: {warnings:?}");

    let addresses = json!({"values": {"relay.addresses": [refusing.url, serving.url]}});
    save(&app, addresses).await;
    ok(&app, "title_lookup", FILM()).await;
    assert_eq!(
        last_key().as_deref(),
        Some(RELAY_TMDB_KEY),
        "the second address"
    );

    let missing = json!({"kind": "film", "tmdb_id": 900002});
    let missing = call(&app, "title_lookup", missing)
        .await
        .expect_err("TMDB has no such film");
    assert!(missing.contains("NotFound"), "TMDB's own 404: {missing}");
    assert_eq!(
        last_key().as_deref(),
        Some(RELAY_TMDB_KEY),
        "asked through it"
    );
}

/// #2272: films through `relay` alone, with the own TMDB key when `own_key`.
async fn films_through(
    dir: &std::path::Path,
    tmdb: &str,
    tvdb: &str,
    relay: &StandInRelay,
    clock: &Arc<AtomicI64>,
    own_key: bool,
) -> crate::App {
    let app = app_at(dir, tmdb, tvdb, clock).await;
    let mut values = json!({"metadata.films": "relay", "relay.addresses": [relay.url]});
    let mut input = json!({});
    if own_key {
        values["tmdb.api_key"] = json!("tmdb.api_key");
        input["secrets"] = json!({"tmdb.api_key": OWN_TMDB_KEY});
    }
    input["values"] = values;
    save(&app, input).await;
    app
}

/// A film TMDB does not have: each is a call of its own, past every cache.
fn unknown_film(n: u32) -> Value {
    json!({"kind": "film", "tmdb_id": 900_100 + n})
}

pub(crate) fn clock() -> Arc<AtomicI64> {
    Arc::new(AtomicI64::new(1_800_000_000))
}

#[tokio::test]
async fn a_served_pace_is_the_addresss_rate_limit() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    relay.serve(json!({"pace": {"per_second": 1, "burst": 2}}));
    let app = films_through(dir.path(), &tmdb, &tvdb, &relay, &clock(), false).await;

    for n in 0..4 {
        call(&app, "title_lookup", unknown_film(n))
            .await
            .expect_err("TMDB has no such film");
    }
    let seen: Vec<Instant> = relay.relayed().into_iter().map(|(at, _)| at).collect();
    assert_eq!(seen.len(), 4, "every lookup went through the relay");
    // Two at once, then one a second.
    for (at, earlier) in [(2, 0), (3, 1)] {
        let spacing = seen[at] - seen[earlier];
        assert!(
            spacing >= Duration::from_millis(900),
            "call {at} came {spacing:?} after call {earlier}"
        );
    }
    let ua = format!("\"user-agent\": \"bowerbird/{}", env!("CARGO_PKG_VERSION"));
    let every = relay.seen.lock().expect("seen").clone();
    for (_, request) in every {
        assert!(request.contains(&ua), "no name and version: {request}");
    }
}

#[tokio::test]
async fn a_served_per_day_once_spent_sends_the_days_calls_to_the_own_key() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, tmdb_keys) = tmdb().await;
    let tvdb = bowerbird_tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    relay.serve(json!({"pace": {"per_second": 100, "burst": 10, "per_day": 2}}));
    let app = films_through(dir.path(), &tmdb, &tvdb, &relay, &clock(), true).await;

    for n in 0..3 {
        call(&app, "title_lookup", unknown_film(n))
            .await
            .expect_err("TMDB has no such film");
    }
    assert_eq!(relay.seen().len(), 2, "the day's two");
    let keys = tmdb_keys.lock().expect("keys").clone();
    assert_eq!(keys, [RELAY_TMDB_KEY, RELAY_TMDB_KEY, OWN_TMDB_KEY]);
}

#[tokio::test]
async fn the_document_is_fetched_again_after_keep_secs_and_its_new_pace_holds() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    relay.serve(json!({"keep_secs": 600, "pace": {"per_second": 100, "burst": 10, "per_day": 1}}));
    let clock = clock();
    let app = films_through(dir.path(), &tmdb, &tvdb, &relay, &clock, false).await;

    for n in 0..2 {
        call(&app, "title_lookup", unknown_film(n))
            .await
            .expect_err("none");
    }
    assert_eq!(relay.seen().len(), 1, "the day's one");
    relay.serve(json!({"keep_secs": 600, "pace": {"per_second": 100, "burst": 10, "per_day": 50}}));
    clock.fetch_add(599, Ordering::SeqCst);
    call(&app, "title_lookup", unknown_film(2))
        .await
        .expect_err("none");
    assert_eq!(relay.seen().len(), 1, "the kept document still holds");
    clock.fetch_add(1, Ordering::SeqCst);
    call(&app, "title_lookup", unknown_film(3))
        .await
        .expect_err("none");
    assert_eq!(
        relay.documents_asked(),
        2,
        "fetched at the first call, then once more"
    );
    assert_eq!(relay.seen().len(), 2, "the new pace");
}

#[tokio::test]
async fn a_document_kept_from_before_a_restart_holds_while_the_relay_is_down() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, tmdb_keys) = tmdb().await;
    let tvdb = bowerbird_tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    // It serves TMDB's searches and nothing else.
    let searches = json!([{"prefix": "/search/movie", "query": ["query", "year"]}]);
    relay.serve(
        json!({"upstreams": [{"name": "tmdb", "attribution": "", "terms": "",
        "link": "", "paths": searches}]}),
    );
    let clock = clock();
    let app = films_through(dir.path(), &tmdb, &tvdb, &relay, &clock, true).await;
    ok(&app, "title_lookup", FILM()).await;
    assert_eq!(relay.documents_asked(), 1);
    drop(app);

    relay.behind(DOWN);
    let app = app_at(dir.path(), &tmdb, &tvdb, &clock).await;
    let looked = call(
        &app,
        "title_lookup",
        json!({"kind": "film", "tmdb_id": 900_001}),
    )
    .await
    .expect_err("TMDB has no such film");
    assert!(
        looked.contains("NotFound"),
        "the own key's answer: {looked}"
    );
    assert_eq!(relay.documents_asked(), 2, "asked again at start");
    assert!(
        relay.seen().is_empty(),
        "the kept document serves no lookup"
    );
    let keys = tmdb_keys.lock().expect("keys").clone();
    assert_eq!(keys, [OWN_TMDB_KEY, OWN_TMDB_KEY]);
}

#[tokio::test]
async fn with_no_document_the_built_in_defaults_hold() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, tmdb_keys) = tmdb().await;
    let tvdb = bowerbird_tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    *relay.about.lock().expect("about") = None;
    let app = films_through(dir.path(), &tmdb, &tvdb, &relay, &clock(), true).await;

    for _ in 0..2 {
        let looked = ok(&app, "title_lookup", FILM()).await;
        assert_eq!(looked["title"]["ids"]["tmdb_id"], 438631);
    }
    assert_eq!(
        relay.documents_asked(),
        1,
        "asked again only after a minute"
    );
    assert_eq!(relay.seen().len(), 1, "then the File cache");
    let keys = tmdb_keys.lock().expect("keys").clone();
    assert_eq!(keys, [RELAY_TMDB_KEY], "every path served, as before");
}

#[tokio::test]
async fn a_path_the_document_does_not_serve_is_never_called() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, tmdb_keys) = tmdb().await;
    let tvdb = bowerbird_tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    let movie = json!({"prefix": "/movie/", "query": ["append_to_response"],
        "values": {"append_to_response": ["videos"]}});
    relay.serve(
        json!({"upstreams": [{"name": "tmdb", "attribution": "", "terms": "",
        "link": "", "paths": [movie]}]}),
    );
    let app = films_through(dir.path(), &tmdb, &tvdb, &relay, &clock(), true).await;

    let looked = ok(&app, "title_lookup", FILM()).await;
    assert_eq!(looked["title"]["ids"]["tmdb_id"], 438631);
    assert!(relay.seen().is_empty(), "{:?}", relay.seen());
    let keys = tmdb_keys.lock().expect("keys").clone();
    assert_eq!(keys, [OWN_TMDB_KEY], "the own key answered");
}

fn too_old(app_warnings: &Value) -> Vec<Value> {
    of_kind(app_warnings, "relay_too_old")
}

#[tokio::test]
async fn a_relay_that_says_bowerbird_is_too_old_is_not_asked_again_and_one_warning_says_so() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, tmdb_keys) = tmdb().await;
    let tvdb = bowerbird_tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    relay.refuse(CLIENT_TOO_OLD);
    let app = films_through(dir.path(), &tmdb, &tvdb, &relay, &clock(), true).await;

    for _ in 0..3 {
        let looked = ok(&app, "title_lookup", FILM()).await;
        assert_eq!(looked["title"]["ids"]["tmdb_id"], 438631);
    }
    assert_eq!(relay.seen().len(), 1, "asked once");
    let keys = tmdb_keys.lock().expect("keys").clone();
    assert_eq!(
        keys,
        [OWN_TMDB_KEY],
        "then the own key, then its File cache"
    );
    let warnings = ok(&app, "warning_list", json!({})).await;
    let raised = too_old(&warnings);
    assert_eq!(raised.len(), 1, "{warnings}");
    assert_eq!(raised[0]["metadata_source"], "relay");
    assert_eq!(
        raised[0]["reason"],
        "Update Bowerbird, or set `tmdb.api_key` and `tvdb.api_key`."
    );
    assert!(metadata_unavailable(&warnings).is_empty(), "{warnings}");
}

#[tokio::test]
async fn a_min_version_above_bowerbird_warns_with_no_call_and_a_lower_one_asks_again() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    relay.serve(json!({"min_version": "999.0.0", "keep_secs": 600}));
    let clock = clock();
    let app = films_through(dir.path(), &tmdb, &tvdb, &relay, &clock, false).await;

    let refused = call(&app, "title_lookup", FILM())
        .await
        .expect_err("no source answers");
    assert!(
        refused.contains("serves only a newer Bowerbird"),
        "{refused}"
    );
    assert!(relay.seen().is_empty(), "{:?}", relay.seen());
    let warnings = ok(&app, "warning_list", json!({})).await;
    assert_eq!(too_old(&warnings).len(), 1, "{warnings}");
    assert!(metadata_unavailable(&warnings).is_empty(), "{warnings}");

    relay.serve(json!({"min_version": "0.0.1", "keep_secs": 600}));
    clock.fetch_add(600, Ordering::SeqCst);
    let looked = ok(&app, "title_lookup", FILM()).await;
    assert_eq!(looked["title"]["ids"]["tmdb_id"], 438631);
    assert_eq!(relay.seen().len(), 1, "asked again");
    let warnings = ok(&app, "warning_list", json!({})).await;
    assert!(too_old(&warnings).is_empty(), "{warnings}");
}

/// A film the relay answered before its 426 comes from the File cache after it: no answer
/// from the relay, so the Warning stays open.
#[tokio::test]
async fn an_answer_from_the_file_cache_leaves_too_old_open() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    let app = films_through(dir.path(), &tmdb, &tvdb, &relay, &clock(), true).await;
    ok(&app, "title_lookup", FILM()).await;

    relay.refuse(CLIENT_TOO_OLD);
    call(&app, "title_lookup", unknown_film(0))
        .await
        .expect_err("TMDB has no such film");
    let warnings = ok(&app, "warning_list", json!({})).await;
    assert_eq!(too_old(&warnings).len(), 1, "{warnings}");

    let looked = ok(&app, "title_lookup", FILM()).await;
    assert_eq!(looked["title"]["ids"]["tmdb_id"], 438631);
    assert_eq!(relay.seen().len(), 2, "the cached film asked nothing");
    let warnings = ok(&app, "warning_list", json!({})).await;
    assert_eq!(too_old(&warnings).len(), 1, "{warnings}");
}

#[tokio::test]
async fn a_refused_own_key_raises_its_own_warning_beside_too_old() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    relay.refuse(CLIENT_TOO_OLD);
    let app = app_at(dir.path(), &tmdb, &tvdb, &clock()).await;
    let input = json!({
        "values": {"metadata.films": "relay", "relay.addresses": [relay.url],
            "tmdb.api_key": "tmdb.api_key"},
        "secrets": {"tmdb.api_key": REFUSED_TMDB_KEY},
    });
    save(&app, input).await;

    call(&app, "title_lookup", FILM())
        .await
        .expect_err("no source answers");
    let warnings = ok(&app, "warning_list", json!({})).await;
    assert_eq!(too_old(&warnings).len(), 1, "{warnings}");
    let unavailable = metadata_unavailable(&warnings);
    assert_eq!(unavailable.len(), 1, "{warnings}");
    let message = unavailable[0]["message"].as_str().unwrap_or_default();
    assert!(message.contains("check tmdb.api_key"), "{message}");
}

/// A 503 with Retry-After pauses lookups at that address alone: the Retry-After stands even when a
/// later address refuses for good, so the caller asks again then, not tomorrow.
#[tokio::test]
async fn a_503_with_retry_after_pauses_lookups_and_says_when_to_ask_again() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_tvdb::testing::serve().await;
    let (busy, refusing) = (relay(&tmdb, &tvdb).await, relay(&tmdb, &tvdb).await);
    busy.refuse(SEARCH_BUDGET);
    refusing.refuse(UNKNOWN_PATH);
    let app = app_at(dir.path(), &tmdb, &tvdb, &clock()).await;
    let relayed = json!({"values": {"metadata.films": "relay",
        "relay.addresses": [busy.url, refusing.url]}});
    save(&app, relayed).await;

    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    for asked in 0..2 {
        let refused = app
            .registry
            .call(context.clone(), "title_lookup", FILM())
            .await
            .expect_err("no source answers");
        let wait = refused.retry_after.expect("a Retry-After");
        assert!(
            wait > Duration::from_secs(25) && wait <= Duration::from_secs(30),
            "{asked}: {wait:?}"
        );
    }
    assert_eq!(busy.seen().len(), 1, "left alone for its Retry-After");
    assert_eq!(refusing.seen().len(), 2);
    let warnings = ok(&app, "warning_list", json!({})).await;
    assert!(too_old(&warnings).is_empty(), "{warnings}");
}

const DAY: i64 = 24 * 60 * 60;

/// #2280: a 403 page, or a 5xx with no body, from in front of the relay.
#[tokio::test]
async fn an_edge_page_holds_the_address_for_a_day_and_the_own_key_answers() {
    let (tmdb, tmdb_keys) = tmdb().await;
    let tvdb = bowerbird_tvdb::testing::serve().await;
    for edge in [BLOCKED, DOWN] {
        tmdb_keys.lock().expect("keys").clear();
        let dir = tempfile::tempdir().expect("temp dir");
        let relay = relay(&tmdb, &tvdb).await;
        relay.behind(edge);
        let clock = clock();
        let app = films_through(dir.path(), &tmdb, &tvdb, &relay, &clock, true).await;

        for n in 0..2 {
            let looked = call(&app, "title_lookup", unknown_film(n))
                .await
                .expect_err("TMDB has no such film");
            assert!(
                looked.contains("NotFound"),
                "{edge:?}: the own key's answer: {looked}"
            );
        }
        assert_eq!(relay.seen().len(), 1, "{edge:?}: asked once, then held");
        assert_eq!(relay.documents_asked(), 1, "{edge:?}: nor its document");
        let warnings = ok(&app, "warning_list", json!({})).await;
        assert!(
            metadata_unavailable(&warnings).is_empty(),
            "{edge:?}: {warnings}"
        );
        assert!(too_old(&warnings).is_empty(), "{edge:?}: {warnings}");

        relay.answer();
        clock.fetch_add(DAY - 1, Ordering::SeqCst);
        call(&app, "title_lookup", unknown_film(2))
            .await
            .expect_err("TMDB has no such film");
        assert_eq!(relay.seen().len(), 1, "{edge:?}: held for the day");
        clock.fetch_add(1, Ordering::SeqCst);
        let looked = ok(&app, "title_lookup", FILM()).await;
        assert_eq!(looked["title"]["ids"]["tmdb_id"], 438631);
        assert_eq!(relay.seen().len(), 2, "{edge:?}: asked after the day");
        let keys = tmdb_keys.lock().expect("keys").clone();
        assert_eq!(
            keys,
            [OWN_TMDB_KEY, OWN_TMDB_KEY, OWN_TMDB_KEY, RELAY_TMDB_KEY],
            "{edge:?}"
        );
    }
}

#[tokio::test]
async fn an_edge_page_with_no_own_key_is_the_one_metadata_warning_and_is_never_shown() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    relay.behind(BLOCKED);
    let app = films_through(dir.path(), &tmdb, &tvdb, &relay, &clock(), false).await;

    for _ in 0..2 {
        let refused = call(&app, "title_lookup", FILM())
            .await
            .expect_err("no source answers");
        assert!(refused.contains("left alone for a day"), "{refused}");
        assert!(!refused.contains("Blocked"), "{refused}");
    }
    assert_eq!(relay.seen().len(), 1, "asked once");
    let warnings = ok(&app, "warning_list", json!({})).await;
    let unavailable = metadata_unavailable(&warnings);
    assert_eq!(unavailable.len(), 1, "{warnings}");
    let message = unavailable[0]["message"].as_str().unwrap_or_default();
    let host = relay.url.trim_start_matches("http://");
    assert!(message.contains(host), "{message}");
    assert!(!message.contains("Blocked"), "{message}");
    assert!(too_old(&warnings).is_empty(), "{warnings}");
}

pub(crate) async fn retry_after_of(app: &crate::App, name: &str, input: Value) -> Option<Duration> {
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let refused = app.registry.call(context, name, input).await;
    refused.expect_err("refused").retry_after
}

/// #2280: the relay refuses searches on their own budget while lookups go on.
#[tokio::test]
async fn a_search_503_pauses_searches_alone_and_at_most_five_minutes() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    let clock = clock();
    let app = films_through(dir.path(), &tmdb, &tvdb, &relay, &clock, false).await;
    ok(&app, "title_lookup", FILM()).await;

    let search = || json!({"kind": "film", "name": "Made Up Film", "year": 2001});
    relay.refuse(RelayRefusal(
        StatusCode::SERVICE_UNAVAILABLE,
        "search_budget",
        Some("3600"),
    ));
    let five_minutes = Some(Duration::from_secs(300));
    let paused = retry_after_of(&app, "title_search", search()).await;
    assert_eq!(paused, five_minutes);
    relay.answer();
    call(&app, "title_lookup", unknown_film(0))
        .await
        .expect_err("TMDB has no such film");
    assert_eq!(relay.seen().len(), 3, "the lookup went");

    let paused = retry_after_of(&app, "title_search", search()).await;
    assert_eq!(paused, five_minutes);
    clock.fetch_add(299, Ordering::SeqCst);
    let left = retry_after_of(&app, "title_search", search()).await;
    assert_eq!(left, Some(Duration::from_secs(1)));
    assert_eq!(relay.seen().len(), 3, "no search while paused");
    clock.fetch_add(1, Ordering::SeqCst);
    let _ = call(&app, "title_search", search()).await;
    assert_eq!(relay.seen().len(), 4, "asked again after five minutes");
}

/// #2311: the first call after a start, refused as busy, is not tried again through the start
/// waits.
#[tokio::test]
async fn a_first_search_at_a_busy_relay_is_refused_at_once() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    let app = films_through(dir.path(), &tmdb, &tvdb, &relay, &clock(), false).await;
    relay.refuse(RelayRefusal(
        StatusCode::SERVICE_UNAVAILABLE,
        "search_budget",
        Some("3600"),
    ));

    let search = json!({"kind": "film", "name": "Made Up Film", "year": 2001});
    let first_wait = bowerbird_core::start::START_WAITS[0];
    let paused = tokio::time::timeout(first_wait, retry_after_of(&app, "title_search", search))
        .await
        .expect("refused before the first start wait");
    assert_eq!(paused, Some(Duration::from_secs(300)));
    assert_eq!(relay.seen().len(), 1, "asked once");
}
