use bowerbird_core::ValidationError;
use bowerbird_http::RateLimit;
use bowerbird_secrets::SecretName;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["api_key", "rate_limit"]))]
pub struct TmdbSettings {
    /// Your TMDB API key, from your TMDB account settings.
    ///
    /// The API key (v3) or API read access token (v4). Without one, nothing can be looked up on
    /// TMDB.
    pub api_key: Option<SecretName>,
    /// Constant: TMDB's image host and size; 342 px wide is sharp on a library card.
    #[serde(skip)]
    pub image_url: String,
    /// Constant: how long an answer from TMDB is reused.
    #[serde(skip)]
    pub cache_hours: u64,
    /// How often to ask TMDB.
    ///
    /// Kept well below TMDB's own limit. Answers already saved do not count.
    pub rate_limit: RateLimit,
}

impl Default for TmdbSettings {
    fn default() -> Self {
        Self {
            api_key: None,
            image_url: "https://image.tmdb.org/t/p/w342".to_owned(),
            cache_hours: 24,
            rate_limit: RateLimit::per_minute(120, 20),
        }
    }
}

impl SettingsSection for TmdbSettings {
    const KEY: &'static str = "tmdb";

    fn validate_save(&self, was: &Self) -> Vec<ValidationError> {
        RateLimit::check_saved(
            "tmdb.rate_limit",
            Some(self.rate_limit),
            Some(was.rate_limit),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use bowerbird_settings::testing::{save, started};
    use serde_json::json;

    use super::*;

    #[test]
    fn a_save_refuses_a_tmdb_limit_of_zero_and_a_start_does_not() {
        let refused = |rate_limit: RateLimit, at_once: u32| {
            let (_dir, saved, _live) = started(&TmdbSettings {
                rate_limit,
                ..TmdbSettings::default()
            });
            save(&saved, json!({"tmdb.api_key": "tmdb.api_key"}));
            let set = BTreeMap::from([("tmdb.rate_limit.at_once".to_owned(), json!(at_once))]);
            let errors = saved.prepare(set, Vec::new()).err().unwrap_or_default();
            (errors.into_iter())
                .map(|error| error.field)
                .collect::<Vec<_>>()
        };
        let usual = RateLimit::per_minute(120, 20);
        assert_eq!(refused(usual, 0), ["tmdb.rate_limit.at_once"]);
        let zero = RateLimit::per_minute(120, 0);
        assert_eq!(refused(zero, 5), [""; 0]);
    }
}
