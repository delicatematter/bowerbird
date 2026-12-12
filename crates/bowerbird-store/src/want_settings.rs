use bowerbird_core::id::ProfileId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct WantSettings {
    /// Days a wanted film or episode is out with nothing found before a `still_wanted`
    /// Warning asks whether it is still wanted; keeping it asks again after as many.
    pub ask_after_days: u32,
    /// The Profile `want_add` uses when given none. Must name a Profile at startup.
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
