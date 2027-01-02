use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::cache::{CacheError, Caches, FileCache};
use bowerbird_core::plugin::{MetadataSourceName, is_past_the_cache};
use bowerbird_core::{ErrorKind, OperationError, duration_words};
use reqwest::header::{CONTENT_TYPE, RETRY_AFTER};
use reqwest::{Method, RequestBuilder, StatusCode, Url};
use serde::de::DeserializeOwned;

use crate::http_client::authority;
use crate::rate_limiter::retry_after;
use crate::relay::{RELAY_RATE_LIMIT, RelayCall, RelayConfig, TOO_OLD_HINT};
use crate::{
    HttpClient, HttpError, MAX_BODY_BYTES, RateLimit, RateLimitKey, RelayAddress, read_body,
};

/// How Bowerbird signs its own request to a Metadata source. Never part of the File
/// cache key.
pub enum SourceKey<'a> {
    /// A query parameter, e.g. TMDB's `api_key`.
    Query(&'static str, &'a str),
    Bearer(&'a str),
}

/// A Metadata source's calls: its File cache, its Rate limit, its count of requests, and
/// failures in its own name. The source keeps its paths, its key and its parsing.
pub struct MetadataClient {
    name: MetadataSourceName,
    http: HttpClient,
    cache: FileCache,
    url: String,
    key: RateLimitKey,
    sent: AtomicU64,
    via: Via,
}

enum Via {
    Direct,
    /// A relay, which holds the upstream keys.
    Relay(Arc<RelayAddress>),
}

/// The relay's config document.
const DOCUMENT: &str = "/about";

const FEEDBACK: &str = "/feedback";

/// Why a call came back without an answer.
enum Failed {
    /// No whole answer within the timeout.
    TimedOut {
        error: HttpError,
        begun: bool,
    },
    Error(OperationError),
}

impl MetadataClient {
    pub fn new(
        name: MetadataSourceName,
        http: HttpClient,
        caches: &Caches,
        url: &str,
        cache_hours: u64,
        rate_limit: RateLimit,
    ) -> Result<Self, CacheError> {
        let key = RateLimitKey::Metadata(name);
        http.set_rate_limit(&key, Some(rate_limit));
        let ttl = Duration::from_secs(cache_hours.saturating_mul(3600));
        Ok(Self {
            name,
            cache: caches.file_cache(name.as_str(), ttl)?,
            http,
            url: url.trim_end_matches('/').to_owned(),
            key,
            sent: AtomicU64::new(0),
            via: Via::Direct,
        })
    }

    /// Calls to the relay at `address`. Each address has its own Rate limit, so a pause at one
    /// leaves the next free. Every relayed client shares the one `cache`.
    pub fn relayed(cache: FileCache, address: Arc<RelayAddress>) -> Self {
        let key = RateLimitKey::Relay(address.address().to_owned());
        let http = address.pooled.clone();
        // The address's other clients may have set its served pace already.
        if http.rate_limit_keys().iter().all(|known| *known != key) {
            http.set_rate_limit(&key, Some(RELAY_RATE_LIMIT));
        }
        Self {
            name: MetadataSourceName::Relay,
            http,
            cache,
            url: address.address().to_owned(),
            key,
            sent: AtomicU64::new(0),
            via: Via::Relay(address),
        }
    }

    /// Requests that went past the cache since start, refused ones included.
    pub fn requests_sent(&self) -> u64 {
        self.sent.load(Ordering::Relaxed)
    }

    /// Sets its Rate limit, which a relay address's clients share.
    pub fn pace(&self, limit: RateLimit) {
        self.http.set_rate_limit(&self.key, Some(limit));
    }

    /// The relay's config document, kept in the File cache. Asked outside the Rate limit:
    /// the relay serves it to every client, and a spent day must not hide a new one.
    pub async fn relay_document(&self) -> Result<RelayConfig, OperationError> {
        let url = self.url(DOCUMENT, &[])?;
        self.sent.fetch_add(1, Ordering::Relaxed);
        let mut request = self.http.request(Method::GET, url.as_str());
        if let Via::Relay(address) = &self.via {
            request = address.marked(request);
        }
        let fetched = match self.http.send(request).await {
            Ok(response) if response.status().is_success() => {
                read_body(response, MAX_BODY_BYTES).await
            }
            Ok(response) => Err(HttpError::answered(&response)),
            Err(error) => Err(error),
        };
        let body = fetched.map_err(|error| self.failed(error, DOCUMENT))?;
        let document = serde_json::from_slice(&body).map_err(|e| self.unreadable(e))?;
        if let Err(error) = self.cache.put(url.as_str(), body).await {
            tracing::warn!(%error, "file cache write failed");
        }
        Ok(document)
    }

    /// The config document [`Self::relay_document`] last kept, while the File cache holds it.
    pub async fn kept_document(&self) -> Option<RelayConfig> {
        let url = self.url(DOCUMENT, &[]).ok()?;
        let body = self.cache.get(url.as_str()).await?;
        serde_json::from_slice(&body).ok()
    }

