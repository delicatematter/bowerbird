//! Retention: deleting old Events and finished Jobs in small batches, so the lock is
//! never held long. Reads the engine's and events' tables (`job`, `refusal`,
//! `sink_cursor`): the binary always creates them.

use bowerbird_core::{Event, EventBus};
use rusqlite::Connection;

use crate::event_log;
use crate::retention_settings::{EventLogSettings, JobHistorySettings};
use crate::store::{Store, StoreError};

/// Rows one batch deletes at most.
pub const BATCH: u32 = 500;

/// Deletes up to `limit` Events logged before `before` (Unix seconds); returns how many.
/// Keeps the newest Event, so the log's last id still answers a Live stream, and every
/// Event a Sink has not passed, or that names an open Want or Warning or a Refusal's Job.
pub fn prune_events(connection: &Connection, before: i64, limit: u32) -> Result<u64, StoreError> {
    let deleted = connection.execute(
        "DELETE FROM event WHERE seq IN (
             SELECT seq FROM event
             WHERE happened_at < strftime('%Y-%m-%dT%H:%M:%SZ', ?1, 'unixepoch')
               AND seq < (SELECT max(seq) FROM event)
               -- One lookup by event.id (its primary key) per Sink: a handful of rows.
               AND seq < coalesce((SELECT min(event.seq) FROM sink_cursor
                                   JOIN event ON event.id = json_extract(sink_cursor.body, '$.cursor')),
                                  1e18)
               AND coalesce(json_extract(payload, '$.want.id'),
                            json_extract(payload, '$.want_id'), '')
                   NOT IN (SELECT id FROM want)
               AND coalesce(json_extract(payload, '$.warning.id'), '')
                   NOT IN (SELECT id FROM warning)
               AND coalesce(json_extract(payload, '$.job_id'), '')
                   NOT IN (SELECT job_id FROM refusal)
             ORDER BY happened_at LIMIT ?2)",
        (before, limit),
    )?;
    Ok(deleted as u64)
}

/// Deletes up to `limit` Jobs that ended before `before` (Unix seconds), with their Parts
/// and step results; returns how many. Each Part's latest Job stays: the worker's search
/// schedule reads when a Part was last searched from it.
pub fn prune_jobs(connection: &mut Connection, before: i64, limit: u32) -> Result<u64, StoreError> {
    let transaction = connection.transaction()?;
    transaction.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS pruned_job (id TEXT PRIMARY KEY);
         DELETE FROM temp.pruned_job;",
    )?;
    transaction.execute(
        "INSERT INTO temp.pruned_job (id)
         SELECT job.id FROM job
         WHERE json_extract(job.body, '$.state') != 'running'
           AND json_extract(job.body, '$.seeding_since') IS NULL
           AND json_extract(job.body, '$.updated_at')
               < strftime('%Y-%m-%dT%H:%M:%SZ', ?1, 'unixepoch')
           AND job.title_id NOT IN (SELECT title_id FROM want)
           AND job.title_id NOT IN (SELECT title_id FROM warning WHERE title_id IS NOT NULL)
           AND job.id NOT IN (SELECT job_id FROM refusal)
           -- Its placing file may still be on disk; the row goes once the file does.
           AND job.id NOT IN (SELECT job_id FROM placing)
           AND NOT EXISTS (
               SELECT 1 FROM job_part AS mine
               WHERE mine.job_id = job.id AND NOT EXISTS (
                   -- Latest by id: Job ids are time-ordered (#193).
                   SELECT 1 FROM job_part AS later
                   WHERE later.part_id = mine.part_id AND later.job_id > mine.job_id))
         ORDER BY json_extract(job.body, '$.updated_at') LIMIT ?2",
        (before, limit),
    )?;
    transaction.execute(
        "DELETE FROM step_result WHERE job_id IN (SELECT id FROM temp.pruned_job)",
        [],
    )?;
    transaction.execute(
        "DELETE FROM job_part WHERE job_id IN (SELECT id FROM temp.pruned_job)",
        [],
    )?;
    let deleted = transaction.execute(
        "DELETE FROM job WHERE id IN (SELECT id FROM temp.pruned_job)",
        [],
    )?;
    transaction.commit()?;
    Ok(deleted as u64)
}

/// What the `retention` Schedule runs. Apart from the Engine, since it never touches a
/// Job's progress.
#[derive(Debug, Clone)]
pub struct Retention {
    store: Store,
    bus: EventBus,
    events: EventLogSettings,
    jobs: JobHistorySettings,
}

/// What a `retention` run deleted.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Pruned {
    pub events: u64,
    pub jobs: u64,
}

