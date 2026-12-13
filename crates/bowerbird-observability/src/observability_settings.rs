use bowerbird_secrets::SecretName;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ObservabilitySettings {
    /// Which log lines Bowerbird writes, as `tracing` filter directives: `info`, or
    /// `info,bowerbird_rest=debug` for more from one part. `rmcp` stays at `warn`.
    pub log_level: String,
    /// The Secret holding where to send errors in Sentry: the project's DSN, which holds its
    /// key. Read at start. Unset: nothing is sent.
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
