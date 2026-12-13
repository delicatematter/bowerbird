use bowerbird_http::RateLimit;
use bowerbird_secrets::SecretName;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct TmdbSettings {
    /// Your TMDB API key (v3) or API read access token (v4), from your TMDB account's settings.
    /// Without one, Bowerbird cannot look anything up on TMDB.
    pub api_key: Option<SecretName>,
    /// Constant: TMDB's API.
    #[serde(skip)]
    pub url: String,
    /// Constant: TMDB's image host and size; 342 px wide is sharp on a library card.
    #[serde(skip)]
    pub image_url: String,
    /// Constant: how long an answer from TMDB is reused.
    #[serde(skip)]
    pub cache_hours: u64,
    /// How often Bowerbird may ask TMDB, kept well below TMDB's own limit. Answers Bowerbird
    /// already has saved do not count.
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
