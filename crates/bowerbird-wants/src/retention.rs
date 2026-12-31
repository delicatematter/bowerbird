//! Retention: deleting old Events and finished Jobs in small batches, so the lock is
//! never held long, and the rows of ended Sessions and Tokens. Reads the engine's, events' and auth's
//! tables (`job`, `refusal`, `sink_cursor`, `credential`, `feedback`): the binary always creates them.

use bowerbird_core::title::METADATA_UNREFRESHED_LIMIT;
use bowerbird_core::{Event, EventBus, Span};
use bowerbird_settings::Live;
use rusqlite::Connection;

use crate::pruning_settings::PruningSettings;
use crate::want::{self, open_want};
use bowerbird_core::store::{Store, StoreError};
use bowerbird_core::store::{event_log, feed_reject};

/// Rows one batch deletes at most.
pub const BATCH: u32 = 500;

/// Deletes up to `limit` Events logged before `before` (Unix seconds); returns how many.
/// Keeps the newest Event, so the log's last id still answers a Live stream, and every
/// Event a Sink has not passed, or that names an open Want, a Warning or a Refusal's Job.
pub fn prune_events(connection: &Connection, before: i64, limit: u32) -> Result<u64, StoreError> {
    let deleted = connection.execute(
        concat!(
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
                   NOT IN (SELECT want.id FROM want JOIN title ON title.id = want.title_id
                       WHERE ",
            open_want!(),
            ")
               AND coalesce(json_extract(payload, '$.warning.id'), '')
                   NOT IN (SELECT id FROM warning)
               AND coalesce(json_extract(payload, '$.job_id'), '')
                   NOT IN (SELECT job_id FROM refusal)
             ORDER BY happened_at LIMIT ?2)"
        ),
        (before, limit),
    )?;
    Ok(deleted as u64)
}

/// A finished Job nothing still needs, ended before `?1` (Unix seconds).
const UNNEEDED_JOB: &str = concat!(
    "
    json_extract(job.body, '$.state') != 'running'
    AND json_extract(job.body, '$.seeding_since') IS NULL
    AND coalesce(json_array_length(job.body, '$.seeding_out'), 0) = 0
    AND coalesce(json_array_length(job.body, '$.seed_folders'), 0) = 0
    AND json_extract(job.body, '$.updated_at') < strftime('%Y-%m-%dT%H:%M:%SZ', ?1, 'unixepoch')
    AND job.title_id NOT IN (SELECT want.title_id FROM want
        JOIN title ON title.id = want.title_id WHERE ",
    open_want!(),
    ")
    AND job.title_id NOT IN (SELECT title_id FROM warning WHERE title_id IS NOT NULL)
    -- A Refusal references its Job.
    AND job.id NOT IN (SELECT job_id FROM refusal)
    -- Its placing file may still be on disk; the row goes once the file does.
    AND job.id NOT IN (SELECT job_id FROM placing)"
);

/// A step judging one Release from one Indexer: most of a Job's rows. The engine's
/// `judged_step` writes it; this crate cannot see that.
const JUDGED_STEP: &str = "json_extract(step_result.body, '$.step') = 'rule chain'
    AND json_extract(step_result.body, '$.release_name') IS NOT NULL";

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
        &format!(
            "INSERT INTO temp.pruned_job (id)
             SELECT job.id FROM job
             WHERE {UNNEEDED_JOB}
               AND NOT EXISTS (
                   SELECT 1 FROM job_part AS mine
                   WHERE mine.job_id = job.id AND NOT EXISTS (
                       -- Latest by id: Job ids are time-ordered.
                       SELECT 1 FROM job_part AS later
                       WHERE later.part_id = mine.part_id AND later.job_id > mine.job_id))
             ORDER BY json_extract(job.body, '$.updated_at') LIMIT ?2"
        ),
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

/// Deletes the judged-Release steps of up to `limit` Jobs `prune_jobs` would delete;
/// returns how many Jobs. Run once `prune_jobs` is done, those left are Parts' latest.
/// Their search, choose, download client, placer, refuse and guard steps stay: what was
/// searched, how many judged and what was taken.
pub fn trim_jobs(connection: &mut Connection, before: i64, limit: u32) -> Result<u64, StoreError> {
    let transaction = connection.transaction()?;
    transaction.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS trimmed_job (id TEXT PRIMARY KEY);
         DELETE FROM temp.trimmed_job;",
    )?;
    let trimmed = transaction.execute(
        &format!(
            "INSERT INTO temp.trimmed_job (id)
             SELECT job.id FROM job
             WHERE {UNNEEDED_JOB}
               AND EXISTS (SELECT 1 FROM step_result
                           WHERE step_result.job_id = job.id AND {JUDGED_STEP})
             LIMIT ?2"
        ),
        (before, limit),
    )?;
    transaction.execute(
        &format!(
            "DELETE FROM step_result
             WHERE job_id IN (SELECT id FROM temp.trimmed_job) AND {JUDGED_STEP}"
        ),
        [],
    )?;
    transaction.commit()?;
    Ok(trimmed as u64)
}

