//! The `/about` document: the client contract. Its own types, so a field added to the config
//! joins the contract only when it is added here too.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;

use crate::config::{Pace, Startup};
use crate::metrics::Counters;
use crate::relay::titles::{FILMS, SHOWS, paths};
use crate::store::Position;
use crate::upstream::Upstream;
use bowerbird_metadata_api::metadata_types::build::Version;
use bowerbird_metadata_api::metadata_types::date;

#[derive(Serialize)]
pub struct Document<'a> {
    upstreams: Vec<Source<'a>>,
    /// The upstream each kind comes from, for the credit beside it.
    serves: Serves,
    pace: ServedPace,
    min_version: Version,
    keep_secs: u64,
    /// This relay's own version, as `bowerbird_metadata_api::metadata_types::build::version()` states it.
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
    /// Every path read from this upstream, so a client asks for no other.
    paths: Vec<ServedPath>,
}

#[derive(Serialize)]
struct ServedPath {
    prefix: &'static str,
    /// The names its query may carry.
    query: &'static [&'static str],
}

/// Set by `deploy/relay/release.sh`; a plain `cargo build` has none.
pub const BUILD: Option<&str> = option_env!("BOWERBIRD_RELAY_BUILD");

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

fn paths_of(name: &str) -> Vec<ServedPath> {
    paths()
        .filter(|(_, _, upstream)| *upstream == name)
        .map(|(prefix, query, _)| ServedPath { prefix, query })
        .collect()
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
                    paths: paths_of(u.name.as_str()),
                })
                .collect(),
            pace: ServedPace::from(&config.pace),
            min_version: config.min_version,
            keep_secs: config.keep_secs,
            version: bowerbird_metadata_api::metadata_types::build::version(),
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
