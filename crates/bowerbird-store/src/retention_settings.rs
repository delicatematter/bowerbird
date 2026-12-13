use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct RetentionSettings {
    /// How many days Activity keeps each entry. Entries an open Want, an open Warning or a refused
    /// release still needs stay longer, as do those not yet sent to Jellyfin or a webhook; 0 keeps them forever.
    pub events_days: u32,
    /// How many days Bowerbird keeps a finished Job and its steps. Jobs still seeding or needed by
    /// an open Want, Warning or refused release stay, and so does each film's or episode's latest
    /// Job, without the releases it compared; 0 keeps them forever.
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
