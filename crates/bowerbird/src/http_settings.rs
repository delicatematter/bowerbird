use bowerbird_core::{Span, ValidationError};
use bowerbird_http::{DEFAULT_REQUEST_TIMEOUT, RequestTimeout};
use bowerbird_settings::{Live, SettingsSection};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Opening a connection alone may take this long.
const SHORTEST: u64 = 10;
/// Prowlarr can wait 3 minutes for one answer of a site behind a browser check.
const LONGEST: u64 = 5 * 60;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct HttpSettings {
    /// How long a tracker or another service has to answer.
    ///
    /// The whole answer has to be in by then. It holds for trackers, torrent files, Prowlarr, Radarr, Sonarr, the
    /// download client, metadata sources, media servers and lists. Webhooks and
    /// opening a connection have 10 seconds, and a sign-in provider and an agent's sign-in 15.
    #[schemars(extend("minimum" = SHORTEST, "maximum" = LONGEST))]
    pub request_timeout: Span,
}

impl Default for HttpSettings {
    fn default() -> Self {
        Self {
            request_timeout: Span::from_seconds(DEFAULT_REQUEST_TIMEOUT.as_secs()),
        }
    }
}

impl SettingsSection for HttpSettings {
    const KEY: &'static str = "http";

    // A save is held to the schema's bounds; this holds the file and the environment to them.
    fn validate(&self) -> Vec<ValidationError> {
        if (SHORTEST..=LONGEST).contains(&self.request_timeout.seconds()) {
            return Vec::new();
        }
        vec![ValidationError::new(
            "http.request_timeout",
            "from 10 secs to 5 mins",
        )]
    }
}

/// `http.request_timeout`, as each request reads it.
pub(crate) fn request_timeout(settings: Live<HttpSettings>) -> RequestTimeout {
    RequestTimeout::new(move || settings.get().request_timeout.to_std())
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tokio::time::Instant;

    use crate::testing::call;

    /// The clock stops once the request has arrived, so the wait for its answer is over at once
    /// and reads as long as it was meant to be.
    #[tokio::test]
    async fn a_saved_request_timeout_holds_for_the_next_request() {
        let silent = axum::Router::new().fallback(|| async {
            tokio::time::pause();
            std::future::pending::<()>().await;
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, silent).await });
        let asks = json!({"url": url, "api_key": "k"});
        let (_dir, app) = crate::test_app();
        for (saved, seconds) in [(None, 30), (Some("10s"), 10), (Some("5m"), 300)] {
            if let Some(length) = saved {
                let set = json!({"values": {"http.request_timeout": length}});
                let answer = call(&app, "settings_save", set).await;
                assert_eq!(answer["errors"], json!([]), "{answer}");
            }
            let started = Instant::now();
            let answer = call(&app, "prowlarr_test", asks.clone()).await;
            let waited = started.elapsed().as_secs();
            tokio::time::resume();
            assert_eq!(answer["prowlarr"], "down", "{answer}");
            assert_eq!(waited, seconds, "{saved:?}");
        }
    }

    #[tokio::test]
    async fn a_request_timeout_outside_its_bounds_is_refused() {
        let (_dir, app) = crate::test_app();
        for (length, taken) in [
            ("0s", false),
            ("9s", false),
            ("10s", true),
            ("5m", true),
            ("5m1s", false),
        ] {
            let set = json!({"values": {"http.request_timeout": length}});
            let answer = call(&app, "settings_save", set).await;
            let errors = answer["errors"].as_array().unwrap();
            assert_eq!(errors.len(), usize::from(!taken), "{length}: {answer}");
            if !taken {
                assert_eq!(errors[0]["field"], "http.request_timeout", "{length}");
            }
        }
    }

    #[test]
    fn a_file_with_a_request_timeout_outside_its_bounds_stops_the_start() {
        for (length, taken) in [("9s", false), ("10s", true), ("301s", false)] {
            let dir = tempfile::tempdir().unwrap();
            let text = format!("http:\n  request_timeout: {length}\n");
            bowerbird_settings::testing::write_settings(dir.path(), &text);
            let files = bowerbird_settings::testing::settings_files(dir.path());
            let mut settings = bowerbird_settings::Settings::load(&files);
            settings.section::<super::HttpSettings>();
            assert_eq!(settings.errors().is_empty(), taken, "{length}");
        }
    }
}
