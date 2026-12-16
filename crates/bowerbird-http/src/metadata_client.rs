use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use bowerbird_cache::{CacheError, Caches, FileCache};
use bowerbird_core::plugin::{MetadataSourceName, is_past_the_cache};
use bowerbird_core::{ErrorKind, Frequency, OperationError};
use reqwest::{Method, RequestBuilder, StatusCode, Url};
use serde::de::DeserializeOwned;

use crate::http_client::authority;
use crate::{HttpClient, HttpError, MAX_BODY_BYTES, RateLimit, RateLimitKey, read_body};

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

#[derive(Clone, Copy)]
enum Via {
    Direct,
    /// A relay, which holds the upstream keys, and the upstream behind it.
    Relay(Option<MetadataSourceName>),
}

/// The relay's own limit for one client, 2 calls a second (#2108, section 2).
const RELAY_RATE_LIMIT: RateLimit = RateLimit::per_minute(120, 20);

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

    /// Calls to the relay at `address`, under `upstream`'s path there (`/tmdb`), or the
    /// relay's own paths with none. Each address has its own Rate limit, so a pause at one
    /// leaves the next free. Every relayed client shares the one `cache`.
    pub fn relayed(
        http: HttpClient,
        cache: FileCache,
        address: &str,
        upstream: Option<MetadataSourceName>,
    ) -> Self {
        let address = address.trim_end_matches('/');
        let key = RateLimitKey::Relay(address.to_owned());
        http.set_rate_limit(&key, Some(RELAY_RATE_LIMIT));
        let path = upstream.map(|name| format!("/{name}")).unwrap_or_default();
        Self {
            name: MetadataSourceName::Relay,
            http,
            cache,
            url: format!("{address}{path}"),
            key,
            sent: AtomicU64::new(0),
            via: Via::Relay(upstream),
        }
    }

    /// Requests that went past the cache since start, refused ones included.
    pub fn requests_sent(&self) -> u64 {
        self.sent.load(Ordering::Relaxed)
    }

    /// Its Rate limit's `calls` now.
    pub fn calls_allowed(&self) -> Frequency {
        self.http.rate_limit(&self.key).calls
    }

    pub async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        params: &[(&str, String)],
        source_key: Option<SourceKey<'_>>,
    ) -> Result<T, OperationError> {
        let body = self.body(path, params, source_key).await?;
        serde_json::from_slice(&body).map_err(|error| self.unreadable(error))
    }

    pub fn unreadable(&self, error: serde_json::Error) -> OperationError {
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
        let url = self.url(path, &[])?;
        let request = self.http.request(Method::POST, url.as_str()).json(json);
        let body = self.send(path, request).await?;
        serde_json::from_slice(&body).map_err(|error| self.unreadable(error))
    }

    fn url(&self, path: &str, params: &[(&str, String)]) -> Result<Url, OperationError> {
        let mut url = Url::parse(&format!("{}{path}", self.url)).map_err(|error| {
            OperationError::new(
                ErrorKind::Internal,
                format!("{} URL: {error}", self.name.label()),
            )
            .with_hint(format!("check {}.url", self.name.as_str()))
        })?;
        if !params.is_empty() {
            url.query_pairs_mut().extend_pairs(params);
        }
        Ok(url)
    }

    /// Only success bodies are cached; a cache write failure is logged and the body
    /// still returned. Inside [`bowerbird_core::plugin::past_the_cache`] the cache answers nothing.
    async fn body(
        &self,
        path: &str,
        params: &[(&str, String)],
        source_key: Option<SourceKey<'_>>,
    ) -> Result<Vec<u8>, OperationError> {
        let mut url = self.url(path, params)?;
        let cache_key = url.to_string();
        let cached = if is_past_the_cache() {
            None
        } else {
            self.cache.get(&cache_key).await
        };
        if let Some(body) = cached {
            metrics::counter!("bowerbird_metadata_requests_total", "source" => self.name.as_str(), "answer" => "cache")
                .increment(1);
            return Ok(body);
        }
        // No key of Bowerbird's ever reaches a relay.
        // #2134: the relay token header is attached here.
        let source_key = match self.via {
            Via::Direct => source_key,
            Via::Relay(_) => None,
        };
        let request = match source_key {
            None => self.http.request(Method::GET, url.as_str()),
            Some(SourceKey::Query(name, value)) => {
                url.query_pairs_mut().append_pair(name, value);
                self.http.request(Method::GET, url.as_str())
            }
            Some(SourceKey::Bearer(token)) => self
                .http
                .request(Method::GET, url.as_str())
                .bearer_auth(token),
        };
        let body = self.send(path, request).await?;
        if let Err(error) = self.cache.put(&cache_key, body.clone()).await {
            tracing::warn!(%error, "file cache write failed");
        }
        Ok(body)
    }

    /// The body of a success answer.
    async fn send(&self, path: &str, request: RequestBuilder) -> Result<Vec<u8>, OperationError> {
        let source = self.name.as_str();
        self.sent.fetch_add(1, Ordering::Relaxed);
        let sent = self.http.send_limited(&self.key, request).await;
        // The Rate limit refuses without sending while the source is paused or spent.
        let answer = match &sent {
            Err(HttpError::RateLimited(_)) => "refused",
            _ => "network",
        };
        metrics::counter!("bowerbird_metadata_requests_total", "source" => source, "answer" => answer)
            .increment(1);
        let response = sent.map_err(|error| self.failed(error, path))?;
        let status = response.status();
        if !status.is_success() {
            let error = HttpError::answered(&response);
            if let Via::Relay(upstream) = self.via {
                let host = authority(response.url());
                if let Some(refusal) = relay_refusal(response).await {
                    return Err(relay_refused(upstream, &host, status, &refusal.error, path));
                }
            }
            return Err(self.failed(error, path));
        }
        read_body(response, MAX_BODY_BYTES)
            .await
            .map_err(|error| self.failed(error, path))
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
                    MetadataSourceName::Skyhook => "set metadata.shows to tmdb while it refuses",
                    MetadataSourceName::RadarrMetadata => {
                        "set metadata.films to tmdb while it refuses"
                    }
                    MetadataSourceName::Tvdb => "check tvdb.api_key and tvdb.pin",
                    MetadataSourceName::Relay => "check relay.addresses",
                })
            }
            _ => error.into(),
        }
    }
}

