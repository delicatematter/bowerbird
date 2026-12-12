use bowerbird_http::RateLimit;
use bowerbird_settings::{Secret, SettingsSection};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct TmdbSettings {
    /// TMDB v3 API key or v4 read access token, e.g. `{env: TMDB_API_KEY}`. Without
    /// one, film search and matching answer `unavailable`.
    pub api_key: Option<Secret>,
    /// TMDB's v3 API root. Tests and the playground point it at a stub.
    pub url: String,
    /// Where the browser loads posters from: TMDB's image host at 342 px wide, sharp on a
    /// library card at 2x. The playground points it at the TMDB Stub.
    pub image_url: String,
    /// How long a TMDB response is reused before it is fetched again.
    pub cache_hours: u64,
    /// Far below TMDB's own limit: cached answers do not count.
    pub rate_limit: RateLimit,
}

impl Default for TmdbSettings {
    fn default() -> Self {
        Self {
            api_key: None,
            url: "https://api.themoviedb.org/3".to_owned(),
            image_url: "https://image.tmdb.org/t/p/w342".to_owned(),
            cache_hours: 24,
            rate_limit: RateLimit {
                per_minute: 120,
                burst: 20,
                per_day: None,
            },
        }
    }
}

impl SettingsSection for TmdbSettings {
    const KEY: &'static str = "tmdb";
}
