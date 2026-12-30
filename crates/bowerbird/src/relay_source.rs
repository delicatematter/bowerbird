//! Films from TMDB and shows from TheTVDB through a relay, chosen per kind. The relay is
//! the real one, started in-process on a port the system picks, in front of the
//! stand-in TMDB and TheTVDB. A door in front of it keeps every request Bowerbird sent.
//!
//! The door stands in for two things the real relay cannot be made to do: an edge's page in
//! front of it ([`TestRelay::behind`] with `BLOCKED`, `DOWN` or [`unreadable_at`]), and a relay
//! from before `/about` ([`TestRelay::without_document`]).

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use bowerbird_core::build::Version;
use bowerbird_core::{CallContext, Caller};
use bowerbird_http::testing::{Answer, replay};
use bowerbird_metadata::tvdb::testing::{KEY, TOKEN};
use bowerbird_relay::clock::ManualClock;
use bowerbird_relay::config::{Attach, Pace, Startup, UpstreamConfig};
use bowerbird_relay::{Deps, Handler, connections, server};
use serde_json::{Value, json};
use tokio::task::JoinHandle;

/// The instance's own TMDB key.
pub(crate) const OWN_TMDB_KEY: &str = "made-up-own-tmdb-key";
/// An own TMDB key TMDB refuses.
const REFUSED_TMDB_KEY: &str = "made-up-refused-tmdb-key";
/// The key the relay holds for TMDB.
pub(crate) const RELAY_TMDB_KEY: &str = "made-up-relay-tmdb-key";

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

const FILM: fn() -> Value = || json!({"kind": "film", "tmdb_id": 9300001});
const SHOW: fn() -> Value = || json!({"kind": "show", "tvdb_id": 900001});

/// A TMDB answering from the made-up films and searches; every key it got, in order, from `api_key` as Bowerbird sends it or as a bearer token as the
/// relay does.
pub(crate) async fn tmdb() -> (String, Arc<Mutex<Vec<String>>>) {
    let keys = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&keys);
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../bowerbird-metadata/tests/fixtures/tmdb");
    let url = replay(dir, move |call| {
        let bearer = (call.headers.get(header::AUTHORIZATION))
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "));
        let Some(key) = call.query.get("api_key").map(String::as_str).or(bearer) else {
            return Answer::Made(StatusCode::UNAUTHORIZED.into_response());
        };
        seen.lock().expect("keys").push(key.to_owned());
        if key == REFUSED_TMDB_KEY {
            return Answer::Made(StatusCode::UNAUTHORIZED.into_response());
        }
        let held = |name: String| call.is_recorded(&name).then_some(name);
        let recorded = |name: String| match held(name) {
            Some(name) => Answer::Recorded(name, StatusCode::OK),
            None => Answer::Made((StatusCode::NOT_FOUND, TMDB_NOT_FOUND).into_response()),
        };
        let segments: Vec<&str> = call.path.split('/').collect();
        match segments.as_slice() {
            ["", "movie", "700002"] => Answer::Made(
                axum::Json(json!({
                    "id": 700002, "title": "a".repeat(1_001),
                    "original_title": "Velvet\nQuarry", "original_language": "hu",
                    "imdb_id": "../x",
                }))
                .into_response(),
            ),
            ["", "movie", id] => recorded(format!("movie_{id}.json")),
            ["", "find", id] => recorded(format!("find_{id}.json")),
            // The made-up TheTVDB show 900001, whose special S00E01 is S00E02 here.
            ["", "tv", "700001"] => Answer::Made(
                axum::Json(json!({
                    "id": 700001, "name": "Harbor Lights", "seasons": [{"season_number": 0}],
                    "season/0": {"episodes": [{"season_number": 0, "episode_number": 2,
                        "name": "Keepers Notes", "air_date": "2019-12-30"}]},
                }))
                .into_response(),
            ),
            ["", "search", "movie"] => {
                let query = call.query.get("query").map_or("", String::as_str);
                let year = (call.query.get("year"))
                    .map(|year| format!("_{year}"))
                    .unwrap_or_default();
                let name = format!("search_movie_{}{year}.json", query.replace(' ', "_"));
                let name = held(name).unwrap_or_else(|| "search_movie_none.json".to_owned());
                Answer::Recorded(name, StatusCode::OK)
            }
            _ => Answer::Made((StatusCode::NOT_FOUND, TMDB_NOT_FOUND).into_response()),
        }
    })
    .await
    .expect("replay");
    (url, keys)
}

/// TMDB's own 404, as it answers an id it does not have.
const TMDB_NOT_FOUND: &str = r#"{"success":false,"status_code":34,"status_message":"The resource you requested could not be found."}"#;

/// The relay's config: `relay.example.toml` in front of the stand-ins, with a pace that never
/// holds a test up.
fn config(dir: &Path, tmdb: &str, tvdb: &str) -> Startup {
    let mut config = Startup::from_toml(include_str!("../../bowerbird-relay/relay.example.toml"))
        .expect("the sample config");
    let any_port = std::net::SocketAddr::from(([127, 0, 0, 1], 0));
    config.listen = any_port;
    config.metrics_listen = any_port;
    config.cache_dir = dir.join("cache");
    pace(&mut config, 100.0, 100, 50_000);
    for upstream in &mut config.upstreams {
        upstream.base = (if upstream.name == "tmdb" { tmdb } else { tvdb }).to_owned();
        upstream.key_file = dir.join(format!("{}.key", upstream.name));
        if let Attach::Login { pin_file, .. } = &mut upstream.attach {
            *pin_file = Some(dir.join("tvdb.pin"));
        }
        upstream.calls_per_second = 100.0;
        upstream.burst = 100;
    }
    config
}

fn upstream<'a>(config: &'a mut Startup, name: &str) -> &'a mut UpstreamConfig {
    (config.upstreams.iter_mut())
        .find(|upstream| upstream.name == name)
        .expect("an upstream of that name")
}

/// TMDB switched off: the relay answers 404 `unknown_path` for it, and `/about` leaves it out.
fn without_tmdb(config: &mut Startup) {
    upstream(config, "tmdb").enabled = false;
}

/// TMDB's budget at the relay; its clock stands still, so a spent one never refills.
fn tmdb_budget(config: &mut Startup, per_second: f64, burst: u32) {
    let tmdb = upstream(config, "tmdb");
    tmdb.calls_per_second = per_second;
    tmdb.burst = burst;
}

fn pace(config: &mut Startup, per_second: f64, burst: u32, per_day: u64) {
    config.pace = Pace {
        per_second,
        burst,
        per_day,
    };
}

fn min_version(config: &mut Startup, version: &str) {
    config.min_version = Version::parse(version).expect("a version");
}