impl Retention {
    pub fn new(
        store: Store,
        bus: EventBus,
        events: EventLogSettings,
        jobs: JobHistorySettings,
    ) -> Self {
        Self {
            store,
            bus,
            events,
            jobs,
        }
    }

    /// Deletes what `events.keep_days` and `jobs.keep_days` let go, and logs
    /// `history_pruned` when anything went.
    pub async fn prune(&self, now: i64) -> Result<Pruned, StoreError> {
        let pruned = self.prune_batches(now).await?;
        if pruned.events + pruned.jobs > 0 {
            let event = Event::HistoryPruned {
                events: pruned.events,
                jobs: pruned.jobs,
            };
            let logged = self
                .store
                .call(move |connection| event_log::append(connection, &event))
                .await?;
            self.bus.publish(logged);
        }
        Ok(pruned)
    }

    /// Batch by batch, each its own store call, so Jobs and requests get the lock between.
    async fn prune_batches(&self, now: i64) -> Result<Pruned, StoreError> {
        let mut pruned = Pruned::default();
        if let Some(before) = cutoff(now, self.jobs.keep_days) {
            loop {
                let deleted = self
                    .store
                    .call(move |c| prune_jobs(c, before, BATCH))
                    .await?;
                pruned.jobs += deleted;
                if deleted < u64::from(BATCH) {
                    break;
                }
            }
        }
        if let Some(before) = cutoff(now, self.events.keep_days) {
            loop {
                let deleted = self
                    .store
                    .call(move |c| prune_events(c, before, BATCH))
                    .await?;
                pruned.events += deleted;
                if deleted < u64::from(BATCH) {
                    break;
                }
            }
        }
        Ok(pruned)
    }
}

/// `None` keeps everything.
fn cutoff(now: i64, keep_days: u32) -> Option<i64> {
    (keep_days > 0).then(|| now - i64::from(keep_days) * 86_400)
}

#[cfg(test)]
mod tests {
    use bowerbird_core::date;

    use super::*;
    use crate::testing::{event_at, ids, job, store, title};

    const DAY: i64 = 86_400;

