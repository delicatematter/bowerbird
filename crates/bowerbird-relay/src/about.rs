//! The `/about` document: the client contract. Its own types, so a field added to the config
//! joins the contract only when it is added here too.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;

use crate::config::{Pace, PathRule, Startup};
use crate::metrics::Counters;
use crate::relay::titles::{FILMS, SHOWS, paths};
use crate::store::Position;
use crate::upstream::Upstream;
use bowerbird_upstream::metadata_types::build::Version;
use bowerbird_upstream::metadata_types::date;

#[derive(Serialize)]
pub struct Document<'a> {
    upstreams: Vec<Source<'a>>,
    /// The upstream each kind comes from, for the credit beside it.
    serves: Serves,
    pace: ServedPace,
    min_version: Version,
    keep_secs: u64,
    /// This relay's own version, as `bowerbird_upstream::metadata_types::build::version()` states it.
    version: &'static str,
    /// The Relay build this binary was made from, which a deploy waits to see served.
    #[serde(skip_serializing_if = "Option::is_none")]
    build: Option<&'static str>,
}

#[derive(Serialize)]
struct Source<'a> {
    name: &'a str,
    attribution: &'a str,
    terms: &'a str,
    link: &'a str,
    /// The router's own rules, so a client cannot ask for what it would refuse: the
    /// pass-through ones, under `/{name}`, then the relay's own paths, at the root. No
    /// pass-through path is under an own prefix, so a released client, which reads every rule
    /// as a pass-through one, decides as before.
    paths: Vec<ServedPath<'a>>,
    login: Option<&'a str>,
}

#[derive(Serialize)]
struct ServedPath<'a> {
    prefix: &'a str,
    query: Vec<&'a str>,
    values: &'a BTreeMap<String, Vec<String>>,
    /// `true` on the relay's own paths, called at its root; absent on a pass-through path,
    /// called under `/{name}`. Absent, so a released client reads the old rules as before.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    root: bool,
}

/// Set by `deploy/relay/release.sh`; a plain `cargo build` has none.
pub const BUILD: Option<&str> = option_env!("BOWERBIRD_RELAY_BUILD");

static NO_VALUES: BTreeMap<String, Vec<String>> = BTreeMap::new();

#[derive(Serialize)]
struct Serves {
    films: Option<&'static str>,
    shows: Option<&'static str>,
}

#[derive(Serialize)]
struct ServedPace {
    per_second: f64,
    burst: u32,
    per_day: u64,
}

impl<'a> From<&'a PathRule> for ServedPath<'a> {
    fn from(rule: &'a PathRule) -> Self {
        // No `..`: a new field must be served here or named as kept back.
        let PathRule {
            prefix,
            query,
            values,
            search: _,
        } = rule;
        Self {
            prefix,
            query: query.iter().map(String::as_str).collect(),
            values,
            root: false,
        }
    }
}

/// The relay's own paths an upstream serves.
fn own<'a>(name: &'a str) -> impl Iterator<Item = ServedPath<'a>> + 'a {
    paths()
        .filter(move |(_, _, upstream)| *upstream == name)
        .map(|(prefix, query, _)| ServedPath {
            prefix,
            query: query.to_vec(),
            values: &NO_VALUES,
            root: true,
        })
}

/// One path rule as clients see it.
pub fn served_path(rule: &PathRule) -> impl Serialize + '_ {
    ServedPath::from(rule)
}

impl From<&Pace> for ServedPace {
    fn from(pace: &Pace) -> Self {
        let Pace {
            per_second,
            burst,
            per_day,
        } = *pace;
        Self {
            per_second,
            burst,
            per_day,
        }
    }
}

impl<'a> Document<'a> {
    /// The enabled upstreams, by name.
    pub fn new(config: &Startup, upstreams: impl Iterator<Item = &'a Upstream>) -> Self {
        let mut listed: Vec<&Upstream> = upstreams.filter(|u| u.enabled).collect();
        listed.sort_by(|a, b| a.name.cmp(&b.name));
        let enabled = |name: &'static str| listed.iter().any(|u| u.name.as_str() == name);
        let serves = Serves {
            films: enabled(FILMS).then_some(FILMS),
            shows: enabled(SHOWS).then_some(SHOWS),
        };
        Self {
            serves,
            upstreams: listed
                .into_iter()
                .map(|u| Source {
                    name: u.name.as_str(),
                    attribution: &u.about.attribution,
                    terms: &u.about.terms,
                    link: &u.about.link,
                    paths: u
                        .paths()
                        .iter()
                        .map(ServedPath::from)
                        .chain(own(u.name.as_str()))
                        .collect(),
                    login: u.login_path(),
                })
                .collect(),
            pace: ServedPace::from(&config.pace),
            min_version: config.min_version,
            keep_secs: config.keep_secs,
            version: bowerbird_upstream::metadata_types::build::version(),
            build: BUILD,
        }
    }
}

/// The document as it is served: with what a deploy and the feed runs are watched by. Totals
/// only, nothing about a client.
#[derive(Serialize)]
pub struct Live<'a> {
    #[serde(flatten)]
    document: &'a serde_json::Value,
    /// By upstream; one never read is absent.
    feeds: BTreeMap<String, Feed>,
    counts: Counts<'a>,
}

#[derive(Serialize)]
struct Feed {
    /// Every change before this is applied.
    through: String,
    ran_at: String,
}

#[derive(Serialize)]
struct Counts<'a> {
    /// The process started then, with every count at 0.
    since: String,
    upstreams: BTreeMap<&'a str, Served>,
}

#[derive(Serialize)]
struct Served {
    requests: u64,
    /// Answered without an upstream call.
    hits: u64,
    upstream_calls: u64,
}

impl<'a> Live<'a> {
    pub fn new(
        document: &'a serde_json::Value,
        started_at: u64,
        feeds: BTreeMap<String, Position>,
        counters: impl Iterator<Item = (&'a str, &'a Counters)>,
    ) -> Self {
        let time = |secs: u64| date::timestamp(i64::try_from(secs).unwrap_or(i64::MAX));
        let count = |counter: &AtomicU64| counter.load(Ordering::Relaxed);
        Self {
            document,
            feeds: feeds
                .into_iter()
                .map(|(name, at)| {
                    let (through, ran_at) = (time(at.through), time(at.ran_at));
                    (name, Feed { through, ran_at })
                })
                .collect(),
            counts: Counts {
                since: time(started_at),
                upstreams: counters
                    .map(|(name, counters)| {
                        let served = Served {
                            requests: count(&counters.requests),
                            hits: count(&counters.hits),
                            upstream_calls: count(&counters.upstream_calls),
                        };
                        (name, served)
                    })
                    .collect(),
            },
        }
    }
}
