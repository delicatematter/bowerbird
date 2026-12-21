//! One relay address: its served config document (delicatematter/bowerbird-relay#14), and
//! what Bowerbird learned of the address since start.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::Duration;

use bowerbird_core::build::Version;
use bowerbird_core::plugin::MetadataSourceName;
use bowerbird_core::{Frequency, Kind, Span};
use bowerbird_upstream::relay::{OWN_FILM_PATHS, OWN_SHOW_PATHS};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::http_client::Connections;
use crate::{Clock, HttpClient, HttpError, RateLimit, lock_or_reset};

/// What a relay's too-old refusal asks of the person; `Watched` tells it from other
/// refusals by it.
pub const TOO_OLD_HINT: &str = "update Bowerbird, or set tmdb.api_key and tvdb.api_key";

/// Built in for an address that never served a `pace`: the relay's own limit before #14,
/// 2 calls a second.
pub const RELAY_RATE_LIMIT: RateLimit = RateLimit::per_minute(120, 20);

/// The daily check: how long a document without `keep_secs` is kept, a refusal as too old
/// or an edge page holds, and one silent answer keeps every answer on a connection of its own.
const DAY: i64 = 24 * 60 * 60;

/// The longest a relay's 503 Retry-After pauses a kind of call.
const MAX_BUSY: i64 = 5 * 60;

/// What a relay budgets apart: it refuses searches (`search_budget`) while lookups go on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RelayCall {
    Search,
    Lookup,
}

impl RelayCall {
    pub(crate) fn of(path: &str) -> Self {
        if under(path, "/search") {
            Self::Search
        } else {
            Self::Lookup
        }
    }

    pub(crate) fn plural(self) -> &'static str {
        match self {
            Self::Search => "searches",
            Self::Lookup => "lookups",
        }
    }
}

/// The shortest `keep_secs` taken: the document is fetched outside the Rate limit.
const MIN_KEEP: i64 = 60;

/// The relay's config document at `/about`. A relay from before #14 serves `upstreams`
/// alone; each missing field is the built-in default.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct RelayConfig {
    #[serde(default)]
    pub upstreams: Vec<ServedUpstream>,
    #[serde(skip_serializing)]
    #[schemars(skip)]
    pub pace: Option<Pace>,
    /// The lowest Bowerbird the relay serves, `MAJOR.MINOR.PATCH`.
    #[serde(skip_serializing)]
    #[schemars(skip)]
    pub min_version: Option<String>,
    #[serde(skip_serializing)]
    #[schemars(skip)]
    pub keep_secs: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ServedUpstream {
    /// `tmdb` or `tvdb`.
    pub name: String,
    /// The text to show.
    pub attribution: String,
    pub terms: String,
    pub link: String,
    #[serde(skip_serializing)]
    #[schemars(skip)]
    pub paths: Option<Vec<PathRule>>,
}

/// One path the relay serves, as its router matches it: the longest `prefix` a path is
/// under decides, and only `query`'s names may follow.
#[derive(Debug, Clone, Deserialize)]
pub struct PathRule {
    pub prefix: String,
    #[serde(default)]
    pub query: Vec<String>,
    /// Allowed values for some names: each comma-separated item listed, or under an item
    /// ending in `*` with digits in its place.
    #[serde(default)]
    pub values: BTreeMap<String, Vec<String>>,
}

/// The pace an honest client keeps.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Pace {
    pub per_second: f64,
    pub burst: u32,
    pub per_day: Option<u64>,
}

impl Pace {
    fn rate_limit(self) -> RateLimit {
        let per_minute = (self.per_second * 60.0).round();
        let calls = if per_minute >= 1.0 {
            per_minute.min(f64::from(u32::MAX)) as u32
        } else {
            1
        };
        RateLimit {
            calls: Frequency::new(calls, Span::minutes(1)),
            at_once: self.burst,
            daily: (self.per_day).map(|per_day| {
                Frequency::new(u32::try_from(per_day).unwrap_or(u32::MAX), Span::days(1))
            }),
        }
    }
}

impl RelayConfig {
    fn rate_limit(&self) -> RateLimit {
        self.pace.map_or(RELAY_RATE_LIMIT, Pace::rate_limit)
    }

    /// Below the served `min_version`. One that does not read as a version refuses nothing.
    fn refuses(&self, version: &str) -> bool {
        let served = self.min_version.as_deref().and_then(Version::parse);
        served.is_some_and(|served| Version::parse(version).is_none_or(|own| own < served))
    }

