use bowerbird_http::RateLimit;

/// Radarr's public metadata service, not a person's own Radarr. Constants, not settings:
/// [`Default`] holds them, and a test sets them here.
#[derive(Debug, Clone)]
pub struct RadarrMetadataSettings {
    pub url: String,
    pub cache_hours: u64,
    /// The service publishes no limit; cached answers do not count.
    pub rate_limit: RateLimit,
}

impl Default for RadarrMetadataSettings {
    fn default() -> Self {
        Self {
            url: "https://api.radarr.video/v1".to_owned(),
            cache_hours: 24,
            rate_limit: RateLimit {
                per_minute: 60,
                burst: 10,
                per_day: None,
            },
        }
    }
}
