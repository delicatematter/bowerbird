use bowerbird_http::RateLimit;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Radarr's public metadata service, not a person's own Radarr.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct RadarrMetadataSettings {
    /// The address of Radarr's metadata service, which Bowerbird asks about films when
    /// `metadata.films` is `radarr_metadata`.
    pub url: String,
    /// How long Bowerbird reuses an answer from the service before asking again.
    pub cache_hours: u64,
    /// How often Bowerbird may call the service. It publishes no limit; cached answers do not
    /// count.
    pub rate_limit: RateLimit,
}

impl Default for RadarrMetadataSettings {
    fn default() -> Self {
        Self {
            url: "https://api.radarr.video/v1".to_owned(),
            cache_hours: 24,
            rate_limit: RateLimit {
                per_minute: 60,
                burst: 10,
                per_day: None,
            },
        }
    }
}

impl SettingsSection for RadarrMetadataSettings {
    const KEY: &'static str = "radarr_metadata";
}
