use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct RetentionSettings {
    /// Days to keep Activity, or 0 to keep it forever.
    ///
    /// Entries an open Want, an open Warning or a refused release still needs stay longer, as do
    /// those not yet sent to Jellyfin.
    pub events_days: u32,
    /// Days to keep finished Jobs, or 0 to keep them forever.
    ///
    /// Jobs still seeding or needed by an open Want, Warning or refused release stay. So does each
    /// film's or episode's latest Job, without the releases it compared.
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