    /// A GET of JSON, as [`Self::get_read`].
    pub async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        params: &[(&str, String)],
        source_key: Option<SourceKey<'_>>,
    ) -> Result<T, OperationError> {
        let read = |body: &[u8]| serde_json::from_slice(body);
        self.get_read(path, params, source_key, read).await
    }

    /// A GET whose answer `read` turns into `T`. The answer is kept in the File cache only
    /// once it reads: one that does not is an upstream error, asked again next time. Inside
    /// [`bowerbird_core::plugin::past_the_cache`] the cache answers nothing.
    pub async fn get_read<T, E: std::fmt::Display>(
        &self,
        path: &str,
        params: &[(&str, String)],
        source_key: Option<SourceKey<'_>>,
        read: impl Fn(&[u8]) -> Result<T, E>,
    ) -> Result<T, OperationError> {
        let url = self.url(path, params)?;
        let cache_key = url.to_string();
        let cached = self.cached(&cache_key).await;
        if let Some(answer) = cached.and_then(|body| read(&body).ok()) {
            self.count_cached();
            return Ok(answer);
        }
        let body = self.fetch(path, params, url, source_key).await?;
        let answer = read(&body).map_err(|error| self.unreadable(error))?;
        if let Via::Relay(address) = &self.via {
            address.answered_itself();
        }
        self.keep(&cache_key, body).await;
        Ok(answer)
    }

    pub fn unreadable(&self, error: impl std::fmt::Display) -> OperationError {
        OperationError::new(
            ErrorKind::Unavailable,
            format!(
                "{} sent an answer we cannot read: {error}",
                self.name.label()
            ),
        )
    }

    /// A POST of `json` answering JSON, never cached: a sign-in. Paced and counted as a GET.
    pub async fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        json: &serde_json::Value,
    ) -> Result<T, OperationError> {
        self.may_ask(path, &[])?;
        let url = self.url(path, &[])?;
        let request = |http: &HttpClient| http.request(Method::POST, url.as_str()).json(json);
        let body = self.send(path, request).await?;
        serde_json::from_slice(&body).map_err(|error| self.unreadable(error))
    }

    /// Posts an agent's `report`, as JSON, to the relay. Outside the Rate limit, and asked even while
    /// lookups are not: a person agreed to this one call.
    pub async fn send_feedback(&self, report: String) -> Result<(), FeedbackError> {
        let Via::Relay(address) = &self.via else {
            let error = OperationError::new(ErrorKind::Internal, "feedback goes to a relay");
            return Err(FeedbackError::NotSent(error));
        };
        let url = self.url(FEEDBACK, &[]).map_err(FeedbackError::NotSent)?;
        let request = address.marked(address.http().request(Method::POST, url.as_str()));
        let request = request
            .header(CONTENT_TYPE, "application/json")
            .body(report);
        let response = match self.http.send(request).await {
            Ok(response) => response,
            Err(HttpError::Request { error, .. }) if error.is_connect() => {
                // True of a first try and of one whose earlier try may be stored.
                let error = "the relay cannot be reached, so this try sent nothing; send the same \
                             report again in a few minutes, word for word: it is stored once";
                return Err(FeedbackError::NotSent(OperationError::new(
                    ErrorKind::Unavailable,
                    error,
                )));
            }
            Err(error) => {
                tracing::warn!(%error, "the relay did not answer a report");
                return Err(FeedbackError::Unanswered(unanswered(None)));
            }
        };
        let status = response.status();
        if status.is_success() {
            return Ok(());
        }
        let wait = (response.headers().get(RETRY_AFTER))
            .and_then(|value| value.to_str().ok())
            .and_then(retry_after);
        if status.is_server_error() {
            return Err(FeedbackError::Unanswered(unanswered(wait)));
        }
        let reason = match relay_answer(response).await {
            RelayAnswer::Refusal(refusal) => refusal.error,
            RelayAnswer::Other | RelayAnswer::Edge => String::new(),
        };
        let error = feedback_refused(address.host(), status, &reason, wait);
        Err(FeedbackError::Refused(error))
    }

    fn url(&self, path: &str, params: &[(&str, String)]) -> Result<Url, OperationError> {
        let mut url = Url::parse(&format!("{}{path}", self.url)).map_err(|error| {
            OperationError::new(
                ErrorKind::Internal,
                format!("{} URL: {error}", self.name.label()),
            )
            .with_hint(format!("check {}.url", self.name.as_str()))
        })?;
        let mut params = params.to_vec();
        // The relay's edge caches by the literal URL.
        if let Via::Relay(..) = self.via {
            params.sort();
        }
        if !params.is_empty() {
            url.query_pairs_mut().extend_pairs(params);
        }
        Ok(url)
    }

    /// Refuses, with no call, what the relay refuses whatever is asked: this Bowerbird as
    /// too old, a path or query it does not serve, any call after an edge page, or the kind
    /// of call it is busy with.
    fn may_ask(&self, path: &str, params: &[(&str, String)]) -> Result<(), OperationError> {
        let Via::Relay(address) = &self.via else {
            return Ok(());
        };
        if address.too_old() {
            return Err(too_old(address.host()));
        }
        if let Some(wait) = address.behind_an_edge() {
            return Err(edge_page(address.host(), wait));
        }
        let call = RelayCall::of(path);
        if let Some(wait) = address.busy(call) {
            return Err(busy(address.host(), call, wait));
        }
        if !address.serves(path, params) {
            return Err(relay_refused(address.host(), None, "unknown_path", path));
        }
        Ok(())
    }

    async fn cached(&self, cache_key: &str) -> Option<Vec<u8>> {
        if is_past_the_cache() {
            return None;
        }
        self.cache.get(cache_key).await
    }

    fn count_cached(&self) {
        metrics::counter!("bowerbird_metadata_requests_total", "source" => self.name.as_str(), "answer" => "cache")
            .increment(1);
    }

    /// A failed write is logged: the answer still counts.
    async fn keep(&self, cache_key: &str, body: Vec<u8>) {
        if let Err(error) = self.cache.put(cache_key, body).await {
            tracing::warn!(%error, "file cache write failed");
        }
    }

    /// A success body from the network.
    async fn fetch(
        &self,
        path: &str,
        params: &[(&str, String)],
        mut url: Url,
        source_key: Option<SourceKey<'_>>,
    ) -> Result<Vec<u8>, OperationError> {
        self.may_ask(path, params)?;
        // No key of Bowerbird's ever reaches a relay.
        let source_key = match self.via {
            Via::Direct => source_key,
            Via::Relay(..) => None,
        };
        let bearer = match source_key {
            None => None,
            Some(SourceKey::Query(name, value)) => {
                url.query_pairs_mut().append_pair(name, value);
                None
            }
            Some(SourceKey::Bearer(token)) => Some(token),
        };
        let request = |http: &HttpClient| {
            let request = http.request(Method::GET, url.as_str());
            match bearer {
                Some(token) => request.bearer_auth(token),
                None => request,
            }
        };
        self.send(path, request).await
    }

    /// The body of a success answer. After a timeout each answer from that relay address comes on
    /// a connection of its own: some networks freeze a connection to the relay's edge once it has
    /// carried about 16 KB. An answer that had begun is asked for once more; a relay that began
    /// none is slow or down, and a second try would only double the wait.
    async fn send(
        &self,
        path: &str,
        request: impl Fn(&HttpClient) -> RequestBuilder,
    ) -> Result<Vec<u8>, OperationError> {
        let sent = match &self.via {
            Via::Direct => self.send_on(path, request(&self.http)).await,
            Via::Relay(address) => match self
                .send_on(path, address.marked(request(address.http())))
                .await
            {
                Err(Failed::TimedOut { error, begun }) => {
                    tracing::warn!(%error, begun, address = address.address(), "a relay answer timed out");
                    address.timed_out();
                    if !begun {
                        return Err(self.failed(error, path));
                    }
                    let request = address.marked(request(&address.one_use));
                    self.send_on(path, request).await
                }
                sent => sent,
            },
        };
        sent.map_err(|failed| match failed {
            Failed::TimedOut { error, .. } => self.failed(error, path),
            Failed::Error(error) => error,
        })
    }

    async fn send_on(&self, path: &str, request: RequestBuilder) -> Result<Vec<u8>, Failed> {
        let source = self.name.as_str();
        self.sent.fetch_add(1, Ordering::Relaxed);
        let sent = self.http.send_limited(&self.key, request).await;
        // The Rate limit refuses without sending while the source is paused or spent.
        let answer = match &sent {
            Err(HttpError::RateLimited(_) | HttpError::Failed(_)) => "refused",
            _ => "network",
        };
        metrics::counter!("bowerbird_metadata_requests_total", "source" => source, "answer" => answer)
            .increment(1);
        // A 429 too: the source's pace, not the Title.
        let held_back = matches!(&sent, Err(HttpError::RateLimited(_)));
        let response = sent.map_err(|error| match self.failure(error, path, false) {
            Failed::Error(error) if held_back => Failed::Error(error.held_back()),
            failed => failed,
        })?;
        let status = response.status();
        if !status.is_success() {
            let error = HttpError::answered(&response);
            if let Via::Relay(address) = &self.via {
                if status == StatusCode::UPGRADE_REQUIRED {
                    address.refused_as_too_old();
                    return Err(Failed::Error(too_old(address.host())));
                }
                let failed = self.relay_failed(address, path, response, error).await;
                return Err(Failed::Error(failed));
            }
            return Err(Failed::Error(self.failed(error, path)));
        }
        read_body(response, MAX_BODY_BYTES)
            .await
            .map_err(|error| self.failure(error, path, true))
    }

    /// A relay address's answer that is neither a success nor a 426. A page from in front of the
    /// relay holds the address; a 503 with Retry-After pauses that kind of call, since the
    /// relay budgets searches apart; any other 5xx pauses the address.
    async fn relay_failed(
        &self,
        address: &RelayAddress,
        path: &str,
        response: reqwest::Response,
        error: HttpError,
    ) -> OperationError {
        let status = response.status();
        let host = authority(response.url());
        let wait = (response.headers().get(RETRY_AFTER))
            .and_then(|value| value.to_str().ok())
            .and_then(retry_after);
        let answer = relay_answer(response).await;
        if matches!(answer, RelayAnswer::Edge)
            && (matches!(status, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND)
                || status.is_server_error())
        {
            tracing::warn!(address = address.address(), %status, "an edge page came from a relay address");
            return edge_page(&host, address.answered_as_an_edge());
        }
        if matches!(answer, RelayAnswer::Refusal(_)) {
            address.answered_itself();
        }
        match wait {
            Some(Duration::ZERO) => {}
            Some(wait) if status == StatusCode::SERVICE_UNAVAILABLE => {
                let call = RelayCall::of(path);
                return busy(&host, call, address.busy_for(call, wait));
            }
            wait if status.is_server_error() => {
                let paused = self.http.pause(&self.key, wait).await;
                return self.failed(HttpError::Failed(paused), path);
            }
            _ => {}
        }
        match answer {
            // An id the relay does not know: the Title's absence.
            RelayAnswer::Refusal(refusal)
                if status == StatusCode::NOT_FOUND && refusal.error == "not_found" =>
            {
                self.failed(error, path)
            }
            RelayAnswer::Refusal(refusal) => {
                relay_refused(&host, Some(status), &refusal.error, path)
            }
            RelayAnswer::Other | RelayAnswer::Edge => self.failed(error, path),
        }
    }

    fn failure(&self, error: HttpError, path: &str, begun: bool) -> Failed {
        match &error {
            HttpError::Request { error: sent, .. } if sent.is_timeout() && !sent.is_connect() => {
                Failed::TimedOut { error, begun }
            }
            _ => Failed::Error(self.failed(error, path)),
        }
    }

    fn failed(&self, error: HttpError, path: &str) -> OperationError {
        let label = self.name.label();
        match &error {
            HttpError::Status { status, .. } if *status == StatusCode::NOT_FOUND => {
                OperationError::new(
                    ErrorKind::NotFound,
                    format!("{label} has nothing at {path}"),
                )
            }
            HttpError::Status { status, .. } if crate::refuses_the_key(*status) => {
                OperationError::new(
                    ErrorKind::Forbidden,
                    format!("{label} refused Bowerbird ({status})"),
                )
                .with_hint(match self.name {
                    MetadataSourceName::Tmdb => "check tmdb.api_key",
                    MetadataSourceName::Tvdb => "check tvdb.api_key and tvdb.pin",
                    MetadataSourceName::Relay => "check metadata.relay_url",
                })
            }
            _ => error.into(),
        }
    }
}

