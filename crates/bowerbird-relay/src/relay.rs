use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use http_body_util::Full;
use hyper::body::Bytes;
use hyper::header::{
    ACCEPT_ENCODING, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_TYPE, ETAG, HeaderName, HeaderValue,
    LAST_MODIFIED, RETRY_AFTER, USER_AGENT, VARY,
};
use hyper::http::request::Parts;
use hyper::{Method, Response, StatusCode};
use tokio::sync::{OnceCell, Semaphore};

use crate::about;
use crate::clock::{Clock, next_day_start, next_month_start};
use crate::config::{PathRule, Startup, UpstreamConfig};
use crate::encoding::{Unpack, accepts_gzip, gunzip};
use crate::limit::{Cap, Egress, retry_after_secs};
use crate::log::Log;
use crate::metrics::{Metrics, add};
use crate::names::{CacheKey, UpstreamName};
use crate::plaintext::Plaintext;
use crate::store::files::FileStore;
use crate::store::object::ObjectStore;
use crate::store::{Row, Store};
use crate::unsent::{Handover, Unsent};
use crate::upstream::{Budget, FetchError, Fetched, KeyError, Share, Upstream};
use bowerbird_upstream::metadata_types::build::Version;

pub type Body = Full<Bytes>;

mod feeds;
pub(crate) mod titles;

/// Cloudflare reads it, purges by it and takes it off what a client gets.
const CACHE_TAG: HeaderName = HeaderName::from_static("cache-tag");

/// A client's own key, dropped from every query.
const CLIENT_KEY_PARAM: &str = "api_key";

/// An upstream error or a missing title is remembered this long, so a missing id cannot be used
/// to hammer the upstream. In memory: it is shorter than the hosted container's idle time.
const ERROR_LIFETIME: Duration = Duration::from_secs(300);
/// Failures remembered at once; past it a new one is not, and costs a call again.
const MAX_FAILURES: usize = 10_000;
/// A longer error body is not remembered, so the memory above stays small.
const MAX_ERROR_BODY: usize = 4096;

/// How long a client and an edge may keep an answer passed through. The relay stores none.
const PASSED_LIFETIME: Duration = Duration::from_secs(86_400);

/// The longest pass-through key; an honest one is far shorter.
const MAX_KEY: usize = 1024;

pub struct Deps {
    /// `connections::TOTAL` permits outside tests: one per open connection.
    pub connections: Arc<Semaphore>,
    pub clock: Arc<dyn Clock>,
    pub log: Arc<dyn Log>,
}

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error(transparent)]
    Key(#[from] KeyError),
    #[error("cache directory: {0}")]
    Cache(std::io::Error),
    #[error("HTTP client: {0}")]
    Client(String),
    #[error("upstream name {0:?} is not valid")]
    Name(String),
}

#[derive(Clone, Copy)]
enum How {
    Hit,
    Miss,
}

#[derive(Clone)]
struct Answer {
    how: How,
    status: u16,
    content_type: Option<String>,
    /// The body is stored compressed.
    gzip: bool,
    etag: Option<String>,
    last_modified: Option<String>,
    body: Bytes,
    /// Unix seconds; `None` may not be kept by anyone.
    keep_until: Option<u64>,
    /// The keys of the Titles it holds, for the edge to purge it by.
    tags: Vec<String>,
}

#[derive(Clone)]
enum Outcome {
    Answer(Answer),
    Refused(Refused),
}

#[derive(Clone)]
pub(crate) struct Refused {
    status: StatusCode,
    reason: &'static str,
    retry_after: Option<u64>,
}

/// A failed call, and how long it is answered from memory.
struct Failed {
    refusal: Refused,
    remember: Duration,
}

impl From<Refused> for Failed {
    fn from(refusal: Refused) -> Self {
        Self {
            refusal,
            remember: Duration::ZERO,
        }
    }
}

type Flight = Arc<OnceCell<Outcome>>;

/// The fills under way, so concurrent misses for one key share one.
#[derive(Default)]
struct Flights(Mutex<HashMap<CacheKey, Flight>>);

