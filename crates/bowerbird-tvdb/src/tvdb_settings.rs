use bowerbird_http::RateLimit;
use bowerbird_secrets::SecretName;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["api_key", "pin"]))]
pub struct TvdbSettings {
    /// Your TheTVDB API key, from your TheTVDB account.
    ///
    /// With one, shows are read from TheTVDB instead of Sonarr's Skyhook, unless
    /// `metadata.shows` is `tmdb`.
    pub api_key: Option<SecretName>,
    /// Your TheTVDB subscriber PIN, if your key needs one.
    pub pin: Option<SecretName>,
    /// Constant: how long an answer from TheTVDB is reused.
    #[serde(skip)]
    pub cache_hours: u64,
    /// Constant: TheTVDB publishes no limit; answers already saved do not count.
    #[serde(skip)]
    pub rate_limit: RateLimit,
}

impl Default for TvdbSettings {
    fn default() -> Self {
        Self {
            api_key: None,
            pin: None,
            cache_hours: 24,
            rate_limit: RateLimit::per_minute(120, 20),
        }
    }
}

impl SettingsSection for TvdbSettings {
    const KEY: &'static str = "tvdb";
}
