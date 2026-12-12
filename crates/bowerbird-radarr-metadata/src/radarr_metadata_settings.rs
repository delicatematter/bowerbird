use bowerbird_http::RateLimit;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Not `radarr`: that is the person's own Radarr, under `takeover`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct RadarrMetadataSettings {
    /// The service's root, as Radarr calls it. Tests, the playground or a mirror point it
    /// elsewhere.
    pub url: String,
    /// How long an answer is reused before it is fetched again.
    pub cache_hours: u64,
    /// The service publishes no limit; cached answers do not count.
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
