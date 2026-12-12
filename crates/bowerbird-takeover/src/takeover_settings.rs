use bowerbird_http::RateLimit;
use bowerbird_settings::{Secret, SettingsSection};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct TakeoverSettings {
    /// Unset: `takeover` has no Radarr to read.
    pub radarr: Option<TakeoverSourceSettings>,
    pub sonarr: Option<TakeoverSourceSettings>,
    /// Each source's own. Sonarr is read one show at a time, and both run on the person's
    /// own network, not an Indexer's: the default is 30 a second.
    pub rate_limit: RateLimit,
}

impl Default for TakeoverSettings {
    fn default() -> Self {
        Self {
            radarr: None,
            sonarr: None,
            rate_limit: RateLimit {
                per_minute: 1800,
                burst: 30,
                per_day: None,
            },
        }
    }
}

impl SettingsSection for TakeoverSettings {
    const KEY: &'static str = "takeover";
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TakeoverSourceSettings {
    /// Its web address, e.g. `http://radarr:7878`.
    pub url: String,
    /// Settings > General > API Key, e.g. `{env: RADARR_API_KEY}`.
    pub api_key: Secret,
}