    /// `None` from a relay that serves no paths: Bowerbird's own are taken as served. With no
    /// `upstream`, the relay's own paths, which each upstream lists beside its own.
    fn paths(&self, upstream: Option<MetadataSourceName>) -> Option<Vec<&PathRule>> {
        if self.upstreams.iter().all(|served| served.paths.is_none()) {
            return None;
        }
        let served = (self.upstreams.iter())
            .filter(|u| upstream.is_none_or(|upstream| u.name == upstream.as_str()));
        Some(served.flat_map(|u| u.paths.iter().flatten()).collect())
    }

    /// Lists every one of the relay's own paths for `kind`.
    fn lists_own(&self, kind: Kind) -> bool {
        let own: &[&str] = if kind.is_show() {
            &OWN_SHOW_PATHS
        } else {
            &OWN_FILM_PATHS
        };
        let rules = self.paths(None).unwrap_or_default();
        own.iter()
            .all(|prefix| rules.iter().any(|rule| rule.prefix == *prefix))
    }
}

/// The header that carries this Bowerbird's version on every call to a relay.
pub const VERSION_HEADER: &str = "bowerbird-version";
/// The header that carries the [`InstallId`] on every call to a relay, and to nothing else.
pub const INSTALL_HEADER: &str = "bowerbird-install";

/// An install's random id, tied to nothing about the machine, the person or the Library. A
/// relay counts installs by it. Clones share one id, so a [`replace`](Self::replace) reaches
/// every relay address at once.
#[derive(Debug, Clone)]
pub struct InstallId(Arc<RwLock<String>>);

impl InstallId {
    /// 1 to 64 letters, digits, `-` and `_`: what goes in a header as it is.
    pub fn parse(text: &str) -> Option<Self> {
        let fits = (1..=64).contains(&text.len())
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        fits.then(|| Self(Arc::new(RwLock::new(text.to_owned()))))
    }

    /// 16 random bytes in hex.
    pub fn random() -> Result<Self, getrandom::Error> {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes)?;
        let hex = bytes.iter().map(|b| format!("{b:02x}")).collect();
        Ok(Self(Arc::new(RwLock::new(hex))))
    }

    pub fn get(&self) -> String {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Every clone reads `new`'s id from now on.
    pub fn replace(&self, new: &Self) {
        let id = new.get();
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = id;
    }
}

/// One relay address, shared by its clients: the document it served, and whether it
/// refused this Bowerbird as too old or went silent mid-answer.
pub struct RelayAddress {
    address: String,
    /// Reuses connections.
    pub(crate) pooled: HttpClient,
    /// One answer per connection.
    pub(crate) one_use: HttpClient,
    version: String,
    install: InstallId,
    clock: Clock,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// The built-in defaults until one is `taken`.
    config: RelayConfig,
    taken: bool,
    /// Unix seconds; `None` until the first fetch since start.
    next_fetch: Option<i64>,
    refused: Option<Refused>,
    /// After a silent answer: until then each answer comes on a new connection.
    one_use_until: Option<i64>,
    /// After an edge page: until then the address is not asked.
    edge_until: Option<i64>,
    /// After a 503 with Retry-After: until then that kind of call is not asked.
    searches_busy_until: Option<i64>,
    lookups_busy_until: Option<i64>,
}

impl State {
    fn busy_until(&mut self, call: RelayCall) -> &mut Option<i64> {
        match call {
            RelayCall::Search => &mut self.searches_busy_until,
            RelayCall::Lookup => &mut self.lookups_busy_until,
        }
    }
}

/// A 426.
struct Refused {
    /// Served then: a new one clears the mark.
    min_version: Option<String>,
    /// Unix seconds: the daily check.
    until: i64,
}

impl RelayAddress {
    /// Calls to `address` through `http`'s Rate limits, each naming `install`; an answer that
    /// sends nothing for `read_deadline` went silent.
    pub fn new(
        address: &str,
        http: &HttpClient,
        read_deadline: Duration,
        clock: Clock,
        install: InstallId,
    ) -> Result<Self, HttpError> {
        Ok(Self {
            address: address.trim_end_matches('/').to_owned(),
            pooled: http.reading_within(read_deadline, Connections::Pooled)?,
            one_use: http.reading_within(read_deadline, Connections::OneUse)?,
            version: bowerbird_core::build::version().to_owned(),
            install,
            clock,
            state: Mutex::default(),
        })
    }