impl Flights {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<CacheKey, Flight>> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    async fn share<F: Future<Output = Outcome>>(
        &self,
        key: &CacheKey,
        fill: impl FnOnce() -> F,
    ) -> Outcome {
        let flight = self.lock().entry(key.clone()).or_default().clone();
        let seat = Seat {
            flights: self,
            key,
            flight,
        };
        seat.flight.get_or_init(fill).await.clone()
    }
}

/// One caller's place in a flight. A client that disconnects drops its future, so only a
/// drop sees every way out.
struct Seat<'a> {
    flights: &'a Flights,
    key: &'a CacheKey,
    flight: Flight,
}

impl Drop for Seat<'_> {
    fn drop(&mut self) {
        let mut flights = self.flights.lock();
        let Some(shared) = flights.get(self.key) else {
            return;
        };
        if !Arc::ptr_eq(shared, &self.flight) {
            return;
        }
        // Let go under the lock, so of two callers leaving at once the second counts right.
        drop(std::mem::take(&mut self.flight));
        if shared.initialized() || Arc::strong_count(shared) == 1 {
            flights.remove(self.key);
        }
    }
}

pub struct Handler {
    upstreams: HashMap<UpstreamName, Upstream>,
    store: Box<dyn Store>,
    egress: Egress,
    egress_soft: Option<u64>,
    egress_hard: Option<u64>,
    egress_daily_soft: Option<u64>,
    flights: Flights,
    /// What failed or was not there, by key, with when it is forgotten.
    failures: Mutex<HashMap<CacheKey, (Outcome, Duration)>>,
    unfinished: titles::Unfinished,
    /// Held by a feed run.
    running: tokio::sync::Mutex<()>,
    failure_memory: Duration,
    metrics: Metrics,
    deps: Deps,
    request_timeout: Duration,
    unsent: Arc<Unsent>,
    max_body: u64,
    about: serde_json::Value,
    started_at: u64,
    min_version: Version,
}

impl Handler {
    pub async fn start(config: &Startup, deps: Deps) -> Result<Self, StartError> {
        let now = deps.clock.now();
        // Answers pass through as they came: never unpacked, whatever reqwest features
        // another workspace member turns on.
        let client = reqwest::Client::builder()
            .no_gzip()
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(format!(
                "bowerbird-relay/{}",
                bowerbird_upstream::metadata_types::build::version()
            ))
            .build()
            .map_err(|e| StartError::Client(e.without_url().to_string()))?;
        let mut upstreams = HashMap::new();
        for upstream in &config.upstreams {
            let name = UpstreamName::parse(&upstream.name)
                .ok_or_else(|| StartError::Name(upstream.name.clone()))?;
            let built = Upstream::build(
                upstream,
                name.clone(),
                client.clone(),
                config.max_body_bytes,
                Duration::from_secs(config.failure_memory_secs),
                now,
            )
            .await?;
            upstreams.insert(name, built);
        }
        tokio::fs::create_dir_all(&config.cache_dir)
            .await
            .map_err(StartError::Cache)?;
        let store: Box<dyn Store> = match &config.store_url {
            Some(url) => Box::new(ObjectStore::new(url, client)),
            None => Box::new(
                FileStore::open(&config.cache_dir, config.cache_max_bytes)
                    .await
                    .map_err(StartError::Cache)?,
            ),
        };
        let (egress, damaged) = Egress::open(config.cache_dir.join("egress.json"))
            .await
            .map_err(StartError::Cache)?;
        if damaged {
            deps.log
                .line("egress.json is damaged: the month's egress counts from zero");
        }
        let ignored = |u: &UpstreamConfig| u.lifetime_secs.is_some() || u.max_stale_secs.is_some();
        if config.upstreams.iter().any(ignored) {
            deps.log
                .line("config: lifetime_secs and max_stale_secs do nothing now, remove them");
        }
        Ok(Self {
            metrics: Metrics::new(upstreams.keys().cloned()),
            about: about(config, &upstreams),
            started_at: now.as_secs(),
            min_version: config.min_version,
            upstreams,
            store,
            egress,
            egress_soft: config.monthly_egress_soft_bytes,
            egress_hard: config.monthly_egress_hard_bytes,
            egress_daily_soft: config.daily_egress_soft_bytes,
            flights: Flights::default(),
            failures: Mutex::new(HashMap::new()),
            unfinished: titles::Unfinished::default(),
            running: tokio::sync::Mutex::new(()),
            failure_memory: Duration::from_secs(config.failure_memory_secs),
            deps,
            request_timeout: Duration::from_secs(config.request_timeout_secs),
            unsent: Unsent::new(config.max_body_bytes),
            max_body: config.max_body_bytes,
        })
    }