/// A status and body from in front of the relay, at every path or at those holding `at`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Edge {
    status: StatusCode,
    page: &'static str,
    at: Option<&'static str>,
}

/// A firewall's block page, as an edge serves one.
const BLOCKED: Edge = Edge {
    status: StatusCode::FORBIDDEN,
    page: "<!DOCTYPE html><html><head><title>Access denied</title></head><body>Blocked.</body></html>",
    at: None,
};

/// A bare 502, as a proxy in front of a relay that is down answers.
const DOWN: Edge = Edge {
    status: StatusCode::BAD_GATEWAY,
    page: "",
    at: None,
};

/// A page that is not the relay's, served as a success for the calls naming `id`.
pub(crate) fn unreadable_at(id: &'static str) -> Edge {
    Edge {
        status: StatusCode::OK,
        page: "<html>not the relay's</html>",
        at: Some(id),
    }
}

/// The real relay behind a door that keeps what Bowerbird sent.
pub(crate) struct TestRelay {
    /// The door's address: Bowerbird's relay address.
    pub(crate) url: String,
    door: Arc<Door>,
    door_task: JoinHandle<()>,
    dir: tempfile::TempDir,
    tmdb: String,
    tvdb: String,
    clock: Arc<ManualClock>,
}

struct Door {
    seen: Mutex<Vec<(Instant, String)>>,
    edge: Mutex<Option<Edge>>,
    no_document: AtomicBool,
    answers_after: Mutex<Option<Duration>>,
    behind: Mutex<Option<Running>>,
    client: reqwest::Client,
}

struct Running {
    url: String,
    relay: Arc<Handler>,
    task: JoinHandle<()>,
}

impl Drop for TestRelay {
    fn drop(&mut self) {
        self.door_task.abort();
        if let Some(running) = self.door.behind.lock().expect("behind").take() {
            running.task.abort();
        }
    }
}

/// The real relay with its sample config in front of `tmdb` and `tvdb`.
pub(crate) async fn relay(tmdb: &str, tvdb: &str) -> TestRelay {
    relay_with(tmdb, tvdb, |_| {}).await
}

