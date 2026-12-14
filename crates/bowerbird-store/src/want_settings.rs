use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct WantSettings {
    /// Days with nothing found before asking if you still want it.
    ///
    /// For a wanted film or episode that is out, a Warning asks. If you keep it, the Warning asks
    /// again after as many days.
    pub ask_after_days: u32,
}

impl Default for WantSettings {
    fn default() -> Self {
        Self {
            ask_after_days: 180,
        }
    }
}

impl bowerbird_settings::SettingsSection for WantSettings {
    const KEY: &'static str = "wants";
}
