//! Job and step-result rows.

use std::collections::HashMap;
use std::str::FromStr;
use std::time::Duration;

pub(crate) use bowerbird_core::RuledOut;
use bowerbird_core::id::{
    IndexerId, JobId, MediaFileId, PartId, ReleaseId, StepResultId, TitleId, WantId,
};
use bowerbird_core::plugin::{ClientDownloadId, DownloadProgress};
use bowerbird_core::{
    ErrorKind, Event, Library, LoggedEvent, Missed, OperationError, PartState, Quality, Release,
    WouldTake, text_enum,
};
use bowerbird_library::NewMediaFile;
use bowerbird_library::guard::{self, Clearance, Cleared};
use bowerbird_library::media_file;
use bowerbird_rules::{DecidedBy, RuleDecision};
use bowerbird_store::{Migrations, StoreError, event_log, want};
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, params_from_iter};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::pacing::PastJob;
use crate::refusal::{self, NewRefusal};

pub const MIGRATIONS: Migrations = Migrations {
    area: "engine",
    steps: &[
        include_str!("../migrations/0001_job.sql"),
        include_str!("../migrations/0002_match_attempt_by_title.sql"),
        include_str!("../migrations/0003_placing.sql"),
        include_str!("../migrations/0004_placing_without_job_fk.sql"),
        include_str!("../migrations/0005_collected_quality.sql"),
        include_str!("../migrations/0006_indexer_failing.sql"),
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
        /// Stopped at a Step boundary: every Part it holds is no longer wanted.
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
    pub title_id: TitleId,
    /// The Want it was started for; none for an upgrade. The Want may be gone since.
    pub want_id: Option<WantId>,
    /// The Parts it searches for until Decide, then the Parts its Release holds.
    pub part_ids: Vec<PartId>,
    /// The Stage it is in, or ended in.
    pub stage: Stage,
    pub state: JobState,
    pub shadow: bool,
    /// The chosen Release's id and name.
    pub release_id: Option<ReleaseId>,
    pub release_name: Option<String>,
    pub client_download_id: Option<ClientDownloadId>,
    /// The Download's latest progress while the Job is running and the client has it.
    pub download: Option<DownloadProgress>,
    /// Searches it stands for. A search that fails with nothing chosen for the same Parts
    /// as this Job did folds into it, so a Part nothing finds keeps one Job, not one a day.
    pub searches: u32,
    /// RFC 3339, UTC. A folded Job's first search, and its last.
    pub started_at: String,
    pub updated_at: String,
    /// RFC 3339, UTC: when it chooses among the Releases it collects, set once something
    /// better than what is held appeared. A running Job in Search or Decide with this set
    /// is collecting.
    pub choose_at: Option<String>,
}

impl Job {
    pub fn collecting(&self) -> bool {
        self.state == JobState::Running
            && matches!(self.stage, Stage::Search | Stage::Decide)
            && self.choose_at.is_some()
    }
}

/// The recorded outcome and reason of one Step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StepResult {
    pub stage: Stage,
    /// Which plugin ran, e.g. `indexer prowlarr`, `rule chain`, `placer`.
    pub step: String,
    pub outcome: StepOutcome,
    /// For a person: never prefixed with an error kind, which is `error_kind`.
    pub reason: String,
    /// The kind of the error a plugin answered, when the Step failed on one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_kind: Option<ErrorKind>,
    /// The Release the Step was about, when it was about one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<StepDetail>,
    /// RFC 3339, UTC.
    pub happened_at: String,
}

/// The facts of a Search or Decide Step, so a reader can group Releases and say why one
/// was chosen without parsing `reason`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "name", rename_all = "snake_case")]
pub enum StepDetail {
    /// What one Indexer's search returned, or what Feeds offered.
    Searched {
        indexer_ids: Vec<IndexerId>,
        releases: usize,
        feed: bool,
    },
    /// One Release Decide judged.
    Judged {
        indexer_id: IndexerId,
        /// The Level it meets, 1 being best; absent when it meets none.
        level: Option<usize>,
        /// `level 1, 2160p`.
        level_name: Option<String>,
        #[serde(default)]
        on_target: bool,
        /// `17.5 GB/h`; absent when the size is unknown.
        #[serde(default)]
        per_hour: Option<String>,
        /// `per_hour` is over a running time assumed, the metadata source giving none.
        #[serde(default)]
        running_assumed: bool,
        /// How many Parts it holds: more than one is a season pack or multi-episode file.
        parts: usize,
        /// 2 and up for a PROPER or REPACK.
        revision: u8,
        /// Absent when the Indexer did not say.
        seeders: Option<u32>,
        /// Bytes per Part it holds; absent when the Indexer did not say.
        size: Option<u64>,
        /// Absent when accepted.
        ruled_out: Option<RuledOut>,
        /// Every Rule's Decision, rejects included.
        rules: Vec<RuleDecision>,
    },
    /// The Release Decide chose, and what set it above the next best.
    Chosen {
        /// Every Release judged, each Indexer's sighting counted.
        found: usize,
        /// Distinct names among `found`: a Release two Indexers offered counts once.
        #[serde(default)]
        distinct: usize,
        /// Distinct names among the accepted, the chosen included.
        acceptable: usize,
        /// 1 is best.
        level: usize,
        level_name: String,
        /// Levels in the Profile.
        levels: usize,
        on_target: bool,
        /// Its Level takes the largest on offer (`Level::takes_largest`): say so, not
        /// closeness to a target.
        #[serde(default)]
        largest: bool,
        decided_by: DecidedBy,
    },
    /// Something better than what is held appeared: the Job collects what else appears
    /// and chooses at `choose_at`.
    Collecting {
        /// RFC 3339, UTC.
        choose_at: String,
        /// Distinct Releases that meet a Level and are better, collected so far.
        releases: usize,
        /// The best of them so far, and the Level it meets.
        best: String,
        level_name: String,
    },
    /// Decide took nothing: why, by cause, and the best that missed.
    Missed { missed: Missed },
    /// A Part gave up after too many Refusals in a row: the Releases, newest first.
    NeedsHelp { release_names: Vec<String> },
}