/// Sinks, as `kind/id` (`SinkName`'s spelling), whose next Event was logged before
/// `before` (Unix seconds): `prune_events` keeps it and everything after for them. A Sink
/// whose cursor is null or names a gone Event holds nothing, here as in `prune_events`.
pub fn holding_sinks(connection: &Connection, before: i64) -> Result<Vec<String>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT sink_cursor.kind || '/' || sink_cursor.id FROM sink_cursor
         JOIN event AS cursor ON cursor.id = json_extract(sink_cursor.body, '$.cursor')
         WHERE (SELECT happened_at FROM event WHERE seq > cursor.seq ORDER BY seq LIMIT 1)
               < strftime('%Y-%m-%dT%H:%M:%SZ', ?1, 'unixepoch')
         ORDER BY 1",
    )?;
    let sinks = statement
        .query_map([before], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(sinks)
}

/// Deletes Sessions expired by `now`, and Tokens expired before `events_before`, the
/// Event log's cutoff: Activity names a Token's Events from its row, so it stays while they
/// may. `None` keeps Tokens.
pub fn forget_credentials(
    connection: &Connection,
    now: i64,
    events_before: Option<i64>,
) -> Result<(), StoreError> {
    connection.execute(
        "DELETE FROM credential WHERE expires_at <= CASE kind WHEN 'session' THEN ?1 ELSE ?2 END",
        (now, events_before),
    )?;
    Ok(())
}

/// Deletes the reports an agent sent before `before` (Unix seconds), at most a few a day.
pub fn forget_feedback(connection: &Connection, before: i64) -> Result<(), StoreError> {
    connection.execute(
        "DELETE FROM feedback
         WHERE json_extract(body, '$.sent_at') < strftime('%Y-%m-%dT%H:%M:%SZ', ?1, 'unixepoch')",
        [before],
    )?;
    Ok(())
}

/// What the `pruning` Schedule runs. Apart from the Engine, since it never touches a
/// Job's progress.
#[derive(Debug, Clone)]
pub struct Retention {
    store: Store,
    bus: EventBus,
    settings: Live<PruningSettings>,
}

/// What a `pruning` run deleted.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Pruned {
    pub events: u64,
    pub jobs: u64,
    /// Jobs kept as a Part's latest that lost their judged-Release steps.
    pub trimmed: u64,
    /// Sinks, as `kind/id`, holding Events past `pruning.keep_activity`.
    pub held_by: Vec<String>,
}

impl Retention {
    pub fn new(store: Store, bus: EventBus, settings: Live<PruningSettings>) -> Self {
        Self {
            store,
            bus,
            settings,
        }
    }

    /// Deletes what `pruning.keep_activity` and `pruning.keep_jobs` let go and Feed rejects past
    /// [`feed_reject::KEPT_FOR`], drops Described text kept too long, and
    /// logs `history.pruned` when an Event or a Job went.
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

