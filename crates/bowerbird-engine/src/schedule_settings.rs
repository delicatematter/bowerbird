use bowerbird_core::Span;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// When the worker asks Trackers, and when it asks the person about a Want nothing was found for.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["search_every", "ask_if_still_wanted_after"]))]
pub struct ScheduleSettings {
    /// Constant: the most pages of a Tracker's Feed one poll reads while looking for the
    /// newest Release it saw last time. Not finding it opens a gap.
    #[serde(skip)]
    pub feed_max_pages: u32,
    /// Time between searches for missing or better files.
    ///
    /// The longest unsearched go first. They find what the Trackers' feeds missed. 0s turns them
    /// off, except after a gap in a Feed, which still searches at the catch-up pace.
    pub search_every: Span,
    /// How long without a find before asking if you still want it.
    ///
    /// For a wanted film or episode that is out, a Warning asks. If you keep it, the Warning asks
    /// again after as long. Counted in whole days: part of one counts as one.
    pub ask_if_still_wanted_after: Span,
    /// Constant: time between searches while the backlog search catches up after a gap in a
    /// Feed.
    #[serde(skip)]
    pub backlog_catch_up: Span,
    /// Constant: how long the backlog search catches up after a gap opens, taking Parts searched
    /// before the gap too.
    #[serde(skip)]
    pub backlog_catch_up_hours: f64,
    /// Constant: how long the backlog search leaves a Part alone after its last search, unless a
    /// gap opened since.
    #[serde(skip)]
    pub backlog_min_interval_hours: f64,
}

impl Default for ScheduleSettings {
    fn default() -> Self {
        Self {
            feed_max_pages: 10,
            search_every: Span::minutes(15),
            ask_if_still_wanted_after: Span::days(180),
            backlog_catch_up: Span::minutes(2),
            backlog_catch_up_hours: 12.0,
            backlog_min_interval_hours: 24.0,
        }
    }
}

impl ScheduleSettings {
    /// Seconds between two backlog searches, faster while catching up; `None` while off.
    pub(crate) fn backlog_spacing(&self, catching_up: bool) -> Option<i64> {
        let spacing = if catching_up {
            self.backlog_catch_up
        } else {
            self.search_every
        };
        (!spacing.is_zero()).then(|| spacing.as_i64())
    }

    pub(crate) fn catch_up(&self) -> i64 {
        minutes(self.backlog_catch_up_hours * 60.0)
    }

    /// For the check by date.
    pub(crate) fn ask_if_still_wanted_after_days(&self) -> u32 {
        u32::try_from(self.ask_if_still_wanted_after.seconds().div_ceil(86_400)).unwrap_or(u32::MAX)
    }

    /// Seconds.
    pub fn backlog_min_interval(&self) -> i64 {
        minutes(self.backlog_min_interval_hours * 60.0)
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

impl SettingsSection for ScheduleSettings {
    const KEY: &'static str = "schedules";
}
