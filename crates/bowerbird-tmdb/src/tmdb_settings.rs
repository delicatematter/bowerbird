use bowerbird_settings::{Secret, SettingsSection};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct TmdbSettings {
    /// TMDB v3 API key or v4 read access token, e.g. `{env: TMDB_API_KEY}`. Without
    /// one, film search and matching answer `unavailable`.
    pub api_key: Option<Secret>,
    /// Changed only by tests, which point it at recorded responses.
    pub url: String,
    /// How long a TMDB response is reused before it is fetched again.
    pub cache_hours: u64,
}

impl Default for TmdbSettings {
    fn default() -> Self {
        Self {
            api_key: None,
            url: "https://api.themoviedb.org/3".to_owned(),
            cache_hours: 24,
        }
    }
}

impl SettingsSection for TmdbSettings {
    const KEY: &'static str = "tmdb";
}
