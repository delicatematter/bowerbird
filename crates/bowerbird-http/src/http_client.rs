use std::sync::Arc;
use std::time::Duration;

use bowerbird_cache::FileCache;
use bowerbird_core::plugin::{FetchedLink, TorrentFile};
use bowerbird_core::{Access, DownloadLink, ErrorKind, FilledLink, OperationError};
use reqwest::header::{HeaderMap, LOCATION, RETRY_AFTER};
use reqwest::{Certificate, Method, RequestBuilder, Response, StatusCode, redirect};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::host_interval::HostInterval;
use crate::rate_limiter::{
    Quota, RateLimit, RateLimitError, RateLimitKey, RateLimitStore, RateLimiter, retry_after,
};

pub const USER_AGENT: &str = concat!(
    "bowerbird/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/delicatematter/bowerbird)"
);

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct HttpSettings {
    pub connect_timeout_seconds: u64,
    /// The whole request, body included.
    pub timeout_seconds: u64,
    /// Minimum gap between two requests to the same host. 0 turns the limit off.
    pub per_host_interval_ms: u64,
    /// For each Indexer without its own `rate_limit`.
    pub indexer_rate_limit: RateLimit,
    /// A call that would wait longer than this for its turn fails instead.
    pub rate_limit_max_wait_seconds: u64,
}

impl Default for HttpSettings {
    fn default() -> Self {
        Self {
            connect_timeout_seconds: 10,
            timeout_seconds: 30,
            per_host_interval_ms: 500,
            indexer_rate_limit: RateLimit::INDEXER,
            rate_limit_max_wait_seconds: 5 * 60,
        }
    }
}

/// Messages never carry the URL: Indexer URLs hold API keys.
#[derive(Debug, thiserror::Error)]
pub enum HttpError {
    #[error("building the HTTP client: {0}")]
    Build(reqwest::Error),
    /// The request did not complete. `error` has no URL; the message is its whole
    /// source chain, since reqwest's own Display stops at "error sending request".
    #[error("{}", request_message(.host, .error))]
    Request { host: String, error: reqwest::Error },
    #[error("{host} answered {status}")]
    Status { host: String, status: StatusCode },
    #[error(transparent)]
    RateLimited(#[from] RateLimitError),
}

impl HttpError {
    /// `url` answered `status`, named by its `host:port` alone.
    pub fn status(url: &reqwest::Url, status: StatusCode) -> Self {
        Self::Status {
            host: authority(url),
            status,
        }
    }

    /// What to check, guessed from the cause.
    pub fn hint(&self) -> Option<String> {
        match self {
            HttpError::Build(_) => None,
            HttpError::RateLimited(RateLimitError::QueueTooLong { .. }) => Some(
                "too many calls at once: raise its rate_limit, or ask for less at a time"
                    .to_owned(),
            ),
            HttpError::RateLimited(
                RateLimitError::Paused { .. } | RateLimitError::QuotaSpent { .. },
            ) => None,
            HttpError::Request { host, error } => request_hint(host, error),
            HttpError::Status { host, status } => match *status {
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Some(format!(
                    "{host} refused: check the key or login in its settings"
                )),
                StatusCode::NOT_FOUND => Some("check the path in the url".to_owned()),
                _ => None,
            },
        }
    }
}

fn request_message(host: &str, error: &reqwest::Error) -> String {
    let chain = cause_chain(error);
    if host.is_empty() {
        chain
    } else {
        format!("{host}: {chain}")
    }
}

/// `error` and each of its sources, joined by ": " and with secrets redacted. A
/// layer whose message already holds the next one's is not repeated.
fn cause_chain(error: &reqwest::Error) -> String {
    let mut parts: Vec<String> = vec![error.to_string()];
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        let text = cause.to_string();
        if !parts.iter().any(|part| part.contains(&text)) {
            parts.push(text);
        }
        source = cause.source();
    }
    crate::redact(&parts.join(": "), &Access::default())
}

