use std::sync::Arc;
use std::time::{Duration, Instant};

use bowerbird_core::address_filter::AddressFilter;
use bowerbird_core::plugin::{FeedPaces, FetchedLink, TorrentFile};
use bowerbird_core::want::NotSearched;
use bowerbird_core::words::UNAUTHORIZED;
use bowerbird_core::{Access, DownloadLink, ErrorKind, FilledLink, OperationError, Size};
use reqwest::header::{HeaderMap, LOCATION, RETRY_AFTER};
use reqwest::{Certificate, Method, RequestBuilder, Response, StatusCode, redirect};

use crate::filtered_dns::{self, FilteredDns, Names};
use crate::off_hosts;
use crate::rate_limiter::{
    CallPurpose, Quota, RateLimit, RateLimitError, RateLimitKey, RateLimitStore, RateLimiter,
    retry_after,
};

/// Not [`RequestTimeout`]'s: only a connection that failed to open says the site was never
/// reached, and such a call spends no quota.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// What [`RequestTimeout`] is until it is set.
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// The longest a request waits for its turn under a Rate limit; one that would wait longer
/// fails instead.
const RATE_LIMIT_MAX_WAIT: Duration = Duration::from_secs(5 * 60);

/// Messages never carry the URL: Indexer URLs hold API keys.
#[derive(Debug, thiserror::Error)]
pub enum HttpError {
    #[error("building the HTTP client: {0}")]
    Build(reqwest::Error),
    /// No answer came back, or it broke off mid-body. `error` has no URL. The message is
    /// a [`NoAnswer`] and the host; the whole chain goes to the log. `through` is the
    /// proxy it went through, by its `host:port`.
    #[error("{}", request_message(.host, .error))]
    Request {
        host: String,
        through: Option<String>,
        error: reqwest::Error,
    },
    #[error("{host} answered {status}")]
    Status { host: String, status: StatusCode },
    /// A [`is_challenge`] page, whatever its status.
    #[error("{host} asks for a browser check")]
    Challenge { host: String },
    #[error(transparent)]
    RateLimited(#[from] RateLimitError),
    /// The 5xx that paused a [`RateLimitKey::Metadata`]: the source failed this call.
    #[error(transparent)]
    Failed(RateLimitError),
    #[error("{host} answered more than {}", Size::from_bytes(*.limit as u64))]
    TooLarge { host: String, limit: usize },
    /// The whole body came and does not decode, such as gzip that is not.
    #[error("unreadable_body · {host}")]
    Unreadable { host: String, error: reqwest::Error },
}

impl HttpError {
    /// `url` answered `status`, named by its `host:port` alone.
    pub fn status(url: &reqwest::Url, status: StatusCode) -> Self {
        Self::Status {
            host: authority(url),
            status,
        }
    }

    /// A `response` that is no success, read as a status or a challenge.
    pub fn answered(response: &Response) -> Self {
        if challenged(response) {
            return Self::Challenge {
                host: authority(response.url()),
            };
        }
        Self::status(response.url(), response.status())
    }

    /// What to check, guessed from the cause.
    pub fn hint(&self) -> Option<String> {
        match self {
            HttpError::Build(_) | HttpError::TooLarge { .. } | HttpError::Unreadable { .. } => None,
            HttpError::Challenge { .. } => Some(CHALLENGE_HINT.to_owned()),
            HttpError::RateLimited(RateLimitError::QueueTooLong { .. }) => Some(
                "too many calls at once: raise its rate_limit, or ask for less at a time"
                    .to_owned(),
            ),
            HttpError::RateLimited(
                RateLimitError::Paused { .. }
                | RateLimitError::QuotaSpent { .. }
                | RateLimitError::Unread { .. },
            )
            | HttpError::Failed(_) => None,
            HttpError::Request {
                host,
                through: Some(proxy),
                error,
            } if error.is_connect() => proxy_hint(host, proxy, error),
            HttpError::Request { host, error, .. } => request_hint(host, error),
            HttpError::Status { host, status } => match *status {
                status if refuses_the_key(status) => Some(format!(
                    "{host} refused: check the key or login in its settings"
                )),
                StatusCode::NOT_FOUND => Some("check the path in the url".to_owned()),
                _ => None,
            },
        }
    }
}

/// A cause [`NoAnswer`] knows is its word and the host. Any other, such as a redirect to
/// another host, keeps its chain: no word would say what to fix.
fn request_message(host: &str, error: &reqwest::Error) -> String {
    let cause = match NoAnswer::of(error) {
        NoAnswer::Failed => cause_chain(error),
        known => known.as_str().to_owned(),
    };
    match host {
        "" => cause,
        host => format!("{cause} · {host}"),
    }
}

/// Why a call got no answer, as a person reads it: one word, never a library's chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoAnswer {
    /// Closed or reset, before the answer or in the middle of its body.
    ConnectionClosed,
    TimedOut,
    /// Nothing listens, or a proxy would not reach the host.
    Refused,
    TlsFailed,
    DnsFailed,
    Failed,
}