/// [`relay`] with its config changed by `set`.
pub(crate) async fn relay_with(tmdb: &str, tvdb: &str, set: impl Fn(&mut Startup)) -> TestRelay {
    let dir = tempfile::tempdir().expect("temp dir");
    for (file, value) in [
        ("tmdb.key", RELAY_TMDB_KEY),
        ("tvdb.key", KEY),
        ("tvdb.pin", "made-up-pin"),
    ] {
        std::fs::write(dir.path().join(file), value).expect("key file");
    }
    let door = Arc::new(Door {
        seen: Mutex::new(Vec::new()),
        edge: Mutex::new(None),
        no_document: AtomicBool::new(false),
        answers_after: Mutex::new(None),
        behind: Mutex::new(None),
        // Answers go back as the relay sent them, gzip included.
        client: (reqwest::Client::builder().no_gzip())
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("client"),
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("address"));
    let app = Router::new().fallback(pass).with_state(Arc::clone(&door));
    let door_task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let relay = TestRelay {
        url,
        door,
        door_task,
        dir,
        tmdb: tmdb.to_owned(),
        tvdb: tvdb.to_owned(),
        clock: Arc::new(ManualClock::at(Duration::from_secs(1_800_000_000))),
    };
    relay.start(set).await;
    relay
}

impl TestRelay {
    async fn start(&self, set: impl Fn(&mut Startup)) {
        let mut config = config(self.dir.path(), &self.tmdb, &self.tvdb);
        set(&mut config);
        let deps = Deps {
            connections: Arc::new(tokio::sync::Semaphore::new(connections::TOTAL)),
            clock: self.clock.clone(),
            log: Arc::new(bowerbird_relay::log::Stderr),
        };
        let relay = Arc::new(
            Handler::start(&config, deps)
                .await
                .expect("the relay starts"),
        );
        let listener = tokio::net::TcpListener::bind(config.listen)
            .await
            .expect("bind");
        let url = format!("http://{}", listener.local_addr().expect("address"));
        let served = Arc::clone(&relay);
        let task = tokio::spawn(async move {
            server::serve(listener, served, None, std::future::pending()).await;
        });
        let running = Running { url, relay, task };
        *self.door.behind.lock().expect("behind") = Some(running);
    }

    /// Restarts the relay behind the door with its config changed by `set`, keeping its cache
    /// and the month's traffic, as an operator does.
    pub(crate) async fn restart(&self, set: impl Fn(&mut Startup)) {
        let running = self.door.behind.lock().expect("behind").take();
        let running = running.expect("a relay runs");
        running.relay.save_egress().await;
        running.task.abort();
        self.start(set).await;
    }

    /// A Bowerbird's GET straight to the relay, past the door: it spends the relay's budget and
    /// traffic, and is not among [`Self::seen`].
    pub(crate) async fn spend(&self, target: &str) {
        let url = self.door.relay_url();
        let agent = bowerbird_core::build::user_agent();
        let answer = (self.door.client.get(format!("{url}{target}")))
            .header(header::USER_AGENT, agent)
            .send()
            .await
            .expect("the relay answers");
        let status = answer.status();
        assert!(
            status.is_success() || status == StatusCode::NOT_FOUND,
            "{status}"
        );
    }

    /// Every call but those for the config document.
    pub(crate) fn seen(&self) -> Vec<String> {
        let relayed = self.relayed();
        relayed.into_iter().map(|(_, request)| request).collect()
    }

    /// [`Self::seen`] with when each came.
    fn relayed(&self) -> Vec<(Instant, String)> {
        let seen = self.door.seen.lock().expect("seen");
        (seen.iter())
            .filter(|(_, request)| !request.starts_with("GET /about"))
            .cloned()
            .collect()
    }

    /// Calls for the config document.
    fn documents_asked(&self) -> usize {
        let seen = self.door.seen.lock().expect("seen");
        (seen.iter())
            .filter(|(_, request)| request.starts_with("GET /about"))
            .count()
    }

    /// An edge answers in front of the relay.
    pub(crate) fn behind(&self, edge: Edge) {
        *self.door.edge.lock().expect("edge") = Some(edge);
    }

    /// No edge answers in front of it.
    fn answer(&self) {
        *self.door.edge.lock().expect("edge") = None;
    }

    /// Each answer begins `wait` after its call. The clock is stopped for it, so no test waits.
    fn answers_after(&self, wait: Duration) {
        *self.door.answers_after.lock().expect("wait") = Some(wait);
    }

    /// `/about` is a 404, as from a relay with no such path.
    fn without_document(&self) {
        self.door.no_document.store(true, Ordering::SeqCst);
    }
}

impl Door {
    fn relay_url(&self) -> String {
        let behind = self.behind.lock().expect("behind");
        behind.as_ref().expect("a relay runs").url.clone()
    }
}

/// Keeps the request, then answers as the edge, or passes it to the relay and its answer back.
async fn pass(
    State(door): State<Arc<Door>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    let target = uri.path_and_query().map_or("/", |target| target.as_str());
    let request = format!("{method} {target} {headers:?}");
    door.seen
        .lock()
        .expect("seen")
        .push((Instant::now(), request));
    let wait = *door.answers_after.lock().expect("wait");
    if let Some(wait) = wait {
        tokio::time::pause();
        tokio::time::sleep(wait).await;
        tokio::time::resume();
    }
    let edge = *door.edge.lock().expect("edge");
    if let Some(edge) = edge.filter(|edge| edge.at.is_none_or(|at| target.contains(at))) {
        return (
            edge.status,
            [(header::CONTENT_TYPE, "text/html")],
            edge.page,
        )
            .into_response();
    }
    if uri.path() == "/about" && door.no_document.load(Ordering::SeqCst) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let mut request = door
        .client
        .request(method, format!("{}{target}", door.relay_url()));
    for (name, value) in &headers {
        if name != header::HOST {
            request = request.header(name, value);
        }
    }
    let answer = request.send().await.expect("the relay answers");
    let status = answer.status();
    let mut sent = HeaderMap::new();
    for (name, value) in answer.headers() {
        if ![
            header::CONTENT_LENGTH,
            header::TRANSFER_ENCODING,
            header::CONNECTION,
        ]
        .contains(name)
        {
            sent.append(name, value.clone());
        }
    }
    let body = answer.bytes().await.expect("body");
    (status, sent, body).into_response()
}

/// The real relay in front of the stand-in TMDB and TheTVDB as the project's: what a fresh
/// install asks, with no key. The relay serves while it is kept.
pub(crate) async fn project_relay() -> (TestRelay, crate::SourceConstants) {
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    let sources = crate::SourceConstants {
        tmdb_url: Some(tmdb),
        tvdb_url: Some(tvdb),
        project_relay: Some(relay.url.clone()),
        ..Default::default()
    };
    (relay, sources)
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

/// [`app`] whose project relay is `project`, as if it were the project's address.
async fn app_with_project_relay(
    dir: &std::path::Path,
    tmdb: &str,
    tvdb: &str,
    project: &str,
) -> crate::App {
    crate::folders::Folders::under(dir);
    let sources = crate::SourceConstants {
        tmdb_url: Some(tmdb.to_owned()),
        tvdb_url: Some(tvdb.to_owned()),
        project_relay: Some(project.to_owned()),
        ..Default::default()
    };
    crate::app_with_sources(dir, sources)
}

/// [`app`] whose relay address reads the time off `clock`, Unix seconds.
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
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    let app = app(dir.path(), &tmdb, &tvdb).await;

    let own = json!({
        "secrets": {"tmdb.api_key": OWN_TMDB_KEY, "tvdb.api_key": KEY},
        "values": {"tmdb.api_key": "tmdb.api_key", "tvdb.api_key": "tvdb.api_key",
            "metadata.films": "tmdb", "metadata.shows": "tvdb"},
    });
    save(&app, own).await;
    let direct_film = ok(&app, "metadata_lookup", FILM()).await;
    let direct_show = ok(&app, "metadata_lookup", SHOW()).await;
    assert!(relay.seen().is_empty(), "{:?}", relay.seen());
    let relayed = json!({"values": {"metadata.films": "relay", "metadata.shows": "relay",
        "metadata.relay_url": relay.url}});
    save(&app, relayed).await;
    let film = ok(&app, "metadata_lookup", FILM()).await;
    let show = ok(&app, "metadata_lookup", SHOW()).await;
    assert_eq!(film["title"], direct_film["title"]);
    assert_eq!(show["title"], direct_show["title"]);
    let about = ok(&app, "relay_about", json!({})).await;
    assert_eq!(about["upstreams"][0]["name"], "tmdb", "{about}");

    let seen = relay.seen();
    for id in ["9300001", "900001"] {
        assert!(seen.iter().any(|request| request.contains(id)), "{seen:?}");
    }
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

/// A film no relay has kept: its lookup is a call to TMDB, which spends the relay's budget.
const SPENT: &str = "/film/tmdb/900500";

#[tokio::test]
async fn a_refusing_relay_waits_its_retry_after_then_the_own_key() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, tmdb_keys) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let refusing = relay_with(&tmdb, &tvdb, |config| tmdb_budget(config, 0.001, 1)).await;
    refusing.spend(SPENT).await;
    let serving = relay(&tmdb, &tvdb).await;
    let app = app(dir.path(), &tmdb, &tvdb).await;
    let films = dir.path().join("films");
    std::fs::create_dir_all(&films).expect("folder");
    let library = json!({"kind": "library", "id": "library", "item": {"media_paths": [
        {"id": "films", "path": films, "download_folder": crate::testing::DOWNLOADS, "films": true},
    ]}});
    save(&app, json!({"config": [library]})).await;

    save(
        &app,
        json!({"values": {"metadata.films": "relay", "metadata.relay_url": ""}}),
    )
    .await;
    let unset = call(&app, "metadata_lookup", FILM())
        .await
        .expect_err("no address");
    assert!(unset.contains("metadata.relay_url"), "{unset}");

    save(&app, json!({"values": {"metadata.relay_url": serving.url}})).await;
    let looked = ok(&app, "metadata_lookup", FILM()).await;
    let added = ok(
        &app,
        "title_create",
        json!({"kind": "film", "name": looked["title"]["name"],
        "ids": looked["title"]["ids"], "profile_id": "2160p-compressed"}),
    )
    .await;
    let title_id = added["title"]["id"].clone();
    ok(&app, "title_refresh", json!({"title_id": title_id})).await;
    let matched = ok(&app, "title_read", json!({"title_id": title_id})).await;
    assert_eq!(matched["want"]["matched"], true, "{matched}");

    save(
        &app,
        json!({"values": {"metadata.relay_url": refusing.url}}),
    )
    .await;
    let name = matched["title"]["name"].clone();
    for _ in 0..2 {
        let refresh = json!({"title_id": title_id});
        call(&app, "title_refresh", refresh)
            .await
            .expect_err("no relay answers");
    }
    let held = ok(&app, "title_read", json!({"title_id": title_id})).await;
    assert_eq!(held["title"]["name"], name, "stored data stays: {held}");
    let warnings = metadata_unavailable(&ok(&app, "warning_list", json!({})).await);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(warnings[0]["metadata_source"], "relay");
    assert_eq!(
        refusing.seen().len(),
        1,
        "asked once, then left for its Retry-After"
    );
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
        "the own key is used while the relay does not answer"
    );
    let warnings = metadata_unavailable(&ok(&app, "warning_list", json!({})).await);
    assert!(warnings.is_empty(), "an answer closes it: {warnings:?}");
}