    pub fn request_timeout(&self) -> Duration {
        self.request_timeout
    }

    pub fn metrics_text(&self) -> String {
        let (month, day) = self.egress.bytes(self.deps.clock.now());
        let cap = self.cap().map(|(cap, _)| cap);
        self.metrics
            .render(self.store.bytes(), month, day, cap, self.unsent.bytes())
    }

    /// Keeps the month's egress across a restart. Called every minute and at shutdown.
    pub async fn save_egress(&self) {
        if let Err(e) = self.egress.save().await {
            self.deps
                .log
                .line(&format!("cannot save the month's egress: {e}"));
        }
    }

    pub fn unsent(&self) -> &Arc<Unsent> {
        &self.unsent
    }

    pub fn connections(&self) -> &Arc<Semaphore> {
        &self.deps.connections
    }

    /// A connection closed at accept: the bound is reached.
    pub fn refuse_connection(&self) {
        self.metrics.refuse(None, "connections");
    }

    /// Ends the connections whose answer is past its deadline. `main` calls it every second.
    pub fn cut_slow(&self) {
        for _ in 0..self.unsent.cut(self.deps.clock.now()) {
            self.metrics.refuse(None, "write_deadline");
        }
    }

    /// The traffic cap in force, if any, and how long until it resets. The hard cap wins.
    fn cap(&self) -> Option<(Cap, Duration)> {
        let now = self.deps.clock.now();
        let (month, day) = self.egress.bytes(now);
        let past = |cap: Option<u64>, bytes| cap.is_some_and(|cap| bytes >= cap);
        let to_month = next_month_start(now).saturating_sub(now);
        if past(self.egress_hard, month) {
            Some((Cap::MonthlyHard, to_month))
        } else if past(self.egress_soft, month) {
            Some((Cap::MonthlySoft, to_month))
        } else if past(self.egress_daily_soft, day) {
            Some((Cap::DailySoft, next_day_start(now).saturating_sub(now)))
        } else {
            None
        }
    }

    pub async fn handle(&self, parts: Parts) -> Response<Body> {
        let version = parts
            .headers
            .get(USER_AGENT)
            .and_then(|v| v.to_str().ok())
            .and_then(Version::of_agent)
            .filter(|v| *v >= self.min_version);
        // Probes are not clients: not counted.
        if parts.uri.path() == "/health" {
            return text(StatusCode::OK, "ok");
        }
        if let Some(version) = version {
            self.metrics.count_version(version);
        }
        if parts.uri.path() == "/about" {
            let mut response = json(StatusCode::OK, self.about_now().await);
            // No edge copy: each install's fetch reaches the hosted relay's Worker, which counts
            // installs by it.
            (response.headers_mut()).insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
            return response;
        }
        if version.is_none() {
            let refusal = refused(StatusCode::UPGRADE_REQUIRED, "client_too_old", None);
            return self.refuse(None, refusal);
        }
        if let Some((Cap::MonthlyHard, wait)) = self.cap() {
            let refusal = refused(
                StatusCode::SERVICE_UNAVAILABLE,
                "egress_hard_cap",
                Some(wait),
            );
            return self.refuse(None, refusal);
        }
        let path = parts.uri.path();
        if let Some((serving, ask)) = titles::Ask::parse(path, parts.uri.query()) {
            let serving = self.enabled(serving);
            return self.own(&parts, ask, serving).await;
        }
        let (name, sub) = path
            .strip_prefix('/')
            .and_then(|rest| rest.find('/').map(|i| rest.split_at(i)))
            .unwrap_or_default();
        let upstream = self.enabled(name);
        let label = upstream.map(|up| &up.name);
        let counters = self.metrics.of(label);
        add(&counters.requests, 1);
        let Some(upstream) = upstream else {
            return self.refuse(None, refused(StatusCode::NOT_FOUND, "unknown_path", None));
        };
        if parts.method == Method::POST && upstream.login_path() == Some(sub) {
            // Clients keep their sign-in step; the relay's own token never leaves it.
            let body = r#"{"status":"success","data":{"token":"bowerbird-relay"}}"#;
            return json(StatusCode::OK, Bytes::from_static(body.as_bytes()));
        }
        if parts.method != Method::GET {
            return self.refuse(
                label,
                refused(StatusCode::METHOD_NOT_ALLOWED, "method", None),
            );
        }
        let Some(rule) = upstream.rule(sub) else {
            return self.refuse(label, refused(StatusCode::NOT_FOUND, "unknown_path", None));
        };
        let Some(query) = normalize(parts.uri.query(), rule) else {
            return self.refuse(label, refused(StatusCode::NOT_FOUND, "query", None));
        };
        let key = CacheKey::new(&upstream.name, sub, &query);
        if key.as_str().len() > MAX_KEY {
            return self.refuse(label, refused(StatusCode::URI_TOO_LONG, "too_long", None));
        }

        let outcome = self
            .flights
            .share(&key, || self.fill(&key, upstream, sub, &query))
            .await;
        self.deliver(&parts, label, outcome).await
    }