impl NoAnswer {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ConnectionClosed => "connection_closed",
            Self::TimedOut => "timed_out",
            Self::Refused => "refused",
            Self::TlsFailed => "tls_failed",
            Self::DnsFailed => "dns_failed",
            Self::Failed => "failed",
        }
    }

    /// Read from the io errors in the chain first, then its words: rustls and hyper name
    /// a missing close_notify or a cut body only in text.
    pub fn of(error: &reqwest::Error) -> Self {
        use std::io::ErrorKind as Io;
        let mut source: Option<&(dyn std::error::Error + 'static)> = Some(error);
        while let Some(cause) = source {
            if let Some(io) = cause.downcast_ref::<std::io::Error>() {
                match io.kind() {
                    Io::TimedOut => return Self::TimedOut,
                    Io::ConnectionRefused => return Self::Refused,
                    Io::UnexpectedEof
                    | Io::ConnectionReset
                    | Io::ConnectionAborted
                    | Io::BrokenPipe => return Self::ConnectionClosed,
                    _ => {}
                }
            }
            source = cause.source();
        }
        let chain = cause_chain(error).to_lowercase();
        let has = |needles: &[&str]| needles.iter().any(|needle| chain.contains(needle));
        if error.is_timeout() || has(&["timed out", "deadline"]) {
            Self::TimedOut
        } else if has(&["dns error", "failed to lookup", "name or service not known"]) {
            Self::DnsFailed
        } else if has(&["connection refused", "tunnel error"]) {
            Self::Refused
        } else if has(&[
            "close_notify",
            "connection closed",
            "connection reset",
            "incomplete message",
            "broken pipe",
            "reading a body from connection",
        ]) {
            Self::ConnectionClosed
        } else if has(&["certificate", "tls", "ssl", "handshake"]) {
            Self::TlsFailed
        } else {
            Self::Failed
        }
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

/// A connection through `proxy` that never reached `host`.
fn proxy_hint(host: &str, proxy: &str, error: &reqwest::Error) -> Option<String> {
    let chain = cause_chain(error).to_lowercase();
    // A tunnel that never connected says "tunnel error" too: the cause goes first.
    let hint = if chain.contains("connection refused") {
        format!("nothing listens at the proxy {proxy}: is it running? check the tracker's proxy")
    } else if error.is_timeout() || chain.contains("timed out") {
        format!("the proxy {proxy} did not answer in time: is it up?")
    } else if chain.contains("tunnel error") {
        format!("the proxy {proxy} would not reach {host}: check that it lets the host through")
    } else {
        return request_hint(host, error);
    };
    Some(hint)
}

/// A far side that is down or refuses is `unavailable`, whatever the status.
impl From<HttpError> for OperationError {
    fn from(error: HttpError) -> Self {
        // The message is one word and the host: the chain is for whoever reads the log.
        match &error {
            HttpError::Request {
                host,
                through,
                error,
            } => tracing::info!(host, ?through, chain = cause_chain(error), "no answer"),
            HttpError::Unreadable { host, error } => {
                tracing::info!(host, chain = cause_chain(error), "an unreadable body");
            }
            _ => {}
        }
        let kind = match error {
            HttpError::Build(_) => ErrorKind::Internal,
            HttpError::Unreadable { .. }
            | HttpError::Request { .. }
            | HttpError::Status { .. }
            | HttpError::Challenge { .. }
            | HttpError::RateLimited(_)
            | HttpError::Failed(_)
            | HttpError::TooLarge { .. } => ErrorKind::Unavailable,
        };
        let mut operation_error = OperationError::new(kind, error.to_string());
        operation_error.retry_after = match &error {
            HttpError::RateLimited(
                RateLimitError::Paused { wait, .. } | RateLimitError::QueueTooLong { wait, .. },
            )
            | HttpError::Failed(RateLimitError::Paused { wait, .. }) => Some(*wait),
            HttpError::RateLimited(RateLimitError::QuotaSpent { resets_in, .. }) => {
                Some(*resets_in)
            }
            _ => None,
        };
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
            through: None,
            error: error.without_url(),
        }
    }
}

/// Far past any real answer about one Title, short of filling memory: reqwest would
/// inflate a gzip bomb whole.
pub const MAX_BODY_BYTES: usize = 16_000_000;
/// For a whole library or download list: Radarr's films run to a few KB each, and a
/// large library must still import.
pub const MAX_LIST_BYTES: usize = 256_000_000;

/// The body, decompressed, refused once it passes `limit` bytes.
pub async fn read_body(mut response: Response, limit: usize) -> Result<Vec<u8>, HttpError> {
    let host = authority(response.url());
    let mut bytes = Vec::new();
    loop {
        let chunk = match response.chunk().await {
            Ok(Some(chunk)) => chunk,
            Ok(None) => break,
            // A body that broke off is no answer; one that came whole and does not decode
            // is the site's.
            Err(error) if error.is_decode() && NoAnswer::of(&error) == NoAnswer::Failed => {
                return Err(HttpError::Unreadable {
                    host,
                    error: error.without_url(),
                });
            }
            Err(error) => {
                return Err(HttpError::Request {
                    host,
                    through: None,
                    error: error.without_url(),
                });
            }
        };
        if bytes.len() + chunk.len() > limit {
            return Err(HttpError::TooLarge { host, limit });
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// `host:port`, never the userinfo, path or query.
pub(crate) fn authority(url: &reqwest::Url) -> String {
    let host = url.host_str().unwrap_or_default();
    match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    }
}

/// The shared client sends Secrets reqwest does not know to strip (`X-Api-Key`, a Sink's
/// headers, a login form re-sent on 307), so it follows a redirect only to the same scheme,
/// host and port, or from http to https on the same host's default ports.
fn same_place(from: &reqwest::Url, to: &reqwest::Url) -> bool {
    from.host_str() == to.host_str()
        && ((from.scheme() == to.scheme()
            && from.port_or_known_default() == to.port_or_known_default())
            || (from.scheme() == "http"
                && to.scheme() == "https"
                && from.port().is_none()
                && to.port().is_none()))
}

/// Not a variant of the crate's error: `attempt.error` takes a boxed std error.
#[derive(Debug, thiserror::Error)]
#[error("redirected to {0}")]
struct OtherHost(String);

/// A reqwest builder that trusts only the compiled-in Mozilla roots: the image is
/// `FROM scratch`, with no CA store to read. For clients outside [`HttpClient`], such
/// as OIDC's.
pub fn client_builder() -> Result<reqwest::ClientBuilder, HttpError> {
    let mut roots = Vec::with_capacity(webpki_root_certs::TLS_SERVER_ROOT_CERTS.len());
    for root in webpki_root_certs::TLS_SERVER_ROOT_CERTS {
        roots.push(Certificate::from_der(root).map_err(HttpError::Build)?);
    }
    Ok(reqwest::Client::builder()
        .tls_certs_only(roots)
        .user_agent(bowerbird_core::build::user_agent())
        // reqwest reads HTTP_PROXY and its kin, which send every host through one proxy:
        // only a Tracker names a proxy.
        .no_proxy())
}

/// A turn [`HttpClient::turn`] gave under a Rate limit, spent by one
/// [`HttpClient::send_in_turn`]: nothing else makes one, so no request skips the limit.
#[must_use]
pub struct Turn(CallPurpose);

impl Turn {
    /// A Tracker's turn says what its request is for.
    pub fn used_for(self, purpose: CallPurpose) -> Self {
        Self(purpose)
    }
}

/// The longest one whole request may take, answer included. It is read as each request is
/// sent, so a change holds from the next one on.
#[derive(Clone)]
pub struct RequestTimeout(Arc<dyn Fn() -> Duration + Send + Sync>);

impl RequestTimeout {
    pub fn new(read: impl Fn() -> Duration + Send + Sync + 'static) -> Self {
        Self(Arc::new(read))
    }

    pub fn get(&self) -> Duration {
        (self.0)()
    }
}

impl Default for RequestTimeout {
    fn default() -> Self {
        Self::new(|| DEFAULT_REQUEST_TIMEOUT)
    }
}

/// Shared by everything that calls out. Cloning shares the connection pool and the Rate limits.
#[derive(Clone)]
pub struct HttpClient {
    clients: Clients,
    rate_limiter: Arc<RateLimiter>,
    timeout: RequestTimeout,
    /// The proxy every request goes through, by its `host:port`, for errors to name.
    proxy: Option<Arc<str>>,
}

/// Whether a client reuses its connections.
#[derive(Clone, Copy)]
enum Connections {
    Pooled,
    /// Each request on a new connection.
    OneUse,
}

#[derive(Clone)]
struct Clients {
    shared: reqwest::Client,
    /// Follows no redirect: [`HttpClient::fetch_link`] follows them by hand.
    link: reqwest::Client,
    /// `link` held to [`AddressFilter::PUBLIC_ONLY`]. `None` through a proxy, which looks
    /// names up itself: no address is seen here.
    public: Option<reqwest::Client>,
}

/// [`HttpClient`]'s clients, through `proxy` if given.
fn clients(
    proxy: Option<&str>,
    connections: Connections,
    names: Names,
) -> Result<Clients, HttpError> {
    let builder = || -> Result<reqwest::ClientBuilder, HttpError> {
        let mut builder = client_builder()?
            .connect_timeout(CONNECT_TIMEOUT)
            // A Referer repeats the previous address, query and all: an Indexer's key
            // would reach whatever host it redirects to.
            .referer(false);
        if matches!(connections, Connections::OneUse) {
            builder = builder.pool_max_idle_per_host(0);
        }
        let Some(proxy) = proxy else {
            return Ok(builder);
        };
        let proxy = reqwest::Proxy::all(proxy).map_err(HttpError::Build)?;
        Ok(builder.proxy(proxy))
    };
    let shared = builder()?
        // A redirect to a magnet comes back as the 30x, not an error.
        .redirect(redirect::Policy::custom(|attempt| {
            let from = attempt.previous().last();
            if !matches!(attempt.url().scheme(), "http" | "https") {
                attempt.stop()
            } else if from.is_some_and(|from| !same_place(from, attempt.url())) {
                let url = attempt.url();
                let to = OtherHost(format!("{}://{}", url.scheme(), authority(url)));
                attempt.error(to)
            } else {
                redirect::Policy::default().redirect(attempt)
            }
        }))
        .build()
        .map_err(HttpError::Build)?;
    let link = builder()?
        .redirect(redirect::Policy::none())
        .build()
        .map_err(HttpError::Build)?;
    let public = if proxy.is_some() {
        None
    } else {
        let filtered = FilteredDns {
            filter: AddressFilter::PUBLIC_ONLY,
            names,
        };
        let public = builder()?
            .redirect(redirect::Policy::none())
            .dns_resolver(filtered)
            .build()
            .map_err(HttpError::Build)?;
        Some(public)
    };
    Ok(Clients {
        shared,
        link,
        public,
    })
}

/// As many as reqwest's default policy follows.
const MAX_REDIRECTS: usize = 10;

/// Real torrent files are kilobytes; a season pack's can reach a few MB.
const MAX_TORRENT_BYTES: usize = 16_000_000;

impl HttpClient {
    pub fn new() -> Result<Self, HttpError> {
        Self::looking_up(Names::System)
    }

    /// This client, and each made from it, with its requests held to `timeout`.
    #[must_use]
    pub fn timing_out_after(self, timeout: RequestTimeout) -> Self {
        Self { timeout, ..self }
    }

    /// [`HttpClient::new`] whose links off their Indexer's hosts find only `names`, each
    /// filtered as the addresses given and reached on loopback.
    #[cfg(any(test, feature = "testing"))]
    pub fn with_names(names: &[(&str, &[std::net::IpAddr])]) -> Result<Self, HttpError> {
        let names = (names.iter())
            .map(|(name, at)| ((*name).to_owned(), at.to_vec()))
            .collect();
        Self::looking_up(Names::StandIn(Arc::new(names)))
    }

    fn looking_up(names: Names) -> Result<Self, HttpError> {
        let clients = clients(None, Connections::Pooled, names)?;
        Ok(Self {
            clients,
            rate_limiter: Arc::new(RateLimiter::new(RateLimit::INDEXER, RATE_LIMIT_MAX_WAIT)),
            timeout: RequestTimeout::default(),
            proxy: None,
        })
    }

    /// [`HttpClient::new`] whose daily quotas count by `clock`.
    #[cfg(any(test, feature = "testing"))]
    pub fn at_clock(clock: crate::Clock) -> Result<Self, HttpError> {
        Ok(Self {
            rate_limiter: Arc::new(RateLimiter::with_clock(
                RateLimit::INDEXER,
                RATE_LIMIT_MAX_WAIT,
                clock,
            )),
            ..Self::new()?
        })
    }

    /// A direct client under the same Rate limits that sends each request on a new connection.
    pub(crate) fn one_use(&self) -> Result<Self, HttpError> {
        let clients = clients(None, Connections::OneUse, Names::System)?;
        Ok(Self {
            clients,
            rate_limiter: Arc::clone(&self.rate_limiter),
            timeout: self.timeout.clone(),
            proxy: None,
        })
    }

    /// This client with every request sent through the HTTP proxy at `proxy`, under the
    /// same Rate limits. An https request goes through a CONNECT tunnel, so TLS runs end
    /// to end with the far side. `proxy` is `http://host:port`, as
    /// `url_field::check_proxy` lets through.
    pub fn through(&self, proxy: &str) -> Result<Self, HttpError> {
        let clients = clients(Some(proxy), Connections::Pooled, Names::System)?;
        let named = proxy.trim_start_matches("http://").trim_end_matches('/');
        Ok(Self {
            clients,
            rate_limiter: Arc::clone(&self.rate_limiter),
            timeout: self.timeout.clone(),
            proxy: Some(named.into()),
        })
    }

    /// `None` is [`RateLimit::INDEXER`]. A key never set gets that too.
    pub fn set_rate_limit(&self, key: &RateLimitKey, limit: Option<RateLimit>) {
        self.rate_limiter.set_limit(key, limit);
    }

    /// The key's limit; the default if never set.
    pub fn rate_limit(&self, key: &RateLimitKey) -> RateLimit {
        self.rate_limiter.limit(key)
    }

    /// From now on each Indexer's Rate limit is read from and written ahead to `store`.
    /// Only the first call counts.
    pub fn keep_rate_limits(&self, store: Arc<dyn RateLimitStore>) {
        self.rate_limiter.keep_in(store);
    }

    /// From now on searches leave each Indexer's Feed the calls `paces` say it needs. Only
    /// the first call counts.
    pub fn follow_feed_paces(&self, paces: Arc<dyn FeedPaces>) {
        self.rate_limiter.follow_feed_paces(paces);
    }

    /// Stores every Indexer's Rate limit exactly, and gives no turn after: the last thing
    /// before the process ends.
    pub async fn settle_rate_limits(&self) {
        self.rate_limiter.settle().await;
    }

    /// How many of the calls left today a search leaves to `key`'s Feed.
    pub async fn kept_for_feed(&self, key: &RateLimitKey) -> u32 {
        self.rate_limiter.kept_for_feed(key).await
    }

    /// Today's count against `key`'s daily quota; `None` without one.
    pub async fn quota(&self, key: &RateLimitKey) -> Option<Quota> {
        self.rate_limiter.quota(key).await
    }

    /// Unix seconds until which `key`'s calls are refused: a pause, or its spent quota.
    pub async fn refused_until(&self, key: &RateLimitKey) -> Option<i64> {
        self.rate_limiter.refused_until(key).await
    }

    /// Why a search under `key` would be refused now, and until when, Unix seconds;
    /// `for_feed` as [`HttpClient::search_turn`] keeps its Feed's share.
    pub async fn search_held(
        &self,
        key: &RateLimitKey,
        for_feed: bool,
    ) -> Option<(NotSearched, i64)> {
        self.rate_limiter.search_held(key, for_feed).await
    }

    /// When `key`'s pause ends, Unix seconds; `None` while it is not paused. An error while
    /// its stored state cannot be read.
    pub async fn paused_until(&self, key: &RateLimitKey) -> Result<Option<i64>, RateLimitError> {
        self.rate_limiter.paused_until(key).await
    }

    /// Every service given a Rate limit or called since start.
    pub fn rate_limit_keys(&self) -> Vec<RateLimitKey> {
        self.rate_limiter.keys()
    }

    /// Send it with [`HttpClient::send`] or [`HttpClient::send_limited`]; its own `send` skips
    /// the Rate limit. A redirect to another host or port is an error.
    pub fn request(&self, method: Method, url: &str) -> RequestBuilder {
        self.clients.shared.request(method, url)
    }

    /// [`HttpClient::request`] that follows no redirect: the caller sees the 3xx. For a
    /// request whose every hop must be checked against an Indexer's hosts.
    pub fn request_unfollowed(&self, method: Method, url: &str) -> RequestBuilder {
        self.clients.link.request(method, url)
    }

    /// Under no Rate limit: for the download client and Jellyfin. Any status is a
    /// success here; check it.
    pub async fn send(&self, request: RequestBuilder) -> Result<Response, HttpError> {
        let (client, request) = request.build_split();
        let mut request = request?;
        *request.timeout_mut() = Some(self.timeout.get());
        client.execute(request).await.map_err(|error| {
            let mut error = HttpError::from(error);
            if let HttpError::Request { through, .. } = &mut error {
                *through = self.proxy.as_deref().map(str::to_owned);
            }
            error
        })
    }

    /// [`HttpClient::send`] after `key`'s turn. A 429 or a 503 with Retry-After pauses `key` and
    /// comes back as [`HttpError::RateLimited`]. Any other 5xx for a [`RateLimitKey::Metadata`]
    /// pauses it too, as [`HttpError::Failed`]. An Indexer's 503 with none pauses it and comes back as it
    /// is, as does a relay's 5xx, which pauses nothing.
    pub async fn send_limited(
        &self,
        key: &RateLimitKey,
        request: RequestBuilder,
    ) -> Result<Response, HttpError> {
        let turn = self.turn(key).await?;
        self.send_in_turn(turn, key, request).await
    }

    /// Waits for `key`'s turn under its Rate limit. A refusal here sent nothing.
    pub async fn turn(&self, key: &RateLimitKey) -> Result<Turn, HttpError> {
        Self::waited(key, self.rate_limiter.wait_turn(key)).await
    }

    /// [`HttpClient::turn`] for a search: refused too once only its Feed's share of the
    /// daily quota is left.
    pub async fn search_turn(&self, key: &RateLimitKey) -> Result<Turn, HttpError> {
        Self::waited(key, self.rate_limiter.wait_search_turn(key)).await
    }

    async fn waited(
        key: &RateLimitKey,
        turn: impl Future<Output = Result<(), RateLimitError>>,
    ) -> Result<Turn, HttpError> {
        let started = Instant::now();
        turn.await?;
        let waited = started.elapsed();
        // A turn given at once says nothing.
        if waited >= Duration::from_millis(1) {
            tracing::debug!(
                ?key,
                waited_ms = waited.as_millis(),
                "waited for the rate limit"
            );
        }
        Ok(Turn(CallPurpose::default()))
    }

    /// [`HttpClient::send_limited`] with the `turn` [`HttpClient::turn`] gave.
    pub async fn send_in_turn(
        &self,
        Turn(purpose): Turn,
        key: &RateLimitKey,
        request: RequestBuilder,
    ) -> Result<Response, HttpError> {
        let started = Instant::now();
        let response = self.send(request).await.inspect_err(|error| {
            key.count_sent(purpose, "failed");
            if let HttpError::Request { error, .. } = error
                && error.is_connect()
            {
                self.rate_limiter.refund(key);
            }
        })?;
        let status = response.status();
        tracing::debug!(
            ?key,
            %status,
            send_ms = started.elapsed().as_millis(),
            "rate-limited request"
        );
        let wait = response
            .headers()
            .get(RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(retry_after);
        let outcome = match status {
            StatusCode::TOO_MANY_REQUESTS => "rate_limited",
            StatusCode::SERVICE_UNAVAILABLE if wait.is_some() => "rate_limited",
            status if status.is_server_error() => "server_error",
            status if status.is_client_error() => "client_error",
            _ => "ok",
        };
        key.count_sent(purpose, outcome);
        let pause = match (status, wait) {
            // A zero wait pauses nothing but a Tracker; the caller sees the status like any other.
            (_, Some(Duration::ZERO)) if !matches!(key, RateLimitKey::Indexer(_)) => {
                return Ok(response);
            }
            (StatusCode::TOO_MANY_REQUESTS, wait) => wait,
            // Whose page a relay's 5xx is decides its pause: `MetadataClient` reads it.
            _ if matches!(key, RateLimitKey::Relay(_)) => return Ok(response),
            (StatusCode::SERVICE_UNAVAILABLE, Some(wait)) => Some(wait),
            (status, wait) if status.is_server_error() && key.backs_off_on_server_error() => {
                return Err(HttpError::Failed(self.pause(key, wait).await));
            }
            // Too busy or down, the site does not say which: left alone as after a 429, but the
            // caller reads the page, as only its Adapter knows what it answers.
            (StatusCode::SERVICE_UNAVAILABLE, None)
                if matches!(key, RateLimitKey::Indexer(_)) && !challenged(&response) =>
            {
                self.pause(key, None).await;
                return Ok(response);
            }
            _ => {
                if !status.is_server_error() {
                    self.rate_limiter.answered(key);
                }
                return Ok(response);
            }
        };
        Err(self.pause(key, pause).await.into())
    }

    /// Leaves `key` alone for `wait`, or the default pause.
    pub(crate) async fn pause(&self, key: &RateLimitKey, wait: Option<Duration>) -> RateLimitError {
        let paused = self.rate_limiter.pause(key, wait).await;
        tracing::warn!(%paused, "a service asked Bowerbird to slow down");
        paused
    }

    /// A Release's link fetched for its Indexer, as [`IndexerProtocol::fetch_link`] says:
    /// markers filled from `access`, every hop under `key`'s Rate limit. Redirects are
    /// followed by hand so `headers` (the Indexer's sign-in) go to the link's own origin
    /// alone; a redirect to a magnet ends there. Errors name hosts only, with `access`'s
    /// values marked. A hop whose URL `hosts` turns down leaves the Indexer's hosts: it goes to
    /// a public address alone, with no header, and not if it holds a key. A redirect holds one
    /// when it has one of `access`'s values: the site that wrote it knows any other already.
    ///
    /// [`IndexerProtocol::fetch_link`]: bowerbird_core::plugin::IndexerProtocol::fetch_link
    pub async fn fetch_link(
        &self,
        key: &RateLimitKey,
        access: &Access,
        link: &DownloadLink,
        headers: &HeaderMap,
        hosts: &(dyn Fn(&reqwest::Url) -> bool + Sync),
    ) -> Result<FetchedLink, OperationError> {
        let filled = access.fill(link)?;
        if filled.is_magnet() {
            return Ok(FetchedLink::Magnet(filled));
        }
        self.follow_link(key, access, &filled, headers, hosts)
            .await
            .map_err(|error| crate::redact_error(error, access))
    }

    async fn follow_link(
        &self,
        key: &RateLimitKey,
        access: &Access,
        link: &FilledLink,
        headers: &HeaderMap,
        hosts: &(dyn Fn(&reqwest::Url) -> bool + Sync),
    ) -> Result<FetchedLink, OperationError> {
        let first = reqwest::Url::parse(link.expose()).map_err(|_| {
            OperationError::new(ErrorKind::InvalidInput, "the release link is not a URL")
        })?;
        let mut url = first.clone();
        // Once a link left the hosts, another site chose every address after.
        let mut left = false;
        for hop in 0..=MAX_REDIRECTS {
            let on_hosts = hosts(&url);
            left |= !on_hosts;
            let client = if on_hosts {
                &self.clients.link
            } else {
                let keyless = match hop {
                    0 => off_hosts::keyless(&url, access),
                    _ => !access.is_in_url(url.as_str()),
                };
                let Some(client) = self.clients.public.as_ref().filter(|_| keyless) else {
                    return Err(link_went(&url, access, "not one of the tracker's hosts"));
                };
                if let Some(why) = AddressFilter::PUBLIC_ONLY.refused_host(&url) {
                    return Err(link_went(&url, access, why));
                }
                client
            };
            let mut request = client.request(Method::GET, url.clone());
            if !left && url.origin() == first.origin() {
                request = request.headers(headers.clone());
            }
            let turn = self.turn(key).await?.used_for(CallPurpose::TorrentFile);
            let response = (self.send_in_turn(turn, key, request).await).map_err(|error| {
                let refused = match &error {
                    HttpError::Request { error, .. } => filtered_dns::refused(error),
                    _ => None,
                };
                match refused {
                    Some(why) => link_went(&url, access, why),
                    None => error.into(),
                }
            })?;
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
                            "the release link redirected to neither a URL nor a magnet",
                        ));
                    }
                }
            }
            if !status.is_success() {
                return Err(link_refused(&response, on_hosts));
            }
            return read_torrent(response).await;
        }
        Err(OperationError::new(
            ErrorKind::Unavailable,
            format!("the release link redirected more than {MAX_REDIRECTS} times"),
        ))
    }
}