/// Ways the real relay refuses a film lookup Bowerbird may send it, each a status of its own.
#[derive(Clone, Copy, Debug)]
enum Refusing {
    /// 502 `too_large`.
    TooLarge,
    /// 502 `upstream_error`: TMDB refuses the relay's key.
    UpstreamError,
    /// 503 `upstream_budget` with Retry-After.
    UpstreamBudget,
    /// 503 `egress_soft_cap` with Retry-After: cache only.
    SoftCap,
    /// 503 `egress_hard_cap` with Retry-After.
    HardCap,
}

async fn refusing(tmdb: &str, tvdb: &str, how: Refusing) -> TestRelay {
    match how {
        Refusing::TooLarge => relay_with(tmdb, tvdb, |config| config.max_body_bytes = 64).await,
        Refusing::UpstreamError => {
            let relay = relay(tmdb, tvdb).await;
            std::fs::write(relay.dir.path().join("refused.token"), REFUSED_TMDB_KEY)
                .expect("key file");
            let refused = |config: &mut Startup| {
                upstream(config, "tmdb")
                    .key_file
                    .set_file_name("refused.token");
            };
            relay.restart(refused).await;
            relay
        }
        Refusing::UpstreamBudget => {
            let relay = relay_with(tmdb, tvdb, |config| tmdb_budget(config, 0.001, 1)).await;
            relay.spend(SPENT).await;
            relay
        }
        Refusing::SoftCap | Refusing::HardCap => {
            let relay = relay(tmdb, tvdb).await;
            relay.spend(SPENT).await;
            let capped = |config: &mut Startup| match how {
                Refusing::SoftCap => config.monthly_egress_soft_bytes = Some(1),
                _ => config.monthly_egress_hard_bytes = Some(1),
            };
            relay.restart(capped).await;
            relay
        }
    }
}

#[tokio::test]
async fn each_refusal_of_the_relays_own_goes_on_to_the_own_key() {
    let (tmdb, tmdb_keys) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    for how in [
        Refusing::TooLarge,
        Refusing::UpstreamError,
        Refusing::UpstreamBudget,
        Refusing::SoftCap,
        Refusing::HardCap,
    ] {
        let dir = tempfile::tempdir().expect("temp dir");
        let refusing = refusing(&tmdb, &tvdb, how).await;
        let app = app(dir.path(), &tmdb, &tvdb).await;
        let relayed = json!({"values": {"metadata.films": "relay",
            "metadata.relay_url": refusing.url, "tmdb.api_key": "tmdb.api_key"},
            "secrets": {"tmdb.api_key": OWN_TMDB_KEY}});
        save(&app, relayed).await;
        let film = call(&app, "metadata_lookup", FILM())
            .await
            .unwrap_or_else(|error| panic!("{how:?}: {error}"));
        assert_eq!(film["title"]["ids"]["tmdb_id"], 9300001, "{how:?}");
        assert_eq!(refusing.seen().len(), 1, "{how:?}: asked once");
        let last_key = tmdb_keys.lock().expect("keys").last().cloned();
        assert_eq!(last_key.as_deref(), Some(OWN_TMDB_KEY), "{how:?}");
        let warnings = metadata_unavailable(&ok(&app, "warning_list", json!({})).await);
        assert!(warnings.is_empty(), "{how:?}: {warnings:?}");
    }
}

/// One address. An own relay that refuses goes on to the own key, never to the
/// project's relay.
#[tokio::test]
async fn a_refused_relay_falls_back_to_the_own_key_not_to_another_address() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, tmdb_keys) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let project = relay(&tmdb, &tvdb).await;
    let own = refusing(&tmdb, &tvdb, Refusing::HardCap).await;
    let app = app_with_project_relay(dir.path(), &tmdb, &tvdb, &project.url).await;
    let relayed = json!({"values": {"metadata.films": "relay",
        "metadata.relay_url": own.url, "tmdb.api_key": "tmdb.api_key"},
        "secrets": {"tmdb.api_key": OWN_TMDB_KEY}});
    save(&app, relayed).await;

    ok(&app, "metadata_lookup", FILM()).await;

    assert_eq!(own.seen().len(), 1, "the own relay was asked");
    assert!(project.seen().is_empty(), "{:?}", project.seen());
    assert_eq!(project.documents_asked(), 0);
    let last_key = tmdb_keys.lock().expect("keys").last().cloned();
    assert_eq!(last_key.as_deref(), Some(OWN_TMDB_KEY));
}

/// With nothing set, `relay` asks the project's relay.
#[tokio::test]
async fn a_fresh_instance_uses_the_project_relay_address() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let project = relay(&tmdb, &tvdb).await;
    let app = app_with_project_relay(dir.path(), &tmdb, &tvdb, &project.url).await;
    save(&app, json!({"values": {"metadata.films": "relay"}})).await;

    let film = ok(&app, "metadata_lookup", FILM()).await;

    assert_eq!(film["title"]["ids"]["tmdb_id"], 9300001);
    assert_eq!(project.seen().len(), 1, "{:?}", project.seen());
    let settings = ok(&app, "settings_get", json!({})).await;
    let address = &settings["values"]["metadata"]["relay_url"];
    assert_eq!(address, bowerbird_metadata::PROJECT_RELAY, "{settings}");
}

/// No limit of the relay's own cuts an answer off before `http.request_timeout` does.
#[tokio::test]
async fn a_relay_has_the_saved_request_timeout_to_answer() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let project = relay(&tmdb, &tvdb).await;
    let app = app_with_project_relay(dir.path(), &tmdb, &tvdb, &project.url).await;
    save(
        &app,
        json!({"values": {"metadata.films": "relay", "http.request_timeout": "1m"}}),
    )
    .await;
    project.answers_after(Duration::from_secs(14));

    let film = ok(&app, "metadata_lookup", FILM()).await;

    assert_eq!(film["title"]["ids"]["tmdb_id"], 9300001);
    assert_eq!(project.seen().len(), 1, "{:?}", project.seen());
}