    /// The relay's own format: see `titles`.
    async fn own(
        &self,
        parts: &Parts,
        ask: Result<titles::Ask, Refused>,
        serving: Option<&Upstream>,
    ) -> Response<Body> {
        let label = serving.map(|up| &up.name);
        add(&self.metrics.of(label).requests, 1);
        let Some(upstream) = serving else {
            return self.refuse(None, refused(StatusCode::NOT_FOUND, "unknown_path", None));
        };
        if parts.method != Method::GET {
            return self.refuse(
                label,
                refused(StatusCode::METHOD_NOT_ALLOWED, "method", None),
            );
        }
        let ask = match ask {
            Ok(ask) => ask,
            Err(refusal) => return self.refuse(label, refusal),
        };
        let outcome = self.title(&ask, upstream).await;
        self.deliver(parts, label, outcome).await
    }

    async fn deliver(
        &self,
        parts: &Parts,
        label: Option<&UpstreamName>,
        outcome: Outcome,
    ) -> Response<Body> {
        let counters = self.metrics.of(label);
        match outcome {
            Outcome::Answer(answer) => {
                let field = match answer.how {
                    How::Hit => &counters.hits,
                    How::Miss => &counters.misses,
                };
                add(field, 1);
                let gzip = accepts_gzip(
                    parts
                        .headers
                        .get(ACCEPT_ENCODING)
                        .and_then(|v| v.to_str().ok()),
                );
                let (mut response, sent) = self.respond(answer, gzip).await;
                if sent > 0 {
                    let deadline = self.deps.clock.now() + self.request_timeout;
                    let Some(held) = self.unsent.take(sent, deadline) else {
                        let wait = Some(Duration::from_secs(1));
                        return self.refuse(
                            label,
                            refused(StatusCode::SERVICE_UNAVAILABLE, "unread_answers", wait),
                        );
                    };
                    response.extensions_mut().insert(Handover::new(held));
                }
                add(&counters.bytes_out, sent);
                self.egress.add(sent, self.deps.clock.now());
                response
            }
            Outcome::Refused(refusal) => self.refuse(label, refusal),
        }
    }

    fn enabled(&self, name: &str) -> Option<&Upstream> {
        UpstreamName::parse(name)
            .and_then(|name| self.upstreams.get(&name))
            .filter(|up| up.enabled)
    }

