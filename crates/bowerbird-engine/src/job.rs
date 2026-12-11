//! Job and step-result rows.

use std::collections::HashMap;
use std::str::FromStr;

use bowerbird_core::id::{JobId, PartId, WantId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadProgress};
use bowerbird_core::{Event, LoggedEvent, PartState, Release, text_enum};
use bowerbird_library::media_file;
use bowerbird_library::{MediaFile, NewMediaFile};
use bowerbird_store::{Migrations, StoreError, event_log, want};
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, params_from_iter};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::refusal::{self, NewRefusal};
use crate::schedule::PastJob;

pub const MIGRATIONS: Migrations = Migrations {
    area: "engine",
    steps: &[
        include_str!("../migrations/0001_job.sql"),
        include_str!("../migrations/0002_match_attempt.sql"),
        include_str!("../migrations/0003_job_part.sql"),
        include_str!("../migrations/0004_refusal.sql"),
    ],
};

text_enum! {
    pub enum Stage ("stage") {
        Search = "search",
        Decide = "decide",
        Fetch = "fetch",
        Process = "process",
        Place = "place",
        Announce = "announce",
    }
}

text_enum! {
    pub enum JobState ("job state") {
        /// Not done; the worker picks it up, also after a restart.
        Running = "running",
        /// Every Part it holds that is still wanted is in the Library.
        Succeeded = "succeeded",
        /// Ended without some of its Parts; the last step result says which and why.
        Failed = "failed",
        /// Stopped after Decide in shadow mode, nothing grabbed.
        Shadowed = "shadowed",
        /// Stopped at a Step boundary: its Want was cancelled or every Part it holds left
        /// the Scope.
        Cancelled = "cancelled",
    }
}