/// With no metadata setting, films and shows come through the project's relay and no
/// other service is asked.
#[tokio::test]
async fn a_fresh_install_looks_a_film_and_a_show_up_through_the_project_relay_alone() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, tmdb_keys) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let project = relay(&tmdb, &tvdb).await;
    crate::folders::Folders::under(dir.path());
    let sources = crate::SourceConstants {
        tmdb_url: Some(tmdb),
        tvdb_url: Some(tvdb),
        project_relay: Some(project.url.clone()),
        relay_clock: None,
        acme: None,
        lists: None,
    };
    let app = crate::app_with_sources(dir.path(), sources);

    let info = ok(&app, "system_info", json!({})).await;
    let film = ok(&app, "metadata_lookup", FILM()).await;
    let show = ok(&app, "metadata_lookup", SHOW()).await;

    assert_eq!(info["films_source"], "relay", "{info}");
    assert_eq!(info["shows_source"], "relay", "{info}");
    assert_eq!(film["title"]["ids"]["tmdb_id"], 9300001, "{film}");
    assert_eq!(show["title"]["ids"]["tvdb_id"], 900001, "{show}");
    let seen = project.seen();
    for id in ["9300001", "900001"] {
        assert!(seen.iter().any(|request| request.contains(id)), "{seen:?}");
    }
    let keys = tmdb_keys.lock().expect("keys").clone();
    assert_eq!(keys, [RELAY_TMDB_KEY], "TMDB asked by the relay alone");
}

/// An own relay's address is asked as the project's is: its `/about`, then the lookup.
#[tokio::test]
async fn an_own_relay_address_is_asked_like_the_project_one() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let own = relay(&tmdb, &tvdb).await;
    let app = app(dir.path(), &tmdb, &tvdb).await;
    let relayed = json!({"values": {"metadata.films": "relay", "metadata.shows": "relay",
        "metadata.relay_url": own.url}});
    save(&app, relayed).await;

    ok(&app, "metadata_lookup", FILM()).await;
    ok(&app, "metadata_lookup", SHOW()).await;

    assert_eq!(own.documents_asked(), 1);
    let seen = own.seen();
    for id in ["9300001", "900001"] {
        assert!(seen.iter().any(|request| request.contains(id)), "{seen:?}");
    }
}

/// Every call to a relay names the install; the id is the same on each and survives a
/// restart.
#[tokio::test]
async fn the_install_id_is_the_same_on_every_relay_call_and_survives_a_restart() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    let relayed = json!({"values": {"metadata.films": "relay", "metadata.shows": "relay",
        "metadata.relay_url": relay.url}});
    let first = app(dir.path(), &tmdb, &tvdb).await;
    save(&first, relayed).await;
    ok(&first, "metadata_lookup", FILM()).await;
    let shown = ok(&first, "system_info", json!({})).await["install_id"].clone();
    drop(first);
    let restarted = app(dir.path(), &tmdb, &tvdb).await;
    ok(&restarted, "metadata_lookup", SHOW()).await;

    let id = shown.as_str().expect("an install id");
    assert!(id.len() >= 16, "{id}");
    let again = ok(&restarted, "system_info", json!({})).await["install_id"].clone();
    assert_eq!(again, shown);
    let calls = relay.door.seen.lock().expect("seen").clone();
    assert!(calls.len() >= 4, "two documents and two lookups: {calls:?}");
    let install = format!("\"bowerbird-install\": \"{id}\"");
    let version = format!(
        "\"bowerbird-version\": \"{}\"",
        bowerbird_core::build::version()
    );
    for (_, call) in &calls {
        assert!(call.contains(&install), "{call}");
        assert!(call.contains(&version), "{call}");
    }
}

/// Rotate gives the install a new id at once: the next relay call carries it, and a
/// restart keeps it.
#[tokio::test]
async fn rotate_gives_the_next_relay_call_a_new_install_id_and_a_restart_keeps_it() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    let relayed = json!({"values": {"metadata.films": "relay", "metadata.shows": "relay",
        "metadata.relay_url": relay.url}});
    let first = app(dir.path(), &tmdb, &tvdb).await;
    save(&first, relayed).await;
    ok(&first, "metadata_lookup", FILM()).await;
    let before = ok(&first, "system_info", json!({})).await["install_id"].clone();

    let rotated = ok(&first, "install_rotate", json!({})).await["install_id"].clone();
    assert_ne!(rotated, before);
    assert_eq!(
        ok(&first, "system_info", json!({})).await["install_id"],
        rotated
    );
    relay.door.seen.lock().expect("seen").clear();
    ok(&first, "metadata_lookup", SHOW()).await;
    let calls = relay.door.seen.lock().expect("seen").clone();
    assert!(!calls.is_empty(), "the lookup reached the relay");
    let new = format!(
        "\"bowerbird-install\": \"{}\"",
        rotated.as_str().expect("id")
    );
    for (_, call) in &calls {
        assert!(call.contains(&new), "{call}");
    }
    drop(first);

    let restarted = app(dir.path(), &tmdb, &tvdb).await;
    assert_eq!(
        ok(&restarted, "system_info", json!({})).await["install_id"],
        rotated
    );
}

/// A month-old id is replaced, at a start and while Bowerbird runs; a younger one is not.
#[tokio::test]
async fn the_install_id_changes_after_a_month() {
    let dir = tempfile::tempdir().expect("temp dir");
    let folders = crate::folders::Folders::under(dir.path());
    let app = async || crate::app_with_sources(dir.path(), crate::SourceConstants::default());
    let shown =
        async |app: &crate::App| ok(app, "system_info", json!({})).await["install_id"].clone();
    let aged = |days: u64| {
        let file = std::fs::File::options()
            .write(true)
            .open(folders.state.join("install_id"))
            .expect("the id's file");
        let age = std::time::Duration::from_secs(days * 86_400);
        file.set_modified(std::time::SystemTime::now() - age)
            .expect("aged");
    };
    let first = app().await;
    let made = shown(&first).await;
    drop(first);
    aged(29);
    let restarted = app().await;
    assert_eq!(shown(&restarted).await, made, "29 days old");
    drop(restarted);
    aged(30);
    let restarted = app().await;
    let second = shown(&restarted).await;
    assert_ne!(second, made, "30 days old at a start");

    aged(30);
    let sent = bowerbird_http::InstallId::parse(second.as_str().expect("id")).expect("an id");
    crate::install_id::renew(&folders.state, &sent).expect("renewed");
    let third = sent.get();
    assert_ne!(second, third, "30 days old while it runs");
    crate::install_id::renew(&folders.state, &sent).expect("looked");
    assert_eq!(sent.get(), third, "a new id is young");
}

