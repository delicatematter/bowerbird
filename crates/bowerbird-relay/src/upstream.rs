use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hyper::body::Bytes;
use reqwest::header::{
    ACCEPT, ACCEPT_ENCODING, AUTHORIZATION, CONTENT_ENCODING, CONTENT_TYPE, ETAG,
    IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED,
};

use crate::config::{Attach, PathRule, UpstreamConfig};
use crate::limit::RateLimit;
use crate::names::UpstreamName;
use crate::plaintext::Plaintext;

/// TMDB API Terms of Use (2023-10-20), section 1.C: no one may "Cache, for longer than
/// 6 months, any information obtained through or from TMDB". 180 days stays under it.
pub const TMDB_MAX_LIFETIME: Duration = Duration::from_secs(180 * 86_400);

/// The hard limit for an upstream whose terms state none.
pub const DEFAULT_MAX_LIFETIME: Duration = Duration::from_secs(365 * 86_400);

#[derive(Debug, thiserror::Error)]
pub enum KeyError {
    #[error("upstream {upstream}: cannot read key_file: {source}")]
    File {
        upstream: String,
        source: std::io::Error,
    },
    #[error("upstream {upstream}: the key is empty")]
    Empty { upstream: String },
}

/// Display never holds the address, so a key in a query cannot reach a log.
#[derive(Debug, Clone, thiserror::Error)]
pub enum FetchError {
    #[error("timed out")]
    Timeout,
    #[error("unreachable: {0}")]
    Unreachable(String),
    #[error("answer larger than {0} bytes")]
    TooLarge(u64),
    #[error("answered a redirect")]
    Redirect,
    #[error("answered in an encoding other than gzip")]
    Encoding,
    #[error("sign-in refused with status {0}")]
    Login(u16),
    #[error("sign-in answer had no token")]
    LoginAnswer,
}

#[derive(Debug, Default, Clone)]
pub struct Conditional {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

pub struct Fetched {
    pub status: u16,
    pub content_type: Option<String>,
    /// `gzip` or none. The body is stored as the upstream sent it.
    pub content_encoding: Option<String>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub body: Bytes,
}

pub struct About {
    pub attribution: String,
    pub terms: String,
    pub link: String,
}

enum KeyAttach {
    Bearer,
    Login {
        path: String,
        pin: Option<Plaintext>,
    },
}

/// A sign-in answers one token.
const MAX_SIGN_IN: u64 = 64 << 10;

// TheTVDB's tokens last a month; renewing earlier avoids a refused call at the edge.
const TOKEN_LIFETIME: Duration = Duration::from_secs(25 * 86_400);

struct HeldToken {
    value: Plaintext,
    made_at: Duration,
}

/// Searches may use a quarter of an upstream's budget: TMDB 5 a second, TheTVDB 2.5. Honest
/// searches are a person adding a handful of titles a minute, and a first import's one search a
/// title at the client's own pace of 2 a second. Three quarters always stay for lookups.
const SEARCH_SHARE: f64 = 0.25;

/// The same quarter of the burst, and at least one call.
fn search_burst(burst: u32) -> u32 {
    (burst / 4).max(1)
}

/// A long build's calls after its first may use half the budget, so lookups always find
/// tokens while one runs.
const BUILD_SHARE: f64 = 0.5;

/// Which share a call draws on before the whole budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Share {
    Search,
    Build,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Budget {
    Search,
    All,
}

pub struct Upstream {
    pub name: UpstreamName,
    pub enabled: bool,
    pub about: About,
    pub hard_max: Duration,
    /// How long past its lifetime an answer may stand in when the upstream cannot be asked.
    pub max_stale: Duration,
    base: String,
    key: Plaintext,
    attach: KeyAttach,
    paths: Vec<PathRule>,
    lifetime: Duration,
    bucket: Mutex<RateLimit>,
    searches: Mutex<RateLimit>,
    builds: Mutex<RateLimit>,
    /// Long builds take turns: racing, they all slow down and may all miss their deadline.
    pub queue: Arc<tokio::sync::Mutex<()>>,
    pub timeout: Duration,
    max_body: u64,
    token: tokio::sync::Mutex<Option<HeldToken>>,
    /// A refused sign-in and when it may be tried again: a bad key would otherwise post a
    /// sign-in on every miss.
    refused_sign_in: Mutex<Option<(FetchError, Duration)>>,
    failure_memory: Duration,
    client: reqwest::Client,
}

impl Upstream {
    pub async fn build(
        config: &UpstreamConfig,
        name: UpstreamName,
        client: reqwest::Client,
        max_body: u64,
        failure_memory: Duration,
        now: Duration,
    ) -> Result<Self, KeyError> {
        let key = read_secret(&name, &config.key_file).await?;
        let attach = match &config.attach {
            Attach::Bearer => KeyAttach::Bearer,
            Attach::Login { path, pin_file } => KeyAttach::Login {
                path: path.clone(),
                pin: match pin_file {
                    None => None,
                    Some(file) => Some(read_secret(&name, file).await?),
                },
            },
        };
        let hard_max = if is_tmdb(&name, &config.base) {
            TMDB_MAX_LIFETIME
        } else {
            DEFAULT_MAX_LIFETIME
        };
        Ok(Self {
            enabled: config.enabled,
            about: About {
                attribution: config.attribution.clone(),
                terms: config.terms.clone(),
                link: config.link.clone(),
            },
            hard_max,
            max_stale: Duration::from_secs(config.max_stale_secs),
            base: config.base.trim_end_matches('/').to_owned(),
            key,
            attach,
            paths: config.paths.clone(),
            lifetime: Duration::from_secs(config.lifetime_secs),
            bucket: Mutex::new(RateLimit::new(config.calls_per_second, config.burst, now)),
            searches: Mutex::new(RateLimit::new(
                config.calls_per_second * SEARCH_SHARE,
                search_burst(config.burst),
                now,
            )),
            builds: Mutex::new(RateLimit::new(
                config.calls_per_second * BUILD_SHARE,
                (config.burst / 2).max(1),
                now,
            )),
            queue: Arc::default(),
            timeout: Duration::from_secs(config.timeout_secs),
            max_body,
            token: tokio::sync::Mutex::new(None),
            refused_sign_in: Mutex::new(None),
            failure_memory,
            client,
            name,
        })
    }