text_enum! {
    pub enum StepOutcome ("step outcome") {
        Ok = "ok",
        Accepted = "accepted",
        Rejected = "rejected",
        Failed = "failed",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Job {
    pub id: JobId,
    pub want_id: WantId,
    /// The Parts it searches for until Decide, then the Parts its Release holds.
    pub part_ids: Vec<PartId>,
    /// The Stage it is in, or ended in.
    pub stage: Stage,
    pub state: JobState,
    pub shadow: bool,
    /// The chosen Release's name. Not the Release: its link can hold an API key.
    pub release_name: Option<String>,
    pub client_download_id: Option<ClientDownloadId>,
    /// The Download's latest progress while the Job is running and the client has it.
    pub download: Option<DownloadProgress>,
    /// RFC 3339, UTC.
    pub started_at: String,
    pub updated_at: String,
}

/// The recorded outcome and reason of one Step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StepResult {
    pub stage: Stage,
    /// Which plugin ran, e.g. `indexer prowlarr`, `rule chain`, `placer`.
    pub step: String,
    pub outcome: StepOutcome,
    pub reason: String,
    /// The Release the Step was about, when it was about one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_name: Option<String>,
    /// Step-specific facts, e.g. every Rule's Decision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<Value>,
    /// RFC 3339, UTC.
    pub happened_at: String,
}

#[derive(Debug, Clone)]
pub(crate) struct NewStepResult {
    pub stage: Stage,
    pub step: String,
    pub outcome: StepOutcome,
    pub reason: String,
    pub release_name: Option<String>,
    pub detail: Option<Value>,
}

impl NewStepResult {
    pub fn new(
        stage: Stage,
        step: impl Into<String>,
        outcome: StepOutcome,
        reason: impl Into<String>,
    ) -> Self {
        Self {
            stage,
            step: step.into(),
            outcome,
            reason: reason.into(),
            release_name: None,
            detail: None,
        }
    }
}

/// A Job with what only the engine reads.
#[derive(Debug, Clone)]
pub(crate) struct JobRow {
    pub job: Job,
    pub release: Option<Release>,
}

/// Where one advance leaves the Job, its Parts and the event log, written together.
#[derive(Debug)]
pub(crate) struct Transition {
    pub stage: Stage,
    pub state: JobState,
    pub part_state: PartState,
    /// `None` keeps what is stored.
    pub release: Option<Release>,
    pub client_download_id: Option<ClientDownloadId>,
    pub steps: Vec<NewStepResult>,
    pub events: Vec<Event>,
    /// The Job's Parts from here on; `None` keeps them. A Part let go goes back to
    /// `missing`, and the Job never counts in its search history.
    pub parts: Option<Vec<PartId>>,
    /// Recorded with the rest, so a later `library_scan` knows the files.
    pub media_files: Vec<NewMediaFile>,
    /// Mark each Part's other media files replaced by its new one. Only when the Profile
    /// upgrades: otherwise a second file is kept beside the first.
    pub retire: bool,
    /// Recorded with the rest; also forgets the Job's Download, so the next Fetch adds
    /// another.
    pub refused: Option<NewRefusal>,
    /// Parts that go `needs_help`, held or let go.
    pub needs_help: Vec<PartId>,
}

/// What `apply` wrote that the engine acts on after the commit.
#[derive(Debug, Default)]
pub(crate) struct Applied {
    pub events: Vec<LoggedEvent>,
    /// Media files the new one replaced; their files are still in the Library.
    pub retired: Vec<MediaFile>,
}

/// One Job per group of Parts given, each `running` at Search. A `missing` Part goes
/// `searching`; an `available` one is an upgrade and stays `available`. Parts that
/// already have a running Job, or are in any other state, are left out of their group.
pub(crate) fn start(
    connection: &mut Connection,
    want_id: WantId,
    groups: &[Vec<PartId>],
    shadow: bool,
) -> Result<Vec<Job>, StoreError> {
    let transaction = connection.transaction()?;
    let mut ids = Vec::new();
    for group in groups {
        let mut parts = Vec::new();
        for part_id in group {
            let state = want::part(&transaction, *part_id)?.state;
            if matches!(state, PartState::Missing | PartState::Available)
                && held_elsewhere(&transaction, None, *part_id)?.is_none()
            {
                parts.push((*part_id, state));
            }
        }
        if parts.is_empty() {
            continue;
        }
        let id: i64 = transaction.query_row(
            "INSERT INTO job (want_id, stage, state, shadow) VALUES (?1, ?2, ?3, ?4)
             RETURNING id",
            (
                want_id.get(),
                Stage::Search.as_str(),
                JobState::Running.as_str(),
                shadow,
            ),
            |row| row.get(0),
        )?;
        for (part_id, state) in parts {
            hold(&transaction, JobId::new(id), part_id)?;
            if state == PartState::Missing {
                want::set_part_state(&transaction, part_id, PartState::Searching)?;
            }
        }
        ids.push(JobId::new(id));
    }
    let mut jobs = Vec::new();
    for id in ids {
        jobs.push(get(&transaction, id)?.job);
    }
    transaction.commit()?;
    Ok(jobs)
}

fn hold(connection: &Connection, job_id: JobId, part_id: PartId) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO job_part (job_id, part_id) VALUES (?1, ?2) ON CONFLICT DO NOTHING",
        (job_id.get(), part_id.get()),
    )?;
    Ok(())
}

/// The running Job other than `job_id` that holds the Part: one Part, one running Job.
fn held_elsewhere(
    connection: &Connection,
    job_id: Option<JobId>,
    part_id: PartId,
) -> Result<Option<JobId>, StoreError> {
    let found = connection
        .query_row(
            "SELECT job.id FROM job_part JOIN job ON job.id = job_part.job_id
             WHERE job_part.part_id = ?1 AND job.state = ?2 AND job.id IS NOT ?3",
            (
                part_id.get(),
                JobState::Running.as_str(),
                job_id.map(JobId::get),
            ),
            |row| row.get(0),
        )
        .optional()?;
    Ok(found.map(JobId::new))
}

