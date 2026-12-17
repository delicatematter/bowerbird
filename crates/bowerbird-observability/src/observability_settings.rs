use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tracing_subscriber::filter::LevelFilter;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["log_level", "metrics"]))]
pub struct ObservabilitySettings {
    /// The lowest level of Bowerbird's own lines to write.
    pub log_level: LogLevel,
    /// Serve `/metrics`, which the Stats page draws from.
    ///
    /// Off, `/metrics` answers 404 and the Stats page shows only a link to this setting.
    pub metrics: bool,
}

/// Metrics on, so a scraper set up before the switch keeps working.
impl Default for ObservabilitySettings {
    fn default() -> Self {
        Self {
            log_level: LogLevel::default(),
            metrics: true,
        }
    }
}

/// OpenTelemetry's severity words; `fatal` writes panics alone.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Debug,
    #[default]
    Info,
    Warn,
    Error,
    Fatal,
}

impl LogLevel {
    /// The lowest level of Bowerbird's own lines that is written; `Fatal` writes none.
    pub(crate) fn own(self) -> LevelFilter {
        match self {
            Self::Debug => LevelFilter::DEBUG,
            Self::Info => LevelFilter::INFO,
            Self::Warn => LevelFilter::WARN,
            Self::Error => LevelFilter::ERROR,
            Self::Fatal => LevelFilter::OFF,
        }
    }
}

impl SettingsSection for ObservabilitySettings {
    const KEY: &'static str = "observability";
}