    /// An answer passed through, which is not stored: each miss at the edge is a call.
    async fn fill(&self, key: &CacheKey, upstream: &Upstream, sub: &str, query: &str) -> Outcome {
        let now = self.deps.clock.now();
        if let Some(outcome) = self.remembered(key, now) {
            return outcome;
        }
        if let Some((_, wait)) = self.cap() {
            let unavailable = StatusCode::SERVICE_UNAVAILABLE;
            return Outcome::Refused(refused(unavailable, "egress_soft_cap", Some(wait)));
        }
        let search = upstream.rule(sub).is_some_and(|rule| rule.search);
        if let Err(spent) = upstream.admit(search.then_some(Share::Search), now) {
            return Outcome::Refused(over_budget(spent));
        }
        let fetched = match self.ask(upstream, sub, query).await {
            Ok((fetched, _)) => fetched,
            Err(failed) => return self.fail(key, failed),
        };
        let ok = (200..300).contains(&fetched.status);
        let mut answer = Answer {
            how: How::Miss,
            status: fetched.status,
            content_type: fetched.content_type,
            gzip: fetched.content_encoding.is_some(),
            etag: fetched.etag,
            last_modified: fetched.last_modified,
            body: fetched.body,
            keep_until: ok.then(|| (now + PASSED_LIFETIME).as_secs()),
            tags: titles::passed_tag(upstream.name.as_str(), sub)
                .into_iter()
                .collect(),
        };
        if !ok && answer.body.len() <= MAX_ERROR_BODY {
            answer.how = How::Hit;
            self.remember(key, Outcome::Answer(answer.clone()), ERROR_LIFETIME);
            answer.how = How::Miss;
        }
        Outcome::Answer(answer)
    }

    /// One call to `upstream`, under a budget already taken: what it answered and the body
    /// unpacked. An answer that is damaged, too large or holds a key is refused.
    async fn ask(
        &self,
        upstream: &Upstream,
        path: &str,
        query: &str,
    ) -> Result<(Fetched, Bytes), Failed> {
        let now = self.deps.clock.now();
        let counters = self.metrics.of(Some(&upstream.name));
        let on_call = || add(&counters.upstream_calls, 1);
        let on_bytes = |bytes| self.egress.add(bytes, self.deps.clock.now());
        let refuse = |status, reason, remember, why: &str| {
            let name = &upstream.name;
            self.deps.log.line(&format!("upstream {name}: {why}"));
            Failed {
                refusal: refused(status, reason, None),
                remember,
            }
        };
        let fetched = upstream
            .fetch(path, query, now, &on_call, &on_bytes)
            .await
            .map_err(|e| {
                let (status, reason) = match e {
                    FetchError::Timeout => (StatusCode::GATEWAY_TIMEOUT, "upstream_timeout"),
                    FetchError::TooLarge(_) => (StatusCode::BAD_GATEWAY, "too_large"),
                    _ => (StatusCode::BAD_GATEWAY, "upstream_error"),
                };
                // Each would fail the same way again at once, at the cost of a call and bytes.
                let remember = match e {
                    FetchError::Timeout | FetchError::TooLarge(_) | FetchError::Unreachable(_) => {
                        self.failure_memory
                    }
                    _ => Duration::ZERO,
                };
                refuse(status, reason, remember, &e.to_string())
            })?;
        let plain = match fetched.content_encoding {
            Some(_) => gunzip(fetched.body.clone(), self.max_body).await,
            None => Ok(fetched.body.clone()),
        };
        let plain = plain.map_err(|e| {
            let reason = match e {
                Unpack::Damaged => "upstream_error",
                Unpack::TooLarge => "too_large",
            };
            let why = format!("a gzip answer was refused: {reason}");
            let remember = match e {
                Unpack::Damaged => Duration::ZERO,
                Unpack::TooLarge => self.failure_memory,
            };
            refuse(StatusCode::BAD_GATEWAY, reason, remember, &why)
        })?;
        if upstream.secrets().await.iter().any(|s| holds(&plain, s)) {
            let why = "an answer carried the key and was refused";
            return Err(refuse(
                StatusCode::BAD_GATEWAY,
                "key_in_answer",
                Duration::ZERO,
                why,
            ));
        }
        Ok((fetched, plain))
    }

    fn fail(&self, key: &CacheKey, failed: Failed) -> Outcome {
        let outcome = Outcome::Refused(failed.refusal);
        self.remember(key, outcome.clone(), failed.remember);
        outcome
    }

