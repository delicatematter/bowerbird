use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Checks that refuse a wrong file. Primary matching has no switch.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["replace_length", "audio"]))]
pub struct MatchingSettings {
    /// Refuse a download far off the held file's length.
    ///
    /// Refused when it runs more than 40% off the held file and also more than 40% off the
    /// listed time.
    pub replace_length: bool,
    /// Refuse a download with no audio, or only commentary.
    pub audio: bool,
}

impl Default for MatchingSettings {
    fn default() -> Self {
        Self {
            replace_length: true,
            audio: true,
        }
    }
}

impl SettingsSection for MatchingSettings {
    const KEY: &'static str = "matching";
}