    #[tokio::test]
    async fn events_before_the_cutoff_go_unless_something_still_needs_them() {
        let dir = tempfile::tempdir().unwrap();
        let cutoff = date::now_seconds() - 30 * DAY;
        let kept = store(&dir)
            .call(move |c| {
                title(c, "title_a");
                c.execute(
                    "INSERT INTO want (id, title_id, body) VALUES ('want_open', 'title_a', '{}')",
                    [],
                )?;
                event_at(c, cutoff - DAY, &[]);
                event_at(c, cutoff - 1, &[]);
                event_at(c, cutoff - DAY, &[("want_id", "want_open")]);
                event_at(c, cutoff - DAY, &[("want_id", "want_gone")]);
                event_at(c, cutoff, &[("since", "at the cutoff")]);
                event_at(c, cutoff - DAY, &[("since", "newest")]);
                assert_eq!(prune_events(c, cutoff, 2)?, 2, "one batch");
                assert_eq!(prune_events(c, cutoff, BATCH)?, 1);
                assert_eq!(prune_events(c, cutoff, BATCH)?, 0);
                Ok(ids(
                    c,
                    "SELECT coalesce(json_extract(payload, '$.want_id'),
                         json_extract(payload, '$.since')) FROM event ORDER BY seq",
                ))
            })
            .await
            .unwrap();
        assert_eq!(kept, ["want_open", "at the cutoff", "newest"]);
    }

    #[tokio::test]
    async fn no_event_a_sink_has_not_passed_goes() {
        let dir = tempfile::tempdir().unwrap();
        let old = date::now_seconds() - 400 * DAY;
        let left = store(&dir)
            .call(move |c| {
                event_at(c, old, &[]);
                let cursor = event_at(c, old, &[]);
                event_at(c, old, &[]);
                event_at(c, old, &[]);
                c.execute(
                    "INSERT INTO sink_cursor (kind, id, body)
                     VALUES ('webhook_sink', 'hook', json_object('cursor', ?1))",
                    [&cursor],
                )?;
                prune_events(c, old + DAY, BATCH)?;
                let count: i64 = c.query_row("SELECT count(*) FROM event", [], |r| r.get(0))?;
                Ok(count)
            })
            .await
            .unwrap();
        assert_eq!(left, 3, "the cursor's Event and those after it stay");
    }

    #[tokio::test]
    async fn the_log_refuses_deleting_a_recent_event() {
        let dir = tempfile::tempdir().unwrap();
        let now = date::now_seconds();
        let refused = store(&dir)
            .call(move |c| {
                event_at(c, now - 60, &[]);
                Ok(c.execute("DELETE FROM event", []).is_err())
            })
            .await
            .unwrap();
        assert!(refused, "the append-only trigger still guards the last day");
    }

    #[tokio::test]
    async fn finished_jobs_before_the_cutoff_go_with_their_rows_unless_needed() {
        let dir = tempfile::tempdir().unwrap();
        let cutoff = date::now_seconds() - 90 * DAY;
        let old = cutoff - DAY;
        let (jobs, rows) = store(&dir)
            .call(move |c| {
                for id in ["title_a", "title_wanted", "title_warned"] {
                    title(c, id);
                }
                // Ids sort by creation, as real ones do: each Part's last Job is its latest.
                job(c, "job_1a", "title_a", &["part_1"], "succeeded", old - DAY);
                job(c, "job_1b", "title_a", &["part_1"], "failed", old);
                job(
                    c,
                    "job_2a",
                    "title_a",
                    &["part_2"],
                    "running",
                    old - 2 * DAY,
                );
                job(c, "job_2b", "title_a", &["part_2"], "cancelled", old - DAY);
                job(c, "job_2c", "title_a", &["part_2"], "succeeded", cutoff);
                job(c, "job_3a", "title_a", &["part_3"], "failed", old - DAY);
                job(c, "job_3b", "title_a", &["part_3"], "failed", old);
                c.execute(
                    "INSERT INTO refusal (id, part_id, job_id, body)
                     VALUES ('refusal_1', 'part_3', 'job_3a', '{}')",
                    [],
                )?;
                job(c, "job_4a", "title_a", &["part_4"], "succeeded", old - DAY);
                job(c, "job_4b", "title_a", &["part_4"], "succeeded", old);
                c.execute(
                    "UPDATE job SET body = json_set(body, '$.seeding_since',
                         json_extract(body, '$.updated_at')) WHERE id = 'job_4a'",
                    [],
                )?;
                job(
                    c,
                    "job_5a",
                    "title_wanted",
                    &["part_5"],
                    "failed",
                    old - DAY,
                );
                job(c, "job_5b", "title_wanted", &["part_5"], "failed", old);
                c.execute(
                    "INSERT INTO want (id, title_id, body) VALUES ('want_1', 'title_wanted', '{}')",
                    [],
                )?;
                job(
                    c,
                    "job_6a",
                    "title_warned",
                    &["part_6"],
                    "failed",
                    old - DAY,
                );
                job(c, "job_6b", "title_warned", &["part_6"], "failed", old);
                c.execute(
                    "INSERT INTO warning (id, title_id, body)
                     VALUES ('warning_1', 'title_warned', '{}')",
                    [],
                )?;
                job(c, "job_7a", "title_a", &["part_7"], "failed", old - DAY);
                job(c, "job_7b", "title_a", &["part_7"], "failed", old);
                c.execute(
                    "INSERT INTO placing (path, job_id) VALUES (CAST('/lib/.x' AS BLOB), 'job_7a')",
                    [],
                )?;
                assert_eq!(prune_jobs(c, cutoff, BATCH)?, 2);
                assert_eq!(prune_jobs(c, cutoff, BATCH)?, 0);
                Ok((
                    ids(c, "SELECT id FROM job ORDER BY id"),
                    ids(
                        c,
                        "SELECT job_id FROM step_result UNION SELECT job_id FROM job_part
                         ORDER BY 1",
                    ),
                ))
            })
            .await
            .unwrap();
        for id in ["job_1a", "job_2b"] {
            assert!(!jobs.iter().any(|job| job == id), "{id} pruned: {jobs:?}");
        }
        assert_eq!(jobs.len(), 13, "{jobs:?}");
        assert!(
            jobs.iter().any(|job| job == "job_7a"),
            "a placing row keeps its Job"
        );
        assert_eq!(rows, jobs, "no step result or job_part outlives its Job");
    }

    #[tokio::test]
    async fn retention_logs_what_it_pruned() {
        let dir = tempfile::tempdir().unwrap();
        let retention = Retention::new(
            store(&dir),
            EventBus::default(),
            EventLogSettings::default(),
            JobHistorySettings::default(),
        );
        let now = date::now_seconds();
        retention
            .store
            .call(move |c| {
                event_at(c, now - 400 * 86_400, &[]);
                event_at(c, now - 2 * 86_400, &[]);
                Ok(())
            })
            .await
            .unwrap();
        let pruned = retention.prune(now).await.unwrap();
        assert_eq!(pruned, Pruned { events: 1, jobs: 0 });
        let again = retention.prune(now + 60).await.unwrap();
        assert_eq!(again, Pruned::default(), "nothing more to prune");
        let names = retention
            .store
            .call(|c| Ok(ids(c, "SELECT name FROM event ORDER BY seq")))
            .await
            .unwrap();
        assert_eq!(names, ["feed_gap", "history_pruned"]);
    }
}