#[derive(Debug, Clone)]
pub(crate) struct NewStepResult {
    pub stage: Stage,
    pub step: String,
    pub outcome: StepOutcome,
    pub reason: String,
    pub error_kind: Option<ErrorKind>,
    pub release_name: Option<String>,
    /// Boxed: a `Judged` is large, and a `NewStepResult` travels in every `Transition`.
    pub detail: Option<Box<StepDetail>>,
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
            error_kind: None,
            release_name: None,
            detail: None,
        }
    }

    /// A Step that failed on a plugin's error: its message is the reason, its kind apart.
    pub fn failed(stage: Stage, step: impl Into<String>, error: OperationError) -> Self {
        Self {
            error_kind: Some(error.kind),
            ..Self::new(stage, step, StepOutcome::Failed, error.message)
        }
    }
}

/// A Job with what only the engine reads.
#[derive(Debug, Clone)]
pub(crate) struct JobRow {
    pub job: Job,
    pub release: Option<Release>,
    /// What a Feed offered it; Search asks the Indexers when empty.
    pub offered: Vec<Release>,
    /// The one Release a person asked for by name.
    pub take: Option<String>,
    /// `Job::choose_at` as Unix seconds.
    pub choose_at: Option<i64>,
}

/// A Release a collecting Job keeps for one of its Parts until it chooses.
#[derive(Debug, Clone)]
pub(crate) struct Collected {
    pub release: Release,
    /// Unix seconds: the Release's publish time, else when it was first seen.
    pub published_at: i64,
    /// The Level it meets, 0 best.
    pub level: usize,
    pub on_target: bool,
    /// From the Level's target, bytes per hour.
    pub distance: Option<u64>,
    pub bytes_per_hour: Option<u64>,
    /// Size per Part.
    pub quality: Quality,
}