/// A link or its redirect that may not go to `url`, which is `what`.
fn link_went(url: &reqwest::Url, access: &Access, what: &str) -> OperationError {
    let origin = url.origin().ascii_serialization();
    let message = if access.is_in(&origin) {
        "the release link went to a host that holds one of the tracker's secrets".to_owned()
    } else {
        format!("the release link went to {origin}, which is {what}")
    };
    OperationError::new(ErrorKind::InvalidInput, message)
}

/// The body as a torrent file, refused past [`MAX_TORRENT_BYTES`] so a misbehaving
/// Indexer cannot fill memory.
async fn read_torrent(response: Response) -> Result<FetchedLink, OperationError> {
    match read_body(response, MAX_TORRENT_BYTES).await {
        Ok(bytes) => Ok(FetchedLink::Torrent(TorrentFile(bytes))),
        Err(HttpError::TooLarge { .. }) => Err(OperationError::new(
            ErrorKind::InvalidInput,
            format!(
                "the release link gave more than {}, too much for a torrent file",
                Size::from_bytes(MAX_TORRENT_BYTES as u64)
            ),
        )),
        Err(error) => Err(error.into()),
    }
}

/// Cloudflare's header on a page it put in front of the site.
pub const MITIGATED: &str = "cf-mitigated";