/// A refusal the relay makes itself: this one field alone.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RelayRefusal {
    error: String,
}

/// Far more than any error body of the relay's.
const ERROR_BYTES: usize = 64 * 1024;

/// Whose a relay address's error answer is.
enum RelayAnswer {
    Refusal(RelayRefusal),
    /// Other JSON, or a body that could not be read.
    Other,
    /// Neither: an HTML page or no body, from an edge in front of the relay. Never shown.
    Edge,
}

async fn relay_answer(response: reqwest::Response) -> RelayAnswer {
    let Ok(body) = read_body(response, ERROR_BYTES).await else {
        return RelayAnswer::Other;
    };
    if let Ok(refusal) = serde_json::from_slice(&body) {
        return RelayAnswer::Refusal(refusal);
    }
    match serde_json::from_slice::<serde::de::IgnoredAny>(&body) {
        Ok(_) => RelayAnswer::Other,
        Err(_) => RelayAnswer::Edge,
    }
}

/// A page from in front of the relay: the address is held for `wait`. The page is not shown.
fn edge_page(host: &str, wait: Duration) -> OperationError {
    let mut edge = OperationError::new(
        ErrorKind::Forbidden,
        format!(
            "{host} answered with a page that is not the relay's; it is left alone for another {}",
            duration_words(wait.max(Duration::from_secs(1)))
        ),
    )
    .with_hint(RELAY_HINT)
    .held_back();
    edge.retry_after = Some(wait);
    edge
}

