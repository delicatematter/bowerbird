//! Jobs, Downloads and Indexers, as `/metrics` shows them. Read on a scrape.

use std::collections::HashMap;
use std::sync::Arc;

use bowerbird_core::id::IndexerId;
use bowerbird_core::plugin::DownloadState;
use bowerbird_store::StoreError;
use rusqlite::Connection;

use crate::engine::Engine;
use crate::feed;
use crate::job::{JobState, Stage};

/// What a Download shows while its Parts are `downloading`.
const RUNNING: [DownloadState; 3] = [
    DownloadState::Queued,
    DownloadState::Downloading,
    DownloadState::Paused,
];

impl Engine {
    /// Sets these and the Library's gauges into `recorder`: only Indexers and Roots in
    /// Config get a series.
    pub async fn set_gauges(
        &self,
        recorder: Arc<dyn metrics::Recorder + Send + Sync>,
    ) -> Result<(), StoreError> {
        let library = self.inner.placement.library();
        let indexers = (self.inner.plugins.indexers)();
        let now = bowerbird_core::date::now_seconds();
        let into = Arc::clone(&recorder);
        let (stages, downloads, feeds) = self
            .inner
            .store
            .call(move |c| {
                // Here, not in serve.rs like the other areas: only the engine holds the Library.
                metrics::with_local_recorder(&*into, || {
                    bowerbird_library::gauges::set(c, now, library.as_ref())
                })?;
                Ok((running_by_stage(c)?, downloads(c)?, feed::all(c)?))
            })
            .await?;
        metrics::with_local_recorder(&*recorder, || {
            self.set(&stages, &downloads, &feeds, indexers.into_keys(), now);
        });
        Ok(())
    }

    fn set(
        &self,
        stages: &HashMap<String, i64>,
        downloads: &[Download],
        feeds: &[feed::FeedRecord],
        indexers: impl Iterator<Item = IndexerId>,
        now: i64,
    ) {
        for stage in Stage::ALL {
            let count = stages.get(stage.as_str()).copied().unwrap_or(0);
            metrics::gauge!("bowerbird_jobs_running", "stage" => stage.as_str()).set(count as f64);
        }
        for state in RUNNING {
            let count = downloads
                .iter()
                .filter(|d| d.state == state.as_str())
                .count();
            metrics::gauge!("bowerbird_downloads", "state" => state.as_str()).set(count as f64);
        }
        let remaining: i64 = downloads.iter().filter_map(|d| d.remaining).sum();
        metrics::gauge!("bowerbird_downloads_remaining_bytes").set(remaining as f64);

        let window = self.inner.indexer_settings.catch_up();
        for id in indexers {
            let stored = feeds.iter().find(|stored| stored.indexer_id == id);
            let indexer = id.to_string();
            let poll_failing = stored.is_some_and(|s| s.row.error.is_some());
            metrics::gauge!("bowerbird_feed_poll_failing", "indexer" => indexer.clone())
                .set(f64::from(u8::from(poll_failing)));
            let failing = stored.is_some_and(|s| s.failing.is_some());
            metrics::gauge!("bowerbird_indexer_failing", "indexer" => indexer.clone())
                .set(f64::from(u8::from(failing)));
            let gap_open = stored
                .and_then(|s| s.row.gap_opened_at)
                .is_some_and(|at| at.saturating_add(window) > now);
            metrics::gauge!("bowerbird_indexer_gap_open", "indexer" => indexer.clone())
                .set(f64::from(u8::from(gap_open)));
            if let Some(read) = stored.and_then(|s| s.row.succeeded_at) {
                let age = now.saturating_sub(read).max(0);
                metrics::gauge!("bowerbird_indexer_last_read_age_seconds", "indexer" => indexer)
                    .set(age as f64);
            }
        }
    }
}

fn running_by_stage(connection: &Connection) -> Result<HashMap<String, i64>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT json_extract(body, '$.stage') AS stage, count(*) FROM job
            WHERE json_extract(body, '$.state') = ?1 GROUP BY stage",
    )?;
    let rows = statement.query_map([JobState::Running.as_str()], |row| {
        Ok((row.get(0)?, row.get(1)?))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

struct Download {
    state: String,
    remaining: Option<i64>,
}

/// One per Download: a season pack's progress sits on each of its Parts.
fn downloads(connection: &Connection) -> Result<Vec<Download>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT max(json_extract(body, '$.download.state')),
             max(json_extract(body, '$.download.bytes')
                 - json_extract(body, '$.download.bytes_done'))
         FROM part WHERE json_extract(body, '$.download') IS NOT NULL
         GROUP BY json_extract(body, '$.download.client_download_id')",
    )?;
    let rows = statement.query_map([], |row| {
        Ok(Download {
            state: row.get(0)?,
            remaining: row.get(1)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}
