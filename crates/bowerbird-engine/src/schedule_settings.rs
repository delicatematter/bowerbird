use bowerbird_core::Span;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// How far a Feed is read, and when to ask the person about a Want nothing was found for.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["ask_if_still_wanted_after"]))]
pub struct ScheduleSettings {
    /// Constant: the most pages of a Tracker's Feed one poll reads while looking for the
    /// newest Release it saw last time. Not finding it, the poll moves on: a gap.
    #[serde(skip)]
    pub feed_max_pages: u32,
    /// How long without a find before asking if you still want it.
    ///
    /// For a wanted film or episode that is out, a Warning asks. If you keep it, the Warning asks
    /// again after as long. Counted in whole days: part of one counts as one.
    pub ask_if_still_wanted_after: Span,
}

impl Default for ScheduleSettings {
    fn default() -> Self {
        Self {
            feed_max_pages: 20,
            ask_if_still_wanted_after: Span::days(180),
        }
    }
}

impl ScheduleSettings {
    /// For the check by date.
    pub(crate) fn ask_if_still_wanted_after_days(&self) -> u32 {
        u32::try_from(self.ask_if_still_wanted_after.seconds().div_ceil(86_400)).unwrap_or(u32::MAX)
    }
}

impl SettingsSection for ScheduleSettings {
    const KEY: &'static str = "schedules";
}
