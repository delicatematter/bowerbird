use bowerbird_core::ValidationError;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// When the worker asks Indexers: following their Feeds, searching, and the comb.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct IndexerSettings {
    /// Constant: the most pages of an Indexer's Feed one poll reads while looking for the
    /// newest Release it saw last time. Not finding it opens a gap.
    #[serde(skip)]
    pub feed_max_pages: u32,
    /// How many background searches an hour Bowerbird makes for films and episodes that are missing
    /// or could be better, the longest unsearched first. They find what the Indexers' feeds of new
    /// releases missed; 0 turns them off.
    pub comb_per_hour: f64,
    /// Constant: searches an hour while the comb catches up after a gap in a Feed.
    #[serde(skip)]
    pub comb_catch_up_per_hour: f64,
    /// Constant: how long the comb catches up after a gap opens, taking Parts searched before
    /// the gap too.
    #[serde(skip)]
    pub comb_catch_up_hours: f64,
    /// Constant: how long the comb leaves a Part alone after its last search, unless a gap
    /// opened since.
    #[serde(skip)]
    pub comb_min_interval_hours: f64,
}

impl Default for IndexerSettings {
    fn default() -> Self {
        Self {
            feed_max_pages: 10,
            comb_per_hour: 4.0,
            comb_catch_up_per_hour: 30.0,
            comb_catch_up_hours: 12.0,
            comb_min_interval_hours: 24.0,
        }
    }
}

impl IndexerSettings {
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
        if self.comb_per_hour.is_finite() && self.comb_per_hour >= 0.0 {
            return Vec::new();
        }
        vec![ValidationError::new(
            "indexers.comb_per_hour",
            "must be a number 0 or more",
        )]
    }
}
