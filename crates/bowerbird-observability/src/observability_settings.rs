use bowerbird_secrets::SecretName;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ObservabilitySettings {
    /// Which log lines Bowerbird writes, as `tracing` filter directives: `info`, or
    /// `info,bowerbird_rest=debug` for more from one part.
    pub log_level: String,
    /// How log lines are written: `text`, `json`, or `auto`: text when stderr is a terminal, JSON
    /// otherwise.
    pub log_format: LogFormat,
    /// The Secret holding where to send errors in Sentry: the project's DSN, which holds its
    /// key. Read at start. Unset: nothing is sent.
    pub sentry_dsn: Option<SecretName>,
}

impl Default for ObservabilitySettings {
    fn default() -> Self {
        Self {
            // rmcp logs every MCP request at info.
            log_level: "info,rmcp=warn".to_owned(),
            log_format: LogFormat::default(),
            sentry_dsn: None,
        }
    }
}

impl SettingsSection for ObservabilitySettings {
    const KEY: &'static str = "observability";
}

bowerbird_core::text_enum! {
    #[derive(Default)]
    pub enum LogFormat ("log format") {
        /// Text when stderr is a terminal, JSON otherwise.
        #[default]
        Auto = "auto",
        Text = "text",
        Json = "json",
    }
}