    /// The longest allowlisted prefix the path is under. A path with a segment that could
    /// climb out of the prefix once decoded upstream has none.
    pub fn rule(&self, path: &str) -> Option<&PathRule> {
        let lower = path.to_ascii_lowercase();
        let unsafe_path = lower.contains("%2f")
            || lower.contains("%5c")
            || lower.contains("%2e")
            || lower.contains('\\')
            || path.split('/').any(|s| s == "." || s == "..");
        if unsafe_path {
            return None;
        }
        self.paths
            .iter()
            .filter(|rule| under(path, &rule.prefix))
            .max_by_key(|rule| rule.prefix.len())
    }

    pub fn paths(&self) -> &[PathRule] {
        &self.paths
    }

    /// TheTVDB clients post their key here first; the relay answers that itself.
    pub fn login_path(&self) -> Option<&str> {
        match &self.attach {
            KeyAttach::Login { path, .. } => Some(path),
            _ => None,
        }
    }

    pub fn lifetime(&self) -> Duration {
        self.lifetime.min(self.hard_max)
    }

    /// One call from the upstream budget, or which budget is spent and how long until it is
    /// not. A call with a share takes from it first, so a flood of searches or a long build
    /// leaves the rest of the budget to single lookups.
    pub fn admit(&self, share: Option<Share>, now: Duration) -> Result<(), (Budget, Duration)> {
        let mut shared = share.map(|share| {
            let bucket = match share {
                Share::Search => &self.searches,
                Share::Build => &self.builds,
            };
            (share, bucket.lock().unwrap_or_else(|p| p.into_inner()))
        });
        if let Some((share, bucket)) = shared.as_mut() {
            let budget = match share {
                Share::Search => Budget::Search,
                Share::Build => Budget::All,
            };
            bucket.take(now).map_err(|wait| (budget, wait))?;
        }
        let taken = self
            .bucket
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take(now)
            .map_err(|wait| (Budget::All, wait));
        // A call the budget refuses was not made: its share keeps the token.
        if let Some((_, bucket)) = shared.as_mut()
            && taken.is_err()
        {
            bucket.give_back();
        }
        taken
    }

    /// The secrets an answer must never carry: the key, the PIN and the current token.
    pub async fn secrets(&self) -> Vec<Plaintext> {
        let mut all = vec![self.key.clone()];
        if let KeyAttach::Login { pin: Some(pin), .. } = &self.attach {
            all.push(pin.clone());
        }
        if let Some(token) = self.token.lock().await.as_ref() {
            all.push(token.value.clone());
        }
        all
    }