/// The relay's 503 with Retry-After, for `call`s alone.
fn busy(host: &str, call: RelayCall, wait: Duration) -> OperationError {
    let mut busy = OperationError::new(
        ErrorKind::Unavailable,
        format!(
            "{host} asked Bowerbird to wait; its {} are left alone for another {}",
            call.plural(),
            duration_words(wait.max(Duration::from_secs(1)))
        ),
    )
    .held_back();
    busy.retry_after = Some(wait);
    busy
}

const RELAY_HINT: &str = "check metadata.relay_url";

/// The relay's 426 `client_too_old`, or a served `min_version` above this Bowerbird.
fn too_old(host: &str) -> OperationError {
    OperationError::new(
        ErrorKind::Forbidden,
        format!("{host} serves only a newer Bowerbird"),
    )
    .with_hint(TOO_OLD_HINT)
    .held_back()
}

/// The relay turned the call down without asking its source, or would by its document
/// (no `status`): never a Title's absence, so the own key is asked. Its
/// 429 and 5xx pause, or hold the address, instead: they get here only with a zero Retry-After.
fn relay_refused(
    host: &str,
    status: Option<StatusCode>,
    reason: &str,
    path: &str,
) -> OperationError {
    let message = match (reason, status) {
        ("unknown_path", _) => format!("{host} does not serve {path}"),
        ("query", _) => format!("{host} does not take Bowerbird's query for {path}"),
        (_, Some(status)) => format!("{host} refused {path}: {} {reason}", status.as_str()),
        (_, None) => format!("{host} refused {path}: {reason}"),
    };
    let refused = OperationError::new(ErrorKind::Forbidden, message).with_hint(RELAY_HINT);
    match status {
        Some(_) => refused,
        None => refused.held_back(),
    }
}

/// Why a report is not known to be stored, for the agent that sent it.
#[derive(Debug)]
pub enum FeedbackError {
    /// It never reached the relay.
    NotSent(OperationError),
    /// The relay turned it down: it is not stored.
    Refused(OperationError),
    /// It went out, and no answer says whether it is stored.
    Unanswered(OperationError),
}

fn unanswered(wait: Option<Duration>) -> OperationError {
    let when = wait.map_or_else(String::new, |wait| format!(" in {}", duration_words(wait)));
    let mut error = OperationError::new(
        ErrorKind::Unavailable,
        format!(
            "the relay did not say whether it stored the report; send the same report again{when}, \
             word for word: it is stored once"
        ),
    );
    error.retry_after = wait;
    error
}