    fn remembered(&self, key: &CacheKey, now: Duration) -> Option<Outcome> {
        let failures = self.failures.lock().unwrap_or_else(|p| p.into_inner());
        failures
            .get(key)
            .filter(|(_, until)| now < *until)
            .map(|(outcome, _)| outcome.clone())
    }

    fn remember(&self, key: &CacheKey, outcome: Outcome, lifetime: Duration) {
        if lifetime.is_zero() {
            return;
        }
        let now = self.deps.clock.now();
        let mut failures = self.failures.lock().unwrap_or_else(|p| p.into_inner());
        // Random ids that all fail could otherwise grow it without bound.
        if failures.len() >= MAX_FAILURES {
            failures.retain(|_, (_, until)| now < *until);
        }
        if failures.len() < MAX_FAILURES {
            failures.insert(key.clone(), (outcome, now + lifetime));
        }
    }

    /// `None` too when the store does not answer: the upstream budgets still bound the calls.
    async fn read_row(&self, key: &CacheKey) -> Option<Row> {
        let now = self.deps.clock.now().as_secs();
        match self.store.read(key.as_str(), now).await {
            Ok(row) => row,
            Err(e) => {
                self.deps.log.line(&format!("cannot read a row: {e}"));
                None
            }
        }
    }

    /// Until when an answer made of `row` may be kept: `None` when the row could not be stored,
    /// since a change feed then finds nothing to purge.
    async fn write_row(&self, row: Row) -> Option<u64> {
        let until = row.head.expires_at;
        match self.store.write(row).await {
            Ok(()) => Some(until),
            Err(e) => {
                self.deps.log.line(&format!("cannot write a row: {e}"));
                None
            }
        }
    }