fn request_hint(host: &str, error: &reqwest::Error) -> Option<String> {
    let chain = cause_chain(error).to_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|needle| chain.contains(needle));
    let hint = if error.is_timeout() || has(&["timed out", "deadline"]) {
        format!("{host} did not answer in time: is it up and reachable from Bowerbird?")
    } else if has(&["dns error", "failed to lookup", "name or service not known"]) {
        format!("{host} does not resolve: check the host name in the url")
    } else if has(&["certificate", "tls", "ssl", "handshake"]) {
        format!("TLS with {host} failed: check http or https in the url, and its certificate")
    } else if has(&["connection refused"]) {
        format!("nothing listens at {host}: check the host and port in the url")
    } else if has(&[
        "connection reset",
        "connection closed",
        "incomplete message",
        "broken pipe",
    ]) {
        format!(
            "{host} dropped the connection: a proxy or mesh sidecar that expects TLS or mTLS \
             does this"
        )
    } else {
        return None;
    };
    Some(hint)
}

impl bowerbird_settings::SettingsSection for HttpSettings {
    const KEY: &'static str = "http";
}

/// A far side that is down or refuses is `unavailable`, whatever the status.
impl From<HttpError> for OperationError {
    fn from(error: HttpError) -> Self {
        let kind = match error {
            HttpError::Build(_) => ErrorKind::Internal,
            HttpError::Request { .. } | HttpError::Status { .. } | HttpError::RateLimited(_) => {
                ErrorKind::Unavailable
            }
        };
        let operation_error = OperationError::new(kind, error.to_string());
        match error.hint() {
            Some(hint) => operation_error.with_hint(hint),
            None => operation_error,
        }
    }
}

impl From<reqwest::Error> for HttpError {
    fn from(error: reqwest::Error) -> Self {
        let host = error.url().map(authority).unwrap_or_default();
        Self::Request {
            host,
            error: error.without_url(),
        }
    }
}

/// `host:port`, never the userinfo, path or query.
fn authority(url: &reqwest::Url) -> String {
    let host = url.host_str().unwrap_or_default();
    match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    }
}

/// A reqwest builder that trusts only the compiled-in Mozilla roots: the image is
/// `FROM scratch`, with no CA store to read. For clients outside [`HttpClient`], such
/// as the CLI talking to its own server.
pub fn client_builder() -> Result<reqwest::ClientBuilder, HttpError> {
    let mut roots = Vec::with_capacity(webpki_root_certs::TLS_SERVER_ROOT_CERTS.len());
    for root in webpki_root_certs::TLS_SERVER_ROOT_CERTS {
        roots.push(Certificate::from_der(root).map_err(HttpError::Build)?);
    }
    Ok(reqwest::Client::builder()
        .tls_certs_only(roots)
        .user_agent(USER_AGENT))
}

/// Shared by everything that calls out. Cloning shares the connection pool, the per-host
/// interval and the Rate limits.
#[derive(Clone)]
pub struct HttpClient {
    client: reqwest::Client,
    /// Follows no redirect: [`HttpClient::fetch_link`] follows them by hand.
    link_client: reqwest::Client,
    host_interval: Arc<HostInterval>,
    rate_limiter: Arc<RateLimiter>,
}

/// As many as reqwest's default policy follows.
const MAX_REDIRECTS: usize = 10;

/// Real torrent files are kilobytes; a season pack's can reach a few MiB.
const MAX_TORRENT_BYTES: usize = 16 * 1024 * 1024;

impl HttpClient {
    pub fn new(settings: &HttpSettings) -> Result<Self, HttpError> {
        let builder = || -> Result<reqwest::ClientBuilder, HttpError> {
            Ok(client_builder()?
                .connect_timeout(Duration::from_secs(settings.connect_timeout_seconds))
                .timeout(Duration::from_secs(settings.timeout_seconds))
                // A Referer repeats the previous address, query and all: an Indexer's key
                // would reach whatever host it redirects to.
                .referer(false))
        };
        let client = builder()?
            // A redirect to a magnet comes back as the 30x, not an error.
            .redirect(redirect::Policy::custom(|attempt| {
                if matches!(attempt.url().scheme(), "http" | "https") {
                    redirect::Policy::default().redirect(attempt)
                } else {
                    attempt.stop()
                }
            }))
            .build()
            .map_err(HttpError::Build)?;
        let link_client = builder()?
            .redirect(redirect::Policy::none())
            .build()
            .map_err(HttpError::Build)?;
        Ok(Self {
            client,
            link_client,
            host_interval: Arc::new(HostInterval::new(Duration::from_millis(
                settings.per_host_interval_ms,
            ))),
            rate_limiter: Arc::new(RateLimiter::new(
                settings.indexer_rate_limit,
                Duration::from_secs(settings.rate_limit_max_wait_seconds),
            )),
        })
    }

