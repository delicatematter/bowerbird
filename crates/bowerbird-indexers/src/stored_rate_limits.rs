use bowerbird_core::id::IndexerId;
use bowerbird_http::{RateLimitState, RateLimitStore};
use bowerbird_store::{Migrations, Store, StoreError};
use futures::future::BoxFuture;
use rusqlite::{Connection, OptionalExtension, params};

pub const MIGRATIONS: Migrations = Migrations {
    area: "indexers",
    steps: &[include_str!("../migrations/0001_indexer_rate_limit.sql")],
};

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
                .call(move |c| Ok(read(c, &indexer)?))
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
                    tx.execute(
                        "INSERT OR REPLACE INTO indexer_rate_limit
                         (indexer_id, due_at, paused_until, quota_day, quota_used)
                         VALUES (?1, ?2, ?3, ?4, ?5)",
                        params![
                            indexer.as_str(),
                            state.due_at,
                            state.paused_until,
                            state.quota_day,
                            state.quota_used
                        ],
                    )?;
                    tx.commit()?;
                    Ok::<_, StoreError>(())
                })
                .await
                .map_err(|error| error.to_string())
        })
    }
}

fn read(c: &Connection, indexer: &IndexerId) -> rusqlite::Result<Option<RateLimitState>> {
    c.query_row(
        "SELECT due_at, paused_until, quota_day, quota_used
         FROM indexer_rate_limit WHERE indexer_id = ?1",
        [indexer.as_str()],
        |row| {
            Ok(RateLimitState {
                due_at: row.get(0)?,
                paused_until: row.get(1)?,
                quota_day: row.get(2)?,
                quota_used: row.get(3)?,
            })
        },
    )
    .optional()
}