    async fn prune_batches(&self, now: i64) -> Result<Pruned, StoreError> {
        let mut pruned = Pruned::default();
        let settings = self.settings.get();
        let events_before = cutoff(now, settings.keep_activity);
        self.store
            .call(move |c| forget_credentials(c, now, events_before))
            .await?;
        let rejects_before = now.saturating_sub(feed_reject::KEPT_FOR);
        self.batches(move |c| feed_reject::prune(c, rejects_before, BATCH))
            .await?;
        if let Some(before) = cutoff(now, settings.keep_jobs) {
            pruned.jobs = self.batches(move |c| prune_jobs(c, before, BATCH)).await?;
            pruned.trimmed = self.batches(move |c| trim_jobs(c, before, BATCH)).await?;
        }
        if let Some(before) = events_before {
            pruned.events = self
                .batches(move |c| prune_events(c, before, BATCH))
                .await?;
            self.store.call(move |c| forget_feedback(c, before)).await?;
            pruned.held_by = self.store.call(move |c| holding_sinks(c, before)).await?;
        }
        // After the prune, so no Event is rewritten only to be deleted.
        self.forget_described(now).await?;
        Ok(pruned)
    }

    /// TMDB's terms cap how long its text is kept, whatever `pruning.keep_activity` says.
    async fn forget_described(&self, now: i64) -> Result<(), StoreError> {
        let before = now.saturating_sub(METADATA_UNREFRESHED_LIMIT);
        let titles = self
            .store
            .call(move |c| want::forget_described(c, now))
            .await?;
        let mut events = 0;
        let mut seq = 0;
        loop {
            let forgot = self
                .store
                .call(move |c| event_log::forget_described_before(c, before, seq, BATCH))
                .await?;
            events += forgot.rewritten;
            let Some(last) = forgot.next_seq else { break };
            seq = last;
        }
        if titles + events > 0 {
            tracing::info!(titles, events, "Described text kept too long dropped");
        }
        Ok(())
    }

    /// Each batch its own store call, so Jobs and requests get the lock between; answers
    /// the sum.
    async fn batches<F>(&self, batch: F) -> Result<u64, StoreError>
    where
        F: Fn(&mut Connection) -> Result<u64, StoreError> + Clone + Send + 'static,
    {
        let mut total = 0;
        loop {
            let done = self.store.call(batch.clone()).await?;
            total += done;
            if done < u64::from(BATCH) {
                return Ok(total);
            }
        }
    }
}