/// What to do about a challenge page, wherever one answers.
pub const CHALLENGE_HINT: &str = "ask the site to let Bowerbird past its browser check";

fn challenged(response: &Response) -> bool {
    let mitigated = response.headers().get(MITIGATED);
    is_challenge(mitigated.and_then(|value| value.to_str().ok()))
}

/// Whether a page is a challenge, by its [`MITIGATED`] header. Cloudflare sends one as a
/// 403, but it refuses a robot, not the key, so it never reaches [`refuses_the_key`].
pub fn is_challenge(mitigated: Option<&str>) -> bool {
    mitigated.is_some_and(|value| value.trim().eq_ignore_ascii_case("challenge"))
}

/// A 401 or 403 that is no [`is_challenge`]: the site refused who is asking, so the key or
/// session is at fault.
pub fn refuses_the_key(status: StatusCode) -> bool {
    matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN)
}

/// A 4xx that recurs until a person acts. 408 and 429 are the site asking for patience
/// and fix themselves, as a 5xx does.
pub fn refused_for_good(status: StatusCode) -> bool {
    status.is_client_error()
        && status != StatusCode::REQUEST_TIMEOUT
        && status != StatusCode::TOO_MANY_REQUESTS
}

/// A wrong or expired key is the Indexer's fault, not the Release's: `forbidden`. Any
/// other 4xx `refused_for_good` means the link expired or was removed, and retrying it
/// every poll would never end. The messages name no Release: the Engine says so once per
/// reason. A challenge is the site down to Bowerbird: retried. Off the Indexer's hosts no key
/// was sent, so there a 401 or 403 is the link's fault too.
fn link_refused(response: &Response, on_hosts: bool) -> OperationError {
    let error = HttpError::answered(response);
    let HttpError::Status { status, .. } = error else {
        return error.into();
    };
    if on_hosts && refuses_the_key(status) {
        return OperationError::new(ErrorKind::Forbidden, UNAUTHORIZED)
            .with_hint("check the tracker's key");
    }
    if refused_for_good(status) {
        return OperationError::new(
            ErrorKind::InvalidInput,
            format!("the tracker refused the link: {error}"),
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
    use axum::Router;
    use axum::response::IntoResponse as _;
    use axum::routing::get;

    use super::*;

    #[test]
    fn the_compiled_in_roots_load() {
        HttpClient::new().unwrap();
    }

    /// The answer starts at once and never ends: its body counts too.
    #[tokio::test]
    async fn a_request_ends_at_the_timeout_in_force_when_it_is_sent() {
        let endless = get(|| async {
            let first = futures::stream::iter([Ok::<_, std::io::Error>("{")]);
            let body = futures::StreamExt::chain(first, futures::stream::pending());
            axum::body::Body::from_stream(body)
        });
        let url = serve(Router::new().route("/", endless)).await;
        let allowed = Arc::new(std::sync::Mutex::new(Duration::from_millis(50)));
        let read = Arc::clone(&allowed);
        let client = HttpClient::new()
            .unwrap()
            .timing_out_after(RequestTimeout::new(move || *read.lock().unwrap()));
        let clones = [client.clone(), client.one_use().unwrap()];
        for allowed_now in [50, 400] {
            *allowed.lock().unwrap() = Duration::from_millis(allowed_now);
            for client in &clones {
                let started = Instant::now();
                let answer = client.send(client.request(Method::GET, &url)).await;
                let error = read_body(answer.unwrap(), MAX_BODY_BYTES)
                    .await
                    .unwrap_err();
                let least = Duration::from_millis(allowed_now);
                assert!((least..least + Duration::from_secs(10)).contains(&started.elapsed()));
                assert!(matches!(&error, HttpError::Request { error, .. } if error.is_timeout()));
            }
        }
    }

    /// The live `indexer_test` once said only "error sending request".
    #[tokio::test]
    async fn a_refused_connection_names_its_cause_but_not_the_key() {
        let address = crate::testing::REFUSING;
        let client = HttpClient::new().unwrap();
        let url = format!("http://{address}/api?t=search&apikey=s3cr3t");
        let error = client
            .send(client.request(Method::GET, &url))
            .await
            .unwrap_err();
        let error = OperationError::from(error);
        let message = error.message.to_lowercase();
        assert_eq!(message, format!("refused · {address}"));
        let hint = error.hint.unwrap_or_default();
        assert!(hint.contains("nothing listens"), "{hint}");
        assert!(!format!("{message}{hint}").contains("s3cr3t"));
    }

    /// A site out of reach spends no quota; one that answers, even 500, does.
    #[tokio::test]
    async fn a_call_that_never_connects_spends_no_quota() {
        let address = crate::testing::REFUSING;
        let client = HttpClient::new().unwrap();
        let limit = RateLimit {
            daily: Some(bowerbird_core::Frequency::new(
                2,
                bowerbird_core::Span::days(1),
            )),
            ..RateLimit::per_minute(6000, 100)
        };
        client.set_rate_limit(&key(), Some(limit));
        let unreachable = format!("http://{address}/");
        for _ in 0..3 {
            let error = client
                .send_limited(&key(), client.request(Method::GET, &unreachable))
                .await
                .unwrap_err();
            assert!(matches!(error, HttpError::Request { .. }), "{error}");
        }
        assert_eq!(client.quota(&key()).await.unwrap().left(), 2);

        let failing = Router::new().route("/", get(|| async { StatusCode::INTERNAL_SERVER_ERROR }));
        let base = serve(failing).await;
        let answered = client
            .send_limited(&key(), client.request(Method::GET, &base))
            .await
            .unwrap();
        assert_eq!(answered.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let quota = client.quota(&key()).await.unwrap();
        assert_eq!((quota.used, quota.left()), (1, 1));
    }

    /// A few hundred bytes on the wire that inflate past the cap.
    #[tokio::test]
    async fn a_body_is_capped_after_it_inflates() {
        use std::io::Write as _;
        let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
        gzip.write_all(&[b'['; 1024 * 1024]).unwrap();
        let wire = gzip.finish().unwrap();
        assert!(wire.len() < 8 * 1024);
        let app = Router::new().route(
            "/",
            get(move || async move { ([(axum::http::header::CONTENT_ENCODING, "gzip")], wire) }),
        );
        let base = serve(app).await;
        let client = HttpClient::new().unwrap();
        let get = || client.send(client.request(Method::GET, &base));
        let error = read_body(get().await.unwrap(), 64 * 1024)
            .await
            .unwrap_err();
        assert!(matches!(error, HttpError::TooLarge { limit, .. } if limit == 64 * 1024));
        let whole = read_body(get().await.unwrap(), 2 * 1024 * 1024).await;
        assert_eq!(whole.unwrap().len(), 1024 * 1024);
    }

    async fn serve(app: Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        base
    }

    fn link_client() -> HttpClient {
        let client = HttpClient::new().unwrap();
        let fast = RateLimit::per_minute(6000, 100);
        client.set_rate_limit(&key(), Some(fast));
        client
    }

    fn key() -> RateLimitKey {
        RateLimitKey::Indexer(bowerbird_core::id::IndexerId::new("test"))
    }

    /// Set in the child [`no_client_reads_the_proxy_environment`] starts.
    const PROXY_ENV_CHILD: &str = "BOWERBIRD_TEST_PROXY_ENV_CHILD";

    /// Reqwest would send every host through `HTTPS_PROXY` and its kin. The variables
    /// are set in a child process: setting them here would reach every other test.
    #[tokio::test]
    async fn no_client_reads_the_proxy_environment() {
        if std::env::var_os(PROXY_ENV_CHILD).is_some() {
            let client = HttpClient::new().unwrap();
            let plain = client_builder().unwrap().build().unwrap();
            for url in ["http://tracker.invalid/", "https://tracker.invalid/"] {
                let _ = client.send(client.request(Method::GET, url)).await;
                let _ = plain.get(url).send().await;
            }
            return;
        }
        let proxy = crate::testing::StandInProxy::start(None).await.unwrap();
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        child
            .args([
                "--exact",
                "http_client::tests::no_client_reads_the_proxy_environment",
            ])
            .env(PROXY_ENV_CHILD, "1")
            .env_remove("NO_PROXY")
            .env_remove("no_proxy");
        for name in [
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "ALL_PROXY",
            "http_proxy",
            "https_proxy",
            "all_proxy",
        ] {
            child.env(name, &proxy.url);
        }
        let status = tokio::task::spawn_blocking(move || child.status())
            .await
            .unwrap()
            .unwrap();
        assert!(status.success(), "the child failed: {status}");
        assert_eq!(proxy.asked(), Vec::<String>::new());
    }

    /// An https request opens a CONNECT tunnel to its own host, and TLS starts with that
    /// host's name inside it: the proxy never sees the hello.
    #[tokio::test]
    async fn an_https_request_tunnels_to_its_host_and_tls_runs_inside() {
        let far = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let to = far.local_addr().unwrap();
        let hello = tokio::spawn(async move {
            use tokio::io::AsyncReadExt as _;
            let (mut stream, _) = far.accept().await.unwrap();
            let mut bytes = vec![0; 4096];
            let read = stream.read(&mut bytes).await.unwrap();
            bytes.truncate(read);
            bytes
        });
        let proxy = crate::testing::StandInProxy::start(Some(to)).await.unwrap();
        let client = HttpClient::new().unwrap().through(&proxy.url).unwrap();
        let request = client.request(Method::GET, "https://tracker.invalid/feed");
        client.send(request).await.unwrap_err();
        assert_eq!(proxy.asked(), ["CONNECT tracker.invalid:443"]);
        let hello = hello.await.unwrap();
        assert_eq!(hello.first(), Some(&0x16), "a TLS handshake record");
        let named = hello.windows(15).any(|bytes| bytes == b"tracker.invalid");
        assert!(named, "the hello names the far host");
    }

    /// A proxy that is down or will not open the tunnel is named, and the call spends no
    /// quota: it never reached the site.
    #[tokio::test]
    async fn a_proxy_down_or_refusing_is_named_and_spends_nothing() {
        let address = crate::testing::REFUSING;
        let down = format!("http://{address}");
        let refusing = crate::testing::StandInProxy::start(None).await.unwrap();
        let shared = link_client();
        let limit = RateLimit {
            daily: Some(bowerbird_core::Frequency::new(
                1,
                bowerbird_core::Span::days(1),
            )),
            ..RateLimit::per_minute(6000, 100)
        };
        shared.set_rate_limit(&key(), Some(limit));
        for (proxy, hint) in [
            (&down, "nothing listens"),
            (&refusing.url, "would not reach"),
        ] {
            let client = shared.through(proxy).unwrap();
            let request = client.request(Method::GET, "https://tracker.invalid/");
            let error = client.send_limited(&key(), request).await.unwrap_err();
            let error = OperationError::from(error);
            assert_eq!(error.kind, ErrorKind::Unavailable);
            let address = proxy.trim_start_matches("http://");
            assert_eq!(error.message, "refused · tracker.invalid", "{error:?}");
            let said = error.hint.unwrap_or_default();
            assert!(said.contains(hint) && said.contains(address), "{said}");
        }
        assert_eq!(refusing.asked(), ["CONNECT tracker.invalid:443"]);
        assert_eq!(shared.quota(&key()).await.unwrap().left(), 1);
    }

    /// A proxied client counts against the same Rate limits as the one it came from.
    #[tokio::test]
    async fn a_proxied_client_shares_the_rate_limits() {
        let shared = link_client();
        let proxied = shared.through("http://127.0.0.1:9").unwrap();
        let limit = RateLimit::per_minute(7, 3);
        proxied.set_rate_limit(&key(), Some(limit));
        assert_eq!(shared.rate_limit(&key()), limit);
    }

    /// A link may answer with a redirect to a magnet. The key goes out filled, in the path as
    /// in the query.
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
            .fetch_link(&key(), &access, &link, &HeaderMap::new(), &|_| true)
            .await
            .unwrap();
        let FetchedLink::Magnet(got) = fetched else {
            panic!("{fetched:?}")
        };
        assert_eq!(got.expose(), magnet);
    }

    /// A host is lowercased, so its case hides a value in it.
    #[tokio::test]
    async fn a_redirect_to_a_host_that_holds_a_value_is_refused_without_naming_it() {
        let base = serve(Router::new().route(
            "/dl",
            get(|| async {
                (
                    axum::http::StatusCode::FOUND,
                    [(axum::http::header::LOCATION, "http://S3cR3t.example/file")],
                )
            }),
        ))
        .await;
        let access = Access::default().with("api_key", "S3cR3t");
        let link = DownloadLink::marked(&format!("{base}/dl"), &access);
        let own = |url: &reqwest::Url| url.host_str() == Some("127.0.0.1");
        let error = link_client()
            .fetch_link(&key(), &access, &link, &HeaderMap::new(), &own)
            .await
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::InvalidInput, "{error:?}");
        let shown = format!("{error:?}").to_lowercase();
        assert!(!shown.contains("s3cr3t"), "{error:?}");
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
            .fetch_link(&key(), &access, &link, &headers, &|_| true)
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

    /// The shapes qBittorrent's login and an Arr import send: a 307 to another port
    /// would re-send each whole.
    #[tokio::test]
    async fn a_redirect_elsewhere_carries_no_secret_there() {
        let reached: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
        let elsewhere = serve(Router::new().fallback({
            let reached = Arc::clone(&reached);
            move |request: axum::extract::Request| async move {
                reached.lock().unwrap().push(format!("{request:?}"));
            }
        }))
        .await;
        let home = serve(
            Router::new().fallback(move |uri: axum::http::Uri| async move {
                let to = format!("{elsewhere}{uri}");
                (
                    axum::http::StatusCode::TEMPORARY_REDIRECT,
                    [(axum::http::header::LOCATION, to)],
                )
            }),
        )
        .await;
        let client = HttpClient::new().unwrap();
        let requests = [
            client
                .request(Method::POST, &format!("{home}/api/v2/auth/login"))
                .header("Content-Type", "application/x-www-form-urlencoded")
                .body("username=admin&password=s3cr3t"),
            client
                .request(Method::GET, &format!("{home}/api/v3/movie"))
                .header("X-Api-Key", "s3cr3t"),
            client
                .request(Method::POST, &format!("{home}/hook"))
                .header("X-Token", "s3cr3t")
                .json(&serde_json::json!({"event": "grabbed"})),
        ];
        for request in requests {
            let error = client.send(request).await.unwrap_err();
            let message = error.to_string();
            assert!(message.contains("redirected to http://"), "{message}");
        }
        assert_eq!(*reached.lock().unwrap(), Vec::<String>::new());
    }

    #[test]
    fn a_redirect_stays_on_its_host_or_moves_to_https() {
        let url = |text: &str| reqwest::Url::parse(text).unwrap();
        let same = |from: &str, to: &str| same_place(&url(from), &url(to));
        assert!(same("http://qb:8080/a", "http://qb:8080/b"));
        assert!(same("http://qb/a", "https://qb/a"));
        assert!(same("https://qb/a", "https://qb:443/b"));
        assert!(!same("http://qb:8080/a", "http://qb:9090/a"));
        assert!(!same("http://qb:8080/a", "https://qb:8443/a"));
        assert!(!same("https://qb/a", "http://qb/a"));
        assert!(!same("http://qb/a", "http://sso.example/login"));
    }

    /// A 4xx is the Release's fault and refuses it, but 401 and 403 are the
    /// Indexer's; anything else is retried. No message holds the key.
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
                .fetch_link(&key(), &access, &link, &HeaderMap::new(), &|_| true)
                .await
                .unwrap_err();
            assert_eq!(error.kind, kind, "{status}: {error:?}");
            assert!(!format!("{error:?}").contains("s3cr3t"), "{error:?}");
        }
    }

    /// A Cloudflare challenge is a 403 that says nothing of the key: the site is
    /// down to Bowerbird, so the link is retried.
    #[tokio::test]
    async fn a_link_answering_a_challenge_is_retried_not_refused() {
        let base = serve(Router::new().route(
            "/dl",
            get(|| async {
                (
                    axum::http::StatusCode::FORBIDDEN,
                    [(MITIGATED, "challenge")],
                    "Just a moment...",
                )
            }),
        ))
        .await;
        let access = Access::default();
        let link = DownloadLink::marked(&format!("{base}/dl"), &access);
        let error = link_client()
            .fetch_link(&key(), &access, &link, &HeaderMap::new(), &|_| true)
            .await
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Unavailable, "{error:?}");
        assert!(
            error.message.ends_with("asks for a browser check"),
            "{error:?}"
        );
    }
}
