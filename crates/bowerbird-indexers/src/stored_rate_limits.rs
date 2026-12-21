use bowerbird_core::id::IndexerId;
use bowerbird_core::store::{Store, StoreError, Tables, record};
use bowerbird_http::{RateLimitState, RateLimitStore};
use futures::future::BoxFuture;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

pub const TABLES: Tables = Tables {
    area: "indexers",
    sql: include_str!("../tables.sql"),
    at_open: None,
};

/// An `indexer_rate_limit` body.
#[derive(Serialize, Deserialize)]
struct RateLimitRecord {
    indexer_id: IndexerId,
    state: RateLimitState,
}

/// Indexers' Rate limits in the Store, for [`bowerbird_http::HttpClient::keep_rate_limits`].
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
        indexer: &'a IndexerId,
    ) -> BoxFuture<'a, Result<Option<RateLimitState>, String>> {
        let indexer = indexer.clone();
        Box::pin(async move {
            self.store
                .call(move |c| read(c, &indexer))
                .await
                .map_err(|error| error.to_string())
        })
    }

    fn save<'a>(
        &'a self,
        indexer: &'a IndexerId,
        state: RateLimitState,
    ) -> BoxFuture<'a, Result<(), String>> {
        let indexer = indexer.clone();
        Box::pin(async move {
            self.store
                .call(move |c| {
                    let tx = c.transaction()?;
                    let state = match read(&tx, &indexer)? {
                        Some(stored) => stored.later(state),
                        None => state,
                    };
                    write(
                        &tx,
                        &RateLimitRecord {
                            indexer_id: indexer,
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
        indexer: &'a IndexerId,
        state: RateLimitState,
    ) -> BoxFuture<'a, Result<(), String>> {
        let stored = RateLimitRecord {
            indexer_id: indexer.clone(),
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

fn read(c: &Connection, indexer: &IndexerId) -> Result<Option<RateLimitState>, StoreError> {
    c.query_row(
        "SELECT body FROM indexer_rate_limit WHERE indexer_id = ?1",
        [indexer.as_str()],
        |row| row.get::<_, String>(0),
    )
    .optional()?
    .map(|body| record::decode::<RateLimitRecord>("indexer_rate_limit", indexer.as_str(), &body))
    .transpose()
    .map(|stored| stored.map(|stored| stored.state))
}

fn write(c: &Connection, stored: &RateLimitRecord) -> Result<(), StoreError> {
    c.execute(
        "INSERT INTO indexer_rate_limit (indexer_id, body) VALUES (?1, ?2)
         ON CONFLICT (indexer_id) DO UPDATE SET body = excluded.body",
        params![stored.indexer_id.as_str(), record::encode(stored)?],
    )?;
    Ok(())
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
            quota: Some(Frequency::new(10, Span::days(1))),
            ..RateLimit::per_minute(10, 5)
        };
        http.set_rate_limit(key, Some(limit));
        http.keep_rate_limits(Arc::new(StoredRateLimits::new(store)));
        http
    }

    #[tokio::test]
    async fn the_spent_count_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let indexer = IndexerId::new("indexer_a");
        let now = date::now_seconds();
        let state = RateLimitState {
            due_at: now,
            paused_until: None,
            quota_day: now.div_euclid(24 * 60 * 60),
            quota_used: 3,
            quota_made: 1,
        };
        StoredRateLimits::new(store(&dir))
            .save(&indexer, state)
            .await
            .unwrap();

        let key = RateLimitKey::Indexer(indexer);
        let quota = client(store(&dir), &key).quota(&key).await.unwrap();
        assert_eq!((quota.used, quota.reserved, quota.left()), (1, 2, 7));
    }

    #[tokio::test]
    async fn a_stored_state_reads_back_to_the_same_quota_and_pause() {
        let dir = tempfile::tempdir().unwrap();
        let indexer = IndexerId::new("indexer_a");
        let now = date::now_seconds();
        let state = RateLimitState {
            due_at: now + 30,
            paused_until: Some(now + 600),
            quota_day: now.div_euclid(24 * 60 * 60),
            quota_used: 3,
            quota_made: 1,
        };
        let stored = StoredRateLimits::new(store(&dir));
        stored.save(&indexer, state).await.unwrap();
        assert_eq!(stored.load(&indexer).await.unwrap(), Some(state));

        let key = RateLimitKey::Indexer(indexer);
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

    /// A row written before `quota_made`: every charged call reads as reserved.
    #[tokio::test]
    async fn a_body_without_calls_made_reads_them_as_reserved() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir);
        let now = date::timestamp(date::now_seconds());
        let today = &now[..10];
        let body = format!(
            r#"{{"indexer_id":"indexer_a","state":{{"due_at":"1970-01-01T00:00:00Z","paused_until":null,"quota_day":"{today}","quota_used":3}}}}"#
        );
        store
            .call(move |c| {
                c.execute(
                    "INSERT INTO indexer_rate_limit (indexer_id, body) VALUES ('indexer_a', ?1)",
                    [body],
                )?;
                Ok(())
            })
            .await
            .unwrap();

        let key = RateLimitKey::Indexer(IndexerId::new("indexer_a"));
        let quota = client(store, &key).quota(&key).await.unwrap();
        assert_eq!((quota.used, quota.reserved, quota.left()), (0, 3, 7));
    }

    #[tokio::test]
    async fn a_body_missing_a_field_reads_as_limited_not_free() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir);
        store
            .call(|c| {
                c.execute(
                    "INSERT INTO indexer_rate_limit (indexer_id, body) VALUES ('indexer_a', ?1)",
                    [r#"{"indexer_id":"indexer_a","state":{"due_at":"1970-01-01T00:00:00Z","quota_day":"1970-01-01","quota_used":0}}"#],
                )?;
                Ok(())
            })
            .await
            .unwrap();

        let key = RateLimitKey::Indexer(IndexerId::new("indexer_a"));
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
