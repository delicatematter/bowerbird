use bowerbird_core::ValidationError;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// When the worker asks Indexers: following their Feeds, searching, and the comb.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct IndexerSettings {
    /// How often each Indexer's Feed is polled; an Indexer may set its own. Fractional so
    /// stubs_flow can poll every second.
    pub feed_interval_minutes: f64,
    /// At most this many pages per poll while looking for the Cursor. Not reaching it opens
    /// a gap.
    pub feed_max_pages: u32,
    /// While any Indexer has no usable Feed, each missing Part is searched again this long
    /// after its last search.
    pub search_interval_hours: f64,
    /// The comb: searches an hour over everything missing or below its cutoff, oldest
    /// searched first, so nothing hangs on having seen the Feed at the right moment.
    pub comb_per_hour: f64,
    /// The comb's rate for `comb_catch_up_hours` after a gap opens.
    pub comb_catch_up_per_hour: f64,
    pub comb_catch_up_hours: f64,
    /// The comb leaves a Part alone this long after its last search, unless a gap opened
    /// since.
    pub comb_min_interval_hours: f64,
    /// How long a Release id is remembered as seen in a Feed.
    pub seen_days: u32,
}

impl Default for IndexerSettings {
    fn default() -> Self {
        Self {
            feed_interval_minutes: 15.0,
            feed_max_pages: 10,
            search_interval_hours: 24.0,
            comb_per_hour: 4.0,
            comb_catch_up_per_hour: 30.0,
            comb_catch_up_hours: 12.0,
            comb_min_interval_hours: 24.0,
            seen_days: 90,
        }
    }
}

impl IndexerSettings {
    pub(crate) fn feed_interval(&self, own: Option<f64>) -> i64 {
        minutes(own.unwrap_or(self.feed_interval_minutes)).max(1)
    }

    pub(crate) fn search_interval(&self) -> i64 {
        minutes(self.search_interval_hours * 60.0).max(1)
    }

    /// Seconds between two comb searches, faster while catching up.
    pub(crate) fn comb_spacing(&self, catching_up: bool) -> i64 {
        let per_hour = if catching_up {
            self.comb_catch_up_per_hour
        } else {
            self.comb_per_hour
        };
        if per_hour <= 0.0 {
            return i64::MAX;
        }
        seconds(3600.0 / per_hour).max(1)
    }

    pub(crate) fn catch_up(&self) -> i64 {
        minutes(self.comb_catch_up_hours * 60.0)
    }

    /// Seconds.
    pub fn comb_min_interval(&self) -> i64 {
        minutes(self.comb_min_interval_hours * 60.0)
    }

    pub(crate) fn seen_for(&self) -> i64 {
        i64::from(self.seen_days) * 86_400
    }

    /// Settings sections have no validate hook, so `main.rs` calls this at startup.
    pub fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        for (key, value, zero) in [
            ("feed_interval_minutes", self.feed_interval_minutes, false),
            ("search_interval_hours", self.search_interval_hours, false),
            ("comb_per_hour", self.comb_per_hour, true),
            ("comb_catch_up_per_hour", self.comb_catch_up_per_hour, true),
            ("comb_catch_up_hours", self.comb_catch_up_hours, true),
            (
                "comb_min_interval_hours",
                self.comb_min_interval_hours,
                true,
            ),
        ] {
            let ok = value.is_finite() && (value > 0.0 || (zero && value == 0.0));
            if !ok {
                let bound = if zero { "0 or more" } else { "above 0" };
                errors.push(ValidationError::new(
                    format!("indexers.{key}"),
                    format!("must be a number {bound}"),
                ));
            }
        }
        if self.feed_max_pages == 0 {
            errors.push(ValidationError::new(
                "indexers.feed_max_pages",
                "must be 1 or more",
            ));
        }
        errors
    }
}

fn minutes(minutes: f64) -> i64 {
    seconds(minutes * 60.0)
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "validated finite and non-negative; `as` saturates"
)]
fn seconds(seconds: f64) -> i64 {
    seconds.round() as i64
}

impl SettingsSection for IndexerSettings {
    const KEY: &'static str = "indexers";
}
