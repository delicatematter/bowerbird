use bowerbird_core::{Frequency, Span};
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// When the worker asks Trackers: following their Feeds, searching, and the comb.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct TrackerSettings {
    /// Constant: the most pages of a Tracker's Feed one poll reads while looking for the
    /// newest Release it saw last time. Not finding it opens a gap.
    #[serde(skip)]
    pub feed_max_pages: u32,
    /// Background searches for missing or better files, like 4/h.
    ///
    /// The longest unsearched go first. They find what the Trackers' feeds missed. 0 turns them
    /// off, except after a gap in a Feed, which still combs at the catch-up pace.
    pub comb: Frequency,
    /// Constant: searches while the comb catches up after a gap in a Feed.
    #[serde(skip)]
    pub comb_catch_up: Frequency,
    /// Constant: how long the comb catches up after a gap opens, taking Parts searched before
    /// the gap too.
    #[serde(skip)]
    pub comb_catch_up_hours: f64,
    /// Constant: how long the comb leaves a Part alone after its last search, unless a gap
    /// opened since.
    #[serde(skip)]
    pub comb_min_interval_hours: f64,
}

impl Default for TrackerSettings {
    fn default() -> Self {
        Self {
            feed_max_pages: 10,
            comb: Frequency::new(4, Span::hours(1)),
            comb_catch_up: Frequency::new(30, Span::hours(1)),
            comb_catch_up_hours: 12.0,
            comb_min_interval_hours: 24.0,
        }
    }
}

impl TrackerSettings {
    /// Seconds between two comb searches, faster while catching up; `None` while off.
    pub(crate) fn comb_spacing(&self, catching_up: bool) -> Option<i64> {
        let comb = if catching_up {
            self.comb_catch_up
        } else {
            self.comb
        };
        let spacing = comb.spacing()?;
        Some(seconds(spacing.as_secs_f64()).max(1))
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
    reason = "finite and non-negative; `as` saturates"
)]
fn seconds(seconds: f64) -> i64 {
    seconds.round() as i64
}

impl SettingsSection for TrackerSettings {
    const KEY: &'static str = "trackers";
    const RESTART: &'static [(&'static str, &'static str)] =
        &[("comb", "Read once at start (#1304)")];
}