    /// As if this Bowerbird were `version`.
    #[cfg(test)]
    #[must_use]
    pub fn at_version(mut self, version: &str) -> Self {
        version.clone_into(&mut self.version);
        self
    }

    /// `request` with this Bowerbird's version and install id.
    pub(crate) fn marked(&self, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        request
            .header(VERSION_HEADER, &self.version)
            .header(INSTALL_HEADER, self.install.get())
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    /// `host:port`, for messages.
    pub(crate) fn host(&self) -> &str {
        let address = self
            .address
            .split_once("://")
            .map_or(&*self.address, |(_, rest)| rest);
        address.split('/').next().unwrap_or(address)
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        lock_or_reset(&self.state)
    }

    /// Whether the document is to be fetched: at the first call since start, and when its
    /// `keep_secs` ends. Never while [`Self::behind_an_edge`].
    pub fn due(&self) -> bool {
        let now = (self.clock)();
        !self.behind_an_edge() && self.state().next_fetch.is_none_or(|next| now >= next)
    }

    /// An edge page came from the address within the day: it is not asked.
    pub(crate) fn behind_an_edge(&self) -> bool {
        let now = (self.clock)();
        self.state().edge_until.is_some_and(|until| now < until)
    }

    pub(crate) fn answered_as_an_edge(&self) {
        let now = (self.clock)();
        self.state().edge_until = Some(now.saturating_add(DAY));
    }

    /// How long `call`s wait still after the relay's 503.
    pub(crate) fn busy(&self, call: RelayCall) -> Option<Duration> {
        let now = (self.clock)();
        let until = (*self.state().busy_until(call))?;
        (until > now).then(|| Duration::from_secs((until - now).unsigned_abs()))
    }

    /// Pauses `call`s for the relay's `wait`, at most [`MAX_BUSY`]; the pause they wait.
    pub(crate) fn busy_for(&self, call: RelayCall, wait: Duration) -> Duration {
        let now = (self.clock)();
        let wait = i64::try_from(wait.as_secs()).map_or(MAX_BUSY, |wait| wait.min(MAX_BUSY));
        let until = now.saturating_add(wait.max(1));
        let mut state = self.state();
        let busy = state.busy_until(call);
        *busy = Some(busy.map_or(until, |earlier| earlier.max(until)));
        drop(state);
        self.busy(call).unwrap_or_default()
    }

    /// Takes `document`, fetched now: asked again after its `keep_secs`, or a day. The Rate
    /// limit to set on the address.
    pub fn follow_fetched(&self, document: RelayConfig) -> RateLimit {
        let mut state = self.state();
        take(&mut state, document);
        let keep = match state.config.keep_secs {
            Some(keep) => i64::try_from(keep).unwrap_or(i64::MAX).max(MIN_KEEP),
            None => DAY,
        };
        self.next_fetch(&mut state, keep)
    }

    /// After a failed fetch: takes `document`, kept from before start; `None` keeps the one
    /// held, else the built-in defaults. Asked again in a minute.
    pub fn follow_kept(&self, document: Option<RelayConfig>) -> RateLimit {
        let mut state = self.state();
        if let Some(document) = document {
            take(&mut state, document);
        }
        self.next_fetch(&mut state, MIN_KEEP)
    }

    fn next_fetch(&self, state: &mut State, keep: i64) -> RateLimit {
        state.next_fetch = Some((self.clock)().saturating_add(keep));
        state.config.rate_limit()
    }

    /// The document held: fetched, kept from before start, or `None`.
    pub fn document(&self) -> Option<RelayConfig> {
        let state = self.state();
        state.taken.then(|| state.config.clone())
    }

    /// The relay refuses this Bowerbird: its 426, until the daily check or a new
    /// `min_version`, or a served `min_version` above it.
    pub fn too_old(&self) -> bool {
        let now = (self.clock)();
        let state = self.state();
        state.config.refuses(&self.version)
            || state
                .refused
                .as_ref()
                .is_some_and(|refused| now < refused.until)
    }

    pub(crate) fn refused_as_too_old(&self) {
        let now = (self.clock)();
        let mut state = self.state();
        state.refused = Some(Refused {
            min_version: state.config.min_version.clone(),
            until: now.saturating_add(DAY),
        });
    }

    /// Whether the document held lists the relay's own paths for `kind`: then they are asked,
    /// and its answers read as the relay's format.
    pub fn serves_format(&self, kind: Kind) -> bool {
        self.state().config.lists_own(kind)
    }

    /// Whether the relay serves `path` with `params`' names and values for `upstream`, or
    /// among its own paths with none.
    pub(crate) fn serves(
        &self,
        upstream: Option<MetadataSourceName>,
        path: &str,
        params: &[(&str, String)],
    ) -> bool {
        let state = self.state();
        let Some(rules) = state.config.paths(upstream) else {
            return true;
        };
        let rule = (rules.iter())
            .filter(|rule| under(path, &rule.prefix))
            .max_by_key(|rule| rule.prefix.len());
        rule.is_some_and(|rule| {
            params.iter().all(|(name, value)| {
                rule.query.iter().any(|served| served == name)
                    && rule
                        .values
                        .get(*name)
                        .is_none_or(|allowed| value.split(',').all(|item| listed(item, allowed)))
            })
        })
    }

    pub(crate) fn went_silent(&self) {
        let now = (self.clock)();
        self.state().one_use_until = Some(now.saturating_add(DAY));
    }

    /// The client for the next answer: a new connection for each since a silent answer,
    /// until the daily check.
    pub(crate) fn http(&self) -> &HttpClient {
        let now = (self.clock)();
        let one_use = self.state().one_use_until.is_some_and(|until| now < until);
        if one_use { &self.one_use } else { &self.pooled }
    }
}

fn take(state: &mut State, config: RelayConfig) {
    let changed = |refused: &Refused| refused.min_version != config.min_version;
    if state.refused.as_ref().is_some_and(changed) {
        state.refused = None;
    }
    state.config = config;
    state.taken = true;
}

/// `prefix` itself, or a path under it, as the relay's router reads it.
fn under(path: &str, prefix: &str) -> bool {
    path.strip_prefix(prefix)
        .is_some_and(|rest| rest.is_empty() || prefix.ends_with('/') || rest.starts_with('/'))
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Each upstream without a credit gets an empty one: a relay always serves it.
    fn address(mut document: serde_json::Value) -> RelayAddress {
        for upstream in document["upstreams"].as_array_mut().unwrap() {
            let upstream = upstream.as_object_mut().unwrap();
            for field in ["attribution", "terms", "link"] {
                upstream.entry(field).or_insert(json!(""));
            }
        }
        let http = HttpClient::new().unwrap();
        let clock: Clock = std::sync::Arc::new(|| 0);
        let address = RelayAddress::new(
            "http://relay.example",
            &http,
            Duration::from_secs(1),
            clock,
            InstallId::parse("made-up-install").unwrap(),
        )
        .unwrap()
        .at_version("1.4.0");
        address.follow_fetched(serde_json::from_value(document).unwrap());
        address
    }

    #[test]
    fn a_served_path_takes_only_its_query_names_and_listed_values() {
        let served = address(json!({"upstreams": [{"name": "tmdb", "paths": [
            {"prefix": "/movie/", "query": ["append_to_response"],
             "values": {"append_to_response": ["credits", "season/*"]}},
            {"prefix": "/search/movie", "query": ["query", "year"]},
        ]}]}));
        let tmdb = MetadataSourceName::Tmdb;
        let take = |path: &str, params: &[(&str, &str)]| {
            let params: Vec<_> = params.iter().map(|(n, v)| (*n, (*v).to_owned())).collect();
            served.serves(Some(tmdb), path, &params)
        };
        assert!(take("/movie/1", &[]), "under a slash prefix");
        assert!(
            take("/movie/1", &[("append_to_response", "credits,season/2")]),
            "listed"
        );
        assert!(
            !take("/movie/1", &[("append_to_response", "videos")]),
            "not listed"
        );
        assert!(
            !take("/movie/1", &[("append_to_response", "season/x")]),
            "not digits"
        );
        assert!(
            !take("/movie/1", &[("language", "en")]),
            "not a served name"
        );
        assert!(
            take("/search/movie", &[("query", "a"), ("year", "2001")]),
            "names served"
        );
        assert!(!take("/search/movies", &[]), "not under a bare prefix");
        assert!(!take("/tv/1", &[]), "no rule");
        assert!(
            !served.serves(Some(MetadataSourceName::Tvdb), "/series/1", &[]),
            "tvdb unlisted"
        );
    }

    /// #2303: as bowerbird-relay#25 lists them, after each upstream's pass-through paths.
    #[test]
    fn the_own_paths_are_asked_only_where_the_document_lists_all_of_a_kinds() {
        let rule = |prefix: &str| json!({"prefix": prefix, "query": []});
        let film_paths = [
            rule("/movie/"),
            rule("/search/film"),
            rule("/film/tmdb/"),
            rule("/film/imdb/"),
        ];
        let show_paths = [
            rule("/series/"),
            rule("/search/show"),
            rule("/show/tvdb/"),
            rule("/show/tmdb/"),
        ];
        let both = address(json!({"upstreams": [
            {"name": "tmdb", "paths": film_paths},
            {"name": "tvdb", "paths": show_paths},
        ]}));
        assert!(both.serves_format(Kind::Film), "every film path");
        assert!(!both.serves_format(Kind::Show), "no /show/imdb/");
        assert!(
            both.serves(None, "/search/film", &[]),
            "an own path under no upstream's name"
        );
        let passed = address(json!({"upstreams": [{"name": "tmdb", "paths": [rule("/movie/")]}]}));
        assert!(!passed.serves_format(Kind::Film), "pass-through paths only");
        let unlisted = address(json!({"upstreams": [{"name": "tmdb"}]}));
        assert!(!unlisted.serves_format(Kind::Film), "no paths at all");
    }

    /// #2296: `relay_about` serves the document's credit and nothing of its rules.
    #[test]
    fn the_document_serializes_as_its_credit_alone() {
        let served = address(json!({"upstreams": [{"name": "tmdb", "attribution": "A",
            "terms": "T", "link": "L", "paths": [{"prefix": "/movie/"}]}],
            "pace": {"per_second": 1.0, "burst": 1}, "min_version": "1.0.0", "keep_secs": 60,
            "serves": {"films": "tmdb"}}));
        assert_eq!(
            serde_json::to_value(served.document()).unwrap(),
            json!({"upstreams": [{"name": "tmdb", "attribution": "A", "terms": "T",
                "link": "L"}]})
        );
    }

    #[test]
    fn a_relay_that_serves_no_paths_takes_every_path() {
        let old = address(json!({"upstreams": [{"name": "tmdb", "attribution": "",
            "terms": "", "link": ""}]}));
        assert!(
            old.serves(
                Some(MetadataSourceName::Tvdb),
                "/series/1",
                &[("page", "0".to_owned())]
            ),
            "paths unknown"
        );
    }

    #[test]
    fn a_min_version_above_this_bowerbird_refuses_it() {
        for (min_version, too_old) in [
            ("1.4.1", true),
            ("2.0.0", true),
            ("1.4.0", false),
            ("1.3.9", false),
            ("soon", false),
        ] {
            let served = address(json!({"upstreams": [], "min_version": min_version}));
            assert_eq!(served.too_old(), too_old, "{min_version}");
        }
    }

    /// #2577: a relay's minimum reads this build's own version; an unstamped one reads as its
    /// `X.Y.0`.
    #[test]
    fn a_relay_minimum_reads_this_builds_version() {
        let own = Version::parse(bowerbird_core::build::version())
            .unwrap()
            .to_string();
        for (min_version, too_old) in [
            ("0.0.0".to_owned(), false),
            (own.clone(), false),
            ("999999.0.0".to_owned(), true),
        ] {
            let http = HttpClient::new().unwrap();
            let clock: Clock = std::sync::Arc::new(|| 0);
            let address = RelayAddress::new(
                "http://relay.example",
                &http,
                Duration::from_secs(1),
                clock,
                InstallId::parse("made-up-install").unwrap(),
            )
            .unwrap();
            let document = json!({"upstreams": [], "min_version": min_version});
            address.follow_fetched(serde_json::from_value(document).unwrap());
            assert_eq!(address.too_old(), too_old, "{min_version} against {own}");
        }
    }

    #[test]
    fn a_served_pace_is_the_rate_limit_and_none_is_the_built_in_one() {
        let paced = address(
            json!({"upstreams": [], "pace": {"per_second": 0.5, "burst": 3, "per_day": 900}}),
        );
        let limit = paced.follow_kept(None);
        assert_eq!(
            limit.calls,
            Frequency::new(30, Span::minutes(1)),
            "kept with no new document"
        );
        assert_eq!(
            (limit.at_once, limit.daily_quota()),
            (3, Some(900)),
            "burst and per_day"
        );
        assert_eq!(
            address(json!({"upstreams": []})).follow_kept(None),
            RELAY_RATE_LIMIT,
            "built in"
        );
    }
}
