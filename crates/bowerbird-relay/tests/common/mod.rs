//! Stand-in upstreams serving fixture files, and a relay started in-process against them.

#![allow(dead_code, reason = "each test file uses part of the harness")]
#![allow(clippy::disallowed_methods, reason = "a test's own temporary folder")]
#![allow(clippy::unwrap_used, reason = "a failure should be loud")]

use std::collections::HashMap;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bowerbird_relay::clock::ManualClock;
use bowerbird_relay::config::Startup;
use bowerbird_relay::connections;
use bowerbird_relay::log::Log;
use bowerbird_relay::{Deps, Handler, server};
use http_body_util::{BodyExt as _, Full};
use hyper::body::{Bytes, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use tokio::net::TcpListener;
use tokio::sync::{Notify, Semaphore};
use tokio::task::JoinHandle;

pub const TMDB_KEY: &str = "standin-tmdb-key-5f1e0c";
pub const TVDB_KEY: &str = "standin-tvdb-key-a9c2d4";
pub const TVDB_PIN: &str = "standin-pin-77e1";
pub const TOKEN_PREFIX: &str = "standin-token-";
/// 2027-01-15T08:00:00Z. Tests never read the real time.
pub const START: Duration = Duration::from_secs(1_800_000_000);

pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

pub async fn fixture_bytes(name: &str) -> Bytes {
    Bytes::from(tokio::fs::read(fixture(name)).await.unwrap())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Auth {
    /// TMDB: the key as a bearer token.
    Bearer,
    /// TheTVDB: `POST /login` with the key and PIN, then a bearer token.
    Login,
}

#[derive(Clone)]
struct Route {
    status: u16,
    body: Bytes,
    etag: Option<String>,
    echo_query: bool,
    /// Sent gzip-compressed to a caller that asks for it, as TMDB's CDN does.
    gzip: bool,
    /// The body is sent as stored, labelled `Content-Encoding: gzip` whatever it holds.
    labelled_gzip: bool,
}

#[derive(Clone, Debug)]
pub struct Recorded {
    pub method: String,
    pub target: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Recorded {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

struct State {
    auth: Auth,
    key: &'static str,
    routes: Mutex<HashMap<String, Route>>,
    seen: Mutex<Vec<Recorded>>,
    generation: AtomicUsize,
    refuse_sign_ins: AtomicBool,
    long_sign_ins: AtomicBool,
    hold: Mutex<Option<Arc<Semaphore>>>,
    arrived: Notify,
}

impl State {
    fn token(&self) -> String {
        format!("{TOKEN_PREFIX}{}", self.generation.load(Ordering::SeqCst))
    }
}

pub struct StandIn {
    pub addr: SocketAddr,
    state: Arc<State>,
    task: JoinHandle<()>,
}

impl Drop for StandIn {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl StandIn {
    pub async fn start(auth: Auth) -> Self {
        let state = Arc::new(State {
            auth,
            key: if auth == Auth::Bearer {
                TMDB_KEY
            } else {
                TVDB_KEY
            },
            routes: Mutex::new(HashMap::new()),
            seen: Mutex::new(Vec::new()),
            generation: AtomicUsize::new(1),
            refuse_sign_ins: AtomicBool::new(false),
            long_sign_ins: AtomicBool::new(false),
            hold: Mutex::new(None),
            arrived: Notify::new(),
        });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let served = state.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    continue;
                };
                let state = served.clone();
                tokio::spawn(async move {
                    let service = service_fn(move |request| {
                        let state = state.clone();
                        async move { Ok::<_, Infallible>(answer(&state, request).await) }
                    });
                    let _ = http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        });
        Self { addr, state, task }
    }

    pub async fn route(&self, path: &str, status: u16, file: &str) {
        self.add(
            path,
            status,
            file,
            Some(format!("\"{file}-v1\"")),
            false,
            false,
        )
        .await;
    }

    pub async fn gzip_route(&self, path: &str, file: &str) {
        self.add(path, 200, file, Some(format!("\"{file}-v1\"")), false, true)
            .await;
    }

    pub async fn echo_route(&self, path: &str) {
        self.add(path, 400, "echo.json", None, true, false).await;
    }

    pub async fn gzip_echo_route(&self, path: &str) {
        self.add(path, 400, "echo.json", None, true, true).await;
    }

    /// A 200 with these bytes as its plain body.
    pub async fn body_route(&self, path: &str, body: Vec<u8>) {
        let route = Route {
            status: 200,
            body: Bytes::from(body),
            etag: None,
            echo_query: false,
            gzip: false,
            labelled_gzip: false,
        };
        self.state
            .routes
            .lock()
            .unwrap()
            .insert(path.to_owned(), route);
    }

    /// Bytes sent as they are, labelled gzip: several members, or not gzip at all.
    pub async fn labelled_gzip_route(&self, path: &str, body: Vec<u8>) {
        let route = Route {
            status: 200,
            body: Bytes::from(body),
            etag: None,
            echo_query: false,
            gzip: false,
            labelled_gzip: true,
        };
        self.state
            .routes
            .lock()
            .unwrap()
            .insert(path.to_owned(), route);
    }

    async fn add(
        &self,
        path: &str,
        status: u16,
        file: &str,
        etag: Option<String>,
        echo: bool,
        gzip: bool,
    ) {
        let route = Route {
            status,
            body: fixture_bytes(file).await,
            etag,
            echo_query: echo,
            gzip,
            labelled_gzip: false,
        };
        self.state
            .routes
            .lock()
            .unwrap()
            .insert(path.to_owned(), route);
    }

    pub fn seen(&self) -> Vec<Recorded> {
        self.state.seen.lock().unwrap().clone()
    }

    /// Calls for data, sign-ins left out.
    pub fn calls(&self) -> usize {
        self.seen().iter().filter(|r| r.method == "GET").count()
    }

    pub fn logins(&self) -> usize {
        self.seen().iter().filter(|r| r.method == "POST").count()
    }

    /// Every sign-in is refused, as for a revoked key.
    pub fn refuse_sign_ins(&self) {
        self.state.refuse_sign_ins.store(true, Ordering::SeqCst);
    }

    /// Ends the current token, as TheTVDB does when one expires.
    pub fn lengthen_sign_ins(&self) {
        self.state.long_sign_ins.store(true, Ordering::SeqCst);
    }

    pub fn revoke_token(&self) {
        self.state.generation.fetch_add(1, Ordering::SeqCst);
    }

    /// Data calls wait for `release` from now on.
    pub fn hold(&self) -> Arc<Semaphore> {
        let gate = Arc::new(Semaphore::new(0));
        *self.state.hold.lock().unwrap() = Some(gate.clone());
        gate
    }

    pub async fn arrived(&self) {
        self.state.arrived.notified().await;
    }
}

async fn answer(state: &State, request: Request<Incoming>) -> Response<Full<Bytes>> {
    let (parts, body) = request.into_parts();
    let body = body.collect().await.unwrap().to_bytes();
    let target = parts
        .uri
        .path_and_query()
        .map(|p| p.as_str().to_owned())
        .unwrap_or_default();
    state.seen.lock().unwrap().push(Recorded {
        method: parts.method.to_string(),
        target: target.clone(),
        headers: parts
            .headers
            .iter()
            .map(|(n, v)| (n.to_string(), v.to_str().unwrap_or_default().to_owned()))
            .collect(),
        body: String::from_utf8_lossy(&body).into_owned(),
    });
    let path = parts.uri.path();
    let unauthorized = || {
        reply(
            401,
            Bytes::from_static(br#"{"status":"failure"}"#),
            None,
            false,
        )
    };

    if parts.method == "POST" && path.ends_with("/login") {
        let sent: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
        if sent["apikey"] != state.key
            || sent["pin"] != TVDB_PIN
            || state.refuse_sign_ins.load(Ordering::SeqCst)
        {
            return unauthorized();
        }
        let token = state.token();
        let filler = if state.long_sign_ins.load(Ordering::SeqCst) {
            "x".repeat(65 << 10)
        } else {
            String::new()
        };
        let answer = serde_json::json!({
            "status": "success", "data": { "token": token }, "filler": filler,
        });
        return reply(200, Bytes::from(answer.to_string()), None, false);
    }
    let bearer = parts
        .headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let authorized = match state.auth {
        Auth::Bearer => bearer == Some(format!("Bearer {}", state.key)),
        Auth::Login => bearer == Some(format!("Bearer {}", state.token())),
    };
    if !authorized {
        return unauthorized();
    }
    let gate = state.hold.lock().unwrap().clone();
    if let Some(gate) = gate {
        state.arrived.notify_one();
        gate.acquire().await.unwrap().forget();
    }
    // A route for the whole target, such as one page, wins over one for the path.
    let route = {
        let routes = state.routes.lock().unwrap();
        routes.get(&target).or_else(|| routes.get(path)).cloned()
    };
    let Some(route) = route else {
        return reply(404, fixture_bytes("not-found.json").await, None, false);
    };
    let if_none_match = parts
        .headers
        .get("if-none-match")
        .and_then(|v| v.to_str().ok());
    if route.etag.is_some() && if_none_match == route.etag.as_deref() {
        return reply(304, Bytes::new(), route.etag, false);
    }
    let mut body = route.body.to_vec();
    if route.echo_query {
        body.extend_from_slice(parts.uri.query().unwrap_or_default().as_bytes());
        body.extend_from_slice(bearer.unwrap_or_default().as_bytes());
    }
    let asked_gzip = parts
        .headers
        .get("accept-encoding")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("gzip"));
    let gzip = route.gzip && asked_gzip;
    let body = if gzip { gzip_bytes(&body) } else { body };
    reply(
        route.status,
        Bytes::from(body),
        route.etag,
        gzip || route.labelled_gzip,
    )
}

/// Show 81001 at a stand-in TheTVDB: the record, two aired pages and a DVD order.
pub async fn tvdb_show(tvdb: &StandIn) {
    let show = "/v4/series/81001";
    tvdb.route(&format!("{show}/extended"), 200, "tvdb-series.json")
        .await;
    let aired = format!("{show}/episodes/official/eng");
    tvdb.route(&format!("{aired}?page=0"), 200, "tvdb-episodes-0.json")
        .await;
    tvdb.route(&format!("{aired}?page=1"), 200, "tvdb-episodes-1.json")
        .await;
    tvdb.route(&format!("{show}/episodes/dvd?page=0"), 200, "tvdb-dvd.json")
        .await;
}

pub fn gzip_bytes(plain: &[u8]) -> Vec<u8> {
    use std::io::Write as _;
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(plain).unwrap();
    encoder.finish().unwrap()
}

fn reply(status: u16, body: Bytes, etag: Option<String>, gzip: bool) -> Response<Full<Bytes>> {
    let mut response = Response::builder()
        .status(status)
        .header("content-type", "application/json;charset=utf-8")
        .header("connection", "keep-alive")
        .header("x-standin", "1");
    if let Some(etag) = etag {
        response = response.header("etag", etag);
    }
    if gzip {
        response = response.header("content-encoding", "gzip");
    }
    response = response.header("last-modified", "Wed, 01 Dec 2027 00:00:00 GMT");
    response.body(Full::new(body)).unwrap()
}

/// Log lines kept for the test to search.
#[derive(Default)]
pub struct Captured(Mutex<Vec<String>>);

impl Captured {
    pub fn lines(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

impl Log for Captured {
    fn line(&self, text: &str) {
        self.0.lock().unwrap().push(text.to_owned());
    }
}

/// A directory removed when the test ends.
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "bowerbird-relay-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub struct Options {
    pub tmdb_lifetime_secs: u64,
    pub tmdb_rate: f64,
    pub tmdb_burst: u32,
    pub egress_soft: u64,
    pub egress_hard: u64,
    pub egress_daily_soft: u64,
    pub tvdb_rate: f64,
    pub tvdb_enabled: bool,
    pub cache_max_bytes: u64,
    pub max_body_bytes: u64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            tmdb_lifetime_secs: 3600,
            tmdb_rate: 100.0,
            tmdb_burst: 100,
            egress_soft: 1 << 60,
            egress_hard: 1 << 60,
            egress_daily_soft: 1 << 60,
            tvdb_rate: 100.0,
            tvdb_enabled: true,
            cache_max_bytes: 1 << 30,
            max_body_bytes: 8 << 20,
        }
    }
}

pub struct Setup {
    pub dir: TempDir,
    pub tmdb: StandIn,
    pub tvdb: StandIn,
    pub config: String,
}

impl Setup {
    pub async fn new(options: Options) -> Self {
        let dir = TempDir::new();
        let tmdb = StandIn::start(Auth::Bearer).await;
        let tvdb = StandIn::start(Auth::Login).await;
        for (file, value) in [
            ("tmdb.key", TMDB_KEY),
            ("tvdb.key", TVDB_KEY),
            ("tvdb.pin", TVDB_PIN),
        ] {
            tokio::fs::write(dir.0.join(file), format!("{value}\n"))
                .await
                .unwrap();
        }
        let config = format!(
            r#"
listen = "127.0.0.1:0"
min_version = "1.0.0"
metrics_listen = "127.0.0.1:0"
cache_dir = "{dir}/cache"
cache_max_bytes = {cache_max_bytes}
max_body_bytes = {max_body_bytes}
monthly_egress_soft_bytes = {egress_soft}
monthly_egress_hard_bytes = {egress_hard}
daily_egress_soft_bytes = {egress_daily_soft}

[[upstream]]
name = "tmdb"
base = "http://{tmdb}/3"
key_file = "{dir}/tmdb.key"
attach = {{ mode = "bearer" }}
paths = [
  {{ prefix = "/movie/", query = ["append_to_response"], values = {{ append_to_response = ["release_dates", "external_ids", "alternative_titles", "keywords", "translations"] }} }},
  {{ prefix = "/search/movie", query = ["query", "year"], search = true }},
  {{ prefix = "/find/", query = ["external_source"], values = {{ external_source = ["imdb_id", "tvdb_id"] }} }},
]
lifetime_secs = {tmdb_lifetime}
calls_per_second = {tmdb_rate:?}
burst = {tmdb_burst}
attribution = "This product uses the TMDB API but is not endorsed or certified by TMDB."
terms = "https://www.themoviedb.org/api-terms-of-use"
link = "https://www.themoviedb.org"

[[upstream]]
name = "tvdb"
enabled = {tvdb_enabled}
base = "http://{tvdb}/v4"
key_file = "{dir}/tvdb.key"
attach = {{ mode = "login", path = "/login", pin_file = "{dir}/tvdb.pin" }}
paths = [
  {{ prefix = "/series/", query = ["meta", "short", "page"] }},
  {{ prefix = "/search", query = ["query", "type", "year"], search = true }},
]
lifetime_secs = 86400
calls_per_second = {tvdb_rate:?}
attribution = "Metadata provided by TheTVDB."
terms = "https://thetvdb.com/tos"
link = "https://thetvdb.com"
"#,
            dir = dir.0.display(),
            tmdb = tmdb.addr,
            tvdb = tvdb.addr,
            egress_soft = options.egress_soft,
            egress_hard = options.egress_hard,
            egress_daily_soft = options.egress_daily_soft,
            tvdb_rate = options.tvdb_rate,
            tvdb_enabled = options.tvdb_enabled,
            cache_max_bytes = options.cache_max_bytes,
            max_body_bytes = options.max_body_bytes,
            tmdb_lifetime = options.tmdb_lifetime_secs,
            tmdb_rate = options.tmdb_rate,
            tmdb_burst = options.tmdb_burst,
        );
        Self {
            dir,
            tmdb,
            tvdb,
            config,
        }
    }

    pub async fn relay(&self, clock: Arc<ManualClock>) -> TestRelay {
        TestRelay::start(&self.config, clock).await
    }
}

pub struct TestRelay {
    pub addr: SocketAddr,
    pub metrics_addr: SocketAddr,
    pub log: Arc<Captured>,
    pub relay: Arc<Handler>,
    tasks: Vec<JoinHandle<()>>,
    /// One kept-alive connection for `/metrics`: tests poll it, and a new connection per poll
    /// runs a busy host out of ports.
    metrics_client: reqwest::Client,
}

impl Drop for TestRelay {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

impl TestRelay {
    pub async fn start(config: &str, clock: Arc<ManualClock>) -> Self {
        let config = Startup::from_toml(config).unwrap();
        let log = Arc::new(Captured::default());
        let deps = Deps {
            connections: Arc::new(Semaphore::new(connections::TOTAL)),
            clock,
            log: log.clone(),
        };
        let relay = Arc::new(Handler::start(&config, deps).await.unwrap());
        let public = TcpListener::bind(config.listen).await.unwrap();
        let private = TcpListener::bind(config.metrics_listen).await.unwrap();
        let addr = public.local_addr().unwrap();
        let metrics_addr = private.local_addr().unwrap();
        let tasks = vec![
            tokio::spawn({
                let relay = relay.clone();
                async move {
                    server::serve(public, relay, None, std::future::pending()).await;
                }
            }),
            tokio::spawn({
                let relay = relay.clone();
                async move {
                    server::serve_metrics(private, relay, std::future::pending()).await;
                }
            }),
        ];
        Self {
            addr,
            metrics_addr,
            metrics_client: client(),
            log,
            relay,
            tasks,
        }
    }

    pub fn url(&self, target: &str) -> String {
        format!("http://{}{target}", self.addr)
    }

    /// A GET from a client that takes no compression, like curl.
    pub async fn get(&self, target: &str) -> Got {
        send(client().get(self.url(target))).await
    }

    /// A GET that takes gzip, as Bowerbird's client does. The body comes back as sent.
    pub async fn get_gzip(&self, target: &str) -> Got {
        send(
            client()
                .get(self.url(target))
                .header("accept-encoding", "gzip"),
        )
        .await
    }

    pub async fn metrics(&self) -> String {
        let url = format!("http://{}/metrics", self.metrics_addr);
        let response = self.metrics_client.get(url).send().await.unwrap();
        response.text().await.unwrap()
    }

    /// One series' value from `/metrics`, 0 when absent.
    pub async fn metric(&self, series: &str) -> u64 {
        self.metrics()
            .await
            .lines()
            .find_map(|line| line.strip_prefix(series)?.strip_prefix(' ')?.parse().ok())
            .unwrap_or(0)
    }
}

pub struct Got {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Bytes,
}

impl Got {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// Everything a client sees, to search for a key.
    pub fn everything(&self) -> String {
        let mut all = String::from_utf8_lossy(&self.body).into_owned();
        for (name, value) in &self.headers {
            all.push_str(&format!("\n{name}: {value}"));
        }
        all
    }
}

/// What Bowerbird sends; the harness config's `min_version` is 1.0.0.
pub const AGENT: &str = "bowerbird/1.0.0 (+https://example.org)";

/// A client that names its Bowerbird version, as every Bowerbird does. It never unpacks gzip,
/// which another workspace member's reqwest features would turn on.
pub fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_gzip()
        .user_agent(AGENT)
        .build()
        .unwrap()
}

/// Also holds, for every test, that no refusal or error answer may be kept by a cache.
pub async fn send(request: reqwest::RequestBuilder) -> Got {
    let response = request.send().await.unwrap();
    let got = Got {
        status: response.status().as_u16(),
        headers: response
            .headers()
            .iter()
            .map(|(n, v)| (n.to_string(), v.to_str().unwrap_or_default().to_owned()))
            .collect(),
        body: response.bytes().await.unwrap(),
    };
    if got.status >= 400 {
        assert_eq!(
            got.header("cache-control"),
            Some("no-store"),
            "{} {}",
            got.status,
            String::from_utf8_lossy(&got.body)
        );
    }
    got
}

pub fn clock() -> Arc<ManualClock> {
    Arc::new(ManualClock::at(START))
}
