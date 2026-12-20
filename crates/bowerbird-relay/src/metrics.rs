//! Counters only, in Prometheus text. No addresses, ids or paths.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::limit::Cap;
use crate::names::UpstreamName;
use bowerbird_upstream::metadata_types::build::Version;

#[derive(Default)]
pub struct Counters {
    pub requests: AtomicU64,
    pub hits: AtomicU64,
    pub misses: AtomicU64,
    pub stale: AtomicU64,
    pub revalidated: AtomicU64,
    pub upstream_calls: AtomicU64,
    pub bytes_out: AtomicU64,
}

pub struct Metrics {
    per_upstream: HashMap<UpstreamName, Counters>,
    unrouted: Counters,
    refusals: Mutex<BTreeMap<(String, &'static str), u64>>,
    versions: Mutex<BTreeMap<String, u64>>,
}

/// Distinct versions counted by name; past it, `other`. A `User-Agent` is the client's to
/// write, so the labels must not grow without bound.
const MAX_VERSIONS: usize = 64;

impl Metrics {
    pub fn new(upstreams: impl IntoIterator<Item = UpstreamName>) -> Self {
        Self {
            per_upstream: upstreams
                .into_iter()
                .map(|name| (name, Counters::default()))
                .collect(),
            unrouted: Counters::default(),
            refusals: Mutex::new(BTreeMap::new()),
            versions: Mutex::new(BTreeMap::new()),
        }
    }

    pub fn of(&self, upstream: Option<&UpstreamName>) -> &Counters {
        upstream
            .and_then(|name| self.per_upstream.get(name))
            .unwrap_or(&self.unrouted)
    }

    pub fn refuse(&self, upstream: Option<&UpstreamName>, reason: &'static str) {
        let label = upstream.map_or_else(|| "none".to_owned(), ToString::to_string);
        let mut refusals = self.refusals.lock().unwrap_or_else(|p| p.into_inner());
        *refusals.entry((label, reason)).or_default() += 1;
    }

    /// One request from a served `version`.
    pub fn count_version(&self, version: Version) {
        let mut versions = self.versions.lock().unwrap_or_else(|p| p.into_inner());
        let mut label = version.to_string();
        if !versions.contains_key(&label) && versions.len() >= MAX_VERSIONS {
            label = "other".to_owned();
        }
        *versions.entry(label).or_default() += 1;
    }

    pub fn render(
        &self,
        cache_bytes: u64,
        month_egress: u64,
        day_egress: u64,
        cap: Option<Cap>,
        unsent: u64,
    ) -> String {
        let mut out = String::new();
        let mut names: Vec<(&str, &Counters)> = self
            .per_upstream
            .iter()
            .map(|(name, c)| (name.as_str(), c))
            .collect();
        names.sort_by_key(|(name, _)| *name);
        names.push(("none", &self.unrouted));
        type Field = fn(&Counters) -> &AtomicU64;
        let series: [(&str, Field); 7] = [
            ("relay_requests_total", |c| &c.requests),
            ("relay_cache_hits_total", |c| &c.hits),
            ("relay_cache_misses_total", |c| &c.misses),
            ("relay_cache_stale_total", |c| &c.stale),
            ("relay_cache_revalidated_total", |c| &c.revalidated),
            ("relay_upstream_calls_total", |c| &c.upstream_calls),
            ("relay_bytes_out_total", |c| &c.bytes_out),
        ];
        for (metric, field) in series {
            let _ = writeln!(out, "# TYPE {metric} counter");
            for (name, counters) in &names {
                let value = field(counters).load(Ordering::Relaxed);
                let _ = writeln!(out, "{metric}{{upstream=\"{name}\"}} {value}");
            }
        }
        let _ = writeln!(out, "# TYPE relay_refusals_total counter");
        let refusals = self.refusals.lock().unwrap_or_else(|p| p.into_inner());
        for ((name, reason), value) in refusals.iter() {
            let _ = writeln!(
                out,
                "relay_refusals_total{{upstream=\"{name}\",reason=\"{reason}\"}} {value}"
            );
        }
        let _ = writeln!(out, "# TYPE relay_requests_by_version_total counter");
        let versions = self.versions.lock().unwrap_or_else(|p| p.into_inner());
        for (version, value) in versions.iter() {
            let _ = writeln!(
                out,
                "relay_requests_by_version_total{{version=\"{version}\"}} {value}"
            );
        }
        let _ = writeln!(out, "# TYPE relay_cache_bytes gauge");
        let _ = writeln!(out, "relay_cache_bytes {cache_bytes}");
        let _ = writeln!(out, "# TYPE relay_month_egress_bytes gauge");
        let _ = writeln!(out, "relay_month_egress_bytes {month_egress}");
        let _ = writeln!(out, "# TYPE relay_day_egress_bytes gauge");
        let _ = writeln!(out, "relay_day_egress_bytes {day_egress}");
        let _ = writeln!(out, "# TYPE relay_egress_cap_in_force gauge");
        for each in [Cap::DailySoft, Cap::MonthlySoft, Cap::MonthlyHard] {
            let on = u8::from(cap == Some(each));
            let _ = writeln!(
                out,
                "relay_egress_cap_in_force{{cap=\"{}\"}} {on}",
                each.label()
            );
        }
        let _ = writeln!(out, "# TYPE relay_unsent_bytes gauge");
        let _ = writeln!(out, "relay_unsent_bytes {unsent}");
        out
    }
}

pub fn add(counter: &AtomicU64, by: u64) {
    counter.fetch_add(by, Ordering::Relaxed);
}