/// A Part with a media file stays `available` whatever its Job does: a failed upgrade
/// leaves the file it had.
pub(crate) fn apply(
    connection: &mut Connection,
    job: &Job,
    transition: Transition,
) -> Result<Applied, StoreError> {
    let release = transition
        .release
        .as_ref()
        .map(serde_json::to_string)
        .transpose()?;
    let transaction = connection.transaction()?;
    transaction.execute(
        "UPDATE job SET stage = ?2, state = ?3, release = coalesce(?4, release),
             client_download_id = CASE WHEN ?6 THEN NULL
                 ELSE coalesce(?5, client_download_id) END,
             updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE id = ?1",
        (
            job.id.get(),
            transition.stage.as_str(),
            transition.state.as_str(),
            release,
            transition
                .client_download_id
                .as_ref()
                .map(ClientDownloadId::as_str),
            transition.refused.is_some(),
        ),
    )?;
    if let Some(refused) = &transition.refused {
        refusal::record(&transaction, job.id, refused)?;
    }
    let mut parts = job.part_ids.clone();
    if let Some(now) = &transition.parts {
        for part_id in now {
            if let Some(other) = held_elsewhere(&transaction, Some(job.id), *part_id)? {
                return Err(StoreError::Conflict(format!(
                    "part {part_id} is held by job {other}"
                )));
            }
            hold(&transaction, job.id, *part_id)?;
        }
        for part_id in &parts {
            if now.contains(part_id) {
                continue;
            }
            transaction.execute(
                "DELETE FROM job_part WHERE job_id = ?1 AND part_id = ?2",
                (job.id.get(), part_id.get()),
            )?;
            settle(&transaction, *part_id, PartState::Missing)?;
        }
        parts.clone_from(now);
    }
    let mut retired = Vec::new();
    for file in &transition.media_files {
        let id = media_file::record(&transaction, file)?;
        if transition.retire {
            retired.extend(media_file::retire(&transaction, file.part_id, id)?);
        }
    }
    // A multi-episode file stays while any Part still lives in it.
    let mut kept = Vec::new();
    for file in retired {
        if media_file::sharing(&transaction, &file)?.is_empty() {
            kept.push(file);
        }
    }
    let retired = kept;
    for part_id in parts {
        settle(&transaction, part_id, transition.part_state)?;
    }
    for part_id in &transition.needs_help {
        settle(&transaction, *part_id, PartState::NeedsHelp)?;
    }
    for step in &transition.steps {
        transaction.execute(
            "INSERT INTO step_result (job_id, stage, step, outcome, reason, release_name, detail)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            (
                job.id.get(),
                step.stage.as_str(),
                &step.step,
                step.outcome.as_str(),
                &step.reason,
                &step.release_name,
                step.detail.as_ref().map(Value::to_string),
            ),
        )?;
    }
    let mut events = Vec::new();
    for event in &transition.events {
        events.push(event_log::append(&transaction, event)?);
    }
    transaction.commit()?;
    Ok(Applied { events, retired })
}

/// A Part skipped mid-Job stays skipped, and one with a live media file stays available.
pub(crate) fn settle(
    connection: &Connection,
    part_id: PartId,
    state: PartState,
) -> Result<(), StoreError> {
    if want::part(connection, part_id)?.state == PartState::Skipped {
        return Ok(());
    }
    let state = if media_file::live(connection, part_id)?.is_empty() {
        state
    } else {
        PartState::Available
    };
    want::set_part_state(connection, part_id, state)
}

/// Whether another running Job holds the same Download.
pub(crate) fn download_shared(
    connection: &Connection,
    job_id: JobId,
    client_download_id: &ClientDownloadId,
) -> Result<bool, StoreError> {
    let found = connection
        .query_row(
            "SELECT 1 FROM job WHERE id != ?1 AND state = ?2 AND client_download_id = ?3",
            (
                job_id.get(),
                JobState::Running.as_str(),
                client_download_id.as_str(),
            ),
            |_| Ok(()),
        )
        .optional()?;
    Ok(found.is_some())
}

