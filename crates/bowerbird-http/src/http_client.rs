use std::sync::Arc;
use std::time::Duration;

use bowerbird_cache::FileCache;
use bowerbird_core::{ErrorKind, OperationError};
use reqwest::{Certificate, Method, RequestBuilder, Response, StatusCode, redirect};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::host_rate_limit::HostRateLimit;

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
}

impl Default for HttpSettings {
    fn default() -> Self {
        Self {
            connect_timeout_seconds: 10,
            timeout_seconds: 30,
            per_host_interval_ms: 500,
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
    crate::redact(&parts.join(": "))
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
            HttpError::Request { .. } | HttpError::Status { .. } => ErrorKind::Unavailable,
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

/// Shared by everything that calls out. Cloning shares the connection pool and the
/// rate limit.
#[derive(Clone)]
pub struct HttpClient {
    client: reqwest::Client,
    rate_limit: Arc<HostRateLimit>,
}

impl HttpClient {
    pub fn new(settings: &HttpSettings) -> Result<Self, HttpError> {
        let client = client_builder()?
            .connect_timeout(Duration::from_secs(settings.connect_timeout_seconds))
            .timeout(Duration::from_secs(settings.timeout_seconds))
            // Indexers (Prowlarr among them) redirect a download link to a magnet; hand
            // that 30x back so the caller can read the Location, instead of an error.
            .redirect(redirect::Policy::custom(|attempt| {
                if matches!(attempt.url().scheme(), "http" | "https") {
                    redirect::Policy::default().redirect(attempt)
                } else {
                    attempt.stop()
                }
            }))
            .build()
            .map_err(HttpError::Build)?;
        Ok(Self {
            client,
            rate_limit: Arc::new(HostRateLimit::new(Duration::from_millis(
                settings.per_host_interval_ms,
            ))),
        })
    }

    /// Send it with [`HttpClient::send`]; its own `send` skips the rate limit.
    pub fn request(&self, method: Method, url: &str) -> RequestBuilder {
        self.client.request(method, url)
    }

    /// Waits for the host's turn. Any status is a success here; check it.
    pub async fn send(&self, request: RequestBuilder) -> Result<Response, HttpError> {
        let request = request.build()?;
        let host = request.url().host_str().unwrap_or_default().to_owned();
        self.rate_limit.wait_turn(&host).await;
        Ok(self.client.execute(request).await?)
    }

    /// Sends `request` unless `cache` holds `key`. The key must not hold a credential:
    /// it names a file on disk. Only success bodies are kept; a cache write failure is
    /// logged and the body still returned.
    pub async fn get_cached(
        &self,
        cache: &FileCache,
        key: &str,
        request: RequestBuilder,
    ) -> Result<Vec<u8>, HttpError> {
        if let Some(body) = cache.get(key).await {
            return Ok(body);
        }
        let response = self.send(request).await?;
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
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use axum::Router;
    use axum::routing::get;
    use bowerbird_cache::{CacheSettings, Caches};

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
                client.get_cached(&cache, &url, request).await.unwrap()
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
}
