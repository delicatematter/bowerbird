use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct EventLogSettings {
    /// How long the event log keeps an Event. Events an open Want, open Warning, Refusal or
    /// unfinished Sink still needs stay longer. 0: kept forever.
    pub keep_days: u32,
}

impl Default for EventLogSettings {
    fn default() -> Self {
        Self { keep_days: 365 }
    }
}

impl bowerbird_settings::SettingsSection for EventLogSettings {
    const KEY: &'static str = "events";
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct JobHistorySettings {
    /// How long a finished Job and its steps are kept after it ended. A Job still seeding, one an
    /// open Want, Warning or Refusal needs, and each Part's latest Job stay. 0: kept forever.
    pub keep_days: u32,
}

impl Default for JobHistorySettings {
    fn default() -> Self {
        Self { keep_days: 90 }
    }
}

impl bowerbird_settings::SettingsSection for JobHistorySettings {
    const KEY: &'static str = "jobs";
}