/// A relay with TMDB switched off is not TMDB saying a film does not exist.
#[tokio::test]
async fn a_relay_that_does_not_serve_tmdb_is_unavailable_never_not_found() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, tmdb_keys) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let refusing = relay_with(&tmdb, &tvdb, without_tmdb).await;
    // With no document Bowerbird asks, and the relay's own 404 `unknown_path` answers.
    refusing.without_document();
    let serving = relay(&tmdb, &tvdb).await;
    let app = app(dir.path(), &tmdb, &tvdb).await;
    let relayed = json!({"values": {"metadata.films": "relay",
        "metadata.relay_url": refusing.url}});
    save(&app, relayed).await;

    let search = json!({"kind": "film", "name": "Made Up Film", "year": 2001});
    let searched = call(&app, "metadata_search", search)
        .await
        .expect_err("no source answers");
    let looked = call(&app, "metadata_lookup", FILM())
        .await
        .expect_err("no source answers");
    let host = refusing.url.trim_start_matches("http://");
    for failed in [&searched, &looked] {
        assert!(!failed.contains("NotFound"), "{failed}");
        assert!(!failed.contains("name and year"), "{failed}");
        let said = format!("{host} does not serve /");
        assert!(failed.contains(&said), "{failed}");
    }
    assert!(!refusing.seen().is_empty(), "the relay was asked");
    let warnings = metadata_unavailable(&ok(&app, "warning_list", json!({})).await);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(warnings[0]["metadata_source"], "relay");
    let message = warnings[0]["message"].as_str().unwrap_or_default();
    assert!(message.contains(host), "{message}");
    assert!(message.contains("does not serve /"), "{message}");

    let own = json!({"secrets": {"tmdb.api_key": OWN_TMDB_KEY},
        "values": {"tmdb.api_key": "tmdb.api_key"}});
    save(&app, own).await;
    ok(&app, "metadata_lookup", FILM()).await;
    let last_key = || tmdb_keys.lock().expect("keys").last().cloned();
    assert_eq!(last_key().as_deref(), Some(OWN_TMDB_KEY), "the own key");
    let warnings = metadata_unavailable(&ok(&app, "warning_list", json!({})).await);
    assert!(warnings.is_empty(), "an answer closes it: {warnings:?}");

    save(&app, json!({"values": {"metadata.relay_url": serving.url}})).await;
    ok(&app, "metadata_lookup", FILM()).await;
    assert_eq!(
        last_key().as_deref(),
        Some(RELAY_TMDB_KEY),
        "the serving relay"
    );

    let missing = json!({"kind": "film", "tmdb_id": 900002});
    let missing = call(&app, "metadata_lookup", missing)
        .await
        .expect_err("TMDB has no such film");
    assert!(missing.contains("NotFound"), "TMDB's 404: {missing}");
    assert_eq!(
        last_key().as_deref(),
        Some(RELAY_TMDB_KEY),
        "asked through it"
    );
}

/// Films through `relay` alone, with the own TMDB key when `own_key`.
async fn films_through(
    dir: &std::path::Path,
    tmdb: &str,
    tvdb: &str,
    relay: &TestRelay,
    clock: &Arc<AtomicI64>,
    own_key: bool,
) -> crate::App {
    let app = app_at(dir, tmdb, tvdb, clock).await;
    let mut values = json!({"metadata.films": "relay", "metadata.relay_url": relay.url});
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
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let relay = relay_with(&tmdb, &tvdb, |config| pace(config, 1.0, 2, 50_000)).await;
    let app = films_through(dir.path(), &tmdb, &tvdb, &relay, &clock(), false).await;

    for n in 0..4 {
        call(&app, "metadata_lookup", unknown_film(n))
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
    let ua = format!(
        "\"user-agent\": \"bowerbird/{} (+",
        bowerbird_core::build::version()
    );
    let every = relay.door.seen.lock().expect("seen").clone();
    for (_, request) in every {
        assert!(request.contains(&ua), "no name and version: {request}");
    }
}

#[tokio::test]
async fn a_served_per_day_once_spent_sends_the_days_calls_to_the_own_key() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, tmdb_keys) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let relay = relay_with(&tmdb, &tvdb, |config| pace(config, 100.0, 10, 2)).await;
    let app = films_through(dir.path(), &tmdb, &tvdb, &relay, &clock(), true).await;

    for n in 0..3 {
        call(&app, "metadata_lookup", unknown_film(n))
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
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let per_day = |per_day| {
        move |config: &mut Startup| {
            config.keep_secs = 600;
            pace(config, 100.0, 10, per_day);
        }
    };
    let relay = relay_with(&tmdb, &tvdb, per_day(1)).await;
    let clock = clock();
    let app = films_through(dir.path(), &tmdb, &tvdb, &relay, &clock, false).await;

    for n in 0..2 {
        call(&app, "metadata_lookup", unknown_film(n))
            .await
            .expect_err("none");
    }
    assert_eq!(relay.seen().len(), 1, "the day's one");
    relay.restart(per_day(50)).await;
    clock.fetch_add(599, Ordering::SeqCst);
    call(&app, "metadata_lookup", unknown_film(2))
        .await
        .expect_err("none");
    assert_eq!(relay.seen().len(), 1, "the kept document still holds");
    clock.fetch_add(1, Ordering::SeqCst);
    call(&app, "metadata_lookup", unknown_film(3))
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
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    // It serves TheTVDB alone.
    let relay = relay_with(&tmdb, &tvdb, without_tmdb).await;
    let clock = clock();
    let app = films_through(dir.path(), &tmdb, &tvdb, &relay, &clock, true).await;
    ok(&app, "metadata_lookup", FILM()).await;
    assert_eq!(relay.documents_asked(), 1);
    drop(app);

    relay.behind(DOWN);
    let app = app_at(dir.path(), &tmdb, &tvdb, &clock).await;
    let looked = call(
        &app,
        "metadata_lookup",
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
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    relay.without_document();
    let app = films_through(dir.path(), &tmdb, &tvdb, &relay, &clock(), true).await;

    for _ in 0..2 {
        let looked = ok(&app, "metadata_lookup", FILM()).await;
        assert_eq!(looked["title"]["ids"]["tmdb_id"], 9300001);
    }
    assert_eq!(
        relay.documents_asked(),
        1,
        "asked again only after a minute"
    );
    assert_eq!(relay.seen().len(), 1, "then the file cache");
    let keys = tmdb_keys.lock().expect("keys").clone();
    assert_eq!(keys, [RELAY_TMDB_KEY], "every path served, as before");
}

#[tokio::test]
async fn a_path_the_document_does_not_serve_is_never_called() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, tmdb_keys) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let relay = relay_with(&tmdb, &tvdb, without_tmdb).await;
    let app = films_through(dir.path(), &tmdb, &tvdb, &relay, &clock(), true).await;

    let looked = ok(&app, "metadata_lookup", FILM()).await;
    assert_eq!(looked["title"]["ids"]["tmdb_id"], 9300001);
    assert!(relay.seen().is_empty(), "{:?}", relay.seen());
    let keys = tmdb_keys.lock().expect("keys").clone();
    assert_eq!(keys, [OWN_TMDB_KEY], "the own key answered");
}

fn too_old(app_warnings: &Value) -> Vec<Value> {
    of_kind(app_warnings, "relay_too_old")
}

/// The relay's operator raises its `min_version` past this Bowerbird, which still holds the
/// document from before.
async fn raise_min_version(relay: &TestRelay) {
    relay.restart(|config| min_version(config, "999.0.0")).await;
}