const SELECT: &str = "SELECT id, want_id, stage, state, shadow, release, client_download_id,
        started_at, updated_at,
        (SELECT json_group_array(part_id) FROM job_part WHERE job_id = job.id)
    FROM job";

pub(crate) fn get(connection: &Connection, id: JobId) -> Result<JobRow, StoreError> {
    let mut row = connection
        .query_row(&format!("{SELECT} WHERE id = ?1"), [id.get()], read)
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("job {id}")))?;
    with_download(connection, &mut row.job)?;
    Ok(row)
}

/// The progress lives on the Parts (the store owns it), so `title_get` reads it too.
fn with_download(connection: &Connection, job: &mut Job) -> Result<(), StoreError> {
    if job.state == JobState::Running {
        job.download = want::download_of(connection, &job.part_ids)?;
    }
    Ok(())
}

/// Oldest first, so the worker takes Jobs in the order they started.
pub(crate) fn running(connection: &Connection) -> Result<Vec<JobRow>, StoreError> {
    let mut statement = connection.prepare(&format!("{SELECT} WHERE state = ?1 ORDER BY id"))?;
    let rows = statement.query_map([JobState::Running.as_str()], read)?;
    Ok(rows.collect::<Result<Vec<JobRow>, rusqlite::Error>>()?)
}

/// More fruitless searches in a row than this change no wait (`Backoff` caps it first).
const HISTORY: i64 = 16;

/// Each Part's latest Jobs, newest first; a Part with none is left out.
pub(crate) fn history(
    connection: &Connection,
    parts: &[PartId],
) -> Result<HashMap<PartId, Vec<PastJob>>, StoreError> {
    let ids: Vec<i64> = parts.iter().map(|id| id.get()).collect();
    let mut statement = connection.prepare(
        "SELECT part_id, state, unixepoch(updated_at) FROM (
             SELECT job_part.part_id, job.state, job.updated_at, job.id,
                 row_number() OVER (PARTITION BY job_part.part_id ORDER BY job.id DESC) AS n
             FROM job_part JOIN job ON job.id = job_part.job_id
             WHERE job_part.part_id IN (SELECT value FROM json_each(?1)))
         WHERE n <= ?2 ORDER BY part_id, id DESC",
    )?;
    let rows = statement.query_map((serde_json::to_string(&ids)?, HISTORY), |row| {
        let job = PastJob {
            state: parsed(row, 1)?,
            updated_at: row.get(2)?,
        };
        Ok((PartId::new(row.get(0)?), job))
    })?;
    let mut history: HashMap<PartId, Vec<PastJob>> = HashMap::new();
    for row in rows {
        let (part_id, job) = row?;
        history.entry(part_id).or_default().push(job);
    }
    Ok(history)
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Filter {
    pub want_id: Option<WantId>,
    pub state: Option<JobState>,
    pub before: Option<JobId>,
    pub limit: u32,
}

/// Newest first.
pub(crate) fn list(connection: &Connection, filter: &Filter) -> Result<Vec<Job>, StoreError> {
    let mut sql = format!("{SELECT} WHERE 1 = 1");
    let mut params: Vec<rusqlite::types::Value> = Vec::new();
    if let Some(want_id) = filter.want_id {
        sql.push_str(" AND want_id = ?");
        params.push(want_id.get().into());
    }
    if let Some(state) = filter.state {
        sql.push_str(" AND state = ?");
        params.push(state.as_str().to_owned().into());
    }
    if let Some(before) = filter.before {
        sql.push_str(" AND id < ?");
        params.push(before.get().into());
    }
    sql.push_str(" ORDER BY id DESC LIMIT ?");
    params.push(i64::from(filter.limit).into());
    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map(params_from_iter(params), |row| Ok(read(row)?.job))?;
    let mut jobs = rows.collect::<Result<Vec<Job>, rusqlite::Error>>()?;
    for job in &mut jobs {
        with_download(connection, job)?;
    }
    Ok(jobs)
}

