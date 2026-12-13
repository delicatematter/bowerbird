use bowerbird_http::RateLimit;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct SkyhookSettings {
    /// The address of Sonarr's Skyhook, which Bowerbird asks about shows when `metadata.shows` is
    /// `skyhook`.
    pub url: String,
    /// How long Bowerbird reuses an answer from Skyhook before asking again.
    pub cache_hours: u64,
    /// How often Bowerbird may call Skyhook. It publishes no limit; cached answers do not count.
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
