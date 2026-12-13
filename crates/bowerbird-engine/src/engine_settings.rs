use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::pacing::{Backoff, CallBudget, Pacer};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct EngineSettings {
    /// Constant: how often the worker looks at unfinished Jobs when nothing wakes it.
    #[serde(skip)]
    pub poll_interval_seconds: u64,
    /// Constant: the first wait before a Want or adopted Title that failed to match is tried
    /// again; it doubles with every failed try.
    #[serde(skip)]
    pub match_interval_minutes: u64,
    /// Constant: the longest that wait grows to.
    #[serde(skip)]
    pub match_max_interval_minutes: u64,
    /// Constant: the least time between two searches for missing Parts, and between two
    /// matches of new Wants, so many Wants never burst at the Indexers or the metadata source.
    #[serde(skip)]
    pub start_spacing_seconds: u64,
    /// Constant: metadata source calls a minute spent matching adopted Titles, apart from
    /// Wants; capped at start to the source's Rate limit.
    #[serde(skip)]
    pub adopted_calls_per_minute: u32,
    /// After this many releases in a row are refused for a film or episode, Bowerbird stops
    /// searching for it and marks it Needs help. Clearing its refused releases starts the search
    /// again.
    pub max_failures: u32,
    /// When on, removing a film or show from the library also deletes its video files from disk;
    /// subtitles, artwork and folders stay. When off, its files stay on disk.
    pub delete_removed_files: bool,
    /// When on, Bowerbird also takes videos it cannot look inside, such as disc images (ISO,
    /// `VIDEO_TS`, `BDMV`), WMV or FLV, judging them by size alone. When off, it refuses such
    /// releases.
    pub place_unchecked: bool,
}

impl Default for EngineSettings {
    fn default() -> Self {
        Self {
            poll_interval_seconds: 30,
            match_interval_minutes: 60,
            match_max_interval_minutes: 24 * 60,
            start_spacing_seconds: 60,
            adopted_calls_per_minute: 100,
            max_failures: 3,
            delete_removed_files: false,
            place_unchecked: false,
        }
    }
}

impl EngineSettings {
    pub(crate) fn match_backoff(&self) -> Backoff {
        backoff(self.match_interval_minutes, self.match_max_interval_minutes)
    }

    /// Spaced starts, as many per poll as the spacing allows.
    pub(crate) fn pacer(&self) -> Pacer {
        let spacing = self.start_spacing_seconds.max(1);
        let per_tick = self.poll_interval_seconds.max(1).div_ceil(spacing);
        Pacer::new(
            seconds(spacing),
            usize::try_from(per_tick).unwrap_or(usize::MAX),
        )
    }

    /// A few calls at once at most: the source's own burst is for Wants.
    pub(crate) fn adopted_budget(&self) -> CallBudget {
        CallBudget::new(self.adopted_calls_per_minute, 10)
    }
}

fn seconds(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn backoff(first_minutes: u64, max_minutes: u64) -> Backoff {
    Backoff {
        first: seconds(first_minutes.saturating_mul(60)).max(1),
        max: seconds(max_minutes.saturating_mul(60)),
    }
}

impl SettingsSection for EngineSettings {
    const KEY: &'static str = "engine";
}