/// Start or go on collecting: keep these and choose at `choose_at`, Unix seconds.
#[derive(Debug)]
pub(crate) struct Collect {
    pub choose_at: i64,
    pub releases: Vec<Collected>,
    pub mode: CollectMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CollectMode {
    /// Adds to what was kept; `choose_at` only moves earlier.
    Add,
    /// Re-judged under a new Profile: what was kept and when it chooses are replaced, since
    /// a later `choose_after_hours` must move the choice later too.
    Replace,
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
    /// A shadowed Decide's choice, kept on the Parts it holds.
    pub would_take: Option<WouldTake>,
    /// The Job collects rather than chooses. Any other transition forgets what its Parts
    /// collected: the choice is made, or the Job ends.
    pub collect: Option<Collect>,
}

/// The Step that names a refusal of the Guard (`bowerbird_library::guard`).
pub(crate) const GUARD_STEP: &str = "guard";

/// The Step that gives up on the Job's Release (a Refusal).
pub(crate) const REFUSE_STEP: &str = "refuse";

/// The Step that records a Part gone `needs_help`.
pub(crate) const NEEDS_HELP_STEP: &str = "needs help";

/// What `apply` wrote that the engine acts on after the commit.
#[derive(Debug, Default)]
pub(crate) struct Applied {
    pub events: Vec<LoggedEvent>,
    /// Files of media files the new ones replaced, cleared by the Guard and still on disk.
    pub retired: Vec<Cleared>,
    /// The new files, when they replaced others.
    pub upgraded: Vec<NewMediaFile>,
    /// The earlier Job this one folded in, now gone.
    pub folded: Option<JobId>,
}

/// One Job per group of the Title's Parts given, each `running` at Search, for the
/// Title's Want if it has one. A `missing` Part goes `searching`; an `available` one is
/// an upgrade and stays `available`. Parts that already have a running Job, or are in any
/// other state, are left out of their group. `offered` is what a Feed found for them,
/// judged instead of a search, `take` the one Release a person asked for. `shadow` is
/// `engine.shadow`; a live Want's Jobs are not shadowed.
pub(crate) fn start(
    connection: &mut Connection,
    title_id: &TitleId,
    groups: &[Vec<PartId>],
    shadow: bool,
    offered: &[Release],
    take: Option<&str>,
) -> Result<Vec<Job>, StoreError> {
    let transaction = connection.transaction()?;
    let jobs = start_in(&transaction, title_id, groups, shadow, offered, take)?;
    transaction.commit()?;
    Ok(jobs)
}

/// [`start`] in the caller's transaction.
pub(crate) fn start_in(
    transaction: &Connection,
    title_id: &TitleId,
    groups: &[Vec<PartId>],
    shadow: bool,
    offered: &[Release],
    take: Option<&str>,
) -> Result<Vec<Job>, StoreError> {
    let offered = (!offered.is_empty())
        .then(|| serde_json::to_string(offered))
        .transpose()?;
    let want = want::of_title(transaction, title_id)?;
    let shadow = shadow && !want.as_ref().is_some_and(|want| want.live);
    let want_id = want.map(|want| want.id);
    let mut ids = Vec::new();
    for group in groups {
        let mut parts = Vec::new();
        for part_id in group {
            let state = want::part(transaction, part_id)?.state;
            if matches!(state, PartState::Missing | PartState::Available)
                && held_elsewhere(transaction, None, part_id)?.is_none()
            {
                parts.push((part_id, state));
            }
        }
        if parts.is_empty() {
            continue;
        }
        let id = JobId::generate();
        transaction.execute(
            "INSERT INTO job (id, title_id, want_id, stage, state, shadow, offered, take)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            (
                &id,
                title_id,
                want_id.as_ref().map(WantId::as_str),
                Stage::Search.as_str(),
                JobState::Running.as_str(),
                shadow,
                &offered,
                take,
            ),
        )?;
        for (part_id, state) in parts {
            hold(transaction, &id, part_id)?;
            if state == PartState::Missing {
                want::set_part_state(transaction, part_id, PartState::Searching)?;
            }
        }
        ids.push(id);
    }
    let mut jobs = Vec::new();
    for id in &ids {
        jobs.push(get(transaction, id)?.job);
    }
    metrics::counter!("bowerbird_jobs_started_total").increment(jobs.len() as u64);
    Ok(jobs)
}

fn hold(connection: &Connection, job_id: &JobId, part_id: &PartId) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO job_part (job_id, part_id) VALUES (?1, ?2) ON CONFLICT DO NOTHING",
        (&job_id, &part_id),
    )?;
    Ok(())
}

/// The running Job other than `job_id` that holds the Part: one Part, one running Job.
fn held_elsewhere(
    connection: &Connection,
    job_id: Option<&JobId>,
    part_id: &PartId,
) -> Result<Option<JobId>, StoreError> {
    Ok(connection
        .query_row(
            "SELECT job.id FROM job_part JOIN job ON job.id = job_part.job_id
             WHERE job_part.part_id = ?1 AND job.state = ?2 AND job.id IS NOT ?3",
            (
                &part_id,
                JobState::Running.as_str(),
                job_id.map(JobId::as_str),
            ),
            |row| row.get(0),
        )
        .optional()?)
}

/// A Part with a media file stays `available` whatever its Job does: a failed upgrade
/// leaves the file it had.
pub(crate) fn apply(
    connection: &mut Connection,
    job: &Job,
    transition: Transition,
    library: Option<&Library>,
) -> Result<Applied, StoreError> {
    let transaction = connection.transaction()?;
    let applied = apply_in(&transaction, job, transition, library)?;
    transaction.commit()?;
    Ok(applied)
}

