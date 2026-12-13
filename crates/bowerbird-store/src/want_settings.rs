use bowerbird_core::id::ProfileId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct WantSettings {
    /// How long a wanted film or episode may be out with nothing found before a Warning asks
    /// whether it is still wanted; keeping it asks again after as long.
    pub ask_after_days: u32,
    /// The Profile a new Want gets when none is given, and an Import's unless it picks one.
    pub default_profile: ProfileId,
}

impl Default for WantSettings {
    fn default() -> Self {
        Self {
            ask_after_days: 180,
            default_profile: ProfileId::new("any"),
        }
    }
}

impl bowerbird_settings::SettingsSection for WantSettings {
    const KEY: &'static str = "wants";
}
