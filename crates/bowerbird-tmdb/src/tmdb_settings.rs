use bowerbird_http::RateLimit;
use bowerbird_secrets::SecretName;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct TmdbSettings {
    /// The Secret holding a TMDB API key (v3) or read access token (v4). Without one, TMDB is
    /// unavailable.
    pub api_key: Option<SecretName>,
    /// The address of TMDB's API, which Bowerbird asks about films and shows when `metadata` names
    /// `tmdb`.
    pub url: String,
    /// Where the browser loads posters from: TMDB's image host and size. The default, 342 px wide,
    /// is sharp on a library card.
    pub image_url: String,
    /// How long Bowerbird reuses an answer from TMDB before asking again.
    pub cache_hours: u64,
    /// How often Bowerbird may call TMDB, far below TMDB's own limit; cached answers do not count.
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