/// [`apply`] in the caller's transaction.
pub(crate) fn apply_in(
    transaction: &Connection,
    job: &Job,
    transition: Transition,
    library: Option<&Library>,
) -> Result<Applied, StoreError> {
    let release = transition
        .release
        .as_ref()
        .map(serde_json::to_string)
        .transpose()?;
    let would_take = transition
        .would_take
        .as_ref()
        .map(serde_json::to_string)
        .transpose()?;
    let ended = transition.state != JobState::Running;
    let searched = matches!(job.stage, Stage::Search | Stage::Decide)
        && transition.state != JobState::Cancelled;
    let fruitless = transition.state == JobState::Failed
        && job.release_id.is_none()
        && transition.release.is_none()
        && transition.refused.is_none()
        && transition.parts.is_none()
        && transition.media_files.is_empty();
    let seeding = ended
        && !transition.media_files.is_empty()
        && (transition.client_download_id.is_some() || job.client_download_id.is_some());
    // An ended Job keeps its Download's id even when refused: one it placed from may
    // still be removed later.
    transaction.execute(
        "UPDATE job SET stage = ?2, state = ?3, release = coalesce(?4, release),
             offered = CASE WHEN ?4 IS NULL THEN offered END,
             client_download_id = CASE WHEN ?6 AND NOT ?7 THEN NULL
                 ELSE coalesce(?5, client_download_id) END,
             seeding_since = CASE WHEN ?8 THEN strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
                 ELSE seeding_since END,
             would_take = CASE WHEN ?9 IS NULL THEN would_take
                 ELSE json_set(?9, '$.decided_at', strftime('%Y-%m-%dT%H:%M:%SZ', 'now')) END,
             updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE id = ?1",
        (
            &job.id,
            transition.stage.as_str(),
            transition.state.as_str(),
            release,
            transition
                .client_download_id
                .as_ref()
                .map(ClientDownloadId::as_str),
            transition.refused.is_some(),
            ended,
            seeding,
            would_take,
        ),
    )?;
    match &transition.collect {
        Some(collect) => self::collect(transaction, &job.id, &job.part_ids, collect)?,
        None => forget_collected(transaction, &job.part_ids)?,
    }
    if let Some(refused) = &transition.refused {
        refusal::record(transaction, &job.id, refused)?;
    }
    let mut parts = job.part_ids.clone();
    if let Some(now) = &transition.parts {
        for part_id in now {
            if let Some(other) = held_elsewhere(transaction, Some(&job.id), part_id)? {
                return Err(StoreError::Conflict(format!(
                    "part {part_id} is held by job {other}"
                )));
            }
            hold(transaction, &job.id, part_id)?;
        }
        for part_id in &parts {
            if now.contains(part_id) {
                continue;
            }
            transaction.execute(
                "DELETE FROM job_part WHERE job_id = ?1 AND part_id = ?2",
                (&job.id, &part_id),
            )?;
            settle(transaction, part_id, PartState::Missing)?;
        }
        parts.clone_from(now);
    }
    let mut retired = Vec::new();
    let mut refused = Vec::new();
    for file in &transition.media_files {
        let id = media_file::record(transaction, file)?;
        if !transition.retire {
            continue;
        }
        let going = media_file::retiring(transaction, &file.part_id, &id)?;
        let ids: Vec<MediaFileId> = going.iter().map(|old| old.id.clone()).collect();
        for old in going {
            let clearance = match library {
                Some(library) => guard::clear(transaction, library, &old.id, &old.part_id, &ids)?,
                None => Clearance::Refused(format!("{}: no Library in config", old.path)),
            };
            match clearance {
                Clearance::Delete(cleared) => retired.push(cleared),
                Clearance::Keep => {}
                // Its row stays live beside the new one: both files are kept.
                Clearance::Refused(reason) => {
                    refused.push((old.part_id, reason));
                    continue;
                }
            }
            media_file::replace(transaction, &old.id, &id)?;
        }
    }
    let upgraded = if transition.retire {
        transition.media_files.clone()
    } else {
        Vec::new()
    };
    for part_id in &parts {
        settle(transaction, part_id, transition.part_state)?;
    }
    for part_id in &transition.needs_help {
        settle(transaction, part_id, PartState::NeedsHelp)?;
    }
    // Settling would leave a Part with a file `available`; a refusal is for a person.
    let guarded = transition
        .steps
        .iter()
        .any(|step| step.step == GUARD_STEP && step.outcome == StepOutcome::Failed);
    for part_id in refused.iter().map(|(part_id, _)| part_id) {
        want::set_part_state(transaction, part_id, PartState::NeedsHelp)?;
    }
    if guarded {
        for part_id in &job.part_ids {
            want::set_part_state(transaction, part_id, PartState::NeedsHelp)?;
        }
    }
    // A Job finishing after its Want was cancelled can leave a choice no Want owns; it
    // shows nowhere and the next `ask_in` for the Title clears it.
    if let Some(would_take) = &transition.would_take {
        want::set_would_take(transaction, would_take)?;
    }
    for step in &transition.steps {
        record_step(transaction, &job.id, step)?;
    }
    for (_, reason) in &refused {
        let step = NewStepResult::new(
            transition.stage,
            GUARD_STEP,
            StepOutcome::Failed,
            format!("the old file was kept: {reason}"),
        );
        record_step(transaction, &job.id, &step)?;
    }
    // `left_needs_help` reads this Step: every path that ends a Job with a Part in
    // `needs_help` records one, not only the Refusal that writes its own.
    if ended
        && !transition
            .steps
            .iter()
            .any(|step| step.step == NEEDS_HELP_STEP)
        && any_needs_help(
            transaction,
            parts
                .iter()
                .chain(&job.part_ids)
                .chain(&transition.needs_help),
        )?
    {
        let step = NewStepResult::new(transition.stage, NEEDS_HELP_STEP, StepOutcome::Failed, "");
        record_step(transaction, &job.id, &step)?;
    }
    if searched {
        want::set_searched(transaction, &job.part_ids)?;
    }
    let folded = if fruitless {
        fold(transaction, job)?
    } else {
        None
    };
    let mut events = Vec::new();
    for event in &transition.events {
        events.push(event_log::append(transaction, event)?);
    }
    events.extend(want::fulfil(transaction, &job.title_id)?);
    if ended {
        metrics::counter!("bowerbird_jobs_finished_total", "state" => transition.state.as_str())
            .increment(1);
    }
    Ok(Applied {
        events,
        retired,
        upgraded,
        folded,
    })
}