    /// `on_call` runs before every request sent upstream, sign-ins included; `on_bytes` for
    /// every part of an answer body received, a refused one too.
    pub async fn fetch(
        &self,
        path: &str,
        query: &str,
        conditional: &Conditional,
        now: Duration,
        on_call: &(dyn Fn() + Sync),
        on_bytes: &(dyn Fn(u64) + Sync),
    ) -> Result<Fetched, FetchError> {
        let KeyAttach::Login { .. } = &self.attach else {
            on_call();
            return self.send(path, query, conditional, None, on_bytes).await;
        };
        let token = self.token(now, on_call, on_bytes).await?;
        on_call();
        let fetched = self
            .send(path, query, conditional, Some(&token), on_bytes)
            .await?;
        if fetched.status != 401 {
            return Ok(fetched);
        }
        // An expired or revoked token: sign in once more, unless another call already did.
        {
            let mut held = self.token.lock().await;
            if held.as_ref().is_some_and(|h| h.value == token) {
                *held = None;
            }
        }
        let token = self.token(now, on_call, on_bytes).await?;
        on_call();
        self.send(path, query, conditional, Some(&token), on_bytes)
            .await
    }

    async fn token(
        &self,
        now: Duration,
        on_call: &(dyn Fn() + Sync),
        on_bytes: &(dyn Fn(u64) + Sync),
    ) -> Result<Plaintext, FetchError> {
        let KeyAttach::Login { path, pin } = &self.attach else {
            return Err(FetchError::LoginAnswer);
        };
        let mut held = self.token.lock().await;
        if let Some(token) = held
            .as_ref()
            .filter(|t| now.saturating_sub(t.made_at) < TOKEN_LIFETIME)
        {
            return Ok(token.value.clone());
        }
        if let Some((error, _)) = self
            .refused_sign_in
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
            .filter(|(_, until)| now < *until)
        {
            return Err(error.clone());
        }
        let signed_in = self.sign_in(path, pin.as_ref(), on_call, on_bytes).await;
        let value = match signed_in {
            Ok(value) => value,
            Err(error) => {
                if matches!(error, FetchError::Login(_) | FetchError::LoginAnswer)
                    && !self.failure_memory.is_zero()
                {
                    *self
                        .refused_sign_in
                        .lock()
                        .unwrap_or_else(|p| p.into_inner()) =
                        Some((error.clone(), now + self.failure_memory));
                }
                return Err(error);
            }
        };
        *held = Some(HeldToken {
            value: value.clone(),
            made_at: now,
        });
        Ok(value)
    }

    async fn sign_in(
        &self,
        path: &str,
        pin: Option<&Plaintext>,
        on_call: &(dyn Fn() + Sync),
        on_bytes: &(dyn Fn(u64) + Sync),
    ) -> Result<Plaintext, FetchError> {
        let mut body = serde_json::json!({ "apikey": self.key.expose() });
        if let Some(pin) = pin {
            body["pin"] = serde_json::Value::from(pin.expose());
        }
        on_call();
        let response = self
            .client
            .post(format!("{}{path}", self.base))
            .timeout(self.timeout)
            .header(ACCEPT, "application/json")
            .header(CONTENT_TYPE, "application/json")
            .body(body.to_string())
            .send()
            .await
            .map_err(fetch_error)?;
        if !response.status().is_success() {
            return Err(FetchError::Login(response.status().as_u16()));
        }
        let bytes = read(response, MAX_SIGN_IN, on_bytes)
            .await
            .map_err(|error| match error {
                FetchError::TooLarge(_) => FetchError::LoginAnswer,
                other => other,
            })?;
        let answer: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|_| FetchError::LoginAnswer)?;
        let value = answer["data"]["token"]
            .as_str()
            .filter(|t| !t.is_empty())
            .map(Plaintext::new)
            .ok_or(FetchError::LoginAnswer)?;
        Ok(value)
    }

