use bowerbird_core::schedule::{self, ScheduleName};
use bowerbird_core::{Span, ValidationError};
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Each schedule a person can change, how far a feed is read, and when to ask about a want nothing
/// was found for.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["ask_if_still_wanted_after", "new_releases", "search_again", "stuck_downloads", "library_scan", "enumerate", "pruning", "watch_sync", "prowlarr_sync", "list_sync"]))]
pub struct ScheduleSettings {
    /// Constant: the most pages of a tracker's feed one poll reads while looking for the
    /// newest release it saw last time. Not finding it, the poll moves on: a gap.
    #[serde(skip)]
    pub feed_max_pages: u32,
    /// How long without a find before asking if you still want it.
    ///
    /// For a wanted film or episode that is out, a warning asks. If you keep it, the warning asks
    /// again after as long. Counted in whole days: part of one counts as one.
    pub ask_if_still_wanted_after: Span,
    /// Reads each tracker's newest releases.
    pub new_releases: ScheduleChoice,
    /// Searches for what had to wait.
    pub search_again: ScheduleChoice,
    /// Cancels a stuck download and tries another release.
    pub stuck_downloads: ScheduleChoice,
    /// Finds files added or removed outside Bowerbird.
    pub library_scan: ScheduleChoice,
    /// Runs automations on each film, show and season.
    pub enumerate: ScheduleChoice,
    /// Deletes old activity and finished jobs.
    pub pruning: ScheduleChoice,
    /// Reads what was watched while watch data syncs.
    pub watch_sync: ScheduleTime,
    /// Adds and removes trackers as a connected Prowlarr has them.
    pub prowlarr_sync: ScheduleTime,
    /// Reads each list while one is enabled.
    pub list_sync: ScheduleTime,
}

/// What a person set of a Schedule. One unset is as `SCHEDULE_DEFAULTS` has it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["enabled", "when"]))]
pub struct ScheduleChoice {
    /// Runs by itself.
    pub enabled: Option<bool>,
    /// How long from one run's start to the next.
    pub when: Option<Span>,
}

/// [`ScheduleChoice`] of one that is on exactly while its feature is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["when"]))]
pub struct ScheduleTime {
    /// How long from one run's start to the next.
    pub when: Option<Span>,
}

impl Default for ScheduleSettings {
    fn default() -> Self {
        Self {
            feed_max_pages: 20,
            ask_if_still_wanted_after: Span::days(180),
            new_releases: ScheduleChoice::default(),
            search_again: ScheduleChoice::default(),
            stuck_downloads: ScheduleChoice::default(),
            library_scan: ScheduleChoice::default(),
            enumerate: ScheduleChoice::default(),
            pruning: ScheduleChoice::default(),
            watch_sync: ScheduleTime::default(),
            prowlarr_sync: ScheduleTime::default(),
            list_sync: ScheduleTime::default(),
        }
    }
}

impl ScheduleSettings {
    /// What a person set of `name`.
    pub fn of(&self, name: ScheduleName) -> ScheduleChoice {
        let timed = |one: ScheduleTime| ScheduleChoice {
            enabled: None,
            when: one.when,
        };
        match name {
            ScheduleName::NewReleases => self.new_releases,
            ScheduleName::SearchAgain => self.search_again,
            ScheduleName::StuckDownloads => self.stuck_downloads,
            ScheduleName::LibraryScan => self.library_scan,
            ScheduleName::Enumerate => self.enumerate,
            ScheduleName::Pruning => self.pruning,
            ScheduleName::WatchSync => timed(self.watch_sync),
            ScheduleName::ProwlarrSync => timed(self.prowlarr_sync),
            ScheduleName::ListSync => timed(self.list_sync),
            // Fixed, or no Schedule now.
            ScheduleName::MetadataRefresh
            | ScheduleName::MissingSearch
            | ScheduleName::TitleRefresh
            | ScheduleName::Certificate => ScheduleChoice::default(),
        }
    }

    /// For the check by date.
    pub(crate) fn ask_if_still_wanted_after_days(&self) -> u32 {
        u32::try_from(self.ask_if_still_wanted_after.seconds().div_ceil(86_400)).unwrap_or(u32::MAX)
    }
}

impl SettingsSection for ScheduleSettings {
    const KEY: &'static str = "schedules";

    fn validate(&self) -> Vec<ValidationError> {
        (ScheduleName::ALL.iter())
            .filter_map(|name| {
                let refused = schedule::check(self.of(*name).when?).err()?;
                let key = format!("{}.{name}.when", Self::KEY);
                Some(ValidationError::new(key, refused))
            })
            .collect()
    }
}
