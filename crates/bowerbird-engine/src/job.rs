//! Job and step-result rows.

use std::collections::HashMap;
use std::str::FromStr;

use bowerbird_core::id::{JobId, PartId, WantId};
use bowerbird_core::plugin::ClientDownloadId;
use bowerbird_core::{Event, LoggedEvent, PartState, Release, text_enum};
use bowerbird_library::media_file;
use bowerbird_library::{MediaFile, NewMediaFile};
use bowerbird_store::{Migrations, StoreError, event_log, want};
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, params_from_iter};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::schedule::PastJob;

pub const MIGRATIONS: Migrations = Migrations {
    area: "engine",
    steps: &[
        include_str!("../migrations/0001_job.sql"),
        include_str!("../migrations/0002_match_attempt.sql"),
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
        /// The Part is in the Library.
        Succeeded = "succeeded",
        /// Ended without the Part; the last step result says why.
        Failed = "failed",
        /// Stopped after Decide in shadow mode, nothing grabbed.
        Shadowed = "shadowed",
        /// Stopped at a Step boundary: its Want was cancelled or its Part left the Scope.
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Job {
    pub id: JobId,
    pub want_id: WantId,
    pub part_id: PartId,
    /// The Stage it is in, or ended in.
    pub stage: Stage,
    pub state: JobState,
    pub shadow: bool,
    /// The chosen Release's name. Not the Release: its link can hold an API key.
    pub release_name: Option<String>,
    pub client_download_id: Option<ClientDownloadId>,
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

/// Where one advance leaves the Job, its Part and the event log, written together.
#[derive(Debug)]
pub(crate) struct Transition {
    pub stage: Stage,
    pub state: JobState,
    pub part_state: PartState,
    /// `None` keeps what is stored.
    pub release: Option<Release>,
    pub client_download_id: Option<ClientDownloadId>,
    pub steps: Vec<NewStepResult>,
    pub event: Option<Event>,
    /// Recorded with the rest, so a later `library_scan` knows the file.
    pub media_file: Option<NewMediaFile>,
    /// Mark the Part's other media files replaced by `media_file`. Only when the Profile
    /// upgrades: otherwise a second file is kept beside the first.
    pub retire: bool,
}

/// What `apply` wrote that the engine acts on after the commit.
#[derive(Debug, Default)]
pub(crate) struct Applied {
    pub event: Option<LoggedEvent>,
    /// Media files the new one replaced; their files are still in the Library.
    pub retired: Vec<MediaFile>,
}

/// One Job per Part given, each `running` at Search. A `missing` Part goes `searching`;
/// an `available` one is an upgrade and stays `available`. Parts that already have a
/// running Job, or are in any other state, are left out.
pub(crate) fn start(
    connection: &mut Connection,
    want_id: WantId,
    parts: &[PartId],
    shadow: bool,
) -> Result<Vec<Job>, StoreError> {
    let transaction = connection.transaction()?;
    let mut ids = Vec::new();
    for part_id in parts {
        let state = want::part(&transaction, *part_id)?.state;
        if !matches!(state, PartState::Missing | PartState::Available) {
            continue;
        }
        let inserted: Option<i64> = transaction
            .query_row(
                "INSERT INTO job (want_id, part_id, stage, state, shadow)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT DO NOTHING RETURNING id",
                (
                    want_id.get(),
                    part_id.get(),
                    Stage::Search.as_str(),
                    JobState::Running.as_str(),
                    shadow,
                ),
                |row| row.get(0),
            )
            .optional()?;
        let Some(id) = inserted else { continue };
        if state == PartState::Missing {
            want::set_part_state(&transaction, *part_id, PartState::Searching)?;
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
             client_download_id = coalesce(?5, client_download_id),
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
        ),
    )?;
    // A Part skipped mid-Job stays skipped; a placed file is still recorded below.
    if want::part(&transaction, job.part_id)?.state != PartState::Skipped {
        let mut part_state = transition.part_state;
        if !media_file::live(&transaction, job.part_id)?.is_empty() {
            part_state = PartState::Available;
        }
        want::set_part_state(&transaction, job.part_id, part_state)?;
    }
    let mut retired = Vec::new();
    if let Some(file) = &transition.media_file {
        let id = media_file::record(&transaction, file)?;
        if transition.retire {
            retired = media_file::retire(&transaction, job.part_id, id)?;
        }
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
    let event = transition
        .event
        .as_ref()
        .map(|event| event_log::append(&transaction, event))
        .transpose()?;
    transaction.commit()?;
    Ok(Applied { event, retired })
}

/// Whether another running Job holds the same Download, as Parts of one season pack do.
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

const SELECT: &str = "SELECT id, want_id, part_id, stage, state, shadow, release,
        client_download_id, started_at, updated_at FROM job";

pub(crate) fn get(connection: &Connection, id: JobId) -> Result<JobRow, StoreError> {
    connection
        .query_row(&format!("{SELECT} WHERE id = ?1"), [id.get()], read)
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("job {id}")))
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
             SELECT part_id, state, updated_at, id,
                 row_number() OVER (PARTITION BY part_id ORDER BY id DESC) AS n
             FROM job WHERE part_id IN (SELECT value FROM json_each(?1)))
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
    Ok(rows.collect::<Result<Vec<Job>, rusqlite::Error>>()?)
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
    let release: Option<String> = row.get(6)?;
    let release = release
        .map(|text| serde_json::from_str::<Release>(&text))
        .transpose()
        .map_err(|e| invalid(6, e))?;
    let client_download_id: Option<String> = row.get(7)?;
    Ok(JobRow {
        job: Job {
            id: JobId::new(row.get(0)?),
            want_id: WantId::new(row.get(1)?),
            part_id: PartId::new(row.get(2)?),
            stage: parsed(row, 3)?,
            state: parsed(row, 4)?,
            shadow: row.get(5)?,
            release_name: release.as_ref().map(|release| release.name.clone()),
            client_download_id: client_download_id.map(ClientDownloadId::new),
            started_at: row.get(8)?,
            updated_at: row.get(9)?,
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