    /// The answer and the body bytes it sends. Gzip goes out as stored to a client that takes it.
    async fn respond(&self, answer: Answer, takes_gzip: bool) -> (Response<Body>, u64) {
        let now = self.deps.clock.now().as_secs();
        let body = if answer.gzip && !takes_gzip {
            // Checked when it was stored; a failure here means the row changed under us.
            match gunzip(answer.body, self.max_body).await {
                Ok(plain) => plain,
                Err(_) => {
                    let refusal = refused(StatusCode::BAD_GATEWAY, "too_large", None);
                    return (self.refuse(None, refusal), 0);
                }
            }
        } else {
            answer.body
        };
        let sent = u64::try_from(body.len()).unwrap_or(u64::MAX);
        let mut response = Response::new(Full::new(body));
        *response.status_mut() =
            StatusCode::from_u16(answer.status).unwrap_or(StatusCode::BAD_GATEWAY);
        let headers = response.headers_mut();
        if answer.gzip && takes_gzip {
            headers.insert(CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        }
        // No answer is particular to a client, so an edge may share it. It may not serve one
        // past its end, not even while the relay is down.
        let cache_control = match answer.keep_until {
            Some(until) if answer.status < 400 => format!(
                "public, max-age={}, must-revalidate",
                until.saturating_sub(now)
            ),
            _ => "no-store".to_owned(),
        };
        let tags = (!answer.tags.is_empty()).then(|| answer.tags.join(","));
        for (name, value) in [
            (CONTENT_TYPE, answer.content_type),
            (ETAG, answer.etag),
            (LAST_MODIFIED, answer.last_modified),
            (CACHE_CONTROL, Some(cache_control)),
            (CACHE_TAG, tags),
        ] {
            if let Some(value) = value.and_then(|v| HeaderValue::from_str(&v).ok()) {
                headers.insert(name, value);
            }
        }
        // An edge keys on the path alone: without the version, a client below `min_version`
        // would get the copy a newer one was sent instead of its 426.
        headers.insert(
            VARY,
            HeaderValue::from_static("accept-encoding, user-agent"),
        );
        (response, sent)
    }

    fn refuse(&self, upstream: Option<&UpstreamName>, refusal: Refused) -> Response<Body> {
        self.metrics.refuse(upstream, refusal.reason);
        let body = serde_json::json!({ "error": refusal.reason }).to_string();
        let mut response = json(refusal.status, Bytes::from(body));
        if let Some(value) = refusal
            .retry_after
            .and_then(|secs| HeaderValue::from_str(&secs.to_string()).ok())
        {
            response.headers_mut().insert(RETRY_AFTER, value);
        }
        response
    }

    async fn about_now(&self) -> Bytes {
        let feeds = self.store.positions().await.unwrap_or_else(|e| {
            self.deps.log.line(&format!("cannot read the feeds: {e}"));
            BTreeMap::new()
        });
        let enabled = self.upstreams.values().filter(|u| u.enabled);
        let counted = enabled.map(|u| (u.name.as_str(), self.metrics.of(Some(&u.name))));
        let live = about::Live::new(&self.about, self.started_at, feeds, counted);
        Bytes::from(serde_json::to_vec(&live).unwrap_or_default())
    }
}

fn over_budget((budget, wait): (Budget, Duration)) -> Refused {
    let reason = match budget {
        Budget::Search => "search_budget",
        Budget::All => "upstream_budget",
    };
    refused(StatusCode::SERVICE_UNAVAILABLE, reason, Some(wait))
}

fn refused(status: StatusCode, reason: &'static str, wait: Option<Duration>) -> Refused {
    Refused {
        status,
        reason,
        retry_after: wait.map(retry_after_secs),
    }
}

fn holds(body: &[u8], secret: &Plaintext) -> bool {
    let needle = secret.expose().as_bytes();
    !needle.is_empty() && body.windows(needle.len()).any(|w| w == needle)
}

/// The query as the cache key and the upstream see it, or `None` when the rule refuses it.
/// Each pair is decoded and encoded again and the pairs are sorted, so every spelling of one
/// question is one entry. A repeated name is refused: sorting would change which value wins.
fn normalize(query: Option<&str>, rule: &PathRule) -> Option<String> {
    let mut pairs = Vec::new();
    for pair in query
        .unwrap_or_default()
        .split('&')
        .filter(|p| !p.is_empty())
    {
        let (raw_name, raw_value) = pair.split_once('=').unwrap_or((pair, ""));
        let name = decode(raw_name);
        if name.eq_ignore_ascii_case(CLIENT_KEY_PARAM.as_bytes()) {
            continue;
        }
        let name = String::from_utf8(name).ok()?;
        if !rule.query.contains(&name) {
            return None;
        }
        let value = decode(raw_value);
        if let Some(allowed) = rule.values.get(&name) {
            let items = std::str::from_utf8(&value).ok()?;
            if !items.split(',').all(|item| listed(item, allowed)) {
                return None;
            }
        }
        pairs.push((name, value));
    }
    pairs.sort_unstable();
    if pairs.windows(2).any(|w| w[0].0 == w[1].0) {
        return None;
    }
    let encoded: Vec<String> = pairs
        .iter()
        .map(|(name, value)| format!("{}={}", encode(name.as_bytes()), encode(value)))
        .collect();
    Some(encoded.join("&"))
}

/// Listed as it is, or under an item ending in `*` with digits in its place.
fn listed(item: &str, allowed: &[String]) -> bool {
    allowed.iter().any(|a| match a.strip_suffix('*') {
        Some(stem) => item
            .strip_prefix(stem)
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())),
        None => a == item,
    })
}

fn decode(raw: &str) -> Vec<u8> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            (b'+', _) => {
                out.push(b' ');
                i += 1;
            }
            (byte, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    out
}