/// A refusal the relay makes itself. Upstream answers pass through byte for byte, and
/// neither TMDB's nor TheTVDB's error body is this one field alone.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RelayRefusal {
    error: String,
}

/// Far more than any refusal of the relay's; an upstream's error page is not read whole.
const RELAY_REFUSAL_BYTES: usize = 1024;

async fn relay_refusal(response: reqwest::Response) -> Option<RelayRefusal> {
    let body = read_body(response, RELAY_REFUSAL_BYTES).await.ok()?;
    serde_json::from_slice(&body).ok()
}

/// The relay turned the call down without asking `upstream`: never a Title's absence, so
/// the next address or the own key is asked. Its 429 and 5xx usually do not get here: the
/// Rate limit pauses the address for them.
fn relay_refused(
    upstream: Option<MetadataSourceName>,
    host: &str,
    status: StatusCode,
    reason: &str,
    path: &str,
) -> OperationError {
    let status = status.as_str();
    let at = match upstream {
        Some(upstream) => format!("{} {path}", upstream.label()),
        None => path.to_owned(),
    };
    let message = match reason {
        "unknown_path" => format!("{host} does not serve {at}"),
        "query" => format!("{host} does not take Bowerbird's query for {at}"),
        _ => format!("{host} refused {at}: {status} {reason}"),
    };
    let hint = match upstream {
        Some(upstream) => format!("check relay.addresses, or set {upstream}.api_key"),
        None => "check relay.addresses".to_owned(),
    };
    OperationError::new(ErrorKind::Forbidden, message).with_hint(hint)
}

#[cfg(test)]
#[allow(
    clippy::disallowed_methods,
    reason = "tests set up and remove their own files"
)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    use axum::Router;
    use axum::routing::get;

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

    /// #1770: past the cache, a get asks the service and caches what it answers.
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
            MetadataSourceName::Skyhook,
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

    /// #573: the worker retries a Title when the pause ends, so the error says when.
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
            MetadataSourceName::Skyhook,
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
}