/// `None` keeps everything.
fn cutoff(now: i64, keep: Span) -> Option<i64> {
    (!keep.is_zero()).then(|| now.saturating_sub(keep.as_i64()))
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::TitleId;
    use bowerbird_core::plugin::{
        EpisodeOrder, EpisodeOrderName, PartMetadata, ShowStatus, TitleFacts, TitleMetadata,
    };
    use bowerbird_core::{ExternalIds, Kind, Scope, date};
    use bowerbird_settings::testing::{save, started};
    use serde_json::json;

    use super::*;
    use crate::testing::{event_at, ids, job, store, title};
    use crate::want::NewWant;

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

    /// A done Want stays, so only one not done keeps its Title's history.
    #[tokio::test]
    async fn a_done_wants_old_events_and_jobs_go_and_an_open_ones_stay() {
        let dir = tempfile::tempdir().unwrap();
        let cutoff = date::now_seconds() - 90 * DAY;
        let old = cutoff - DAY;
        let (events, jobs) = store(&dir)
            .call(move |c| {
                for (want, title_id, body) in [
                    ("want_open", "title_open", "{}"),
                    (
                        "want_done",
                        "title_done",
                        r#"{"done_at":"2026-01-01T00:00:00Z","matched_at":"2025-12-01T00:00:00Z"}"#,
                    ),
                ] {
                    title(c, title_id);
                    // Done needs a match, and a match an id.
                    c.execute(
                        "UPDATE title SET body = json_set(body, '$.ids.tmdb_id', 1) WHERE id = ?1",
                        [title_id],
                    )?;
                    c.execute(
                        "INSERT INTO want (id, title_id, body) VALUES (?1, ?2, ?3)",
                        [want, title_id, body],
                    )?;
                    event_at(c, old, &[("want_id", want)]);
                    job(
                        c,
                        &format!("{want}_a"),
                        title_id,
                        &[want],
                        "failed",
                        old - DAY,
                    );
                    job(c, &format!("{want}_b"), title_id, &[want], "failed", old);
                }
                event_at(c, cutoff, &[]);
                prune_events(c, cutoff, BATCH)?;
                prune_jobs(c, cutoff, BATCH)?;
                Ok((
                    ids(
                        c,
                        "SELECT json_extract(payload, '$.want_id') FROM event
                         WHERE json_extract(payload, '$.want_id') IS NOT NULL",
                    ),
                    ids(c, "SELECT id FROM job ORDER BY id"),
                ))
            })
            .await
            .unwrap();
        assert_eq!(events, ["want_open"]);
        assert_eq!(jobs, ["want_done_b", "want_open_a", "want_open_b"]);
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
                     VALUES ('jellyfin_sink', 'home', json_object('cursor', ?1))",
                    [&cursor],
                )?;
                prune_events(c, old + DAY, BATCH)?;
                let count: i64 = c.query_row("SELECT count(*) FROM event", [], |r| r.get(0))?;
                Ok((count, holding_sinks(c, old + DAY)?, holding_sinks(c, old)?))
            })
            .await
            .unwrap();
        let (count, holding, not_yet) = left;
        assert_eq!(count, 3, "the cursor's event and those after it stay");
        assert_eq!(holding, ["jellyfin_sink/home"]);
        assert!(not_yet.is_empty(), "{not_yet:?}");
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
                job(c, "job_2b", "title_a", &["part_2"], "canceled", old - DAY);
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
                job(c, "job_8a", "title_a", &["part_8"], "canceled", old - DAY);
                job(c, "job_8b", "title_a", &["part_8"], "failed", old);
                c.execute(
                    "UPDATE job SET body = json_set(body, '$.seeding_out',
                         json_array(json_object('client_download_id', 'x')))
                     WHERE id = 'job_8a'",
                    [],
                )?;
                job(c, "job_9a", "title_a", &["part_9"], "canceled", old - DAY);
                job(c, "job_9b", "title_a", &["part_9"], "failed", old);
                c.execute(
                    "UPDATE job SET body = json_set(body, '$.seed_folders',
                         json_array(json_object('info_hash', 'x')))
                     WHERE id = 'job_9a'",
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
        assert_eq!(jobs.len(), 17, "{jobs:?}");
        assert!(
            jobs.iter().any(|job| job == "job_8a"),
            "a download seeding out its rule keeps its job"
        );
        assert!(
            jobs.iter().any(|job| job == "job_9a"),
            "a cross-seed's folder keeps the job that deletes it"
        );
        assert!(
            jobs.iter().any(|job| job == "job_7a"),
            "a placing row keeps its job"
        );
        assert_eq!(rows, jobs, "no step result or job_part outlives its job");
    }

    #[tokio::test]
    async fn a_kept_latest_job_past_the_cutoff_loses_only_its_judged_steps() {
        let dir = tempfile::tempdir().unwrap();
        let cutoff = date::now_seconds() - 90 * DAY;
        let left = store(&dir)
            .call(move |c| {
                title(c, "title_a");
                title(c, "title_wanted");
                job(
                    c,
                    "job_old",
                    "title_a",
                    &["part_1"],
                    "succeeded",
                    cutoff - DAY,
                );
                job(
                    c,
                    "job_new",
                    "title_a",
                    &["part_2"],
                    "succeeded",
                    cutoff + DAY,
                );
                job(
                    c,
                    "job_wanted",
                    "title_wanted",
                    &["part_3"],
                    "failed",
                    cutoff - DAY,
                );
                c.execute(
                    "INSERT INTO want (id, title_id, body) VALUES ('want_1', 'title_wanted', '{}')",
                    [],
                )?;
                for job_id in ["job_old", "job_new", "job_wanted"] {
                    for (n, release) in [(1, Some("Release.A")), (2, None)] {
                        c.execute(
                            "INSERT INTO step_result (id, job_id, body) VALUES (?1, ?2,
                                 json_object('step', 'rule chain', 'release_name', ?3))",
                            (format!("{job_id}_judged_{n}"), job_id, release),
                        )?;
                    }
                }
                assert_eq!(trim_jobs(c, cutoff, BATCH)?, 1);
                assert_eq!(trim_jobs(c, cutoff, BATCH)?, 0);
                Ok(ids(c, "SELECT id FROM step_result ORDER BY id"))
            })
            .await
            .unwrap();
        assert_eq!(
            left,
            [
                "job_new_judged_1",
                "job_new_judged_2",
                "job_new_step",
                // A rule chain that failed outright judged no Release.
                "job_old_judged_2",
                "job_old_step",
                "job_wanted_judged_1",
                "job_wanted_judged_2",
                "job_wanted_step",
            ]
        );
    }

    #[tokio::test]
    async fn expired_sessions_go_and_tokens_stay_while_their_events_may() {
        let dir = tempfile::tempdir().unwrap();
        let now = date::now_seconds();
        let left = |events_before: Option<i64>| {
            store(&dir).call(move |c| {
                c.execute("DELETE FROM credential", [])?;
                c.execute(
                    "INSERT OR IGNORE INTO user (id, email, body) VALUES ('user_a', 'a@b', '{}')",
                    [],
                )?;
                for (id, kind, name, expires_at, revoked) in [
                    ("session_ended", "session", None, now, 0),
                    ("session_live", "session", None, now + 1, 0),
                    ("token_old", "token", Some("old"), now - 400 * DAY, 1),
                    ("token_recent", "token", Some("recent"), now - DAY, 1),
                ] {
                    c.execute(
                        "INSERT INTO credential (id, user_id, kind, name, added_at, expires_at, revoked)
                         VALUES (?1, 'user_a', ?2, ?3, 0, ?4, ?5)",
                        (id, kind, name, expires_at, revoked),
                    )?;
                }
                forget_credentials(c, now, events_before)?;
                Ok(ids(c, "SELECT id FROM credential ORDER BY id"))
            })
        };
        assert_eq!(
            left(Some(now - 365 * DAY)).await.unwrap(),
            ["session_live", "token_recent"]
        );
        assert_eq!(
            left(None).await.unwrap(),
            ["session_live", "token_old", "token_recent"],
            "Events kept forever"
        );
    }

    #[tokio::test]
    async fn reports_go_with_activity() {
        let dir = tempfile::tempdir().unwrap();
        let (_settings, _saved, live) = started(&PruningSettings::default());
        let retention = Retention::new(store(&dir), EventBus::default(), live);
        let now = date::now_seconds();
        let sent = |c: &Connection, id: &str, at: i64| {
            let body = format!(r#"{{"sent_at":"{}"}}"#, date::timestamp(at));
            c.execute(
                "INSERT INTO feedback (id, body) VALUES (?1, ?2)",
                (id, body),
            )
        };
        retention
            .store
            .call(move |c| {
                sent(c, "old", now - 366 * DAY)?;
                sent(c, "recent", now - 364 * DAY)?;
                Ok(())
            })
            .await
            .unwrap();

        retention.prune(now).await.unwrap();

        let left = retention
            .store
            .call(|c| Ok(ids(c, "SELECT id FROM feedback")));
        assert_eq!(left.await.unwrap(), ["recent"]);
    }

    #[tokio::test]
    async fn retention_logs_what_it_pruned_and_a_day_with_nothing_to_prune_adds_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (_settings, _saved, live) = started(&PruningSettings::default());
        let retention = Retention::new(store(&dir), EventBus::default(), live);
        let now = date::now_seconds();
        retention
            .store
            .call(move |c| {
                event_at(c, now - 400 * DAY, &[]);
                event_at(c, now - 2 * DAY, &[]);
                Ok(())
            })
            .await
            .unwrap();
        let pruned = retention.prune(now).await.unwrap();
        assert_eq!(
            pruned,
            Pruned {
                events: 1,
                ..Pruned::default()
            }
        );
        let again = retention.prune(now + DAY).await.unwrap();
        assert_eq!(again, Pruned::default(), "nothing more to prune");
        let (names, oldest) = retention
            .store
            .call(|c| {
                let names = ids(c, "SELECT name FROM event ORDER BY seq");
                Ok((names, event_log::oldest_at(c)?))
            })
            .await
            .unwrap();
        assert_eq!(names, ["history.pruned", "history.pruned"]);
        assert_eq!(oldest, Some(date::timestamp(now - 2 * DAY)));
    }

    #[tokio::test]
    async fn feed_rejects_go_after_14_days_even_when_history_is_kept_forever() {
        let dir = tempfile::tempdir().unwrap();
        let forever = PruningSettings {
            keep_activity: Span::ZERO,
            keep_jobs: Span::ZERO,
        };
        let (_settings, _saved, live) = started(&forever);
        let retention = Retention::new(store(&dir), EventBus::default(), live);
        let now = date::now_seconds();
        let title = bowerbird_core::id::TitleId::generate();
        let seen = |name: &str, at: i64| {
            let indexer_id = bowerbird_core::id::IndexerId::new("tracker");
            feed_reject::FeedReject {
                title_id: title.clone(),
                release_id: bowerbird_core::id::ReleaseId::of(&indexer_id, name),
                indexer_id,
                name: name.into(),
                bytes: None,
                seeders: None,
                link: bowerbird_core::DownloadLink::marked("magnet:?", &Default::default()),
                info_url: None,
                category_language: None,
                added_dub: None,
                ids: Default::default(),
                seen_at: at,
                passed_over: false,
                not_listed: false,
                not_loaded: false,
            }
        };
        let rejects = [seen("Old", now - 15 * DAY), seen("Recent", now - 13 * DAY)];
        retention
            .store
            .call(move |c| feed_reject::keep(c, &rejects))
            .await
            .unwrap();
        retention.prune(now).await.unwrap();
        let left = retention
            .store
            .call(move |c| feed_reject::for_title(c, &title))
            .await
            .unwrap();
        let names: Vec<_> = left.into_iter().map(|reject| reject.name).collect();
        assert_eq!(names, ["Recent"]);
    }

    /// An Event as an older build logged it, `title` whole, at `at`.
    fn logged_whole(c: &Connection, title: &bowerbird_core::Title, at: i64) -> String {
        let event = Event::TitleMatchUpdated {
            by: None,
            title: title.clone(),
            change: "matched".into(),
        };
        let id = bowerbird_core::id::EventId::generate();
        c.execute(
            "INSERT INTO event (id, seq, happened_at, name, payload)
             VALUES (?1, (SELECT coalesce(max(seq), 0) + 1 FROM event), ?2, 'title.match_updated', ?3)",
            (
                &id,
                date::timestamp(at),
                serde_json::to_string(&event).unwrap(),
            ),
        )
        .unwrap();
        id.to_string()
    }

    #[tokio::test]
    async fn an_event_older_than_five_months_loses_its_titles_source_text_and_keeps_its_place() {
        let dir = tempfile::tempdir().unwrap();
        let forever = PruningSettings {
            keep_activity: Span::ZERO,
            keep_jobs: Span::ZERO,
        };
        let (_settings, _saved, live) = started(&forever);
        let retention = Retention::new(store(&dir), EventBus::default(), live);
        let now = date::now_seconds();
        let whole = bowerbird_core::Title {
            id: bowerbird_core::id::TitleId::generate(),
            kind: bowerbird_core::Kind::Film,
            name: "Dune".into(),
            year: Some(2021),
            ids: bowerbird_core::ExternalIds::default(),
            poster: Some("https://image.example/p.jpg".into()),
            aliases: vec!["Other Name".into()],
            profile_id: None,
            locked: false,
            removed: false,
            needs_pick: false,
            tags: Vec::new(),
            show_type: None,
            status: None,
            namesakes: None,
            genre: Some("Science Fiction".into()),
            rating: None,
            original_language: None,
            premiere_year: None,
            language_names: Vec::new(),
        };
        let at = move |days: i64| now - days * DAY;
        let rows = |c: &Connection| {
            ids(
                c,
                "SELECT id || ' ' || seq || ' ' || happened_at || ' '
                     || coalesce(json_extract(payload, '$.title.poster'), '-')
                     || ' ' || json_extract(payload, '$.title.name') FROM event ORDER BY seq",
            )
        };
        let (before, old, recent) = {
            let whole = whole.clone();
            retention
                .store
                .call(move |c| {
                    let old = logged_whole(c, &whole, at(151));
                    let recent = logged_whole(c, &whole, at(149));
                    Ok((rows(c), old, recent))
                })
                .await
                .unwrap()
        };
        retention.prune(now).await.unwrap();
        let after = retention.store.call(move |c| Ok(rows(c))).await.unwrap();
        let poster = "https://image.example/p.jpg";
        assert_eq!(after[0], before[0].replace(poster, "-"), "{old}");
        assert!(before[0].contains(poster));
        assert_eq!(after[1], before[1], "{recent} is younger than five months");
    }

    /// A `kind` with every Described field set, a tmdb id and, for a show, a DVD order.
    fn described(kind: Kind) -> TitleMetadata {
        let mut metadata = TitleMetadata {
            ids: ExternalIds {
                tmdb_id: Some(438_631),
                ..ExternalIds::default()
            },
            parts: vec![PartMetadata::default()],
            poster: Some("https://image.example/p.jpg".into()),
            aliases: vec!["Other Name".into()],
            facts: TitleFacts {
                genres: vec!["Science Fiction".into()],
                ..TitleFacts::default()
            },
            ..TitleMetadata::new(kind, "Dune", Some(2021))
        };
        if kind.is_show() {
            metadata.parts[0].season = Some(1);
            metadata.parts[0].number = Some(1);
            metadata.status = Some(ShowStatus::Ended);
            metadata.orders = vec![EpisodeOrder {
                order: EpisodeOrderName::Dvd,
                episodes: Vec::new(),
            }];
        }
        metadata
    }

    /// `metadata` wanted and matched now, then removed when `removed`.
    async fn matched(
        retention: &Retention,
        input: NewWant,
        metadata: TitleMetadata,
        removed: bool,
    ) -> TitleId {
        let matched = retention.store.call(move |c| {
            let bus = EventBus::default();
            let want = want::add(c, &bus, input, "local")?;
            let now = date::now_seconds();
            let adopts = want::adopts_nothing();
            let today = "2026-12-11";
            want::match_title(
                c, &bus, &want.id, &metadata, None, today, now, &adopts, None,
            )?;
            if removed {
                let transaction = c.transaction()?;
                want::remove_title(&transaction, &want.title.id, "local")?;
                transaction.commit()?;
            }
            Ok(want.title.id)
        });
        matched.await.unwrap()
    }

    fn asked(kind: Kind) -> NewWant {
        NewWant {
            kind,
            name: "Dune".into(),
            year: Some(2021),
            ids: ExternalIds::default(),
            scope: Scope::default(),
            profile_id: bowerbird_core::id::ProfileId::new("hd"),
        }
    }

    /// With no refresh since the match, the text goes past six months, or five for a removed
    /// show, which nothing looks up. A show in the Library keeps its status and orders.
    #[tokio::test]
    async fn a_title_not_refreshed_loses_its_source_text_and_keeps_what_names_it() {
        for (case, kind, removed, days, keeps_status) in [
            ("film", Kind::Film, false, 181, false),
            ("removed film", Kind::Film, true, 181, false),
            ("show", Kind::Show, false, 181, true),
            ("removed show", Kind::Show, true, 150, false),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let (_settings, _saved, live) = started(&PruningSettings::default());
            let retention = Retention::new(store(&dir), EventBus::default(), live);
            let metadata = described(kind);
            let now = date::now_seconds();
            let id = matched(&retention, asked(kind), metadata.clone(), removed).await;
            let read = || {
                let id = id.clone();
                (retention.store).call(move |c| {
                    let (title, orders) = want::title_and_orders(c, &id)?;
                    Ok((title, orders, want::parts(c, &id)?))
                })
            };
            let whole = read().await.unwrap();
            assert!(
                whole.0.poster.is_some() && whole.0.genre.is_some(),
                "{case}"
            );

            // The setup's Events, logged at the real now, fall before the later cutoff;
            // `append` already stripped them, so none is rewritten (a rewrite would hit
            // `event_no_delete`).
            retention.prune(now + (days - 1) * DAY).await.unwrap();
            assert_eq!(read().await.unwrap(), whole, "{case}, a day before");

            retention.prune(now + (days + 1) * DAY).await.unwrap();
            let (title, orders, parts) = read().await.unwrap();
            let expected = bowerbird_core::Title {
                poster: None,
                aliases: Vec::new(),
                genre: None,
                status: whole.0.status.filter(|_| keeps_status),
                ..whole.0.clone()
            };
            assert_eq!(title, expected, "{case}, a day after");
            assert_eq!(!orders.is_empty(), keeps_status, "{case}, its orders");
            assert_eq!(parts, whole.2, "{case}, its parts");
        }
    }

    #[tokio::test]
    async fn a_title_asked_for_again_after_its_text_went_is_due_for_a_refresh() {
        let dir = tempfile::tempdir().unwrap();
        let (_settings, _saved, live) = started(&PruningSettings::default());
        let retention = Retention::new(store(&dir), EventBus::default(), live);
        let later = date::now_seconds() + 151 * DAY;
        let id = matched(&retention, asked(Kind::Show), described(Kind::Show), true).await;
        retention.prune(later).await.unwrap();

        let asking = retention.store.call(move |c| {
            let gone = want::filled_titles(c)?;
            let again = want::add(c, &EventBus::default(), asked(Kind::Show), "local")?;
            Ok((gone, again, want::filled_titles(c)?))
        });
        let (gone, again, filled) = asking.await.unwrap();
        assert!(gone.is_empty(), "nothing looks up a removed show: {gone:?}");
        assert_eq!(again.title.id, id, "the same title comes back");
        let due = (filled.iter())
            .any(|(title, at)| title.id == id && *at + METADATA_UNREFRESHED_LIMIT <= later);
        assert!(due, "due for a refresh by age at once: {filled:?}");
    }

    #[tokio::test]
    async fn a_saved_jobs_length_applies_at_the_next_run() {
        let dir = tempfile::tempdir().unwrap();
        let (_settings, saved, live) = started(&PruningSettings::default());
        let retention = Retention::new(store(&dir), EventBus::default(), live);
        let now = date::now_seconds();
        retention
            .store
            .call(move |c| {
                title(c, "title_a");
                job(c, "job_a", "title_a", &["part_a"], "failed", now - 10 * DAY);
                job(c, "job_b", "title_a", &["part_a"], "failed", now - 9 * DAY);
                Ok(())
            })
            .await
            .unwrap();
        assert_eq!(retention.prune(now).await.unwrap().jobs, 0, "90d keeps it");
        save(&saved, json!({"pruning.keep_jobs": "5d"}));
        assert_eq!(retention.prune(now).await.unwrap().jobs, 1);
    }
}
