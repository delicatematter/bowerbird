use std::collections::{BTreeMap, HashSet};
use std::net::SocketAddr;
use std::path::PathBuf;

use serde::Deserialize;

use crate::names::UpstreamName;
use bowerbird_upstream::metadata_types::build::Version;

#[derive(Debug, thiserror::Error)]
pub enum StartupError {
    /// Names a line and a key, never the line's text: a key pasted there by mistake would
    /// reach the log.
    #[error("{0}")]
    Toml(String),
    #[error("{0} must be above 0")]
    Zero(String),
    #[error("upstream name {0:?} must be lowercase letters, digits and -")]
    Name(String),
    #[error("upstream {0} is listed twice")]
    Duplicate(String),
    #[error("upstream {0}: base must start with http:// or https://")]
    Base(String),
    #[error("upstream {0}: path {1:?} must start with /")]
    Path(String, String),
    #[error("upstream {0}: calls_per_second must be a number above 0")]
    Rate(String),
    #[error("listen and metrics_listen must differ: /metrics stays off the public address")]
    SameListen,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Startup {
    pub listen: SocketAddr,
    /// Meant to stay private: `/metrics` answers only here.
    pub metrics_listen: SocketAddr,
    pub cache_dir: PathBuf,
    /// Where answers are stored in place of `cache_dir`. Only the hosted relay sets it: the
    /// Durable Object in front of its container.
    pub store_url: Option<String>,
    #[serde(default = "default_cache_max_bytes")]
    pub cache_max_bytes: u64,
    #[serde(default = "default_max_body_bytes")]
    pub max_body_bytes: u64,
    /// The longest a client waits for an answer, and the longest it may take to read one.
    #[serde(default = "default_request_timeout_secs")]
    pub request_timeout_secs: u64,
    /// How long a too-large answer, a timeout or an unreachable upstream is answered from
    /// memory, so a repeated request costs no call and no bytes. 0 remembers nothing.
    #[serde(default = "default_failure_memory_secs")]
    pub failure_memory_secs: u64,
    /// Past this many bytes counted in a month, in and out, the relay answers from its cache only.
    pub monthly_egress_soft_bytes: Option<u64>,
    /// Past this many, every answer is 503 until the month ends.
    pub monthly_egress_hard_bytes: Option<u64>,
    /// Like the monthly soft cap, for one UTC day, so an early flood cannot spend the month.
    pub daily_egress_soft_bytes: Option<u64>,
    /// Without it the public listener speaks plain HTTP.
    pub tls: Option<Tls>,
    /// The pace an honest client keeps, served at `/about`. The relay does not enforce it.
    #[serde(default = "default_pace")]
    pub pace: Pace,
    /// Older Bowerbird versions, and requests that name none, are refused with 426.
    pub min_version: Version,
    /// How long a client may keep `/about` before fetching it again.
    #[serde(default = "default_keep_secs")]
    pub keep_secs: u64,
    #[serde(rename = "upstream", default)]
    pub upstreams: Vec<UpstreamConfig>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pace {
    pub per_second: f64,
    pub burst: u32,
    /// Calls a UTC day.
    pub per_day: u64,
}

/// PEM files, as an ACME client writes them: the chain, then the private key.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tls {
    pub cert_file: PathBuf,
    pub key_file: PathBuf,
}

/// An allowed path prefix and the query it may carry. The longest matching prefix decides.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PathRule {
    pub prefix: String,
    /// Allowed parameter names. Any other is 404.
    #[serde(default)]
    pub query: Vec<String>,
    /// Allowed values for some of them: each comma-separated item must be listed.
    /// An item ending in `*` takes digits in its place: `season/*`.
    #[serde(default)]
    pub values: BTreeMap<String, Vec<String>>,
    /// Free-text searches: a random query misses the cache every time, so they draw on a
    /// share of the upstream budget of their own.
    #[serde(default)]
    pub search: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpstreamConfig {
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Everything before the client's path: `https://api.themoviedb.org/3`.
    pub base: String,
    /// Keys are files: argv and the environment show up in `ps`, `docker inspect` and crash
    /// reports.
    pub key_file: PathBuf,
    pub attach: Attach,
    /// A prefix matches itself and paths under it.
    pub paths: Vec<PathRule>,
    /// This and the next do nothing: an answer's kind sets its lifetime. A config written for an
    /// older relay still starts.
    pub lifetime_secs: Option<u64>,
    pub max_stale_secs: Option<u64>,
    pub calls_per_second: f64,
    #[serde(default = "default_burst")]
    pub burst: u32,
    #[serde(default = "default_upstream_timeout_secs")]
    pub timeout_secs: u64,
    #[serde(default)]
    pub attribution: String,
    #[serde(default)]
    pub terms: String,
    #[serde(default)]
    pub link: String,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum Attach {
    /// The key as `Authorization: Bearer`: TMDB's v4 read access token, never a key in a URL.
    Bearer,
    /// TheTVDB v4: the relay posts the key to `path` and sends the token it gets back.
    Login {
        path: String,
        pin_file: Option<PathBuf>,
    },
}

impl Startup {
    pub fn from_toml(text: &str) -> Result<Self, StartupError> {
        let config: Self =
            toml::from_str(text).map_err(|e| StartupError::Toml(describe(&e, text)))?;
        let zero = |value: u64, key: &str| (value == 0).then(|| StartupError::Zero(key.to_owned()));
        let checks = [
            zero(config.request_timeout_secs, "request_timeout_secs"),
            zero(config.keep_secs, "keep_secs"),
            zero(u64::from(config.pace.burst), "pace.burst"),
            zero(config.pace.per_day, "pace.per_day"),
            zero(config.max_body_bytes, "max_body_bytes"),
            zero(config.cache_max_bytes, "cache_max_bytes"),
            config
                .monthly_egress_soft_bytes
                .and_then(|b| zero(b, "monthly_egress_soft_bytes")),
            config
                .monthly_egress_hard_bytes
                .and_then(|b| zero(b, "monthly_egress_hard_bytes")),
            config
                .daily_egress_soft_bytes
                .and_then(|b| zero(b, "daily_egress_soft_bytes")),
        ];
        if let Some(error) = checks.into_iter().flatten().next() {
            return Err(error);
        }
        if !positive(config.pace.per_second) {
            return Err(StartupError::Zero("pace.per_second".to_owned()));
        }
        // Port 0 picks a free port for each, so two of them never collide. An unspecified
        // address covers every other one on its port.
        let (public, private) = (config.listen, config.metrics_listen);
        let overlap = public.ip() == private.ip()
            || public.ip().is_unspecified()
            || private.ip().is_unspecified();
        if public.port() == private.port() && public.port() != 0 && overlap {
            return Err(StartupError::SameListen);
        }
        let mut seen = HashSet::new();
        for upstream in &config.upstreams {
            let name = &upstream.name;
            if UpstreamName::parse(name).is_none() {
                return Err(StartupError::Name(name.clone()));
            }
            if !seen.insert(name.clone()) {
                return Err(StartupError::Duplicate(name.clone()));
            }
            if !(upstream.base.starts_with("http://") || upstream.base.starts_with("https://")) {
                return Err(StartupError::Base(name.clone()));
            }
            if let Some(bad) = upstream.paths.iter().find(|p| !p.prefix.starts_with('/')) {
                return Err(StartupError::Path(name.clone(), bad.prefix.clone()));
            }
            if !positive(upstream.calls_per_second) {
                return Err(StartupError::Rate(name.clone()));
            }
            for (value, key) in [
                (upstream.timeout_secs, "timeout_secs"),
                (u64::from(upstream.burst), "burst"),
            ] {
                if value == 0 {
                    return Err(StartupError::Zero(format!("upstream {name}: {key}")));
                }
            }
        }
        Ok(config)
    }
}

/// The line, and the key when the line starts with one this config knows. Never the text: the
/// value, or a line pasted by mistake, may be a key.
fn describe(error: &toml::de::Error, text: &str) -> String {
    let Some(start) = error.span().map(|s| s.start) else {
        return "config is not valid".to_owned();
    };
    let before = text.get(..start).unwrap_or_default();
    let number = before.matches('\n').count() + 1;
    let line = text.lines().nth(number - 1).unwrap_or_default();
    let key = line.split('=').next().unwrap_or_default().trim();
    let message = error.message();
    let what = if message.starts_with("unknown field") {
        "an unknown key"
    } else if let Some(missing) = message
        .strip_prefix("missing field `")
        .and_then(|m| m.split('`').next())
        .filter(|m| KEYS.contains(m))
    {
        return format!("config line {number}: missing key `{missing}`");
    } else {
        "a value that is not valid"
    };
    if KEYS.contains(&key) {
        format!("config line {number}: `{key}` has {what}")
    } else {
        format!("config line {number}: {what}")
    }
}

/// Every key the config takes. Only these are ever named in an error.
const KEYS: &[&str] = &[
    "listen",
    "metrics_listen",
    "cache_dir",
    "store_url",
    "cache_max_bytes",
    "max_body_bytes",
    "request_timeout_secs",
    "failure_memory_secs",
    "burst",
    "monthly_egress_soft_bytes",
    "monthly_egress_hard_bytes",
    "daily_egress_soft_bytes",
    "tls",
    "pace",
    "per_second",
    "per_day",
    "min_version",
    "keep_secs",
    "cert_file",
    "key_file",
    "upstream",
    "name",
    "enabled",
    "base",
    "attach",
    "mode",
    "path",
    "pin_file",
    "paths",
    "prefix",
    "query",
    "values",
    "lifetime_secs",
    "max_stale_secs",
    "calls_per_second",
    "timeout_secs",
    "attribution",
    "terms",
    "link",
];

fn positive(rate: f64) -> bool {
    rate.is_finite() && rate > 0.0
}

/// Bowerbird's own pace for a relay (`RELAY_RATE_LIMIT`). The client takes `per_day` as its
/// daily quota: a first import of a 20,000-film library must finish in a day.
fn default_pace() -> Pace {
    Pace {
        per_second: 2.0,
        burst: 20,
        per_day: 50_000,
    }
}
/// An hour: a change reaches every client within it.
fn default_keep_secs() -> u64 {
    3600
}

fn yes() -> bool {
    true
}
fn default_cache_max_bytes() -> u64 {
    1 << 30
}
fn default_max_body_bytes() -> u64 {
    8 << 20
}
fn default_failure_memory_secs() -> u64 {
    60
}

fn default_request_timeout_secs() -> u64 {
    30
}
fn default_burst() -> u32 {
    10
}
fn default_upstream_timeout_secs() -> u64 {
    10
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_example_config_parses() {
        let config = Startup::from_toml(include_str!("../relay.example.toml")).unwrap();
        assert_eq!(config.upstreams.len(), 2, "both upstreams");
    }

    #[test]
    fn a_config_for_an_older_relay_still_starts() {
        let upstream = "[[upstream]]\nname = \"u\"\nbase = \"https://example.org\"\nkey_file = \"/k\"\nattach = { mode = \"bearer\" }\npaths = []\ncalls_per_second = 1.0\n";
        let older = "lifetime_secs = 86400\nmax_stale_secs = 604800\n";
        Startup::from_toml(&with(&format!("{upstream}{older}"))).unwrap();
    }

    /// The hosted config is a second file only because Cloudflare mounts nothing: its path
    /// rules, budgets and credits must not drift from the example's.
    #[test]
    fn the_hosted_config_takes_the_examples_upstreams() {
        let hosted_text = include_str!("../../../deploy/relay/cloudflare.toml");
        Startup::from_toml(hosted_text).unwrap();
        let upstreams = |text: &str| -> Vec<toml::Table> {
            let table: toml::Table = toml::from_str(text).unwrap();
            let toml::Value::Array(list) = &table["upstream"] else {
                panic!("no [[upstream]]");
            };
            list.iter()
                .map(|u| {
                    let mut u = u.as_table().unwrap().clone();
                    // TheTVDB's pin: a project key has none.
                    if let Some(toml::Value::Table(attach)) = u.get_mut("attach") {
                        attach.remove("pin_file");
                    }
                    u
                })
                .collect()
        };
        assert_eq!(
            upstreams(hosted_text),
            upstreams(include_str!("../relay.example.toml")),
        );
    }

    #[test]
    fn a_refusal_names_the_keys_at_fault() {
        let base = |extra: &str| {
            format!(
                "listen = \"0.0.0.0:8443\"\nmetrics_listen = \"127.0.0.1:9090\"\ncache_dir = \"/cache\"\nmin_version = \"1.0.0\"\n{extra}"
            )
        };
        let refusal = |text: &str| Startup::from_toml(text).unwrap_err().to_string();
        assert!(Startup::from_toml(&base("")).is_ok(), "the base parses");
        assert!(
            refusal(
                "listen = \"0.0.0.0:8443\"\nmetrics_listen = \"0.0.0.0:8443\"\ncache_dir = \"/c\"\nmin_version = \"1.0.0\""
            )
            .starts_with("listen and metrics_listen must differ"),
            "one address for both"
        );
        assert!(
            refusal(&base("[tls]\ncert_file = \"/c.pem\"")).contains("key_file"),
            "a missing key: {}",
            refusal(&base("[tls]\ncert_file = \"/c.pem\""))
        );
        assert_eq!(
            refusal(&base("cache_max_byte = 1")),
            "config line 5: an unknown key",
            "a misspelled key, by its line: its name could be anything pasted"
        );
    }

    fn with(extra: &str) -> String {
        format!(
            "listen = \"0.0.0.0:8443\"\nmetrics_listen = \"127.0.0.1:9090\"\ncache_dir = \"/cache\"\nmin_version = \"1.0.0\"\n{extra}"
        )
    }

    fn refusal(text: &str) -> String {
        Startup::from_toml(text).unwrap_err().to_string()
    }

    #[test]
    fn a_parse_error_names_the_line_and_key_never_the_text() {
        let wrong_type = refusal(&with("request_timeout_secs = \"pasted-secret-value\""));
        let pasted = refusal(&with("pasted-secret-value=="));
        assert_eq!(
            wrong_type, "config line 5: `request_timeout_secs` has a value that is not valid",
            "the key and line"
        );
        assert_eq!(
            pasted, "config line 5: a value that is not valid",
            "the line only"
        );
        assert_eq!(
            refusal("listen = \"0.0.0.0:1\"\nmetrics_listen = \"127.0.0.1:2\"\n"),
            "config line 1: missing key `cache_dir`",
            "a missing key is ours to name"
        );
    }

    #[test]
    fn a_zero_that_would_stop_the_relay_is_refused() {
        let upstream = "[[upstream]]\nname = \"u\"\nbase = \"https://example.org\"\nkey_file = \"/k\"\nattach = { mode = \"bearer\" }\npaths = []\ncalls_per_second = 1.0\n";
        for (extra, key) in [
            ("request_timeout_secs = 0", "request_timeout_secs"),
            ("max_body_bytes = 0", "max_body_bytes"),
            ("monthly_egress_hard_bytes = 0", "monthly_egress_hard_bytes"),
        ] {
            assert_eq!(
                refusal(&with(extra)),
                format!("{key} must be above 0"),
                "{extra}"
            );
        }
        assert_eq!(
            refusal(&with(&format!("{upstream}timeout_secs = 0"))),
            "upstream u: timeout_secs must be above 0",
            "an upstream's"
        );
        assert!(
            refusal(
                "listen = \"0.0.0.0:8080\"\nmetrics_listen = \"127.0.0.1:8080\"\ncache_dir = \"/c\"\nmin_version = \"1.0.0\""
            )
            .starts_with("listen and metrics_listen must differ"),
            "an unspecified address takes the port on every address"
        );
    }
}