#[tokio::test]
async fn a_relay_that_says_bowerbird_is_too_old_is_not_asked_again_and_one_warning_says_so() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, tmdb_keys) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    let app = films_through(dir.path(), &tmdb, &tvdb, &relay, &clock(), true).await;
    ok(&app, "relay_about", json!({})).await;
    raise_min_version(&relay).await;

    for _ in 0..3 {
        let looked = ok(&app, "metadata_lookup", FILM()).await;
        assert_eq!(looked["title"]["ids"]["tmdb_id"], 9300001);
    }
    assert_eq!(relay.seen().len(), 1, "asked once");
    let keys = tmdb_keys.lock().expect("keys").clone();
    assert_eq!(
        keys,
        [OWN_TMDB_KEY],
        "then the own key, then its file cache"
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
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let at = |version: &'static str| {
        move |config: &mut Startup| {
            min_version(config, version);
            config.keep_secs = 600;
        }
    };
    let relay = relay_with(&tmdb, &tvdb, at("999.0.0")).await;
    let clock = clock();
    let app = films_through(dir.path(), &tmdb, &tvdb, &relay, &clock, false).await;

    let refused = call(&app, "metadata_lookup", FILM())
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

    relay.restart(at("0.0.1")).await;
    clock.fetch_add(600, Ordering::SeqCst);
    let looked = ok(&app, "metadata_lookup", FILM()).await;
    assert_eq!(looked["title"]["ids"]["tmdb_id"], 9300001);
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
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    let app = films_through(dir.path(), &tmdb, &tvdb, &relay, &clock(), true).await;
    ok(&app, "metadata_lookup", FILM()).await;

    raise_min_version(&relay).await;
    call(&app, "metadata_lookup", unknown_film(0))
        .await
        .expect_err("TMDB has no such film");
    let warnings = ok(&app, "warning_list", json!({})).await;
    assert_eq!(too_old(&warnings).len(), 1, "{warnings}");

    let looked = ok(&app, "metadata_lookup", FILM()).await;
    assert_eq!(looked["title"]["ids"]["tmdb_id"], 9300001);
    assert_eq!(relay.seen().len(), 2, "the cached film asked nothing");
    let warnings = ok(&app, "warning_list", json!({})).await;
    assert_eq!(too_old(&warnings).len(), 1, "{warnings}");
}

#[tokio::test]
async fn a_refused_own_key_raises_its_own_warning_beside_too_old() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let relay = relay_with(&tmdb, &tvdb, |config| min_version(config, "999.0.0")).await;
    let app = app_at(dir.path(), &tmdb, &tvdb, &clock()).await;
    let input = json!({
        "values": {"metadata.films": "relay", "metadata.relay_url": relay.url,
            "tmdb.api_key": "tmdb.api_key"},
        "secrets": {"tmdb.api_key": REFUSED_TMDB_KEY},
    });
    save(&app, input).await;

    call(&app, "metadata_lookup", FILM())
        .await
        .expect_err("no source answers");
    let warnings = ok(&app, "warning_list", json!({})).await;
    assert_eq!(too_old(&warnings).len(), 1, "{warnings}");
    let unavailable = metadata_unavailable(&warnings);
    assert_eq!(unavailable.len(), 1, "{warnings}");
    let message = unavailable[0]["message"].as_str().unwrap_or_default();
    assert!(message.contains("check tmdb.api_key"), "{message}");
}

/// A 503 with Retry-After pauses lookups at the relay: the caller asks again then, not tomorrow.
#[tokio::test]
async fn a_503_with_retry_after_pauses_lookups_and_says_when_to_ask_again() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    // One call each 30 seconds, and that one spent.
    let busy = relay_with(&tmdb, &tvdb, |config| tmdb_budget(config, 1.0 / 30.0, 1)).await;
    busy.spend(SPENT).await;
    let app = app_at(dir.path(), &tmdb, &tvdb, &clock()).await;
    let relayed = json!({"values": {"metadata.films": "relay",
        "metadata.relay_url": busy.url}});
    save(&app, relayed).await;

    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    for asked in 0..2 {
        let refused = app
            .registry
            .call(context.clone(), "metadata_lookup", FILM())
            .await
            .expect_err("no source answers");
        let wait = refused.retry_after.expect("a Retry-After");
        assert!(
            wait > Duration::from_secs(25) && wait <= Duration::from_secs(30),
            "{asked}: {wait:?}"
        );
    }
    assert_eq!(busy.seen().len(), 1, "left alone for its Retry-After");
    let warnings = ok(&app, "warning_list", json!({})).await;
    assert!(too_old(&warnings).is_empty(), "{warnings}");
}