    /// `None` is `indexer_rate_limit`. A key never set gets that too.
    pub fn set_rate_limit(&self, key: &RateLimitKey, limit: Option<RateLimit>) {
        self.rate_limiter.set_limit(key, limit);
    }

    /// The default limit for a key that was never set.
    pub fn rate_limit(&self, key: &RateLimitKey) -> RateLimit {
        self.rate_limiter.limit(key)
    }

    /// From now on each Indexer's Rate limit is read from and written ahead to `store`.
    /// Only the first call counts.
    pub fn keep_rate_limits(&self, store: Arc<dyn RateLimitStore>) {
        self.rate_limiter.keep_in(store);
    }

    /// Today's count against `key`'s `per_day`; `None` without one.
    pub async fn quota(&self, key: &RateLimitKey) -> Option<Quota> {
        self.rate_limiter.quota(key).await
    }

    /// Send it with [`HttpClient::send`] or [`HttpClient::send_limited`]; its own `send` skips
    /// both the per-host interval and the Rate limit.
    pub fn request(&self, method: Method, url: &str) -> RequestBuilder {
        self.client.request(method, url)
    }

    /// [`HttpClient::request`] that follows no redirect: the caller sees the 3xx. For a
    /// request whose every hop must be checked against an Indexer's hosts.
    pub fn request_unfollowed(&self, method: Method, url: &str) -> RequestBuilder {
        self.link_client.request(method, url)
    }

    /// Waits for the host's turn. Any status is a success here; check it.
    pub async fn send(&self, request: RequestBuilder) -> Result<Response, HttpError> {
        let (client, request) = request.build_split();
        let request = request?;
        let host = request.url().host_str().unwrap_or_default().to_owned();
        self.host_interval.wait_turn(&host).await;
        Ok(client.execute(request).await?)
    }