fn feedback_refused(
    host: &str,
    status: StatusCode,
    reason: &str,
    wait: Option<Duration>,
) -> OperationError {
    let again = wait.map_or_else(
        || "try again in a few minutes".to_owned(),
        |wait| format!("try again in {}", duration_words(wait)),
    );
    let message = match (status, reason) {
        (StatusCode::UPGRADE_REQUIRED, _) => return too_old(host),
        // A relay with no Worker in front of it takes no reports.
        (StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED, _) => {
            "the relay does not take feedback yet; try again another day".to_owned()
        }
        (_, "install_limit") => format!(
            "this Bowerbird has sent all the reports the relay takes from it in a day; {again}"
        ),
        (_, "daily_limit") => format!("the relay takes no more reports today; {again}"),
        (StatusCode::TOO_MANY_REQUESTS, _) => {
            format!("the relay cannot take the report now; {again}")
        }
        _ => {
            let error = format!("the relay refused the report: {} {reason}", status.as_str());
            return OperationError::new(ErrorKind::Forbidden, error.trim_end());
        }
    };
    let mut error = OperationError::new(ErrorKind::Unavailable, message);
    error.retry_after = wait;
    error
}

#[cfg(test)]
#[allow(
    clippy::disallowed_methods,
    reason = "tests set up and remove their own files"
)]
mod tests {
    use std::sync::atomic::{AtomicI64, AtomicUsize};
    use std::sync::{Arc, Mutex};

    use axum::Router;
    use axum::routing::get;
    use serde_json::json;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::sync::Notify;

    use crate::{INSTALL_HEADER, VERSION_HEADER};

    use super::*;