/// A 403 page, or a 5xx with no body, from in front of the relay.
#[tokio::test]
async fn an_edge_page_holds_the_address_and_the_own_key_answers() {
    let (tmdb, tmdb_keys) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    for edge in [BLOCKED, DOWN] {
        tmdb_keys.lock().expect("keys").clear();
        let dir = tempfile::tempdir().expect("temp dir");
        let relay = relay(&tmdb, &tvdb).await;
        relay.behind(edge);
        let clock = clock();
        let app = films_through(dir.path(), &tmdb, &tvdb, &relay, &clock, true).await;

        for n in 0..2 {
            let looked = call(&app, "metadata_lookup", unknown_film(n))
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
        clock.fetch_add(299, Ordering::SeqCst);
        call(&app, "metadata_lookup", unknown_film(2))
            .await
            .expect_err("TMDB has no such film");
        assert_eq!(relay.seen().len(), 1, "{edge:?}: held for five minutes");
        clock.fetch_add(1, Ordering::SeqCst);
        let looked = ok(&app, "metadata_lookup", FILM()).await;
        assert_eq!(looked["title"]["ids"]["tmdb_id"], 9300001);
        assert_eq!(relay.seen().len(), 2, "{edge:?}: asked after them");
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
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    relay.behind(BLOCKED);
    let app = films_through(dir.path(), &tmdb, &tvdb, &relay, &clock(), false).await;

    for _ in 0..2 {
        let refused = call(&app, "metadata_lookup", FILM())
            .await
            .expect_err("no source answers");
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

/// The own key's refusal is no answer about the film, and the relay may still give one: the
/// error says when to ask it again.
#[tokio::test]
async fn a_relay_held_back_beside_a_refused_own_key_is_asked_again_when_its_stop_ends() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    relay.behind(BLOCKED);
    let app = app_at(dir.path(), &tmdb, &tvdb, &clock()).await;
    let input = json!({"values": {"metadata.films": "relay", "metadata.relay_url": relay.url,
        "tmdb.api_key": "tmdb.api_key"}, "secrets": {"tmdb.api_key": REFUSED_TMDB_KEY}});
    save(&app, input).await;
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let refused = app.registry.call(context, "metadata_lookup", FILM()).await;
    let refused = refused.expect_err("no source answers");
    assert!(refused.held_back, "{refused}");
    assert_eq!(refused.retry_after, Some(Duration::from_secs(300)));
}

/// The relay answered for the film, with an error: an own key held back does not undo that.
#[tokio::test]
async fn a_relay_that_failed_beside_an_own_key_held_back_is_a_failed_lookup() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    relay.behind(Edge {
        status: StatusCode::INTERNAL_SERVER_ERROR,
        page: r#"{"error": "upstream"}"#,
        at: None,
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a port");
    let busy_tmdb = format!("http://{}", listener.local_addr().expect("its address"));
    let busy = Router::new().fallback(|| async { StatusCode::TOO_MANY_REQUESTS });
    tokio::spawn(async move { axum::serve(listener, busy).await });
    let app = films_through(dir.path(), &busy_tmdb, &tvdb, &relay, &clock(), true).await;
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let failed = app.registry.call(context, "metadata_lookup", FILM()).await;
    let failed = failed.expect_err("no source answers");
    assert!(
        failed.message.contains("TMDB"),
        "the own key was asked: {failed}"
    );
    assert!(!failed.held_back, "{failed}");
}

/// The stop is in memory: a start asks at once, and its first edge page is a first one.
#[tokio::test]
async fn a_restart_ends_the_stop_after_an_edge_page() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    relay.behind(BLOCKED);
    let clock = clock();
    let app = films_through(dir.path(), &tmdb, &tvdb, &relay, &clock, false).await;
    let refused = async |app: &crate::App| {
        call(app, "metadata_lookup", FILM())
            .await
            .expect_err("no source answers")
    };
    refused(&app).await;
    clock.fetch_add(300, Ordering::SeqCst);
    refused(&app).await;
    assert_eq!(relay.seen().len(), 2, "stopped for ten minutes now");
    drop(app);

    let app = app_at(dir.path(), &tmdb, &tvdb, &clock).await;
    refused(&app).await;
    assert_eq!(relay.seen().len(), 3, "asked at start");
    clock.fetch_add(299, Ordering::SeqCst);
    refused(&app).await;
    assert_eq!(relay.seen().len(), 3, "stopped");
    clock.fetch_add(1, Ordering::SeqCst);
    refused(&app).await;
    assert_eq!(relay.seen().len(), 4, "for five minutes");
}

pub(crate) async fn retry_after_of(app: &crate::App, name: &str, input: Value) -> Option<Duration> {
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let refused = app.registry.call(context, name, input).await;
    refused.expect_err("refused").retry_after
}

/// TMDB's searches at the relay take one call an hour, and that one is spent by another
/// Bowerbird; lookups have calls left.
async fn searches_spent(tmdb: &str, tvdb: &str) -> TestRelay {
    let relay = relay_with(tmdb, tvdb, |config| tmdb_budget(config, 4.0 / 3600.0, 4)).await;
    relay
        .spend("/search/film?q=another+bowerbirds+search")
        .await;
    relay
}

/// The relay refuses searches on their own budget while lookups go on.
#[tokio::test]
async fn a_search_503_pauses_searches_alone_and_at_most_five_minutes() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let relay = searches_spent(&tmdb, &tvdb).await;
    let clock = clock();
    let app = films_through(dir.path(), &tmdb, &tvdb, &relay, &clock, false).await;
    ok(&app, "metadata_lookup", FILM()).await;

    let search = || json!({"kind": "film", "name": "Made Up Film", "year": 2001});
    let five_minutes = Some(Duration::from_secs(300));
    let paused = retry_after_of(&app, "metadata_search", search()).await;
    assert_eq!(paused, five_minutes);
    call(&app, "metadata_lookup", unknown_film(0))
        .await
        .expect_err("TMDB has no such film");
    assert_eq!(relay.seen().len(), 3, "the lookup went");

    let paused = retry_after_of(&app, "metadata_search", search()).await;
    assert_eq!(paused, five_minutes);
    clock.fetch_add(299, Ordering::SeqCst);
    let left = retry_after_of(&app, "metadata_search", search()).await;
    assert_eq!(left, Some(Duration::from_secs(1)));
    assert_eq!(relay.seen().len(), 3, "no search while paused");
    clock.fetch_add(1, Ordering::SeqCst);
    let _ = call(&app, "metadata_search", search()).await;
    assert_eq!(relay.seen().len(), 4, "asked again after five minutes");
}

/// The first call after a start, refused as busy, is not tried again through the start
/// waits.
#[tokio::test]
async fn a_first_search_at_a_busy_relay_is_refused_at_once() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let relay = searches_spent(&tmdb, &tvdb).await;
    let app = films_through(dir.path(), &tmdb, &tvdb, &relay, &clock(), false).await;

    let search = json!({"kind": "film", "name": "Made Up Film", "year": 2001});
    let first_wait = bowerbird_core::start::START_WAITS[0];
    let paused = tokio::time::timeout(first_wait, retry_after_of(&app, "metadata_search", search))
        .await
        .expect("refused before the first start wait");
    assert_eq!(paused, Some(Duration::from_secs(300)));
    assert_eq!(relay.seen().len(), 1, "asked once");
}

/// Reset puts the project's relay back.
#[tokio::test]
async fn reset_sets_the_relay_address_back_to_the_project_one() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = crate::app_in(dir.path());
    let address = async |app: &crate::App| {
        let settings = ok(app, "settings_get", json!({})).await;
        settings["values"]["metadata"]["relay_url"].clone()
    };
    save(
        &app,
        json!({"values": {"metadata.relay_url": "https://relay.example.org"}}),
    )
    .await;
    assert_eq!(address(&app).await, "https://relay.example.org");

    save(&app, json!({"reset": ["metadata.relay_url"]})).await;

    assert_eq!(address(&app).await, bowerbird_metadata::PROJECT_RELAY);
}

/// An empty address is no relay at all; the project's is not asked in its place.
#[tokio::test]
async fn an_empty_relay_address_asks_no_relay() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let project = relay(&tmdb, &tvdb).await;
    let app = app_with_project_relay(dir.path(), &tmdb, &tvdb, &project.url).await;
    save(
        &app,
        json!({"values": {"metadata.films": "relay", "metadata.relay_url": ""}}),
    )
    .await;

    let refused = call(&app, "metadata_lookup", FILM())
        .await
        .expect_err("no relay");

    assert!(refused.contains("no relay address is set"), "{refused}");
    assert!(project.seen().is_empty(), "{:?}", project.seen());
    assert_eq!(project.documents_asked(), 0);
    let about = ok(&app, "relay_about", json!({})).await;
    assert_eq!(about["upstreams"], json!([]), "no address, no call");
    assert_eq!(project.documents_asked(), 0);
}
