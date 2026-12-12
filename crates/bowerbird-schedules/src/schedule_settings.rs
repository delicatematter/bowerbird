use std::collections::BTreeMap;

use bowerbird_core::schedule::{ScheduleName, UtcOffset, When};
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ScheduleSettings {
    /// The offset a Schedule's time of day is read in, `+HH:MM` east of UTC. Fixed: it
    /// does not follow daylight saving. Default UTC.
    pub utc_offset: UtcOffset,
    /// An install's own default for a built-in Schedule, by name, over Bowerbird's. Read
    /// only when the store first sees the Schedule; after that, `schedule_set` changes it.
    pub defaults: BTreeMap<ScheduleName, ScheduleDefault>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ScheduleDefault {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when: Option<When>,
}

impl SettingsSection for ScheduleSettings {
    const KEY: &'static str = "schedules";
}