    #[tokio::test]
    async fn a_get_hits_the_network_once_across_calls_and_restarts() {
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&hits);
        let app = Router::new().route(
            "/thing",
            get(move || {
                counter.fetch_add(1, Ordering::SeqCst);
                async { "\"body\"" }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });

        let dir = std::env::temp_dir().join(format!("bowerbird-http-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let client = || {
            let http = HttpClient::new().unwrap();
            let caches = Caches::new(dir.clone());
            MetadataClient::new(
                MetadataSourceName::Tmdb,
                http,
                &caches,
                &url,
                1,
                RateLimit::INDEXER,
            )
            .unwrap()
        };
        let first = client();
        for _ in 0..2 {
            let body: String = first.get("/thing", &[], None).await.unwrap();
            assert_eq!(body, "body");
        }
        assert_eq!(first.requests_sent(), 1, "the second came from the cache");

        // A restart: new client, new caches, same directory.
        let again = client();
        let body: String = again.get("/thing", &[], None).await.unwrap();
        assert_eq!(body, "body");
        assert_eq!(again.requests_sent(), 0);

        assert_eq!(hits.load(Ordering::SeqCst), 1, "one network hit in total");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Past the cache, a get asks the service and caches what it answers.
    #[tokio::test]
    async fn a_get_past_the_cache_asks_again_and_caches_the_answer() {
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&hits);
        let app = Router::new().route(
            "/thing",
            get(move || {
                let hit = counter.fetch_add(1, Ordering::SeqCst);
                async move { format!("\"answer {hit}\"") }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        let dir = std::env::temp_dir().join(format!("bowerbird-past-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let client = MetadataClient::new(
            MetadataSourceName::Tvdb,
            HttpClient::new().unwrap(),
            &Caches::new(dir.clone()),
            &url,
            1,
            RateLimit::INDEXER,
        )
        .unwrap();

        let first: String = client.get("/thing", &[], None).await.unwrap();
        let past = bowerbird_core::plugin::past_the_cache(client.get("/thing", &[], None));
        let fresh: String = past.await.unwrap();
        let cached: String = client.get("/thing", &[], None).await.unwrap();
        assert_eq!((first.as_str(), fresh.as_str()), ("answer 0", "answer 1"));
        assert_eq!(cached, "answer 1");
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An answer that does not read is not kept: the next get asks again.
    #[tokio::test]
    async fn a_get_keeps_only_an_answer_that_reads() {
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&hits);
        let app = Router::new().route(
            "/thing",
            get(move || {
                let hit = counter.fetch_add(1, Ordering::SeqCst);
                async move { if hit == 0 { "\"cut" } else { "\"whole\"" } }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        let dir = std::env::temp_dir().join(format!("bowerbird-reads-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let client = MetadataClient::new(
            MetadataSourceName::Tmdb,
            HttpClient::new().unwrap(),
            &Caches::new(dir.clone()),
            &url,
            1,
            RateLimit::INDEXER,
        )
        .unwrap();

        let cut = client.get::<String>("/thing", &[], None).await;
        assert_eq!(cut.unwrap_err().kind, ErrorKind::Unavailable);
        let cache_key = client.url("/thing", &[]).unwrap().to_string();
        assert_eq!(client.cached(&cache_key).await, None);
        for _ in 0..2 {
            let whole: String = client.get("/thing", &[], None).await.unwrap();
            assert_eq!(whole, "whole");
        }
        assert_eq!(hits.load(Ordering::SeqCst), 2, "the whole one is kept");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The worker retries a Title when the pause ends, so the error says when.
    #[tokio::test]
    async fn a_429_and_the_refusals_after_it_say_how_long_to_wait() {
        let app = Router::new().route(
            "/busy",
            get(|| async {
                (
                    axum::http::StatusCode::TOO_MANY_REQUESTS,
                    [(axum::http::header::RETRY_AFTER, "60")],
                )
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        let dir = std::env::temp_dir().join(format!("bowerbird-http-busy-{}", std::process::id()));
        let caches = Caches::new(dir.clone());
        let http = HttpClient::new().unwrap();
        let client = MetadataClient::new(
            MetadataSourceName::Tvdb,
            http,
            &caches,
            &url,
            1,
            RateLimit::INDEXER,
        )
        .unwrap();

        let answered = client.get::<String>("/busy", &[], None).await.unwrap_err();
        assert_eq!(answered.kind, ErrorKind::Unavailable);
        assert_eq!(answered.retry_after, Some(Duration::from_secs(60)));
        let refused = client.get::<String>("/busy", &[], None).await.unwrap_err();
        let wait = refused.retry_after.unwrap();
        assert!(
            wait > Duration::from_secs(58) && wait <= Duration::from_secs(60),
            "{wait:?}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A stand-in edge that goes silent at one request.
    struct Edge {
        url: String,
        /// The connection each request came on, by the order they were opened. One that carried no
        /// request is not here: the client can open one it then does not need.
        requests: Arc<Mutex<Vec<usize>>>,
        silent: Arc<Notify>,
    }

    /// Silent at the `nth` request, from 1: before any answer, or part way in once it `begins` one.
    async fn edge_silent_at(nth: usize, begins: bool) -> Edge {
        // More than the sockets between them can hold, so once it is written the client has read
        // some of the answer.
        const PART: usize = 12_000_000;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let edge = Edge {
            url: format!("http://{}", listener.local_addr().unwrap()),
            requests: Arc::default(),
            silent: Arc::default(),
        };
        let (requests, silent) = (Arc::clone(&edge.requests), Arc::clone(&edge.silent));
        let head = |length: usize| format!("HTTP/1.1 200 OK\r\ncontent-length: {length}\r\n\r\n");
        let answer = format!("{}\"{}\"", head(102), "x".repeat(100));
        let part = format!("{}{}", head(PART + 1), " ".repeat(PART));
        tokio::spawn(async move {
            let mut connection = 0;
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                connection += 1;
                let (requests, silent) = (Arc::clone(&requests), Arc::clone(&silent));
                let (answer, part) = (answer.clone(), part.clone());
                tokio::spawn(async move {
                    let (mut read, mut buffer) = (Vec::new(), [0; 1024]);
                    while let Ok(n @ 1..) = socket.read(&mut buffer).await {
                        read.extend_from_slice(&buffer[..n]);
                        if !read.ends_with(b"\r\n\r\n") {
                            continue;
                        }
                        read.clear();
                        let asked = {
                            let mut requests = requests.lock().unwrap();
                            requests.push(connection);
                            requests.len()
                        };
                        if asked != nth {
                            socket.write_all(answer.as_bytes()).await.unwrap();
                            continue;
                        }
                        if begins {
                            socket.write_all(part.as_bytes()).await.unwrap();
                        }
                        silent.notify_one();
                        std::future::pending::<()>().await;
                    }
                });
            }
        });
        edge
    }

    /// What `asked` gives when its time is up as soon as the edge is silent.
    async fn timing_out<T>(edge: &Edge, asked: impl Future<Output = T>) -> T {
        let time_is_up = async {
            edge.silent.notified().await;
            tokio::time::pause();
            tokio::time::advance(crate::DEFAULT_REQUEST_TIMEOUT).await;
            tokio::time::resume();
        };
        tokio::join!(asked, time_is_up).0
    }

    #[tokio::test]
    async fn a_silent_relay_answer_is_asked_again_and_each_answer_after_gets_a_new_connection() {
        let dir = tempfile_dir("bowerbird-relay-silent");
        let caches = Caches::new(dir.clone());
        let cache = caches.file_cache("relay", Duration::from_secs(60)).unwrap();
        let edge = edge_silent_at(2, true).await;
        let clock: crate::Clock = Arc::new(|| 0);
        let http = HttpClient::new().unwrap();
        let address = RelayAddress::new(&edge.url, &http, clock, install()).unwrap();
        let client = MetadataClient::relayed(cache, Arc::new(address));

        for id in 1..=4 {
            let path = format!("/movie/{id}");
            let asked = client.get::<String>(&path, &[], None);
            let answer = match id {
                2 => timing_out(&edge, asked).await,
                _ => asked.await,
            };
            let answer = answer.unwrap_or_else(|error| panic!("answer {id}: {error}"));
            assert_eq!(answer.len(), 100, "answer {id}");
        }
        let requests = edge.requests.lock().unwrap().clone();
        assert_eq!(requests.len(), 5, "the silent answer was asked twice");
        for (after, connection) in requests.iter().enumerate().skip(2) {
            let before = &requests[..after];
            assert!(!before.contains(connection), "a new one each: {requests:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A second try would only double the wait at a relay that is slow or down.
    #[tokio::test]
    async fn a_relay_that_begins_no_answer_is_asked_once() {
        let dir = tempfile_dir("bowerbird-relay-no-answer");
        let caches = Caches::new(dir.clone());
        let cache = caches.file_cache("relay", Duration::from_secs(60)).unwrap();
        let edge = edge_silent_at(1, false).await;
        let clock: crate::Clock = Arc::new(|| 0);
        let http = HttpClient::new().unwrap();
        let address = RelayAddress::new(&edge.url, &http, clock, install()).unwrap();
        let client = MetadataClient::relayed(cache, Arc::new(address));

        let asked = client.get::<String>("/movie/1", &[], None);
        let error = timing_out(&edge, asked).await.unwrap_err();
        assert!(error.message.starts_with("timed_out"), "{error}");
        assert_eq!(client.requests_sent(), 1);
        assert_eq!(edge.requests.lock().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Held back is what says nothing of the Title: a call never sent, a wait the source asked
    /// for, a page in front of the relay. The source's own failure is not, though the pause it
    /// starts holds the next call back.
    #[tokio::test]
    async fn a_call_is_held_back_unless_the_source_answered_for_the_title() {
        const REFUSED: &str = r#"{"error": "not_found"}"#;
        // The answer to the first call, whether that one is held back, and the next.
        for (relay, status, wait, body, first, next) in [
            (true, 502, None, "", true, true),
            (true, 403, None, "<html>Blocked</html>", true, true),
            (true, 503, Some("60"), r#"{"error": "busy"}"#, true, true),
            (true, 429, Some("60"), r#"{"error": "pace"}"#, true, true),
            (
                true,
                426,
                None,
                r#"{"error": "client_too_old"}"#,
                true,
                true,
            ),
            (true, 500, None, r#"{"error": "upstream"}"#, false, true),
            (true, 404, None, REFUSED, false, false),
            (true, 404, None, "404 page not found", true, true),
            (
                true,
                403,
                None,
                r#"{"error": "unknown_path"}"#,
                false,
                false,
            ),
            // An own key: any body is the source's.
            (false, 429, Some("60"), "", true, true),
            (false, 503, Some("60"), "", true, true),
            (false, 502, None, "", false, true),
            (false, 401, None, "", false, false),
            (false, 404, None, "", false, false),
        ] {
            let app = Router::new().fallback(move || async move {
                let mut answer = axum::http::Response::builder().status(status);
                if let Some(wait) = wait {
                    answer = answer.header(RETRY_AFTER, wait);
                }
                answer.body(axum::body::Body::from(body)).unwrap()
            });
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            tokio::spawn(async move { axum::serve(listener, app).await });
            let dir = tempfile_dir("bowerbird-relay-held");
            let caches = Caches::new(dir.clone());
            let http = HttpClient::new().unwrap();
            let client = if relay {
                let cache = caches.file_cache("relay", Duration::from_secs(60)).unwrap();
                let clock: crate::Clock = Arc::new(|| 0);
                let address = RelayAddress::new(&url, &http, clock, install());
                MetadataClient::relayed(cache, Arc::new(address.unwrap()))
            } else {
                let rate = RateLimit::per_minute(60, 10);
                let tmdb = MetadataSourceName::Tmdb;
                MetadataClient::new(tmdb, http, &caches, &url, 1, rate).unwrap()
            };
            for (call, held_back) in [("first", first), ("next", next)] {
                let asked = client.get::<String>("/film/tmdb/1", &[], None).await;
                let error = asked.unwrap_err();
                assert_eq!(
                    error.held_back, held_back,
                    "relay {relay} {status} {body} {call}: {error}"
                );
            }
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[tokio::test]
    async fn a_spent_quota_holds_a_call_back_until_it_resets() {
        let app = Router::new().fallback(|| async { axum::Json("found") });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        let dir = tempfile_dir("bowerbird-own-quota");
        let caches = Caches::new(dir.clone());
        let rate = RateLimit {
            daily: Some(bowerbird_core::Frequency::new(
                1,
                bowerbird_core::Span::days(1),
            )),
            ..RateLimit::per_minute(60, 10)
        };
        let http = HttpClient::new().unwrap();
        let tmdb = MetadataSourceName::Tmdb;
        let client = MetadataClient::new(tmdb, http, &caches, &url, 1, rate).unwrap();
        let _: String = client.get("/movie/1", &[], None).await.unwrap();
        let spent = client.get::<String>("/movie/2", &[], None).await;
        let spent = spent.unwrap_err();
        assert!(spent.held_back, "{spent}");
        assert!(spent.retry_after.is_some(), "{spent}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn an_answer_of_the_relays_own_makes_the_next_edge_page_a_first_one() {
        const PAGE: &str = "<html>not the relay's</html>";
        let edge = |minutes: i64| (StatusCode::BAD_GATEWAY, PAGE, Some(minutes));
        // Each answer in turn, and the stop it starts.
        let answers = [
            edge(5),
            edge(10),
            (StatusCode::OK, PAGE, None),
            edge(15),
            (StatusCode::OK, r#""found""#, None),
            edge(5),
            edge(10),
            (StatusCode::NOT_FOUND, r#"{"error": "not_found"}"#, None),
            edge(5),
        ];
        let asked = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&asked);
        let app = Router::new().fallback(move || {
            let (status, body, _) = answers[count.fetch_add(1, Ordering::SeqCst)];
            async move { (status, body) }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        let dir = tempfile_dir("bowerbird-relay-edge");
        let caches = Caches::new(dir.clone());
        let cache = caches.file_cache("relay", Duration::from_secs(60)).unwrap();
        let now = Arc::new(AtomicI64::new(1_800_000_000));
        let time = Arc::clone(&now);
        let clock: crate::Clock = Arc::new(move || time.load(Ordering::SeqCst));
        let http = HttpClient::new().unwrap();
        let address = Arc::new(RelayAddress::new(&url, &http, clock, install()).unwrap());
        let client = MetadataClient::relayed(cache, Arc::clone(&address));

        for (n, (status, body, stop)) in answers.into_iter().enumerate() {
            let path = format!("/film/tmdb/{n}");
            let ask = || {
                client.get_read(&path, &[], None, |body| {
                    serde_json::from_slice::<String>(body)
                })
            };
            let _ = ask().await;
            assert_eq!(asked.load(Ordering::SeqCst), n + 1, "{n}: asked");
            let seconds = stop.map(|minutes| minutes * 60);
            let wait = seconds.map(|seconds| Duration::from_secs(seconds.unsigned_abs()));
            assert_eq!(address.behind_an_edge(), wait, "{n}: after {status} {body}");
            if let Some(seconds) = seconds {
                assert!(ask().await.is_err(), "{n}: refused while stopped");
                assert_eq!(asked.load(Ordering::SeqCst), n + 1, "{n}: with no call");
                now.fetch_add(seconds, Ordering::SeqCst);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The relay's edge caches by the literal URL.
    #[tokio::test]
    async fn a_relay_query_goes_out_in_one_order_whatever_the_callers() {
        let queries = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&queries);
        let app = Router::new().fallback(move |uri: axum::http::Uri| {
            let seen = Arc::clone(&seen);
            async move {
                seen.lock()
                    .unwrap()
                    .push(uri.query().unwrap_or_default().to_owned());
                axum::Json("found")
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        let dir = tempfile_dir("bowerbird-relay-order");
        let caches = Caches::new(dir.clone());
        let cache = caches.file_cache("relay", Duration::from_secs(60)).unwrap();
        let clock: crate::Clock = Arc::new(|| 0);
        let http = HttpClient::new().unwrap();
        let address = RelayAddress::new(&url, &http, clock, install()).unwrap();
        let client = MetadataClient::relayed(cache, Arc::new(address));

        let year_first = [("year", "2001".to_owned()), ("query", "Made Up".to_owned())];
        let query_first = [year_first[1].clone(), year_first[0].clone()];
        for params in [year_first, query_first] {
            let found: String = client.get("/search/movie", &params, None).await.unwrap();
            assert_eq!(found, "found");
        }
        let queries = queries.lock().unwrap().clone();
        assert_eq!(
            queries,
            ["query=Made+Up&year=2001"],
            "one URL, then its cache"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn install() -> crate::InstallId {
        crate::InstallId::parse("made-up-install").unwrap()
    }

    /// The relay counts installs by these two headers; a source asked directly never
    /// learns the install's id.
    /// An edge page stops lookups for minutes; a report goes at once.
    #[tokio::test]
    async fn a_report_goes_while_lookups_are_stopped() {
        let app = Router::new()
            .route(
                "/feedback",
                axum::routing::post(|| async { StatusCode::NO_CONTENT }),
            )
            .fallback(|| async { (StatusCode::BAD_GATEWAY, "<html>a page</html>") });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        let dir = tempfile_dir("bowerbird-relay-feedback");
        let http = HttpClient::new().unwrap();
        let clock: crate::Clock = Arc::new(|| 0);
        let address = RelayAddress::new(&url, &http, clock, install());
        let address = Arc::new(address.unwrap());
        let cache = Caches::new(dir.clone()).file_cache("relay", Duration::from_secs(60));
        let relayed = MetadataClient::relayed(cache.unwrap(), Arc::clone(&address));

        let lookup = relayed.get::<serde_json::Value>("/film/tmdb/1", &[], None);
        lookup.await.unwrap_err();
        assert!(address.behind_an_edge().is_some());
        relayed.send_feedback("{}".to_owned()).await.unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_relay_call_names_the_version_and_install_and_a_direct_call_names_no_install() {
        let headers = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&headers);
        let app =
            Router::new().fallback(move |uri: axum::http::Uri, sent: axum::http::HeaderMap| {
                let seen = Arc::clone(&seen);
                async move {
                    let named = |name: &str| {
                        sent.get(name)
                            .and_then(|v| v.to_str().ok())
                            .map(str::to_owned)
                    };
                    let call = (
                        uri.path().to_owned(),
                        named(VERSION_HEADER),
                        named(INSTALL_HEADER),
                    );
                    seen.lock().unwrap().push(call);
                    axum::Json(json!({"upstreams": []}))
                }
            });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        let dir = tempfile_dir("bowerbird-relay-headers");
        let caches = Caches::new(dir.clone());
        let http = HttpClient::new().unwrap();
        let clock: crate::Clock = Arc::new(|| 0);
        let address = RelayAddress::new(&url, &http, clock, install());
        let cache = caches.file_cache("relay", Duration::from_secs(60)).unwrap();
        let relayed = MetadataClient::relayed(cache, Arc::new(address.unwrap()));
        let rate = RateLimit::per_minute(60, 10);
        let direct =
            MetadataClient::new(MetadataSourceName::Tmdb, http, &caches, &url, 1, rate).unwrap();

        relayed.relay_document().await.unwrap();
        let _: serde_json::Value = relayed.get("/film/tmdb/1", &[], None).await.unwrap();
        let _: serde_json::Value = direct.get("/movie/1", &[], None).await.unwrap();

        let version = Some(bowerbird_core::build::version().to_owned());
        let id = Some("made-up-install".to_owned());
        let calls = headers.lock().unwrap().clone();
        assert_eq!(
            calls,
            [
                ("/about".to_owned(), version.clone(), id.clone()),
                ("/film/tmdb/1".to_owned(), version, id),
                ("/movie/1".to_owned(), None, None),
            ]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn tempfile_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }
}
