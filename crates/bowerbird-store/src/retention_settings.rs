use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct EventLogSettings {
    /// Days the event log keeps an Event; 0 keeps them all. Events about an open Want or
    /// Warning, or a Refusal's Job, stay longer.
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
    /// Days a finished Job and its step results are kept after it ended; 0 keeps them
    /// all. A Job of a Title with an open Want or Warning, one a Refusal names, one still
    /// seeding, and each Part's latest Job stay.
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