    async fn send(
        &self,
        path: &str,
        query: &str,
        conditional: &Conditional,
        token: Option<&Plaintext>,
        on_bytes: &(dyn Fn(u64) + Sync),
    ) -> Result<Fetched, FetchError> {
        let mut url = format!("{}{path}", self.base);
        if !query.is_empty() {
            url.push('?');
            url.push_str(query);
        }
        let mut request = self
            .client
            .get(url)
            .timeout(self.timeout)
            .header(ACCEPT, "application/json")
            .header(ACCEPT_ENCODING, "gzip");
        let bearer = match &self.attach {
            KeyAttach::Bearer => Some(self.key.expose()),
            KeyAttach::Login { .. } => token.map(Plaintext::expose),
        };
        if let Some(bearer) = bearer {
            request = request.header(AUTHORIZATION, format!("Bearer {bearer}"));
        }
        if let Some(etag) = &conditional.etag {
            request = request.header(IF_NONE_MATCH, etag);
        }
        if let Some(modified) = &conditional.last_modified {
            request = request.header(IF_MODIFIED_SINCE, modified);
        }
        let response = request.send().await.map_err(fetch_error)?;
        let status = response.status();
        if status.is_redirection() && status.as_u16() != 304 {
            return Err(FetchError::Redirect);
        }
        let header = |name| {
            response
                .headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned)
        };
        let content_type = header(CONTENT_TYPE);
        let content_encoding =
            header(CONTENT_ENCODING).filter(|e| !e.eq_ignore_ascii_case("identity"));
        if content_encoding
            .as_deref()
            .is_some_and(|e| !e.eq_ignore_ascii_case("gzip"))
        {
            return Err(FetchError::Encoding);
        }
        let etag = header(ETAG);
        let last_modified = header(LAST_MODIFIED);
        let body = read(response, self.max_body, on_bytes).await?;
        Ok(Fetched {
            status: status.as_u16(),
            content_type,
            content_encoding,
            etag,
            last_modified,
            body: Bytes::from(body),
        })
    }
}

/// `prefix` itself, or a path under it: `/movie/` takes `/movie/1`, `/find` takes `/find/x`
/// but not `/finder`.
fn under(path: &str, prefix: &str) -> bool {
    path.strip_prefix(prefix)
        .is_some_and(|rest| rest.is_empty() || prefix.ends_with('/') || rest.starts_with('/'))
}

fn is_tmdb(name: &UpstreamName, base: &str) -> bool {
    let host = base
        .split_once("://")
        .map_or(base, |(_, rest)| rest)
        .split(['/', ':'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    name.as_str() == "tmdb" || host == "themoviedb.org" || host.ends_with(".themoviedb.org")
}

fn len(bytes: &[u8]) -> u64 {
    u64::try_from(bytes.len()).unwrap_or(u64::MAX)
}

fn fetch_error(error: reqwest::Error) -> FetchError {
    if error.is_timeout() {
        FetchError::Timeout
    } else {
        FetchError::Unreachable(error.without_url().to_string())
    }
}

/// The body, refused once it passes `max` bytes.
async fn read(
    mut response: reqwest::Response,
    max: u64,
    on_bytes: &(dyn Fn(u64) + Sync),
) -> Result<Vec<u8>, FetchError> {
    if response.content_length().is_some_and(|l| l > max) {
        return Err(FetchError::TooLarge(max));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(fetch_error)? {
        on_bytes(len(&chunk));
        body.extend_from_slice(&chunk);
        if len(&body) > max {
            return Err(FetchError::TooLarge(max));
        }
    }
    Ok(body)
}

async fn read_secret(upstream: &UpstreamName, file: &Path) -> Result<Plaintext, KeyError> {
    let upstream = upstream.to_string();
    let raw = tokio::fs::read_to_string(file)
        .await
        .map_err(|source| KeyError::File {
            upstream: upstream.clone(),
            source,
        })?;
    let value = raw.trim();
    if value.is_empty() {
        return Err(KeyError::Empty { upstream });
    }
    Ok(Plaintext::new(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prefix_takes_itself_and_paths_under_it() {
        assert!(under("/find", "/find"), "itself");
        assert!(under("/find/tt1", "/find"), "under");
        assert!(!under("/finder", "/find"), "a longer word");
        assert!(under("/movie/1", "/movie/"), "slash prefix");
        assert!(!under("/movies", "/movie/"), "not under a slash prefix");
    }

    #[test]
    fn tmdb_is_known_by_name_or_host() {
        let other = UpstreamName::parse("films").unwrap();
        let tmdb = UpstreamName::parse("tmdb").unwrap();
        assert!(is_tmdb(&tmdb, "http://127.0.0.1:1/3"), "by name");
        assert!(
            is_tmdb(&other, "https://api.themoviedb.org/3"),
            "by host under another name"
        );
        assert!(!is_tmdb(&other, "https://example.org/3"), "neither");
    }
}
