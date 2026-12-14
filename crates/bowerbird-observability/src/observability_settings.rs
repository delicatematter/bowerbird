use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ObservabilitySettings {
    /// How much to log: `info`, or `debug` for more.
    ///
    /// To hear more from one part only, name it, like `info,bowerbird_rest=debug`.
    pub log_level: String,
}

impl Default for ObservabilitySettings {
    fn default() -> Self {
        Self {
            // rmcp logs every MCP request at info.
            log_level: "info,rmcp=warn".to_owned(),
        }
    }
}

impl SettingsSection for ObservabilitySettings {
    const KEY: &'static str = "observability";
    const RESTART: &'static [(&'static str, &'static str)] =
        &[("log_level", "Read once at start (#1308)")];
}