    /// [`HttpClient::send`] after `key`'s turn; a service on the person's own network skips
    /// the per-host interval. A 429, a 503 with Retry-After, or for a
    /// [`RateLimitKey::Metadata`] any 5xx, pauses `key` and comes back as
    /// [`HttpError::RateLimited`].
    pub async fn send_limited(
        &self,
        key: &RateLimitKey,
        request: RequestBuilder,
    ) -> Result<Response, HttpError> {
        self.rate_limiter.wait_turn(key).await?;
        let response = if key.own_network() {
            let (client, request) = request.build_split();
            client.execute(request?).await?
        } else {
            self.send(request).await?
        };
        let status = response.status();
        let wait = response
            .headers()
            .get(RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(retry_after);
        let pause = match (status, wait) {
            // A zero wait pauses nothing; the caller sees the status like any other.
            (_, Some(Duration::ZERO)) => return Ok(response),
            (StatusCode::TOO_MANY_REQUESTS, wait) => wait,
            (StatusCode::SERVICE_UNAVAILABLE, Some(wait)) => Some(wait),
            (status, wait) if status.is_server_error() && key.backs_off_on_server_error() => wait,
            _ => return Ok(response),
        };
        let paused = self.rate_limiter.pause(key, pause).await;
        tracing::warn!(%paused, "a service asked Bowerbird to slow down");
        Err(paused.into())
    }

    /// Sends `request` through `service`'s rate limit unless `cache` holds `key`. The key
    /// must not hold a credential: it names a file on disk. Only success bodies are kept;
    /// a cache write failure is logged and the body still returned.
    pub async fn get_cached(
        &self,
        cache: &FileCache,
        key: &str,
        service: &RateLimitKey,
        request: RequestBuilder,
    ) -> Result<Vec<u8>, HttpError> {
        if let Some(body) = cache.get(key).await {
            return Ok(body);
        }
        let response = self.send_limited(service, request).await?;
        let status = response.status();
        if !status.is_success() {
            return Err(HttpError::status(response.url(), status));
        }
        let body = response.bytes().await?.to_vec();
        if let Err(error) = cache.put(key, body.clone()).await {
            tracing::warn!(%error, "file cache write failed");
        }
        Ok(body)
    }

    /// A Release's link fetched for its Indexer, as [`IndexerProtocol::fetch_link`] says:
    /// markers filled from `access`, every hop under `key`'s Rate limit. Redirects are
    /// followed by hand so `headers` (the Indexer's sign-in) go to the link's own origin
    /// alone; a redirect to a magnet ends there. Errors name hosts only, with `access`'s
    /// values marked.
    ///
    /// [`IndexerProtocol::fetch_link`]: bowerbird_core::plugin::IndexerProtocol::fetch_link
    pub async fn fetch_link(
        &self,
        key: &RateLimitKey,
        access: &Access,
        link: &DownloadLink,
        headers: &HeaderMap,
    ) -> Result<FetchedLink, OperationError> {
        self.fetch_link_within(key, access, link, headers, &|_| true)
            .await
    }

    /// As [`HttpClient::fetch_link`], refusing any hop whose URL `within` turns down: a
    /// script Indexer keeps a redirect on its Hosts.
    pub async fn fetch_link_within(
        &self,
        key: &RateLimitKey,
        access: &Access,
        link: &DownloadLink,
        headers: &HeaderMap,
        within: &(dyn Fn(&reqwest::Url) -> bool + Sync),
    ) -> Result<FetchedLink, OperationError> {
        let filled = access.fill(link)?;
        if filled.is_magnet() {
            return Ok(FetchedLink::Magnet(filled));
        }
        self.follow_link(key, &filled, headers, within)
            .await
            .map_err(|error| crate::redact_error(error, access))
    }

    async fn follow_link(
        &self,
        key: &RateLimitKey,
        link: &FilledLink,
        headers: &HeaderMap,
        within: &(dyn Fn(&reqwest::Url) -> bool + Sync),
    ) -> Result<FetchedLink, OperationError> {
        let first = reqwest::Url::parse(link.expose()).map_err(|_| {
            OperationError::new(ErrorKind::InvalidInput, "the Release link is not a URL")
        })?;
        let mut url = first.clone();
        for _ in 0..=MAX_REDIRECTS {
            if !within(&url) {
                return Err(OperationError::new(
                    ErrorKind::InvalidInput,
                    format!(
                        "the Release link went to {}, which is not one of the Indexer's hosts",
                        url.host_str().unwrap_or("no host")
                    ),
                ));
            }
            let mut request = self.link_client.request(Method::GET, url.clone());
            if url.origin() == first.origin() {
                request = request.headers(headers.clone());
            }
            let response = self.send_limited(key, request).await?;
            let status = response.status();
            let location = response
                .headers()
                .get(LOCATION)
                .and_then(|location| location.to_str().ok());
            if let (true, Some(location)) = (status.is_redirection(), location) {
                let received = FilledLink::received(location);
                if received.is_magnet() {
                    return Ok(FetchedLink::Magnet(received));
                }
                match url.join(location) {
                    Ok(next) if matches!(next.scheme(), "http" | "https") => {
                        url = next;
                        continue;
                    }
                    // Retrying would land on the same place every poll.
                    _ => {
                        return Err(OperationError::new(
                            ErrorKind::InvalidInput,
                            "the Release link redirected to neither a URL nor a magnet",
                        ));
                    }
                }
            }
            if !status.is_success() {
                return Err(link_refused(&url, status));
            }
            return read_torrent(response).await;
        }
        Err(OperationError::new(
            ErrorKind::Unavailable,
            format!("the Release link redirected more than {MAX_REDIRECTS} times"),
        ))
    }
}

/// The body as a torrent file, refused past [`MAX_TORRENT_BYTES`] so a misbehaving
/// Indexer cannot fill memory.
pub async fn read_torrent(mut response: Response) -> Result<FetchedLink, OperationError> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(HttpError::from)? {
        if bytes.len() + chunk.len() > MAX_TORRENT_BYTES {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!(
                    "the Release link gave more than {} MiB, too much for a torrent file",
                    MAX_TORRENT_BYTES / 1024 / 1024
                ),
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(FetchedLink::Torrent(TorrentFile(bytes)))
}

/// A wrong or expired key is the Indexer's fault, not the Release's: `forbidden`. Any
/// other 4xx means the link expired or was removed, and retrying it every poll would never
/// end; 408 and 429 are transient, as in `SinkError::is_permanent`, and a 5xx is the
/// Indexer being down. The messages name no Release: the Engine says so once per reason.
pub fn link_refused(url: &reqwest::Url, status: StatusCode) -> OperationError {
    let error = HttpError::status(url, status);
    if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
        return OperationError::new(
            ErrorKind::Forbidden,
            format!("{error} for a Release link: check its key"),
        );
    }
    if status.is_client_error()
        && status != StatusCode::REQUEST_TIMEOUT
        && status != StatusCode::TOO_MANY_REQUESTS
    {
        return OperationError::new(
            ErrorKind::InvalidInput,
            format!("the Indexer refused the link: {error}"),
        );
    }
    error.into()
}

#[cfg(test)]
#[allow(
    clippy::disallowed_methods,
    reason = "tests set up and remove their own files"
)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use axum::Router;
    use axum::response::IntoResponse as _;
    use axum::routing::get;
    use bowerbird_cache::{CacheSettings, Caches};
    use bowerbird_core::plugin::MetadataSourceName;

    use super::*;

    #[test]
    fn the_compiled_in_roots_load() {
        HttpClient::new(&HttpSettings::default()).unwrap();
    }

    #[tokio::test]
    async fn a_cached_get_hits_the_network_once_across_calls_and_restarts() {
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&hits);
        let app = Router::new().route(
            "/thing",
            get(move || {
                counter.fetch_add(1, Ordering::SeqCst);
                async { "body" }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/thing", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });

        let dir = std::env::temp_dir().join(format!("bowerbird-http-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let settings = CacheSettings {
            dir: dir.clone(),
            ..CacheSettings::default()
        };
        let http = HttpSettings {
            per_host_interval_ms: 0,
            ..HttpSettings::default()
        };
        let ttl = Duration::from_secs(60);

        let get = |client: HttpClient, cache: FileCache| {
            let url = url.clone();
            async move {
                let request = client.request(Method::GET, &url);
                client
                    .get_cached(
                        &cache,
                        &url,
                        &RateLimitKey::Metadata(MetadataSourceName::Tmdb),
                        request,
                    )
                    .await
                    .unwrap()
            }
        };
        let client = HttpClient::new(&http).unwrap();
        let cache = Caches::new(settings.clone())
            .file_cache("test", ttl)
            .unwrap();
        assert_eq!(get(client.clone(), cache.clone()).await, b"body");
        assert_eq!(get(client, cache).await, b"body");

        // A restart: new client, new caches, same directory.
        let client = HttpClient::new(&http).unwrap();
        let cache = Caches::new(settings).file_cache("test", ttl).unwrap();
        assert_eq!(get(client, cache).await, b"body");

        assert_eq!(hits.load(Ordering::SeqCst), 1, "one network hit in total");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The live `indexer_test` once said only "error sending request" (#92).
    #[tokio::test]
    async fn a_refused_connection_names_its_cause_but_not_the_key() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        let client = HttpClient::new(&HttpSettings::default()).unwrap();
        let url = format!("http://{address}/api?t=caps&apikey=s3cr3t");
        let error = client
            .send(client.request(Method::GET, &url))
            .await
            .unwrap_err();
        let error = OperationError::from(error);
        let message = error.message.to_lowercase();
        assert!(message.starts_with(&address.to_string()), "{message}");
        assert!(message.contains("connection refused"), "{message}");
        let hint = error.hint.unwrap_or_default();
        assert!(hint.contains("nothing listens"), "{hint}");
        assert!(!format!("{message}{hint}").contains("s3cr3t"));
    }

    async fn serve(app: Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        base
    }

    fn link_client() -> HttpClient {
        HttpClient::new(&HttpSettings {
            per_host_interval_ms: 0,
            indexer_rate_limit: RateLimit {
                per_minute: 6000,
                burst: 100,
                per_day: None,
            },
            ..HttpSettings::default()
        })
        .unwrap()
    }

    fn key() -> RateLimitKey {
        RateLimitKey::indexer(&bowerbird_core::id::IndexerId::new("test"))
    }

    /// Prowlarr answers a link for a magnet with a redirect to it. The key goes out filled,
    /// in the path as in the query.
    #[tokio::test]
    async fn a_marked_link_is_filled_and_its_redirect_to_a_magnet_followed() {
        const MAGNET: &str = "magnet:?xt=urn:btih:0001&tr=http%3A%2F%2Ft%2Fannounce%2Fs3cr3t";
        let magnet = MAGNET;
        let app = Router::new().route(
            "/dl/{key}",
            get(
                |axum::extract::Path(key): axum::extract::Path<String>,
                 query: axum::extract::RawQuery| async move {
                    if key != "s3cr3t" || query.0.as_deref() != Some("apikey=s3cr3t") {
                        return axum::http::StatusCode::UNAUTHORIZED.into_response();
                    }
                    (
                        axum::http::StatusCode::FOUND,
                        [(axum::http::header::LOCATION, MAGNET)],
                    )
                        .into_response()
                },
            ),
        );
        let base = serve(app).await;
        let access = Access::default().with("api_key", "s3cr3t");
        let link = DownloadLink::marked(&format!("{base}/dl/s3cr3t?apikey=s3cr3t"), &access);
        assert!(!link.as_str().contains("s3cr3t"), "{link}");
        let fetched = link_client()
            .fetch_link(&key(), &access, &link, &HeaderMap::new())
            .await
            .unwrap();
        let FetchedLink::Magnet(got) = fetched else {
            panic!("{fetched:?}")
        };
        assert_eq!(got.expose(), magnet);
    }

    /// The Indexer's sign-in goes to its own origin alone, and no hop names the one before.
    #[tokio::test]
    async fn a_redirect_to_another_host_carries_no_header_and_no_referer() {
        let seen: Arc<std::sync::Mutex<Vec<(String, axum::http::HeaderMap)>>> = Arc::default();
        let record = |name: &'static str, seen: Arc<std::sync::Mutex<Vec<_>>>| {
            move |headers: axum::http::HeaderMap| {
                seen.lock().unwrap().push((name.to_owned(), headers));
                async {}
            }
        };
        let elsewhere = serve(Router::new().route(
            "/file.torrent",
            get({
                let record = record("elsewhere", Arc::clone(&seen));
                move |headers| async move {
                    record(headers).await;
                    b"d4:infod4:name1:aee".to_vec()
                }
            }),
        ))
        .await;
        let target = format!("{elsewhere}/file.torrent");
        let indexer = serve(Router::new().route(
            "/dl",
            get({
                let record = record("indexer", Arc::clone(&seen));
                move |headers| async move {
                    record(headers).await;
                    (
                        axum::http::StatusCode::FOUND,
                        [(axum::http::header::LOCATION, target)],
                    )
                }
            }),
        ))
        .await;
        let access = Access::default().with("api_key", "s3cr3t");
        let link = DownloadLink::marked(&format!("{indexer}/dl?apikey=s3cr3t"), &access);
        let mut headers = HeaderMap::new();
        headers.insert("x-api-key", "s3cr3t".parse().unwrap());
        let fetched = link_client()
            .fetch_link(&key(), &access, &link, &headers)
            .await
            .unwrap();
        assert!(matches!(fetched, FetchedLink::Torrent(_)), "{fetched:?}");
        let seen = seen.lock().unwrap();
        let names: Vec<&str> = seen.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["indexer", "elsewhere"]);
        assert!(seen[0].1.contains_key("x-api-key"), "its own origin");
        let other = format!("{:?}", seen[1].1);
        assert!(!other.contains("s3cr3t"), "{other}");
        assert!(!seen[1].1.contains_key("referer"), "{other}");
    }

    /// A 4xx is the Release's fault and refuses it (#174), but 401 and 403 are the
    /// Indexer's (#229); anything else is retried. No message holds the key.
    #[tokio::test]
    async fn a_link_that_answers_4xx_refuses_the_release() {
        let base = serve(Router::new().route(
            "/{key}/{status}",
            get(
                |axum::extract::Path((_, status)): axum::extract::Path<(String, u16)>| async move {
                    axum::http::StatusCode::from_u16(status).unwrap()
                },
            ),
        ))
        .await;
        let access = Access::default().with("passkey", "s3cr3t");
        let client = link_client();
        for (status, kind) in [
            (404, ErrorKind::InvalidInput),
            (410, ErrorKind::InvalidInput),
            (401, ErrorKind::Forbidden),
            (403, ErrorKind::Forbidden),
            (500, ErrorKind::Unavailable),
            (429, ErrorKind::Unavailable),
        ] {
            let link = DownloadLink::marked(&format!("{base}/s3cr3t/{status}"), &access);
            let error = client
                .fetch_link(&key(), &access, &link, &HeaderMap::new())
                .await
                .unwrap_err();
            assert_eq!(error.kind, kind, "{status}: {error:?}");
            assert!(!format!("{error:?}").contains("s3cr3t"), "{error:?}");
        }
    }
}