/// In the order they were recorded.
pub(crate) fn steps(connection: &Connection, id: JobId) -> Result<Vec<StepResult>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT stage, step, outcome, reason, release_name, detail, happened_at
         FROM step_result WHERE job_id = ?1 ORDER BY id",
    )?;
    let rows = statement.query_map([id.get()], |row| {
        let detail: Option<String> = row.get(5)?;
        Ok(StepResult {
            stage: parsed(row, 0)?,
            step: row.get(1)?,
            outcome: parsed(row, 2)?,
            reason: row.get(3)?,
            release_name: row.get(4)?,
            detail: detail
                .map(|text| serde_json::from_str::<Value>(&text))
                .transpose()
                .map_err(|e| invalid(5, e))?,
            happened_at: row.get(6)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<StepResult>, rusqlite::Error>>()?)
}

fn read(row: &Row<'_>) -> rusqlite::Result<JobRow> {
    let release: Option<String> = row.get(5)?;
    let release = release
        .map(|text| serde_json::from_str::<Release>(&text))
        .transpose()
        .map_err(|e| invalid(5, e))?;
    let client_download_id: Option<String> = row.get(6)?;
    let parts: String = row.get(9)?;
    let mut part_ids: Vec<PartId> = serde_json::from_str(&parts).map_err(|e| invalid(9, e))?;
    part_ids.sort_unstable();
    Ok(JobRow {
        job: Job {
            id: JobId::new(row.get(0)?),
            want_id: WantId::new(row.get(1)?),
            part_ids,
            stage: parsed(row, 2)?,
            state: parsed(row, 3)?,
            shadow: row.get(4)?,
            release_name: release.as_ref().map(|release| release.name.clone()),
            client_download_id: client_download_id.map(ClientDownloadId::new),
            download: None,
            started_at: row.get(7)?,
            updated_at: row.get(8)?,
        },
        release,
    })
}

fn parsed<T>(row: &Row<'_>, index: usize) -> rusqlite::Result<T>
where
    T: FromStr,
    T::Err: std::error::Error + Send + Sync + 'static,
{
    let text: String = row.get(index)?;
    text.parse().map_err(|e| invalid(index, e))
}

fn invalid(index: usize, error: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(index, Type::Text, Box::new(error))
}

#[cfg(test)]
mod tests {
    use rusqlite::{Connection, TransactionBehavior};

    use super::MIGRATIONS;

    #[test]
    fn job_part_migration_keeps_step_results() {
        let mut connection = Connection::open_in_memory().unwrap();
        connection
            .pragma_update(None, "foreign_keys", "ON")
            .unwrap();
        let earlier = bowerbird_store::MIGRATIONS
            .steps
            .iter()
            .chain(bowerbird_library::MIGRATIONS.steps)
            .chain(&MIGRATIONS.steps[..2]);
        for step in earlier {
            connection.execute_batch(step).unwrap();
        }
        connection
            .execute_batch(
                r#"INSERT INTO title (id, kind, name) VALUES (1, 'film', 'Dune');
                INSERT INTO part (id, title_id, state) VALUES (1, 1, 'available');
                INSERT INTO want (id, title_id, scope, profile_id, library_id)
                    VALUES (1, 1, '"all"', 'hd', 'films');
                INSERT INTO job (id, want_id, part_id, stage, state, shadow)
                    VALUES (1, 1, 1, 'place', 'done', 0);
                INSERT INTO step_result (job_id, stage, step, outcome, reason)
                    VALUES (1, 'place', 'placed', 'ok', 'placed');"#,
            )
            .unwrap();
        // As the store runs it: one IMMEDIATE transaction, foreign keys on.
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .unwrap();
        transaction.execute_batch(MIGRATIONS.steps[2]).unwrap();
        transaction.commit().unwrap();
        let row: (i64, i64, i64) = connection
            .query_row(
                "SELECT job_part.part_id, step_result.job_id, count(*)
                 FROM job_part JOIN step_result USING (job_id)",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(row, (1, 1, 1));
    }
}
