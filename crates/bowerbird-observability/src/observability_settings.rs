use bowerbird_secrets::SecretName;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ObservabilitySettings {
    /// How much Bowerbird writes to its log: `info` for everyday use, `debug` for more. To hear
    /// more from one part only, name it, e.g. `info,bowerbird_rest=debug`.
    pub log_level: String,
    /// Your Sentry project's DSN, to send Bowerbird's errors there; a change takes effect at the
    /// next start. If empty, errors are sent nowhere.
    pub sentry_dsn: Option<SecretName>,
}

impl Default for ObservabilitySettings {
    fn default() -> Self {
        Self {
            // rmcp logs every MCP request at info.
            log_level: "info,rmcp=warn".to_owned(),
            sentry_dsn: None,
        }
    }
}

impl SettingsSection for ObservabilitySettings {
    const KEY: &'static str = "observability";
}
