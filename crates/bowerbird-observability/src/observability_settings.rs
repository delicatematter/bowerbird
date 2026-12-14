use bowerbird_secrets::SecretName;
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
    /// Send errors to this Sentry project.
    ///
    /// Its DSN. A change takes effect at the next start. If empty, errors are sent nowhere.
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
    const RESTART: &'static [(&'static str, &'static str)] = &[
        ("log_level", "Read once at start (#1308)"),
        ("sentry_dsn", "The error reporter starts once"),
    ];
}
