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
    #[error("{0}")]
    Request(reqwest::Error),
    #[error("{host} answered {status}")]
    Status { host: String, status: StatusCode },
}

impl bowerbird_settings::SettingsSection for HttpSettings {
    const KEY: &'static str = "http";
}

/// A far side that is down or refuses is `unavailable`, whatever the status.
impl From<HttpError> for OperationError {
    fn from(error: HttpError) -> Self {
        let kind = match error {
            HttpError::Build(_) => ErrorKind::Internal,
            HttpError::Request(_) | HttpError::Status { .. } => ErrorKind::Unavailable,
        };
        OperationError::new(kind, error.to_string())
    }
}

impl From<reqwest::Error> for HttpError {
    fn from(error: reqwest::Error) -> Self {
        Self::Request(error.without_url())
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

    /// GET through `cache`, keyed by URL. Only success bodies are kept; a cache write
    /// failure is logged and the body still returned.
    pub async fn get_cached(&self, cache: &FileCache, url: &str) -> Result<Vec<u8>, HttpError> {
        if let Some(body) = cache.get(url).await {
            return Ok(body);
        }
        let response = self.send(self.request(Method::GET, url)).await?;
        let status = response.status();
        if !status.is_success() {
            let host = response.url().host_str().unwrap_or_default().to_owned();
            return Err(HttpError::Status { host, status });
        }
        let body = response.bytes().await?.to_vec();
        if let Err(error) = cache.put(url, body.clone()).await {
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

        let client = HttpClient::new(&http).unwrap();
        let cache = Caches::new(settings.clone())
            .file_cache("test", ttl)
            .unwrap();
        assert_eq!(client.get_cached(&cache, &url).await.unwrap(), b"body");
        assert_eq!(client.get_cached(&cache, &url).await.unwrap(), b"body");

        // A restart: new client, new caches, same directory.
        let client = HttpClient::new(&http).unwrap();
        let cache = Caches::new(settings).file_cache("test", ttl).unwrap();
        assert_eq!(client.get_cached(&cache, &url).await.unwrap(), b"body");

        assert_eq!(hits.load(Ordering::SeqCst), 1, "one network hit in total");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
