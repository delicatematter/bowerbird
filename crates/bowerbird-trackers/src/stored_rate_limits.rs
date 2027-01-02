use bowerbird_core::id::TrackerId;
use bowerbird_core::store::{Store, StoreError, Tables, record};
use bowerbird_http::{RateLimitState, RateLimitStore};
use futures::future::BoxFuture;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

pub const TABLES: Tables = Tables {
    area: "trackers",
    sql: include_str!("../tables.sql"),
};

/// A `tracker_rate_limit` body.
#[derive(Serialize, Deserialize)]
struct RateLimitRecord {
    tracker_id: TrackerId,
    state: RateLimitState,
}

/// Trackers' Rate limits in the Store, for [`bowerbird_http::HttpClient::keep_rate_limits`].
pub struct StoredRateLimits {
    store: Store,
}

impl StoredRateLimits {
    pub fn new(store: Store) -> Self {
        Self { store }
    }
}

impl RateLimitStore for StoredRateLimits {
    fn load<'a>(
        &'a self,
        tracker: &'a TrackerId,
    ) -> BoxFuture<'a, Result<Option<RateLimitState>, String>> {
        let tracker = tracker.clone();
        Box::pin(async move {
            self.store
                .call(move |c| read(c, &tracker))
                .await
                .map_err(|error| error.to_string())
        })
    }

    fn save<'a>(
        &'a self,
        tracker: &'a TrackerId,
        state: RateLimitState,
    ) -> BoxFuture<'a, Result<(), String>> {
        let tracker = tracker.clone();
        Box::pin(async move {
            self.store
                .call(move |c| {
                    let tx = c.transaction()?;
                    let state = match read(&tx, &tracker)? {
                        Some(stored) => stored.later(state),
                        None => state,
                    };
                    write(
                        &tx,
                        &RateLimitRecord {
                            tracker_id: tracker,
                            state,
                        },
                    )?;
                    tx.commit()?;
                    Ok(())
                })
                .await
                .map_err(|error| error.to_string())
        })
    }

    fn replace<'a>(
        &'a self,
        tracker: &'a TrackerId,
        state: RateLimitState,
    ) -> BoxFuture<'a, Result<(), String>> {
        let stored = RateLimitRecord {
            tracker_id: tracker.clone(),
            state,
        };
        Box::pin(async move {
            self.store
                .call(move |c| write(c, &stored))
                .await
                .map_err(|error| error.to_string())
        })
    }
}

fn read(c: &Connection, tracker: &TrackerId) -> Result<Option<RateLimitState>, StoreError> {
    let stored: Option<RateLimitRecord> =
        record::get(c, "tracker_rate_limit", "tracker_id", tracker.as_str())?;
    Ok(stored.map(|stored| stored.state))
}

fn write(c: &Connection, stored: &RateLimitRecord) -> Result<(), StoreError> {
    record::put(
        c,
        "tracker_rate_limit",
        "tracker_id",
        stored.tracker_id.as_str(),
        stored,
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bowerbird_core::{Frequency, Span, date};
    use bowerbird_http::{HttpClient, HttpError, RateLimit, RateLimitError, RateLimitKey};
    use reqwest::Method;

    use super::*;

    fn store(dir: &tempfile::TempDir) -> Store {
        Store::open(dir.path().join("bowerbird.db"), &[TABLES]).unwrap()
    }

    fn client(store: Store, key: &RateLimitKey) -> HttpClient {
        let http = HttpClient::new().unwrap();
        let limit = RateLimit {
            daily: Some(Frequency::new(10, Span::days(1))),
            ..RateLimit::per_minute(10, 5)
        };
        http.set_rate_limit(key, Some(limit));
        http.keep_rate_limits(Arc::new(StoredRateLimits::new(store)));
        http
    }

    #[tokio::test]
    async fn the_spent_count_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let tracker = TrackerId::new("tracker_a");
        let now = date::now_seconds();
        let state = RateLimitState {
            due_at: now,
            paused_until: None,
            quota_day: now.div_euclid(24 * 60 * 60),
            quota_used: 3,
            quota_made: 1,
        };
        StoredRateLimits::new(store(&dir))
            .save(&tracker, state)
            .await
            .unwrap();

        let key = RateLimitKey::Tracker(tracker);
        let quota = client(store(&dir), &key).quota(&key).await.unwrap();
        assert_eq!((quota.used, quota.reserved, quota.left()), (1, 2, 7));
    }

    #[tokio::test]
    async fn a_stored_state_reads_back_to_the_same_quota_and_pause() {
        let dir = tempfile::tempdir().unwrap();
        let tracker = TrackerId::new("tracker_a");
        let now = date::now_seconds();
        let state = RateLimitState {
            due_at: now + 30,
            paused_until: Some(now + 600),
            quota_day: now.div_euclid(24 * 60 * 60),
            quota_used: 3,
            quota_made: 1,
        };
        let stored = StoredRateLimits::new(store(&dir));
        stored.save(&tracker, state).await.unwrap();
        assert_eq!(stored.load(&tracker).await.unwrap(), Some(state));

        let key = RateLimitKey::Tracker(tracker);
        let http = client(store(&dir), &key);
        assert_eq!(http.quota(&key).await.unwrap().used, 1);
        let request = http.request(Method::GET, "http://127.0.0.1:9/");
        let error = http.send_limited(&key, request).await.unwrap_err();
        assert!(
            matches!(
                error,
                HttpError::RateLimited(RateLimitError::Paused { wait, .. })
                    if wait.as_secs() > 500
            ),
            "{error}"
        );
    }

    #[tokio::test]
    async fn a_body_missing_a_field_reads_as_limited_not_free() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir);
        store
            .call(|c| {
                c.execute(
                    "INSERT INTO tracker_rate_limit (tracker_id, body) VALUES ('tracker_a', ?1)",
                    [r#"{"tracker_id":"tracker_a","state":{"due_at":"1970-01-01T00:00:00Z","quota_day":"1970-01-01","quota_used":0}}"#],
                )?;
                Ok(())
            })
            .await
            .unwrap();

        let key = RateLimitKey::Tracker(TrackerId::new("tracker_a"));
        let http = client(store, &key);
        // Never sent: a refused turn comes before the request.
        let request = http.request(Method::GET, "http://127.0.0.1:9/");
        let error = http.send_limited(&key, request).await.unwrap_err();
        assert!(
            matches!(error, HttpError::RateLimited(RateLimitError::Unread { .. })),
            "{error}"
        );
    }
}
