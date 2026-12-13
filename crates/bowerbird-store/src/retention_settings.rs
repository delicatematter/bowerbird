use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct RetentionSettings {
    /// How long the event log keeps an Event. Events an open Want, open Warning, Refusal or
    /// unfinished Sink still needs stay longer. 0: kept forever.
    pub events_days: u32,
    /// How long a finished Job and its steps are kept after it ended. A Job still seeding, one an
    /// open Want, Warning or Refusal needs, and each Part's latest Job stay; the latest loses the
    /// judgment of each Release it saw. 0: kept forever.
    pub jobs_days: u32,
}

impl Default for RetentionSettings {
    fn default() -> Self {
        Self {
            events_days: 365,
            jobs_days: 90,
        }
    }
}

impl bowerbird_settings::SettingsSection for RetentionSettings {
    const KEY: &'static str = "retention";
}