/// Folds the Job, just ended failed with nothing chosen, into the previous Job for any of
/// its Parts when that one ended the same way for the same Parts: this Job takes over its
/// count and first start, and the earlier one goes with its step results. The latest
/// search's step results are the ones kept. Returns the Job that went.
fn fold(connection: &Connection, job: &Job) -> Result<Option<JobId>, StoreError> {
    let mut parts: Vec<&str> = job.part_ids.iter().map(PartId::as_str).collect();
    parts.sort_unstable();
    let previous: Option<(JobId, bool)> = connection
        .query_row(
            "SELECT id, state = ?2 AND release IS NULL AND client_download_id IS NULL
                 AND shadow = ?3 AND want_id IS ?4
                 AND (SELECT group_concat(part_id) FROM (SELECT part_id FROM job_part
                     WHERE job_id = job.id ORDER BY part_id)) = ?5
                 AND NOT EXISTS (SELECT 1 FROM refusal WHERE refusal.job_id = job.id)
             FROM job
             -- Ids sort by creation: they start with milliseconds in an ASCII-ordered base62.
             WHERE id < ?1 AND id IN (SELECT job_id FROM job_part
                 WHERE part_id IN (SELECT value FROM json_each(?6)))
             ORDER BY id DESC LIMIT 1",
            (
                &job.id,
                JobState::Failed.as_str(),
                job.shadow,
                job.want_id.as_ref().map(WantId::as_str),
                parts.join(","),
                serde_json::to_string(&parts)?,
            ),
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((previous, true)) = previous else {
        return Ok(None);
    };
    connection.execute(
        "UPDATE job SET searches = searches + (SELECT searches FROM job WHERE id = ?2),
             started_at = (SELECT started_at FROM job WHERE id = ?2)
         WHERE id = ?1",
        (&job.id, &previous),
    )?;
    connection.execute("DELETE FROM step_result WHERE job_id = ?1", [&previous])?;
    connection.execute("DELETE FROM job_part WHERE job_id = ?1", [&previous])?;
    connection.execute("DELETE FROM job WHERE id = ?1", [&previous])?;
    Ok(Some(previous))
}

fn record_step(
    connection: &Connection,
    job_id: &JobId,
    step: &NewStepResult,
) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO step_result
             (id, job_id, stage, step, outcome, reason, error_kind, release_name, detail)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        (
            StepResultId::generate(),
            job_id,
            step.stage.as_str(),
            &step.step,
            step.outcome.as_str(),
            &step.reason,
            step.error_kind.map(ErrorKind::as_str),
            &step.release_name,
            step.detail
                .as_ref()
                .map(serde_json::to_string)
                .transpose()?,
        ),
    )?;
    Ok(())
}

/// A Download left in the client after its Job placed files from it.
#[derive(Debug, Clone)]
pub(crate) struct Seeding {
    pub job_id: JobId,
    /// The Stage the Job ended in, for the step result of removing it.
    pub stage: Stage,
    pub client_download_id: ClientDownloadId,
    /// Since the Job placed.
    pub seeded: Duration,
}

/// Oldest first.
pub(crate) fn seeding(connection: &Connection) -> Result<Vec<Seeding>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT id, stage, client_download_id,
             max(0, unixepoch('now') - unixepoch(seeding_since))
         FROM job WHERE seeding_since IS NOT NULL AND client_download_id IS NOT NULL
         ORDER BY id",
    )?;
    let rows = statement.query_map([], |row| {
        let client_download_id: String = row.get(2)?;
        Ok(Seeding {
            job_id: row.get(0)?,
            stage: parsed(row, 1)?,
            client_download_id: ClientDownloadId::new(client_download_id),
            seeded: Duration::from_secs(row.get::<_, i64>(3)?.unsigned_abs()),
        })
    })?;
    Ok(rows.collect::<Result<Vec<Seeding>, rusqlite::Error>>()?)
}

/// The Download is no longer Bowerbird's to remove; `step` says why.
pub(crate) fn stop_seeding(
    connection: &mut Connection,
    job_id: &JobId,
    step: Option<&NewStepResult>,
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    transaction.execute(
        "UPDATE job SET seeding_since = NULL WHERE id = ?1",
        [job_id],
    )?;
    if let Some(step) = step {
        record_step(&transaction, job_id, step)?;
    }
    transaction.commit()?;
    Ok(())
}