/// Every byte but the unreserved ones as `%XX`.
fn encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &byte in bytes {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn about(config: &Startup, upstreams: &HashMap<UpstreamName, Upstream>) -> serde_json::Value {
    let document = about::Document::new(config, upstreams.values());
    // Strings and numbers only: it cannot fail to serialize.
    serde_json::to_value(&document).unwrap_or_default()
}

pub fn text(status: StatusCode, body: &'static str) -> Response<Body> {
    let mut response = Response::new(Full::new(Bytes::from_static(body.as_bytes())));
    *response.status_mut() = status;
    response.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    no_store_errors(response)
}

fn json(status: StatusCode, body: Bytes) -> Response<Body> {
    let mut response = Response::new(Full::new(body));
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    no_store_errors(response)
}

/// A refusal or error must not outlive its cause in a cache in front.
fn no_store_errors(mut response: Response<Body>) -> Response<Body> {
    if !response.status().is_success() {
        response
            .headers_mut()
            .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(query: &[&str], values: &[(&str, &[&str])]) -> PathRule {
        PathRule {
            prefix: "/".to_owned(),
            query: query.iter().map(|q| (*q).to_owned()).collect(),
            values: values
                .iter()
                .map(|(n, v)| ((*n).to_owned(), v.iter().map(|x| (*x).to_owned()).collect()))
                .collect(),
            search: false,
        }
    }

    #[test]
    fn a_query_loses_its_key_and_is_sorted() {
        let rule = rule(&["query", "page"], &[]);
        assert_eq!(
            normalize(Some("query=b&api_key=secret&page=1&API%5Fkey=x"), &rule).as_deref(),
            Some("page=1&query=b"),
            "both spellings of the key go"
        );
        assert_eq!(normalize(None, &rule).as_deref(), Some(""), "no query");
        assert_eq!(normalize(Some("region=x"), &rule), None, "an unlisted name");
    }

    #[test]
    fn one_meaning_is_one_query() {
        let rule = rule(
            &["query", "append_to_response"],
            &[("append_to_response", &["keywords", "season/*"])],
        );
        let key = |q| normalize(Some(q), &rule);
        let spellings = [
            (
                "append_to_response=keywords,season/1",
                "append_to_response=keywords%2Cseason%2F1",
            ),
            ("query=a b", "query=a+b"),
            ("query=a+b", "query=a%20b"),
            ("query=x", "%71uery=x"),
            ("query", "query="),
        ];
        for (a, b) in spellings {
            assert_eq!(key(a), key(b), "{a} and {b}");
        }
        assert_eq!(key("query=a&query=b"), None, "a name twice");
        assert_eq!(key("query=%FF").as_deref(), Some("query=%FF"), "bytes kept");
    }

    #[test]
    fn listed_values_hold_for_each_comma_item() {
        let rule = rule(
            &["append_to_response"],
            &[("append_to_response", &["keywords", "season/*"])],
        );
        let ok = |q| normalize(Some(q), &rule).is_some();
        assert!(
            ok("append_to_response=keywords,season/0,season/19"),
            "listed"
        );
        assert!(ok("append_to_response=keywords%2Cseason%2F3"), "encoded");
        assert!(
            !ok("append_to_response=keywords,credits"),
            "one item unlisted"
        );
        assert!(!ok("append_to_response=season/x"), "not digits");
        assert!(!ok("append_to_response=season/"), "no digits");
    }

    fn landed() -> Outcome {
        Outcome::Refused(refused(StatusCode::NOT_FOUND, "landed", None))
    }

    #[tokio::test]
    async fn a_flight_its_last_caller_leaves_is_forgotten() {
        let flights = Flights::default();
        let key = CacheKey::own("/film/tmdb/1".to_owned());
        let mut first = Box::pin(flights.share(&key, std::future::pending));
        let mut second = Box::pin(flights.share(&key, || async { landed() }));
        assert!(
            pending_after_a_poll(first.as_mut()).await,
            "the first fills"
        );
        assert!(
            pending_after_a_poll(second.as_mut()).await,
            "the second waits"
        );
        drop(first);
        assert_eq!(flights.lock().len(), 1, "the second still waits on it");
        second.await;
        assert!(flights.lock().is_empty(), "it landed");

        let mut only = Box::pin(flights.share(&key, std::future::pending));
        assert!(pending_after_a_poll(only.as_mut()).await);
        drop(only);
        assert!(flights.lock().is_empty(), "its only caller left");
    }

    /// Polls once; whether it is still pending.
    async fn pending_after_a_poll<F: Future>(mut future: std::pin::Pin<&mut F>) -> bool {
        std::future::poll_fn(|cx| std::task::Poll::Ready(future.as_mut().poll(cx).is_pending()))
            .await
    }
}
