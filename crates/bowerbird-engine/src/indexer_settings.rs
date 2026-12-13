use bowerbird_core::ValidationError;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// When the worker asks Indexers: following their Feeds, searching, and the comb.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct IndexerSettings {
    /// The most pages of an Indexer's Feed one poll reads while looking for the newest Release it
    /// saw last time. Not finding it opens a gap: Releases may have been missed, so the comb
    /// catches up.
    pub feed_max_pages: u32,
    /// Searches an hour the comb starts over every Part missing or wanting better, oldest searched
    /// first, so nothing depends on catching a Release in a Feed. 0 stops the comb.
    pub comb_per_hour: f64,
    /// Searches an hour the comb starts while it catches up after a gap in a Feed.
    pub comb_catch_up_per_hour: f64,
    /// How long the comb catches up after a gap in a Feed opens, searching faster and taking Parts
    /// searched before the gap too.
    pub comb_catch_up_hours: f64,
    /// How long the comb leaves a Part alone after its last search, unless a gap in a Feed opened
    /// since.
    pub comb_min_interval_hours: f64,
    /// How long Bowerbird remembers a Release a Feed showed, so a later poll does not judge it
    /// again.
    pub seen_days: u32,
}

impl Default for IndexerSettings {
    fn default() -> Self {
        Self {
            feed_max_pages: 10,
            comb_per_hour: 4.0,
            comb_catch_up_per_hour: 30.0,
            comb_catch_up_hours: 12.0,
            comb_min_interval_hours: 24.0,
            seen_days: 90,
        }
    }
}

impl IndexerSettings {
    /// An Indexer's own least time between polls, in seconds; none without one.
    pub(crate) fn feed_floor(own: Option<f64>) -> i64 {
        own.map_or(0, |minutes_| minutes(minutes_).max(1))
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

    fn invalid(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        for (key, value) in [
            ("comb_per_hour", self.comb_per_hour),
            ("comb_catch_up_per_hour", self.comb_catch_up_per_hour),
            ("comb_catch_up_hours", self.comb_catch_up_hours),
            ("comb_min_interval_hours", self.comb_min_interval_hours),
        ] {
            if !(value.is_finite() && value >= 0.0) {
                errors.push(ValidationError::new(
                    format!("indexers.{key}"),
                    "must be a number 0 or more",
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

    fn validate(&self) -> Vec<ValidationError> {
        self.invalid()
    }
}