fn any_needs_help<'a>(
    connection: &Connection,
    part_ids: impl Iterator<Item = &'a PartId>,
) -> Result<bool, StoreError> {
    for part_id in part_ids {
        if want::part(connection, part_id)?.state == PartState::NeedsHelp {
            return Ok(true);
        }
    }
    Ok(false)
}

/// A Part skipped mid-Job stays skipped, and one with a live media file stays available.
pub(crate) fn settle(
    connection: &Connection,
    part_id: &PartId,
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
    job_id: &JobId,
    client_download_id: &ClientDownloadId,
) -> Result<bool, StoreError> {
    let found = connection
        .query_row(
            "SELECT 1 FROM job WHERE id != ?1 AND state = ?2 AND client_download_id = ?3",
            (
                &job_id,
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
        (SELECT json_group_array(part_id) FROM job_part WHERE job_id = job.id), title_id,
        offered, searches, take, choose_at, unixepoch(choose_at)
    FROM job";

pub(crate) fn get(connection: &Connection, id: &JobId) -> Result<JobRow, StoreError> {
    let mut row = connection
        .query_row(&format!("{SELECT} WHERE id = ?1"), [&id], read)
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
    let ids: Vec<&str> = parts.iter().map(|id| id.as_str()).collect();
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
        Ok((row.get::<_, PartId>(0)?, job))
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
    pub title_id: Option<TitleId>,
    pub state: Option<JobState>,
    pub offset: u32,
    pub limit: u32,
}

/// Last changed first, as a list showing when each changed reads in order; and how many
/// match across every page.
pub(crate) fn list(
    connection: &Connection,
    filter: &Filter,
) -> Result<(Vec<Job>, u32), StoreError> {
    let mut sql = String::from(" WHERE 1 = 1");
    let mut params: Vec<rusqlite::types::Value> = Vec::new();
    if let Some(want_id) = &filter.want_id {
        sql.push_str(" AND want_id = ?");
        params.push(want_id.as_str().to_owned().into());
    }
    if let Some(title_id) = &filter.title_id {
        sql.push_str(" AND title_id = ?");
        params.push(title_id.as_str().to_owned().into());
    }
    if let Some(state) = filter.state {
        sql.push_str(" AND state = ?");
        params.push(state.as_str().to_owned().into());
    }
    let total = connection.query_row(
        &format!("SELECT count(*) FROM job{sql}"),
        params_from_iter(&params),
        |row| row.get(0),
    )?;
    params.push(i64::from(filter.limit).into());
    params.push(i64::from(filter.offset).into());
    let mut statement = connection.prepare(&format!(
        "{SELECT}{sql} ORDER BY updated_at DESC, id DESC LIMIT ? OFFSET ?"
    ))?;
    let rows = statement.query_map(params_from_iter(params), |row| Ok(read(row)?.job))?;
    let mut jobs = rows.collect::<Result<Vec<Job>, rusqlite::Error>>()?;
    for job in &mut jobs {
        with_download(connection, job)?;
    }
    Ok((jobs, total))
}

/// A shadowed Job's choice, with what the totals count it by.
#[derive(Debug, Clone)]
pub(crate) struct Shadowed {
    pub would_take: WouldTake,
    pub title_id: TitleId,
    pub want_id: Option<WantId>,
    pub indexer_id: IndexerId,
    pub bytes: Option<u64>,
}

/// Shadowed Jobs of one Level from one Indexer.
#[derive(Debug, Clone)]
pub(crate) struct ShadowedGroup {
    pub level: String,
    pub indexer_id: IndexerId,
    pub jobs: u32,
    pub bytes: u64,
}

/// Jobs that ended shadowed, `since` (store timestamp form) on: a page, newest first, and
/// every group.
pub(crate) fn shadowed(
    connection: &Connection,
    since: Option<&str>,
    offset: u32,
    limit: u32,
) -> Result<(Vec<Shadowed>, Vec<ShadowedGroup>), StoreError> {
    const WHERE: &str =
        "WHERE state = 'shadowed' AND would_take IS NOT NULL AND (?1 IS NULL OR updated_at >= ?1)";
    let mut statement = connection.prepare(&format!(
        "SELECT would_take, title_id, want_id, release FROM job {WHERE}
         ORDER BY id DESC LIMIT ?2 OFFSET ?3"
    ))?;
    let rows = statement.query_map((since, limit, offset), |row| {
        let would_take: String = row.get(0)?;
        let release: String = row.get(3)?;
        let release: Release = serde_json::from_str(&release).map_err(|e| invalid(3, e))?;
        Ok(Shadowed {
            would_take: serde_json::from_str(&would_take).map_err(|e| invalid(0, e))?,
            title_id: row.get(1)?,
            want_id: row.get(2)?,
            indexer_id: release.indexer_id,
            bytes: release.bytes,
        })
    })?;
    let page = rows.collect::<Result<Vec<Shadowed>, rusqlite::Error>>()?;
    let mut statement = connection.prepare(&format!(
        "SELECT json_extract(would_take, '$.level'), json_extract(release, '$.indexer_id'),
             count(*), sum(coalesce(json_extract(release, '$.bytes'), 0))
         FROM job {WHERE} GROUP BY 1, 2"
    ))?;
    // A read-only total: a row with no Level or a negative size counts rather than failing
    // the whole read.
    let rows = statement.query_map([since], |row| {
        let indexer_id: String = row.get(1)?;
        let bytes: i64 = row.get(3)?;
        Ok(ShadowedGroup {
            level: row.get::<_, Option<String>>(0)?.unwrap_or_default(),
            indexer_id: IndexerId::new(indexer_id),
            jobs: row.get(2)?,
            bytes: u64::try_from(bytes).unwrap_or(0),
        })
    })?;
    let totals = rows.collect::<Result<Vec<_>, rusqlite::Error>>()?;
    Ok((page, totals))
}

/// A Refusal recorded by a Job.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct JobRefusal {
    pub release_name: String,
    pub reason: String,
}

/// Oldest first.
pub(crate) fn refusals(connection: &Connection, id: &JobId) -> Result<Vec<JobRefusal>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT release_name, reason FROM step_result
         WHERE job_id = ?1 AND step = ?2 ORDER BY id",
    )?;
    let rows = statement.query_map((id, REFUSE_STEP), |row| {
        Ok(JobRefusal {
            release_name: row.get::<_, Option<String>>(0)?.unwrap_or_default(),
            reason: row.get(1)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<JobRefusal>, rusqlite::Error>>()?)
}

/// Whether the Job left a Part `needs_help`.
pub(crate) fn left_needs_help(connection: &Connection, id: &JobId) -> Result<bool, StoreError> {
    let found = connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM step_result WHERE job_id = ?1 AND step = ?2)",
        (id, NEEDS_HELP_STEP),
        |row| row.get(0),
    )?;
    Ok(found)
}

/// In the order they were recorded.
pub(crate) fn steps(connection: &Connection, id: &JobId) -> Result<Vec<StepResult>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT stage, step, outcome, reason, release_name, detail, happened_at, error_kind
         FROM step_result WHERE job_id = ?1 ORDER BY id",
    )?;
    let rows = statement.query_map([&id], |row| {
        let detail: Option<String> = row.get(5)?;
        let error_kind: Option<String> = row.get(7)?;
        Ok(StepResult {
            stage: parsed(row, 0)?,
            step: row.get(1)?,
            outcome: parsed(row, 2)?,
            reason: row.get(3)?,
            error_kind: error_kind
                .map(|kind| kind.parse::<ErrorKind>())
                .transpose()
                .map_err(|e| invalid(7, e))?,
            release_name: row.get(4)?,
            detail: detail
                .map(|text| serde_json::from_str::<StepDetail>(&text))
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
    let offered: Option<String> = row.get(11)?;
    let offered = offered
        .map(|text| serde_json::from_str::<Vec<Release>>(&text))
        .transpose()
        .map_err(|e| invalid(10, e))?
        .unwrap_or_default();
    Ok(JobRow {
        job: Job {
            id: row.get(0)?,
            title_id: row.get(10)?,
            want_id: row.get(1)?,
            part_ids,
            stage: parsed(row, 2)?,
            state: parsed(row, 3)?,
            shadow: row.get(4)?,
            release_id: release.as_ref().map(|release| release.id.clone()),
            release_name: release.as_ref().map(|release| release.name.clone()),
            client_download_id: client_download_id.map(ClientDownloadId::new),
            download: None,
            searches: row.get(12)?,
            started_at: row.get(7)?,
            updated_at: row.get(8)?,
            choose_at: row.get(14)?,
        },
        release,
        offered,
        take: row.get(13)?,
        choose_at: row.get(15)?,
    })
}

pub(crate) fn parsed<T>(row: &Row<'_>, index: usize) -> rusqlite::Result<T>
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

/// Kept per Part at most: the best by Level, on target, then distance. A choice needs few,
/// and a Feed that floods one title must not grow the store.
const COLLECTED_PER_PART: u32 = 100;

/// Keeps `collect`'s Releases for each of `parts` and moves the Job's choice to
/// `choose_at`, or leaves it where it was if that is earlier. [`CollectMode::Replace`] replaces both.
pub(crate) fn collect(
    connection: &Connection,
    job_id: &JobId,
    parts: &[PartId],
    collect: &Collect,
) -> Result<(), StoreError> {
    let replace = collect.mode == CollectMode::Replace;
    if replace {
        forget_collected(connection, parts)?;
    }
    connection.execute(
        "UPDATE job SET choose_at = CASE
             WHEN ?3 OR choose_at IS NULL OR unixepoch(choose_at) > ?2
             THEN strftime('%Y-%m-%dT%H:%M:%SZ', ?2, 'unixepoch') ELSE choose_at END
         WHERE id = ?1",
        (job_id, collect.choose_at, replace),
    )?;
    let mut insert = connection.prepare(
        "INSERT INTO collected_release (part_id, release_id, release, indexer_id, published_at,
             level, on_target, distance, bytes_per_hour, quality)
         VALUES (?1, ?2, ?3, ?4, strftime('%Y-%m-%dT%H:%M:%SZ', ?5, 'unixepoch'), ?6, ?7, ?8,
             ?9, ?10)
         ON CONFLICT DO NOTHING",
    )?;
    for part_id in parts {
        for collected in &collect.releases {
            let release = &collected.release;
            insert.execute(rusqlite::params![
                part_id,
                release.id.as_str(),
                serde_json::to_string(release)?,
                release.indexer_id.as_str(),
                collected.published_at,
                i64::try_from(collected.level).unwrap_or(i64::MAX),
                collected.on_target,
                collected
                    .distance
                    .map(|distance| i64::try_from(distance).unwrap_or(i64::MAX)),
                collected
                    .bytes_per_hour
                    .map(|bytes| i64::try_from(bytes).unwrap_or(i64::MAX)),
                serde_json::to_string(&collected.quality)?,
            ])?;
        }
        connection.execute(
            "DELETE FROM collected_release WHERE part_id = ?1 AND release_id NOT IN (
                 SELECT release_id FROM collected_release WHERE part_id = ?1
                 ORDER BY level, on_target DESC, distance IS NULL, distance, published_at
                 LIMIT ?2)",
            (part_id, COLLECTED_PER_PART),
        )?;
    }
    Ok(())
}

/// What the Parts collected, each Release once, best first.
pub(crate) fn collected(
    connection: &Connection,
    parts: &[PartId],
) -> Result<Vec<Collected>, StoreError> {
    let ids: Vec<&str> = parts.iter().map(PartId::as_str).collect();
    let mut statement = connection.prepare(
        "SELECT release, unixepoch(min(published_at)), min(level), max(on_target), min(distance),
             max(bytes_per_hour), max(quality)
         FROM collected_release WHERE part_id IN (SELECT value FROM json_each(?1))
         GROUP BY release_id
         ORDER BY min(level), max(on_target) DESC, min(distance) IS NULL, min(distance), release_id",
    )?;
    let rows = statement.query_map([serde_json::to_string(&ids)?], |row| {
        let release: String = row.get(0)?;
        let distance: Option<i64> = row.get(4)?;
        let bytes_per_hour: Option<i64> = row.get(5)?;
        let quality: Option<String> = row.get(6)?;
        Ok(Collected {
            release: serde_json::from_str(&release).map_err(|e| invalid(0, e))?,
            published_at: row.get(1)?,
            level: usize::try_from(row.get::<_, i64>(2)?).unwrap_or(usize::MAX),
            on_target: row.get(3)?,
            distance: distance.and_then(|distance| u64::try_from(distance).ok()),
            bytes_per_hour: bytes_per_hour.and_then(|bytes| u64::try_from(bytes).ok()),
            quality: quality
                .map(|quality| serde_json::from_str(&quality).map_err(|e| invalid(6, e)))
                .transpose()?
                .unwrap_or_default(),
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub(crate) fn forget_collected(
    connection: &Connection,
    parts: &[PartId],
) -> Result<(), StoreError> {
    let ids: Vec<&str> = parts.iter().map(PartId::as_str).collect();
    connection.execute(
        "DELETE FROM collected_release WHERE part_id IN (SELECT value FROM json_each(?1))",
        [serde_json::to_string(&ids)?],
    )?;
    Ok(())
}

/// Forgets what no collecting Job holds any more, as when a Job ended outside `apply`.
pub(crate) fn forget_stale_collected(connection: &Connection) -> Result<usize, StoreError> {
    Ok(connection.execute(
        "DELETE FROM collected_release WHERE part_id NOT IN (
             SELECT job_part.part_id FROM job_part JOIN job ON job.id = job_part.job_id
             WHERE job.state = ?1 AND job.choose_at IS NOT NULL AND job.stage IN (?2, ?3))",
        (
            JobState::Running.as_str(),
            Stage::Search.as_str(),
            Stage::Decide.as_str(),
        ),
    )?)
}

/// Running Jobs that are collecting.
pub(crate) fn collecting(connection: &Connection) -> Result<Vec<JobRow>, StoreError> {
    let mut statement = connection.prepare(&format!(
        "{SELECT} WHERE state = ?1 AND choose_at IS NOT NULL AND stage IN (?2, ?3) ORDER BY id"
    ))?;
    let rows = statement.query_map(
        (
            JobState::Running.as_str(),
            Stage::Search.as_str(),
            Stage::Decide.as_str(),
        ),
        read,
    )?;
    Ok(rows.collect::<Result<Vec<JobRow>, rusqlite::Error>>()?)
}
