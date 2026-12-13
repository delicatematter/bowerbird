use bowerbird_http::RateLimit;

/// Constants, not settings: [`Default`] holds them, and a test sets them here.
#[derive(Debug, Clone)]
pub struct SkyhookSettings {
    pub url: String,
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
