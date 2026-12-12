use bowerbird_http::RateLimit;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct SkyhookSettings {
    /// Skyhook's TheTVDB root, as Sonarr v4 calls it. Tests, the playground or a mirror
    /// point it elsewhere.
    pub url: String,
    /// How long an answer is reused before it is fetched again.
    pub cache_hours: u64,
    /// Skyhook publishes no limit; cached answers do not count.
    pub rate_limit: RateLimit,
}

impl Default for SkyhookSettings {
    fn default() -> Self {
        Self {
            url: "https://skyhook.sonarr.tv/v1/tvdb".to_owned(),
            cache_hours: 24,
            rate_limit: RateLimit {
                per_minute: 60,
                burst: 10,
                per_day: None,
            },
        }
    }
}

impl SettingsSection for SkyhookSettings {
    const KEY: &'static str = "skyhook";
}
