//! Jobs and their step results, stored as records (`JobRecord`, `StepRecord`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

pub(crate) use bowerbird_core::RuledOut;
use bowerbird_core::id::{
    IndexerId, JobId, MediaFileId, PartId, ProfileId, ReleaseId, StepResultId, TitleId, WantId,
};
use bowerbird_core::plugin::{ClientDownloadId, DownloadClientKind, DownloadProgress, Verdict};
use bowerbird_core::store::{StoreError, Tables, event_log, record};
use bowerbird_core::{
    Comparison, ErrorKind, Event, Facts, Kind, Languages, LoggedEvent, Missed, OperationError,
    PartState, Quality, Release, ReplacedFile, Score, SearchFailure, Title, TitleFlag, Word, date,
    text_enum,
};
use bowerbird_core::{DecidedBy, FileComparison, Library};
use bowerbird_library::LibraryConfig;
use bowerbird_library::NewMediaFile;
use bowerbird_library::guard::{self, Clearance, Cleared, Guard, JudgedFiles};
use bowerbird_library::media_file::{self, MediaFile};
use bowerbird_library::{file_warnings, in_flight};
use bowerbird_profiles::{CompiledProfile, Fit, Rank, RuleDecision, TrackerOrder};
use bowerbird_wants::want;
use bowerbird_wants::warning::{self, NewWarning};
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::automated::Reached;
use crate::cross_seed::{self, CrossSeed, CrossSeedCandidate};
use crate::decide::{self, Holder};
use crate::pacing::{Asks, PastJob};
use crate::partial::SeedFolder;
use crate::refusal::{self, NewRefusal};
use crate::same_file::{self, PlacedFrom};
use crate::task::Owed;

pub const TABLES: Tables = Tables {
    area: "engine",
    sql: include_str!("../tables.sql"),
    at_open: Some(at_open),
};

/// An older build stored the state `cancelled`. Why: [store.md](../../../docs/architecture/store.md).
fn at_open(connection: &Connection) -> Result<(), StoreError> {
    let jobs = connection.execute(
        "UPDATE job SET body = json_set(body, '$.state', 'canceled')
         WHERE json_extract(body, '$.state') = 'cancelled'",
        [],
    )?;
    if jobs > 0 {
        tracing::info!(
            jobs,
            "Jobs of an older build rewritten: cancelled as canceled"
        );
    }
    Ok(())
}

text_enum! {
    pub enum Stage ("stage") {
        Search = "search",
        Decide = "decide",
        Fetch = "fetch",
        Process = "process",
        Place = "place",
        /// A Move to Job stored by an older build, when a move was a Job; no code makes one now.
        Move = "move",
    }
}

text_enum! {
    pub enum JobState ("job state") {
        /// Not done; the worker picks it up, also after a restart.
        Running = "running",
        /// Every Part it holds that is still wanted is in the Library.
        Succeeded = "succeeded",
        /// Ended without some of its Parts; the last step result says why.
        Failed = "failed",
        /// Its Parts are no longer wanted, or another Job took them.
        Canceled = "canceled",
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
    /// The want it was started for; none for an upgrade of a title with no want. The want
    /// may be gone since.
    pub want_id: Option<WantId>,
    /// The parts it searches for until `decide`, then the parts its release holds.
    pub part_ids: Vec<PartId>,
    /// The stage it is in, or ended in.
    pub stage: Stage,
    pub state: JobState,
    /// The chosen release's id and name.
    pub release_id: Option<ReleaseId>,
    pub release_name: Option<String>,
    pub client_download_id: Option<ClientDownloadId>,
    /// The download's latest progress while the job is running and the client has it.
    pub download: Option<DownloadProgress>,
    /// Searches it stands for. A search that fails with nothing chosen for the same parts
    /// as this job did folds into it, so a part nothing finds keeps one job, not one a day.
    pub searches: u32,
    /// RFC 3339, UTC. A folded job's first search, and its last.
    pub started_at: String,
    pub updated_at: String,
    /// RFC 3339, UTC: when it chooses among the releases it collects, set once something
    /// better than what is held appeared. A running job in `search` or `decide` with this set
    /// is choosing.
    pub choose_at: Option<String>,
    /// RFC 3339, UTC: when its shadow choice was recorded, not fetched. A running job at
    /// Fetch with this set waits.
    pub shadowed_at: Option<String>,
    /// A person picked its release (Choose): nothing replaces it, and a refusal ends the job.
    pub picked: bool,
    /// Why it waits at `fetch`: its media path has no room for the release.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_room: Option<String>,
}

impl Job {
    pub fn choosing(&self) -> bool {
        self.state == JobState::Running
            && matches!(self.stage, Stage::Search | Stage::Decide)
            && self.choose_at.is_some()
    }

    /// Whether it holds one of the Parts `only`; any Job does with none.
    pub(crate) fn holds_any(&self, only: Option<&HashSet<PartId>>) -> bool {
        only.is_none_or(|only| self.part_ids.iter().any(|part| only.contains(part)))
    }
}

/// A Job as stored. [`Job`] adds its Parts (`job_part`) and Download, and names the
/// Release it holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct JobRecord {
    pub id: JobId,
    pub title_id: TitleId,
    pub want_id: Option<WantId>,
    pub stage: Stage,
    pub state: JobState,
    /// The chosen Release. Its link holds Secret markers, never a key.
    pub release: Option<Release>,
    /// Releases a Feed or another Job found: Search judges these instead of asking the
    /// Indexers. Emptied once a Release is chosen, so a Refusal searches for real, and moved
    /// to `from_feed` when a person asks for a search.
    pub offered: Vec<Release>,
    /// The Job whose search found `offered`; none when a Feed did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub found_by: Option<JobId>,
    /// No person, agent or new Want asked for it: it asks no Tracker whose Feed is off. Absent
    /// in a record from before, which asks every one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub followed_only: bool,
    /// Releases a Feed brought while it was [`JobRow::unsearched`], or [`ask`] moved from
    /// `offered`: judged with what it finds, then forgotten.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub from_feed: Vec<Release>,
    /// A person picked its Release (Choose, [`start_picked`]): nothing replaces it, and a
    /// refusal ends the Job, its Parts searched again at once.
    #[serde(default)]
    pub picked: bool,
    pub client_download_id: Option<ClientDownloadId>,
    /// The client `client_download_id` is in. A record from before had only qBittorrent.
    #[serde(default)]
    pub client: DownloadClientKind,
    /// And that client's address. None in a record from before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_address: Option<String>,
    /// RFC 3339, UTC: when Fetch added `client_download_id`. None in a record from before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grabbed_at: Option<String>,
    /// RFC 3339, UTC. Set when the Job ends with files placed from a Download left in the
    /// client; cleared once Bowerbird removes it or the client no longer has it.
    pub seeding_since: Option<String>,
    /// Files were placed from `client_download_id`. Unlike `seeding_since` it outlives the
    /// Download, so another Title's Job never places the same torrent.
    #[serde(default)]
    pub placed: bool,
    pub searches: u32,
    pub started_at: String,
    pub updated_at: String,
    pub choose_at: Option<String>,
    /// The media files its placements replaced: what an upgrade took the place of.
    pub replaced: Vec<MediaFileId>,
    /// `replaced` as each file was before: a placement under the old file's name rewrites
    /// its row. Empty in a record from before, whose History reads `replaced`'s rows.
    #[serde(default)]
    pub replaced_files: Vec<ReplacedFile>,
    /// Downloads it let go of complete but unplaced, each left in the client until its
    /// Tracker's rule removes it. Empty in a record from before: those were
    /// removed at once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seeding_out: Vec<SeedingOut>,
    /// Releases of its own on other Trackers, to seed there too from the same files
    /// ([`crate::cross_seed`]). None before it chose, and in a record from before, whose Download
    /// is never cross-seeded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cross_seeds: Option<Vec<CrossSeedCandidate>>,
    /// The own folder of each Partial cross-seed, from before it is made until it is deleted
    /// ([`crate::partial`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seed_folders: Vec<SeedFolder>,
    /// While it downloads or places: other Releases its Profile accepted for its Parts, from
    /// its own Decide and the Feeds since. A ruled-out Download looks here before it searches.
    /// Kept past a placing end until judged against what it placed.
    #[serde(default)]
    pub alternatives: Vec<Release>,
    /// Those of `alternatives` offered since it chose and not yet judged against its Release.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub newly_offered: Vec<ReleaseId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadowed_at: Option<String>,
    /// Its Parts' live files at Decide: a file not among them appeared since. An older
    /// build wrote none at Decide, and none for a Shadow choice over no file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadowed_over: Option<Vec<MediaFileId>>,
    /// A person asked to cancel its Download; the worker does it at its next round.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancel: Option<DownloadCancel>,
    /// The Download another Title's Job runs with, which this one waits on at Fetch: kept
    /// so a restart asks no Tracker for the link again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub put_off: Option<ClientDownloadId>,
    /// The failed tries of its Release's link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_tries: Option<LinkTries>,
    /// The Job waits at Fetch for room on its Media path, for this reason, until
    /// `Engine::follow_room` finds the room.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_room: Option<String>,
    /// The Download whose file list Fetch read from its torrent file: its completion does
    /// not read it again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listed: Option<ClientDownloadId>,
    /// The name inside the torrent file Fetch read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub torrent_name: Option<String>,
    /// Set by a Profile change that asks for another Release than its running Download's;
    /// cleared when that one fits, nothing else does, or the Release changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_check: Option<ProfileCheck>,
}

/// A Profile changed under a running Download. Without one it runs to its end: only a change
/// that asked judges it, never a start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ProfileCheck {
    /// To be judged under its Title's Profile, and searched for at once when that rules it out.
    /// `out`: an older build searched for that one every day.
    #[serde(alias = "out")]
    Asked,
}

/// A cancel a person asked for, of the one Download it names: a Job that has since moved
/// to another Download ignores it. With none named, its Release was not in the client yet
/// ([`apply`] names the Download once it is).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct DownloadCancel {
    pub client_download_id: Option<ClientDownloadId>,
    /// Who asked.
    pub by: String,
    /// The pick that takes the Download's place ([`ask_pick_over`]): the Job goes on with it
    /// rather than search.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pick: Option<PickOver>,
}

/// A picked Release and the Parts it brings, replacing a running Download.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct PickOver {
    pub release: Release,
    pub parts: Vec<PartId>,
}

/// A running Job's Download that a pick may replace, in the client or still to be added.
#[derive(Debug, Clone)]
pub(crate) struct RunningDownload {
    pub job_id: JobId,
    pub release_name: String,
    pub client_download_id: Option<ClientDownloadId>,
    pub part_ids: Vec<PartId>,
}

impl RunningDownload {
    /// Whether a pick for `parts` leaves it none.
    pub(crate) fn stops_for(&self, parts: &[PartId]) -> bool {
        self.part_ids.iter().all(|part| parts.contains(part))
    }
}

/// The Title's Jobs downloading at Fetch, or about to; a Shadow choice does neither.
pub(crate) fn downloading(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<Vec<RunningDownload>, StoreError> {
    Ok(running(connection)?
        .into_iter()
        .filter(|row| {
            let job = &row.job;
            job.title_id == *title_id && job.stage == Stage::Fetch && job.shadowed_at.is_none()
        })
        .filter_map(|row| {
            Some(RunningDownload {
                release_name: row.release?.name,
                client_download_id: row.job.client_download_id,
                job_id: row.job.id,
                part_ids: row.job.part_ids,
            })
        })
        .collect())
}

/// The Parts of the Title's waiting Shadow choices, which a pick takes from them
/// (BEHAVIORS.md 5.10).
pub(crate) fn shadow_parts(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<Vec<PartId>, StoreError> {
    Ok(shadow_choices(connection)?
        .into_iter()
        .filter(|(_, of, _)| of == title_id)
        .flat_map(|(_, _, part_ids)| part_ids)
        .collect())
}

/// Each waiting Shadow choice's Job, Title and Parts.
pub(crate) fn shadow_choices(
    connection: &Connection,
) -> Result<Vec<(JobId, TitleId, Vec<PartId>)>, StoreError> {
    Ok(running(connection)?
        .into_iter()
        .filter(|row| row.job.stage == Stage::Fetch && row.job.shadowed_at.is_some())
        .map(|row| (row.job.id, row.job.title_id, row.job.part_ids))
        .collect())
}

/// Takes every Part holding a whole file from the waiting Shadow choices, of `titles` or of all;
/// a choice left with none ends `canceled`. The Jobs changed.
pub(crate) fn drop_shadow_upgrades(
    transaction: &Connection,
    titles: Option<&BTreeSet<TitleId>>,
    now: i64,
) -> Result<Vec<JobId>, StoreError> {
    let mut changed = Vec::new();
    for (job_id, title_id, part_ids) in shadow_choices(transaction)? {
        if titles.is_some_and(|titles| !titles.contains(&title_id)) {
            continue;
        }
        let mut held = Vec::new();
        for part_id in &part_ids {
            if media_file::holds_whole(transaction, part_id)? {
                held.push(part_id);
            }
        }
        if held.is_empty() {
            continue;
        }
        let step = NewStepResult::new(Stage::Fetch, SHADOW_STEP, StepOutcome::Ok, SHADOW_DROPPED);
        record_step(transaction, &job_id, &step)?;
        if held.len() < part_ids.len() {
            for part_id in held {
                transaction.execute(
                    "DELETE FROM job_part WHERE job_id = ?1 AND part_id = ?2",
                    (&job_id, part_id),
                )?;
            }
        } else {
            // Its Parts' rows stay as its history, as in [`take_from`].
            cancel(transaction, read(transaction, &job_id)?, now)?;
        }
        changed.push(job_id);
    }
    Ok(changed)
}

/// Asks the worker to let go of `downloading` and go on with `pick` in its place
/// (BEHAVIORS.md 1.24). The Job is the person's pick from here. Refused when the Job has since
/// moved to another Download or ended.
pub(crate) fn ask_pick_over(
    connection: &Connection,
    downloading: &RunningDownload,
    pick: PickOver,
    steps: &[NewStepResult],
    by: String,
) -> Result<Job, StoreError> {
    let mut record = still_downloading(connection, downloading)?;
    let fileless = fileless(connection, &pick.parts)?;
    record.cancel = Some(DownloadCancel {
        client_download_id: record.client_download_id.clone(),
        by,
        pick: Some(pick),
    });
    record.picked = true;
    write(connection, &record)?;
    for step in steps {
        record_step(connection, &record.id, step)?;
    }
    want::set_picked(connection, &fileless, true)?;
    Ok(get(connection, &record.id)?.job)
}

/// Takes `parts` from `downloading`, which goes on for the rest, for a pick of `release`.
pub(crate) fn give_to_pick(
    connection: &Connection,
    downloading: &RunningDownload,
    parts: &[PartId],
    release: &Release,
) -> Result<(), StoreError> {
    let record = still_downloading(connection, downloading)?;
    for part_id in parts {
        let label = decide::label(&want::part(connection, part_id)?);
        let mut step = NewStepResult::new(
            Stage::Fetch,
            STEP_ASIDE_STEP,
            StepOutcome::Ok,
            format!("a pick takes {label}"),
        );
        step.release_name = Some(release.name.clone());
        record_step(connection, &record.id, &step)?;
        connection.execute(
            "DELETE FROM job_part WHERE job_id = ?1 AND part_id = ?2",
            (&record.id, part_id),
        )?;
    }
    want::clear_flag(connection, &record.title_id, TitleFlag::SearchAgain, parts)?;
    Ok(())
}

/// The Job's record while it still runs `downloading`'s Download at Fetch.
fn still_downloading(
    connection: &Connection,
    downloading: &RunningDownload,
) -> Result<JobRecord, StoreError> {
    let record = read(connection, &downloading.job_id)?;
    let same = record.state == JobState::Running
        && record.stage == Stage::Fetch
        && (record.release.as_ref())
            .is_some_and(|release| release.name == downloading.release_name)
        // It may have reached the client since.
        && (downloading.client_download_id.is_none()
            || record.client_download_id == downloading.client_download_id);
    if !same {
        return Err(StoreError::Conflict(format!(
            "{} is no longer downloading: list the releases again",
            downloading.release_name
        )));
    }
    Ok(record)
}

/// A Download its Job let go of with nothing placed from it, complete or perhaps complete: it
/// stays in the client until its Tracker's rule removes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SeedingOut {
    pub client_download_id: ClientDownloadId,
    /// Its Release's: whose rule it follows, and the upload figures by Indexer.
    pub indexer_id: IndexerId,
    /// Its Release's, which names it on Downloads; absent on one stored by an older build.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_name: Option<String>,
    /// Unix seconds: when its Job let go of it.
    #[serde(with = "date::stored")]
    pub since: i64,
    /// The client did not answer its removal: removed once it answers, whatever the rule.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub removal_unanswered: bool,
    /// Its files were not placed for a cause outside the Release: see [`Seeding::placeable`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unplaced: bool,
    /// A file of it did not fit: it is placed again once the Media path has more free than this,
    /// the file's size or what was free then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_room: Option<u64>,
    /// It is a cross-seed: added over the files of the Job's own Download, or over hard links to them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cross_seed: Option<CrossSeed>,
    /// A Partial cross-seed: the most bytes it may still download once its files are checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_fetch: Option<u64>,
}

impl SeedingOut {
    /// Whether it is still in the client as the Job's `release`. An entry of a Release the Job
    /// went on from keeps too little to tell it by.
    fn is_of(&self, release: &Release) -> bool {
        !self.removal_unanswered
            && self.indexer_id == release.indexer_id
            && self.release_name.as_ref() == Some(&release.name)
    }
}

impl JobRecord {
    fn is_shadow_choice(&self) -> bool {
        self.stage == Stage::Fetch && self.shadowed_at.is_some()
    }

    fn into_row(self, part_ids: Vec<PartId>) -> JobRow {
        JobRow {
            job: Job {
                id: self.id,
                title_id: self.title_id,
                want_id: self.want_id,
                part_ids,
                stage: self.stage,
                state: self.state,
                release_id: self.release.as_ref().map(|release| release.id.clone()),
                release_name: self.release.as_ref().map(|release| release.name.clone()),
                client_download_id: self.client_download_id,
                download: None,
                searches: self.searches,
                started_at: self.started_at,
                updated_at: self.updated_at,
                choose_at: self.choose_at,
                shadowed_at: self.shadowed_at,
                picked: self.picked,
                no_room: self.no_room,
            },
            release: self.release,
            client: self.client,
            client_address: self.client_address,
            offered: self.offered,
            found_by: self.found_by,
            followed_only: self.followed_only,
            from_feed: self.from_feed,
            replaced: self.replaced,
            replaced_files: self.replaced_files,
            alternatives: self.alternatives,
            newly_offered: self.newly_offered,
            shadowed_over: self.shadowed_over.unwrap_or_default(),
            cancel: self.cancel,
            put_off: self.put_off,
            link_tries: self.link_tries,
            listed: self.listed,
            profile_check: self.profile_check,
        }
    }
}

/// The recorded outcome and reason of one step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StepResult {
    pub stage: Stage,
    /// Which plugin ran, e.g. `indexer alpha`, `rule chain`, `placer`.
    pub step: String,
    pub outcome: StepOutcome,
    /// For a person: never prefixed with an error kind, which is `error_kind`.
    pub reason: String,
    /// The kind of the error a plugin answered, when the step failed on one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_kind: Option<ErrorKind>,
    /// The release the step was about, when it was about one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<StepDetail>,
    /// RFC 3339, UTC.
    pub happened_at: String,
}

/// A step result as stored: [`StepResult`] with its ids.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct StepRecord {
    pub id: StepResultId,
    pub job_id: JobId,
    #[serde(flatten)]
    pub step: StepResult,
}

/// The facts of a `search` or `decide` step, so a reader can group releases and say why one
/// was chosen without parsing `reason`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "name", rename_all = "snake_case")]
pub enum StepDetail {
    /// What one indexer's search returned, or what feeds offered.
    Searched {
        indexer_ids: Vec<IndexerId>,
        releases: usize,
        feed: bool,
        /// The search terms the search sent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        terms: Option<String>,
        /// Why the search failed; absent on a step stored by an older build.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        failed: Option<SearchFailure>,
    },
    /// One release `decide` judged.
    Judged {
        indexer_id: IndexerId,
        /// The level it meets, 1 being best; absent when it meets none.
        level: Option<usize>,
        /// `Level 1, 2160p`.
        level_name: Option<String>,
        #[serde(default)]
        on_target: bool,
        /// A rate, `17.5GB/h`, to the places its level's ends have; absent when the size is
        /// unknown.
        #[serde(default)]
        per_hour: Option<String>,
        /// `per_hour` is over a running time assumed, the metadata source giving none; false
        /// without a `per_hour`.
        #[serde(default)]
        running_assumed: bool,
        /// How many parts `size` is each one's of, so the two multiplied are the whole release:
        /// more than one is a season pack or multi-episode file. On a step an older build stored,
        /// those the job wanted of it.
        parts: usize,
        /// 2 and up for a PROPER or REPACK.
        revision: u8,
        /// Absent when the indexer did not say.
        seeders: Option<u32>,
        /// Bytes per part; absent when the indexer did not say.
        size: Option<u64>,
        /// Absent when accepted.
        ruled_out: Option<RuledOut>,
        /// Every rule's decision, rejects included.
        rules: Vec<RuleDecision>,
        /// Against each held file it would replace, parts that share a verdict as one.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        compared: Vec<Comparison>,
        /// Its facts, held against a file or not; absent when it meets no level, and on a step
        /// an older build stored.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        facts: Option<Facts>,
        /// Why it meets no level, in the few words of the release list: `Too big for its
        /// level`; absent when it meets one, and on a step an older build stored.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unmet: Option<String>,
        /// The tracker category it was listed under, as the tracker names it; absent when it
        /// gave none, and on a step stored before categories were kept.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        category: Option<String>,
        /// Why it was ruled out, in words: `with no seeders and in other languages`; absent when
        /// accepted.
        // Rewritten on every read, so older steps get it.
        #[serde(default, skip_deserializing)]
        ruled_out_words: Option<String>,
    },
    /// The release `decide` chose, and what set it above the next best.
    Chosen {
        /// Every release judged, each indexer's sighting counted.
        found: usize,
        /// Distinct names among `found`: a release two indexers offered counts once.
        #[serde(default)]
        distinct: usize,
        /// Distinct names among the accepted, the chosen included.
        acceptable: usize,
        /// 1 is best.
        level: usize,
        level_name: String,
        /// Levels in the profile.
        levels: usize,
        on_target: bool,
        /// Its level takes the largest in range (`Level::takes_largest`: no target): say so, not closeness to a target.
        #[serde(default)]
        largest: bool,
        // A retired one is a word an older build ranked by.
        decided_by: Word<DecidedBy>,
        /// Absent on a step stored by an older build.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        score: Option<Score>,
        /// The next best's; absent when it was the only one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        next_score: Option<Score>,
    },
    /// Something better than what is held appeared: the job collects what else appears
    /// and chooses at `choose_at`.
    // Stored in `step_result` under its old name, which stays.
    #[serde(rename = "collecting")]
    Choosing {
        /// RFC 3339, UTC.
        choose_at: String,
        /// Distinct releases that meet a level and are better, collected so far.
        releases: usize,
        /// The best of them so far, and the level it meets.
        best: String,
        level_name: String,
    },
    /// Decide took nothing: why, by cause, and the best that missed.
    Missed { missed: Missed },
    /// Written by an older build, when a part gave up after too many refusals in a row: the
    /// releases, newest first.
    NeedsHelp { release_names: Vec<String> },
    /// On the refuse step of a person's cancel: the caller who canceled.
    Canceled { by: String },
    /// On the refuse step of a video refused after download for a cause one of its facts
    /// decides: it against the held file.
    FileCompared { compared: FileComparison },
    /// On a `step aside` step: the job that took the part, and the caller who picked its
    /// release when a person did.
    TakenOver {
        job_id: JobId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        by: Option<String>,
    },
    /// On a `placer` or `processor` step the disk failed: the system's own words, behind the reason.
    NotPlaced { error: String },
    /// On a [`CROSS_SEED_STEP`]: the other tracker.
    CrossSeeded { indexer_id: IndexerId },
    /// On a [`QUOTA_STEP`]: when the first of its trackers' spent quotas resets, RFC 3339, UTC.
    QuotaSpent { resets_at: String },
    /// On a [`RATE_LIMIT_STEP`]: when the first of its trackers takes a search again, RFC 3339, UTC.
    RateLimited { until: String },
}

impl StepDetail {
    /// Writes its served words from its facts; they are never read back.
    pub(crate) fn write_words(&mut self) {
        match self {
            Self::Missed { missed } => missed.write_words(),
            Self::Judged {
                ruled_out: Some(ruled_out),
                rules,
                ruled_out_words,
                ..
            } => {
                let why: Vec<&str> = match ruled_out {
                    RuledOut::Rules => (rules.iter())
                        .filter(|rule| rule.decision.verdict == Verdict::Reject)
                        .map(|rule| ruled_out.words(Some(&rule.rule)))
                        .collect(),
                    _ => Vec::new(),
                };
                *ruled_out_words = Some(match why.split_last() {
                    None => ruled_out.words(None).to_owned(),
                    Some((last, [])) => (*last).to_owned(),
                    Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
                });
            }
            _ => {}
        }
    }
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
    /// As [`SeedingOut::no_room`]. Not stored with the step.
    pub no_room: Option<u64>,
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
            no_room: None,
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
    /// The client its Download is in, and that one's address.
    pub client: DownloadClientKind,
    pub client_address: Option<String>,
    /// What a Feed or `found_by` offered it; Search asks the Indexers when empty.
    pub offered: Vec<Release>,
    pub found_by: Option<JobId>,
    pub followed_only: bool,
    pub from_feed: Vec<Release>,
    /// The media files its placements replaced.
    pub replaced: Vec<MediaFileId>,
    pub replaced_files: Vec<ReplacedFile>,
    pub alternatives: Vec<Release>,
    pub newly_offered: Vec<ReleaseId>,
    pub shadowed_over: Vec<MediaFileId>,
    pub cancel: Option<DownloadCancel>,
    pub put_off: Option<ClientDownloadId>,
    pub link_tries: Option<LinkTries>,
    pub listed: Option<ClientDownloadId>,
    pub profile_check: Option<ProfileCheck>,
}

/// How often a Release's link failed while its Tracker had no failure itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinkTries {
    /// Another Release starts from none.
    pub release_id: ReleaseId,
    pub failed: u32,
    /// Unix seconds: not asked for again before.
    #[serde(with = "date::stored")]
    pub next_at: i64,
}

impl JobRow {
    /// The failed tries of `release`'s link.
    pub(crate) fn link_tries_of(&self, release: &Release) -> Option<&LinkTries> {
        (self.link_tries.as_ref()).filter(|tries| tries.release_id == release.id)
    }

    /// Whether its Download is in the client `kind` at `address`. A record from before the
    /// address was kept is at the one asked for.
    pub(crate) fn is_in(&self, kind: DownloadClientKind, address: &str) -> bool {
        self.client == kind && (self.client_address.as_deref()).is_none_or(|own| own == address)
    }
}

/// A Release a choosing Job keeps for one of its Parts until it chooses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Collected {
    pub release: Release,
    /// Unix seconds: the Release's publish time, else when it was first seen.
    #[serde(with = "date::stored")]
    pub published_at: i64,
    /// The Level it meets, 0 best.
    pub level: usize,
    pub on_target: bool,
    pub bytes_per_hour: Option<u64>,
    /// `Fit::hdr_preferred`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hdr_preferred: bool,
    /// Size per Part.
    pub quality: Quality,
}

/// What ranks collected Releases besides the Releases themselves. Engine-internal, not a
/// domain term.
#[derive(Debug, Clone)]
pub(crate) struct Ranking {
    /// Scores each Release.
    pub profile: CompiledProfile,
    /// Which parser reads the name.
    pub kind: Kind,
    pub languages: Languages,
    pub order: TrackerOrder,
}

impl Ranking {
    pub(crate) fn rank(&self, kept: &Collected) -> Rank {
        let release = &kept.release;
        let fit = Fit {
            level: kept.level,
            on_target: kept.on_target,
            bytes_per_hour: kept.bytes_per_hour,
            hdr_preferred: kept.hdr_preferred,
        };
        Rank::collected(
            &self.profile,
            self.kind,
            &self.languages,
            &release.name,
            release.category_language,
            release.added_dub,
            fit,
            release.seeders,
            &release.indexer_id,
            &self.order,
            release.id.clone(),
        )
    }
}

/// A [`Collected`] as stored, one per Part.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct CollectedRecord {
    pub part_id: PartId,
    #[serde(flatten)]
    pub collected: Collected,
}

/// Start or go on collecting: keep these and choose at `choose_at`, Unix seconds.
#[derive(Debug)]
pub(crate) struct Collect {
    pub choose_at: i64,
    pub releases: Vec<Collected>,
    /// Orders a Part's Releases when more than `COLLECTED_PER_PART` are kept.
    pub ranking: Ranking,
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
    /// The client a new `client_download_id` is in.
    pub client: DownloadClientKind,
    pub client_address: Option<String>,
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
    /// The Media path's folder `media_files` were placed in. One saved since holds none of
    /// them, so nothing there is deleted for them.
    pub placed_in: Option<PathBuf>,
    /// The Parts with a new file the disk did not confirm, each with why: their old files stay.
    pub unconfirmed: BTreeMap<PartId, String>,
    /// The held files `media_files` were judged against: no other is deleted for them.
    pub judged: JudgedFiles,
    /// Recorded with the rest; also forgets the Job's Download, so the next Fetch adds
    /// another.
    pub refused: Option<NewRefusal>,
    /// Forgets the Job's Download as `refused` does, with no Refusal: a better Release
    /// takes its place, or it is in another client than the one chosen.
    pub let_go: bool,
    /// The Job collects rather than chooses. Any other transition forgets what its Parts
    /// collected: the choice is made, or the Job ends.
    pub collect: Option<Collect>,
    /// A Download let go of unplaced that seeds out, from `now`.
    pub seed_out: Option<NewSeedingOut>,
    pub alternatives: Alternatives,
    /// Jobs to start, after the rest is written, for Parts this one let go.
    pub starts: Option<Starts>,
    /// Raised with the rest: a `file_incomplete` for the refused Release.
    pub warning: Option<NewWarning>,
    /// Its Release is a Shadow choice: sets `shadowed_at`. A Job leaving Fetch forgets it.
    pub shadowed: bool,
    /// The Job waits at Fetch on this Download; `None` ends a wait.
    pub put_off: Option<ClientDownloadId>,
    /// Its Release's link failed again; `None` keeps what is counted.
    pub link_tries: Option<LinkTries>,
    /// The Job waits at Fetch for room, for this reason; `None` ends a wait.
    pub no_room: Option<String>,
    /// Fetch read `client_download_id`'s file list from its torrent file.
    pub listed: bool,
    /// The name inside that torrent file.
    pub torrent_name: Option<String>,
    /// The Job waits at Search for its Title's seasons not yet searched, then judges these
    /// Releases it found instead of searching again.
    pub waits_with: Option<Vec<Release>>,
    /// The search its Trackers' limits held back, queued as a Task in the same write.
    pub owed: Option<Owed>,
}

/// [`SeedingOut`] before it is dated.
#[derive(Debug, Clone)]
pub(crate) struct NewSeedingOut {
    pub client_download_id: ClientDownloadId,
    pub indexer_id: IndexerId,
    pub release_name: String,
    pub removal_unanswered: bool,
    pub unplaced: bool,
    pub no_room: Option<u64>,
}

/// What a transition does to the Job's `alternatives`.
#[derive(Debug, Default)]
pub(crate) enum Alternatives {
    #[default]
    Keep,
    Set(Vec<Release>),
    /// Drops these, keeping any a Feed added while the Job judged.
    Drop(Vec<ReleaseId>),
}

/// One Job per group, each judging `offered`, which the Job starting them found, instead of
/// searching.
#[derive(Debug)]
pub(crate) struct Starts {
    pub groups: Vec<Vec<PartId>>,
    pub offered: Vec<Release>,
}

/// The most `alternatives` a Job keeps, best first: a replacement needs one, and a few
/// spare cover those refused meanwhile.
pub(crate) const ALTERNATIVES_KEPT: usize = 20;

/// The Step that names a refusal of the Guard (`bowerbird_library::guard`).
pub(crate) const GUARD_STEP: &str = "guard";

/// The Step of a Job that waits for its Title's other seasons' searches.
pub(crate) const WAIT_FOR_SEASONS_STEP: &str = "wait for seasons";

/// The Step that refuses the Job's Release (a Refusal).
pub(crate) const REFUSE_STEP: &str = "refuse";

/// The Step that replaces a running Download with another Release.
pub(crate) const REPLACE_STEP: &str = "replace";

/// The Step of a Download that must finish though another Release would replace it.
pub(crate) const FINISH_FIRST_STEP: &str = "finish first";

/// The Step that records a Shadow choice, or drops one in Active.
pub(crate) const SHADOW_STEP: &str = "shadow";

/// The Step of a Job that ended asking no Tracker, every one used for it out of its daily quota.
pub(crate) const QUOTA_STEP: &str = "quota";

/// As [`QUOTA_STEP`], the first of its Trackers to take a search again kept back by its pace or
/// a pause the site asked for.
pub(crate) const RATE_LIMIT_STEP: &str = "rate limit";

/// The [`SHADOW_STEP`] reason of a Shadow choice dropped as Shadow is left. Stored step words, read
/// back by the kept-state tests: they keep "pick".
pub(crate) const SHADOW_DROPPED: &str = "Shadow pick dropped";

/// The [`SHADOW_STEP`] reason of a Shadow choice that, judged again, is no longer taken.
pub const JUDGED_NOT_TAKEN: &str = "judged again: not taken";

/// Lives in bowerbird-wants because `title_read` reads it too.
pub(crate) use bowerbird_wants::want::NEEDS_HELP_STEP;
/// What came of a cross-seed.
pub(crate) const CROSS_SEED_STEP: &str = "cross-seed";

/// The Step that records a Part another Job took for its Release.
pub(crate) const STEP_ASIDE_STEP: &str = "step aside";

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
    /// The Jobs `Transition::starts` started.
    pub started: Vec<JobId>,
    /// The Jobs it took Parts from, none of which had chosen.
    pub took_from: Vec<JobId>,
}

/// One Job per group of the Title's Parts given, each `running` at Search, for the
/// Title's Want if it has one. A `missing` Part goes `searching`; an `available` one is
/// an upgrade and stays `available`. Parts that already have a running Job, or are in any
/// other state, are left out of their group. `offered` is what a Feed, or the Job
/// `found_by`, found for them, judged instead of a search.
pub(crate) fn start(
    connection: &mut Connection,
    title_id: &TitleId,
    groups: &[Vec<PartId>],
    offered: &[Release],
    asks: Asks,
) -> Result<Vec<Job>, StoreError> {
    let transaction = connection.transaction()?;
    let jobs = start_in(&transaction, title_id, groups, offered, None)?;
    if asks == Asks::Followed {
        follow_only(&transaction, &jobs)?;
    }
    transaction.commit()?;
    Ok(jobs)
}

/// The Jobs, just started, ask no Tracker whose Feed is off.
pub(crate) fn follow_only(transaction: &Connection, jobs: &[Job]) -> Result<(), StoreError> {
    for job in jobs {
        let mut record = read(transaction, &job.id)?;
        record.followed_only = true;
        write(transaction, &record)?;
    }
    Ok(())
}

/// [`start`] in the caller's transaction, asking every Tracker.
pub(crate) fn start_in(
    transaction: &Connection,
    title_id: &TitleId,
    groups: &[Vec<PartId>],
    offered: &[Release],
    found_by: Option<&JobId>,
) -> Result<Vec<Job>, StoreError> {
    let want_id = want::of_title(transaction, title_id)?.map(|want| want.id);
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
        let now = date::timestamp(date::now_seconds());
        write(
            transaction,
            &JobRecord {
                id: id.clone(),
                title_id: title_id.clone(),
                want_id: want_id.clone(),
                stage: Stage::Search,
                state: JobState::Running,
                release: None,
                offered: offered.to_vec(),
                found_by: found_by.cloned(),
                followed_only: false,
                from_feed: Vec::new(),
                picked: false,
                client_download_id: None,
                client: DownloadClientKind::default(),
                client_address: None,
                grabbed_at: None,
                seeding_since: None,
                placed: false,
                searches: 1,
                started_at: now.clone(),
                updated_at: now,
                choose_at: None,
                replaced: Vec::new(),
                replaced_files: Vec::new(),
                seeding_out: Vec::new(),
                cross_seeds: None,
                seed_folders: Vec::new(),
                alternatives: Vec::new(),
                newly_offered: Vec::new(),
                shadowed_at: None,
                shadowed_over: None,
                cancel: None,
                put_off: None,
                link_tries: None,
                no_room: None,
                listed: None,
                torrent_name: None,
                profile_check: None,
            },
        )?;
        for (part_id, state) in parts {
            hold(transaction, &id, part_id)?;
            if state == PartState::Missing {
                want::set_part_state(transaction, part_id, PartState::Searching)?;
                // A Feed's Job judges only what it offered, not the Part's back catalog.
                if offered.is_empty() {
                    want::set_asked(transaction, part_id, false)?;
                }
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

/// Starts a Job for `group` that judges `offered`, what a search it does not repeat found for
/// it: it asks no Tracker and, unlike a Feed's, chooses at once.
pub(crate) fn start_found(
    transaction: &Connection,
    title_id: &TitleId,
    group: Vec<PartId>,
    offered: &[Release],
) -> Result<Vec<Job>, StoreError> {
    let jobs = start_in(transaction, title_id, &[group], offered, None)?;
    for job in &jobs {
        let mut record = read(transaction, &job.id)?;
        record.found_by = Some(job.id.clone());
        write(transaction, &record)?;
    }
    Ok(jobs)
}

/// A Job for the Release a person picked, running at Fetch as if Decide had chosen it, for
/// the Parts it holds, which a person picked for. `steps` say what the pick overrules. It
/// takes its Parts from a Job that has not chosen ([`take_from`]): a person's pick wins over
/// an automatic search. Logs `title.matched` by the Caller who picked, `by`; publish it
/// after commit.
pub(crate) fn start_picked(
    transaction: &Connection,
    title_id: &TitleId,
    parts: &[PartId],
    release: &Release,
    steps: &[NewStepResult],
    by: &str,
) -> Result<(Job, LoggedEvent), StoreError> {
    let id = JobId::generate();
    let now = date::now_seconds();
    for part_id in parts {
        if let Some(other) = held_elsewhere(transaction, None, part_id)? {
            // Its Feed's Releases are dropped: nothing betters a picked file.
            let by = Taker {
                job: &id,
                release: Some(release),
                picked_by: Some(by),
            };
            take_from(transaction, &other, part_id, by, now)?;
        }
    }
    let want_id = want::of_title(transaction, title_id)?.map(|want| want.id);
    let at = date::timestamp(now);
    let mut record = JobRecord {
        id: id.clone(),
        title_id: title_id.clone(),
        want_id: want_id.clone(),
        stage: Stage::Fetch,
        state: JobState::Running,
        release: Some(release.clone()),
        offered: Vec::new(),
        found_by: None,
        followed_only: false,
        from_feed: Vec::new(),
        picked: true,
        client_download_id: None,
        client: DownloadClientKind::default(),
        client_address: None,
        grabbed_at: None,
        seeding_since: None,
        placed: false,
        searches: 1,
        started_at: at.clone(),
        updated_at: at,
        choose_at: None,
        replaced: Vec::new(),
        replaced_files: Vec::new(),
        seeding_out: Vec::new(),
        cross_seeds: None,
        seed_folders: Vec::new(),
        alternatives: Vec::new(),
        newly_offered: Vec::new(),
        shadowed_at: None,
        shadowed_over: Some(live_files(transaction, parts)?),
        cancel: None,
        put_off: None,
        link_tries: None,
        no_room: None,
        listed: None,
        torrent_name: None,
        profile_check: None,
    };
    cross_seed::find(transaction, &mut record, now)?;
    write(transaction, &record)?;
    for part_id in parts {
        hold(transaction, &id, part_id)?;
        settle(transaction, part_id, PartState::Searching)?;
        // The pick answers the ask.
        want::set_asked(transaction, part_id, false)?;
    }
    // A held file keeps its mark until the pick's file is placed (`apply`): a failed pick
    // leaves nothing saying the person chose it. A Part with no file is marked now, until
    // the pick fails (BEHAVIORS.md 4.9).
    want::set_picked(transaction, &fileless(transaction, parts)?, true)?;
    want::set_searched(transaction, parts, now)?;
    for step in steps {
        record_step(transaction, &id, step)?;
    }
    let held = (want::parts(transaction, title_id)?.into_iter())
        .filter(|part| parts.contains(&part.id))
        .collect();
    let event = Event::TitleMatched {
        by: Some(by.to_owned()),
        job_id: id.clone(),
        title: want::title(transaction, title_id)?,
        want_id,
        parts: held,
        release_id: release.id.clone(),
        release_name: release.name.clone(),
        why: None,
    };
    let logged = event_log::append(transaction, &event)?;
    metrics::counter!("bowerbird_jobs_started_total").increment(1);
    Ok((get(transaction, &id)?.job, logged))
}

fn live_files(connection: &Connection, parts: &[PartId]) -> Result<Vec<MediaFileId>, StoreError> {
    let mut ids = Vec::new();
    for part_id in parts {
        let live = media_file::live(connection, part_id)?;
        ids.extend(live.into_iter().map(|file| file.id));
    }
    Ok(ids)
}

/// The Parts with no live file: those `live_files` finds nothing for.
pub(crate) fn fileless(
    connection: &Connection,
    parts: &[PartId],
) -> Result<Vec<PartId>, StoreError> {
    let mut ids = Vec::new();
    for part_id in parts {
        if media_file::live(connection, part_id)?.is_empty() {
            ids.push(part_id.clone());
        }
    }
    Ok(ids)
}

fn hold(connection: &Connection, job_id: &JobId, part_id: &PartId) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO job_part (job_id, part_id) VALUES (?1, ?2) ON CONFLICT DO NOTHING",
        (&job_id, &part_id),
    )?;
    Ok(())
}

/// Each of `parts` a running Job holds, by whether that Job has chosen its Release.
pub(crate) fn holders(
    connection: &Connection,
    parts: &[PartId],
) -> Result<HashMap<PartId, Holder>, StoreError> {
    let ids: Vec<&str> = parts.iter().map(PartId::as_str).collect();
    let mut statement = connection.prepare(
        "SELECT job_part.part_id, json_extract(job.body, '$.stage') IN ('search', 'decide'),
             json_extract(job.body, '$.stage') = 'search'
                 AND json_extract(job.body, '$.found_by') IS NULL
                 AND coalesce(json_array_length(job.body, '$.offered'), 0) = 0
         FROM job_part JOIN job ON job.id = job_part.job_id
         WHERE json_extract(job.body, '$.state') = 'running'
             AND job_part.part_id IN (SELECT value FROM json_each(?1))",
    )?;
    let rows = statement.query_map([serde_json::to_string(&ids)?], |row| {
        Ok((
            row.get::<_, PartId>(0)?,
            row.get::<_, bool>(1)?,
            row.get::<_, bool>(2)?,
        ))
    })?;
    let mut holders = HashMap::new();
    for row in rows {
        let (part_id, unchosen, unsearched) = row?;
        let holder = match (unchosen, unsearched) {
            (_, true) => Holder::Unsearched,
            (true, false) => Holder::Unchosen,
            (false, _) => Holder::Chosen,
        };
        holders.insert(part_id, holder);
    }
    Ok(holders)
}

/// Whether another running Job of `title_id` has not run its search yet.
pub(crate) fn unsearched_beside(
    connection: &Connection,
    title_id: &TitleId,
    job_id: &JobId,
) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM job
         WHERE title_id = ?1 AND id != ?2
             AND json_extract(body, '$.state') = 'running'
             AND json_extract(body, '$.stage') = 'search'
             AND json_extract(body, '$.found_by') IS NULL
             AND coalesce(json_array_length(body, '$.offered'), 0) = 0)",
        (title_id, job_id),
        |row| row.get(0),
    )?)
}

/// Whether what `job` judged no longer holds: it does not run with the Parts it was read
/// with, as another Job took some, or of the Parts it now `claims` one is held by a Job
/// that chose since. Either way it judges again on a fresh read, so a claim never fails
/// twice for the same reason.
pub(crate) fn claim_moved(
    transaction: &Connection,
    job: &Job,
    claims: Option<&[PartId]>,
) -> Result<bool, StoreError> {
    let now = get(transaction, &job.id)?.job;
    let (mut was, mut is) = (job.part_ids.clone(), now.part_ids);
    was.sort_unstable();
    is.sort_unstable();
    if now.state != JobState::Running || was != is {
        return Ok(true);
    }
    let claims = claims.unwrap_or_default();
    let others = holders(transaction, claims)?;
    Ok(claims
        .iter()
        .any(|part| decide::elsewhere(part, &job.part_ids, &others) == Some(Holder::Chosen)))
}

/// The running Job other than `job_id` that holds the Part: one Part, one running Job.
pub(crate) fn held_elsewhere(
    connection: &Connection,
    job_id: Option<&JobId>,
    part_id: &PartId,
) -> Result<Option<JobId>, StoreError> {
    Ok(connection
        .query_row(
            "SELECT job.id FROM job_part JOIN job ON job.id = job_part.job_id
             WHERE job_part.part_id = ?1 AND json_extract(job.body, '$.state') = ?2
                 AND job.id IS NOT ?3",
            (
                &part_id,
                JobState::Running.as_str(),
                job_id.map(JobId::as_str),
            ),
            |row| row.get(0),
        )
        .optional()?)
}

/// What a running Job makes of a Part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Held {
    Free,
    /// It only recorded a Shadow choice, and downloads nothing.
    ShadowChoice,
    /// It searches for the Part, downloads or places it, or recorded a person's pick.
    Busy,
}

pub(crate) fn held(connection: &Connection, part_id: &PartId) -> Result<Held, StoreError> {
    let Some(id) = held_elsewhere(connection, None, part_id)? else {
        return Ok(Held::Free);
    };
    let record = read(connection, &id)?;
    Ok(if record.is_shadow_choice() && !record.picked {
        Held::ShadowChoice
    } else {
        Held::Busy
    })
}

/// Whether the steps asked a Tracker, and none asked failed or was held back.
fn answered_in_full(steps: &[NewStepResult]) -> bool {
    let mut asked = (steps.iter())
        .filter(|step| {
            let detail = step.detail.as_deref();
            matches!(detail, Some(StepDetail::Searched { feed: false, .. }))
        })
        .peekable();
    asked.peek().is_some() && asked.all(|step| step.outcome == StepOutcome::Ok)
}

/// A Part with a media file stays `available` whatever its Job does: a failed upgrade
/// leaves the file it had. The Job and its searched Parts are dated `now`, Unix seconds.
pub(crate) fn apply(
    transaction: &Connection,
    job: &Job,
    transition: Transition,
    library_config: Option<&LibraryConfig>,
    now: i64,
) -> Result<Applied, StoreError> {
    let reached = Reached::by(&transition);
    let mut applied = apply_transition(transaction, job, transition, library_config, now)?;
    applied.events.extend(reached.fire(transaction, job)?);
    Ok(applied)
}

fn apply_transition(
    transaction: &Connection,
    job: &Job,
    transition: Transition,
    library_config: Option<&LibraryConfig>,
    now: i64,
) -> Result<Applied, StoreError> {
    let ended = transition.state != JobState::Running;
    let searched = transition
        .steps
        .iter()
        .any(|step| matches!(step.detail.as_deref(), Some(StepDetail::Searched { .. })));
    let fruitless = transition.state == JobState::Failed
        && job.release_id.is_none()
        && transition.release.is_none()
        && transition.refused.is_none()
        && transition.parts.is_none()
        && transition.media_files.is_empty();
    let seeding = ended
        && !transition.media_files.is_empty()
        && (transition.client_download_id.is_some() || job.client_download_id.is_some());
    let mut record = read(transaction, &job.id)?;
    // The search a flag asked for. A Job that was offered Releases asked no Tracker itself.
    if job.client_download_id.is_none()
        && record.offered.is_empty()
        && answered_in_full(&transition.steps)
    {
        let flag = TitleFlag::SearchAgain;
        want::clear_flag(transaction, &job.title_id, flag, &job.part_ids)?;
    }
    // Back in Search after a pick, it searches afresh rather than choose from nothing.
    if record.stage == Stage::Fetch && transition.stage == Stage::Search {
        record.choose_at = None;
    }
    record.stage = transition.stage;
    record.state = transition.state;
    if let Some(found) = &transition.waits_with {
        record.offered.clone_from(found);
        record.found_by = Some(job.id.clone());
    }
    let mut finds_cross_seeds = seeding;
    if let Some(release) = &transition.release {
        if (record.release.as_ref()).is_none_or(|chosen| chosen.id != release.id) {
            record.cross_seeds = None;
            finds_cross_seeds = true;
        }
        record.release = Some(release.clone());
        record.offered.clear();
        record.profile_check = None;
    }
    if searched {
        record.from_feed.clear();
    }
    // An ended Job keeps its Download's id even when refused: one it placed from may
    // still be removed later.
    let let_go = transition.refused.is_some() || transition.let_go;
    if let_go && !ended {
        record.client_download_id = None;
        record.listed = None;
    } else if let Some(id) = &transition.client_download_id {
        let grabbed = record.client_download_id.as_ref() != Some(id);
        if grabbed {
            record.client = transition.client;
            record.client_address.clone_from(&transition.client_address);
            record.grabbed_at = Some(date::timestamp(now));
        }
        record.client_download_id = Some(id.clone());
        // Only Fetch's add states the id; a later re-statement without `listed` would
        // clear it and read a torrent's list again at completion.
        record.listed = transition.listed.then(|| id.clone());
        if grabbed {
            record.torrent_name.clone_from(&transition.torrent_name);
        }
    }
    // A cancel names one Download: spent once the Job ends or holds another. One asked while
    // the Release was on its way to the client names the Download now, and stands until the
    // Refusal a cancel or a pick over it makes.
    let let_go_by_hand = (transition.refused.as_ref()).is_some_and(|one| one.blocked_by.is_some());
    if let Some(cancel) = &mut record.cancel {
        if cancel.client_download_id.is_none() {
            cancel
                .client_download_id
                .clone_from(&record.client_download_id);
        }
        if ended || let_go_by_hand || cancel.client_download_id != record.client_download_id {
            record.cancel = None;
        }
    }
    // Written on every transition, not kept when `None`: that is how a wait ends.
    record.put_off = transition.put_off.clone();
    record.no_room.clone_from(&transition.no_room);
    if transition.link_tries.is_some() {
        record.link_tries.clone_from(&transition.link_tries);
    }
    if seeding {
        record.seeding_since = Some(date::timestamp(now));
        record.placed = true;
    }
    if finds_cross_seeds {
        cross_seed::find(transaction, &mut record, now)?;
    }
    if let Some(out) = &transition.seed_out {
        record.seeding_out.push(SeedingOut {
            client_download_id: out.client_download_id.clone(),
            indexer_id: out.indexer_id.clone(),
            release_name: Some(out.release_name.clone()),
            since: now,
            removal_unanswered: out.removal_unanswered,
            unplaced: out.unplaced,
            no_room: out.no_room,
            cross_seed: None,
            to_fetch: None,
        });
    }
    match transition.alternatives {
        _ if ended && transition.media_files.is_empty() => record.alternatives.clear(),
        // Kept until judged against what it placed ([`left_alternatives`]).
        _ if ended => {}
        Alternatives::Keep => {}
        Alternatives::Set(alternatives) => record.alternatives = alternatives,
        Alternatives::Drop(ids) => record.alternatives.retain(|known| !ids.contains(&known.id)),
    }
    if ended {
        record.newly_offered.clear();
    }
    // The flag waits for this Download to be placed: with it gone there is nothing to better.
    if job.client_download_id.is_some() && (ended || let_go) {
        let unplaced: Vec<PartId> = (job.part_ids.iter())
            .filter(|part| {
                !transition
                    .media_files
                    .iter()
                    .any(|file| file.part_id == **part)
            })
            .cloned()
            .collect();
        want::clear_flag(
            transaction,
            &job.title_id,
            TitleFlag::SearchAgain,
            &unplaced,
        )?;
    }
    // Taken on every new Release at Fetch, Decide included, so a file adopted before the first
    // Shadow round counts as new.
    if transition.shadowed {
        if record.shadowed_at.is_none() && record.shadowed_over.is_none() {
            record.shadowed_over = Some(live_files(transaction, &job.part_ids)?);
        }
        record.shadowed_at = Some(date::timestamp(now));
    } else if transition.stage == Stage::Fetch && transition.release.is_some() {
        let parts = transition.parts.as_ref().unwrap_or(&job.part_ids);
        record.shadowed_over = Some(live_files(transaction, parts)?);
    } else if transition.stage != Stage::Fetch {
        record.shadowed_at = None;
        record.shadowed_over = None;
    }
    record.updated_at = date::timestamp(now);
    in_flight::forget(transaction, job.id.as_str())?;
    if let Some(refused) = &transition.refused {
        refusal::record(transaction, &job.id, refused)?;
    }
    let mut parts = job.part_ids.clone();
    let mut took_from = Vec::new();
    if let Some(kept) = &transition.parts {
        for part_id in kept {
            if let Some(other) = held_elsewhere(transaction, Some(&job.id), part_id)? {
                let by = Taker {
                    job: &job.id,
                    release: transition.release.as_ref(),
                    picked_by: None,
                };
                let fed = take_from(transaction, &other, part_id, by, now)?;
                // A Feed shows a Release once: the taker judges what the other had yet to.
                // Unjudged, so kept past `ALTERNATIVES_KEPT` until the next ranking.
                let chosen = transition.release.as_ref().map(|release| &release.id);
                let fed = fed
                    .into_iter()
                    .filter(|release| chosen != Some(&release.id));
                add_unknown(&mut record.alternatives, fed);
                took_from.push(other);
            }
            hold(transaction, &job.id, part_id)?;
        }
        for part_id in &parts {
            if kept.contains(part_id) {
                continue;
            }
            transaction.execute(
                "DELETE FROM job_part WHERE job_id = ?1 AND part_id = ?2",
                (&job.id, &part_id),
            )?;
            settle(transaction, part_id, PartState::Missing)?;
        }
        parts.clone_from(kept);
    }
    let mut retired = Vec::new();
    let mut refused = Vec::new();
    let mut replaced: Vec<ReplacedFile> = Vec::new();
    let placed_there = |library: &Library| {
        transition.placed_in.as_ref().is_none_or(|folder| {
            (transition.media_files.iter())
                .filter_map(|file| library.media_path(&file.media_path_id))
                .all(|media_path| media_path.path == *folder)
        })
    };
    let guard = match library_config {
        Some(library_config) if transition.retire && !transition.media_files.is_empty() => {
            library_config
                .library()
                .filter(placed_there)
                .map(|library| Guard::new(transaction, library, library_config))
                .transpose()?
        }
        _ => None,
    };
    let mut placed: Vec<MediaFileId> = Vec::new();
    for file in &transition.media_files {
        // A file placed under the old one's name takes over its row, so read it first.
        let before = if transition.retire {
            media_file::live(transaction, &file.part_id)?
        } else {
            Vec::new()
        };
        let id = match &record.release {
            Some(release) => {
                let origin = media_file::Origin {
                    release,
                    client_download_id: record.client_download_id.as_ref(),
                    grabbed_at: record.grabbed_at.as_deref(),
                    torrent_name: record.torrent_name.as_deref(),
                };
                media_file::record_placed(transaction, file, origin)?
            }
            None => media_file::record(transaction, file)?,
        };
        if !transition.retire {
            continue;
        }
        // A film's pieces are placed together: none retires another, nor an old row at any
        // new file's path, whose file is now the new one and whose row it takes over.
        let mut going = media_file::retiring(transaction, &file.part_id, &id)?;
        going.retain(|old| {
            !placed.contains(&old.id)
                && !transition
                    .media_files
                    .iter()
                    .any(|new| new.media_path_id == old.media_path_id && new.path == old.path)
        });
        placed.push(id.clone());
        // A second copy stays on disk, listed beside the new file for a person to choose.
        if let Some(guard) = &guard {
            for copy in media_file::second_copies(transaction, &file.part_id, |old| {
                old.id != id && guard.there(old)
            })? {
                let had = going.len();
                going.retain(|old| old.id != copy.id);
                if going.len() < had {
                    media_file::let_go(transaction, &copy)?;
                }
            }
        }
        let ids: Vec<MediaFileId> = going.iter().map(|old| old.id.clone()).collect();
        let mut gone = vec![id.clone()];
        // Taken over: `record` rewrote the live row at the same path.
        if before.iter().any(|old| old.id == id) {
            record.replaced.push(id.clone());
        }
        for old in going {
            let mut clearance = match &guard {
                Some(guard) => guard::clear(transaction, guard, &old.id, &old.part_id, &ids)?,
                None => {
                    Clearance::Refused(format!("{}: its media path changed meanwhile", old.path))
                }
            };
            // `Keep` is asked too: a double episode's file stays for the first episode, and goes
            // with the second.
            if let Some(guard) = &guard
                && !matches!(clearance, Clearance::Refused(_))
                && guard.there_beside(&old, &transition.media_files)
            {
                // Taken in or rewritten since the new file was judged: it stays, listed beside it
                // for a person to choose, as a second copy is. Left live, the next upgrade would
                // delete it.
                if !transition.judged.holds(guard, &old) {
                    media_file::let_go(transaction, &old)?;
                    continue;
                }
                if let Some(why) = transition.unconfirmed.get(&file.part_id) {
                    clearance = Clearance::Refused(format!("{}: {why}", old.path));
                }
            }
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
            gone.push(old.id.clone());
            record.replaced.push(old.id);
        }
        for old in before.iter().filter(|old| gone.contains(&old.id)) {
            add_replaced(&mut replaced, replaced_file(old));
        }
    }
    record.replaced_files.extend(replaced.iter().cloned());
    write(transaction, &record)?;
    // After the write: `collect` reads the record again to set `choose_at`.
    match &transition.collect {
        Some(collect) => self::collect(transaction, &job.id, &job.part_ids, collect)?,
        None => forget_collected(transaction, &job.part_ids)?,
    }
    let upgraded = if transition.retire {
        transition.media_files.clone()
    } else {
        Vec::new()
    };
    for part_id in &parts {
        settle(transaction, part_id, transition.part_state)?;
    }
    // A file is the person's choice only when they picked its Release.
    let placed: Vec<PartId> = (transition.media_files.iter())
        .map(|file| file.part_id.clone())
        .collect();
    want::set_picked(transaction, &placed, record.picked)?;
    // A pick that placed nothing for a Part leaves it to the next best Release.
    if ended && record.picked {
        let left = fileless(transaction, &parts)?;
        want::set_picked(transaction, &left, false)?;
        for part_id in left.iter().filter(|_| transition.refused.is_some()) {
            want::set_asked(transaction, part_id, true)?;
        }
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
    if searched {
        want::set_searched(transaction, &job.part_ids, now)?;
    }
    // Before a fold moves its steps.
    let outcome = match transition.state {
        JobState::Failed if ended => want::ended_outcome(transaction, &job.id)?.as_str(),
        state => state.as_str(),
    };
    let folded = if fruitless {
        fold(transaction, job)?
    } else {
        None
    };
    let mut events = Vec::new();
    for mut event in transition.events {
        if let Event::TitlePlaced {
            replaced: files, ..
        } = &mut event
        {
            *files = std::mem::take(&mut replaced);
        }
        events.push(event_log::append(transaction, &event)?);
    }
    let placed: Vec<PartId> = transition
        .media_files
        .iter()
        .map(|file| file.part_id.clone())
        .collect();
    if !placed.is_empty() {
        events.extend(warning::close_placed(transaction, &job.title_id, &placed)?);
        events.extend(file_warnings::warn_placed(
            transaction,
            &job.title_id,
            &placed,
        )?);
    }
    // After closing: what this Job placed never answers the Warning it raises.
    if let Some(new) = &transition.warning {
        events.push(warning::raise(transaction, new)?);
    }
    events.extend(want::fulfill(transaction, &job.title_id)?);
    if ended {
        metrics::counter!(
            "bowerbird_jobs_finished_total",
            "state" => transition.state.as_str(),
            "outcome" => outcome,
        )
        .increment(1);
    }
    let started = match &transition.starts {
        Some(starts) => {
            let started = start_in(
                transaction,
                &job.title_id,
                &starts.groups,
                &starts.offered,
                Some(&job.id),
            )?;
            if record.followed_only {
                follow_only(transaction, &started)?;
            }
            started.into_iter().map(|job| job.id).collect()
        }
        None => Vec::new(),
    };
    Ok(Applied {
        events,
        retired,
        upgraded,
        folded,
        started,
        took_from,
    })
}

/// A `step aside` step's reason: what took `label`, never by its Job id.
fn taken_over_reason(picked: bool, label: &str) -> String {
    if picked {
        format!("a pick takes {label}")
    } else {
        format!("another job takes {label}")
    }
}

/// The Job taking a Part in [`take_from`].
struct Taker<'a> {
    job: &'a JobId,
    release: Option<&'a Release>,
    /// The Caller who picked `release`; none when Decide chose it.
    picked_by: Option<&'a str>,
}

/// Takes `part_id` from `other`, a Job that has not chosen, for `by`; `other` ends `canceled`
/// once it holds no Part. A Job that has chosen keeps its
/// Parts: Decide leaves them out, so a claim on one was judged on a stale read. Answers the
/// Feed's Releases `other` had yet to judge, which may be for the Part taken.
fn take_from(
    transaction: &Connection,
    other: &JobId,
    part_id: &PartId,
    by: Taker<'_>,
    now: i64,
) -> Result<Vec<Release>, StoreError> {
    let record = read(transaction, other)?;
    // A pick replaces a Shadow choice: it fetched nothing, so there is nothing to let go of.
    let shadow_picked = by.picked_by.is_some() && record.is_shadow_choice();
    // Otherwise unreachable: every caller checks `claim_moved` first. Kept so a stale claim
    // never takes a Part from a Job that chose.
    if !matches!(record.stage, Stage::Search | Stage::Decide) && !shadow_picked {
        return Err(StoreError::Conflict(format!(
            "part {part_id} is held by job {other}"
        )));
    }
    let label = decide::label(&want::part(transaction, part_id)?);
    let mut step = NewStepResult::new(
        record.stage,
        STEP_ASIDE_STEP,
        StepOutcome::Ok,
        taken_over_reason(by.picked_by.is_some(), &label),
    );
    step.release_name = by.release.map(|release| release.name.clone());
    step.detail = Some(Box::new(StepDetail::TakenOver {
        job_id: by.job.clone(),
        by: by.picked_by.map(str::to_owned),
    }));
    record_step(transaction, other, &step)?;
    let mut fed = record.from_feed.clone();
    if record.found_by.is_none() {
        fed.extend(record.offered.iter().cloned());
    }
    let keeps: i64 = transaction.query_row(
        "SELECT count(*) FROM job_part WHERE job_id = ?1 AND part_id != ?2",
        (other, part_id),
        |row| row.get(0),
    )?;
    if keeps > 0 {
        transaction.execute(
            "DELETE FROM job_part WHERE job_id = ?1 AND part_id = ?2",
            (other, part_id),
        )?;
        return Ok(fed);
    }
    // Its last Part's row stays as its history: an ended Job holds nothing. It ends here, not
    // through a Transition and `apply`, because `apply` is already running for the taker in
    // this transaction. Its `collected_release` rows stay until the next tick's
    // `forget_stale_collected`, harmless as it no longer chooses.
    cancel(transaction, record, now)?;
    Ok(fed)
}

/// Ends a Job `canceled` outside a Transition.
fn cancel(transaction: &Connection, mut record: JobRecord, now: i64) -> Result<(), StoreError> {
    record.state = JobState::Canceled;
    record.updated_at = date::timestamp(now);
    write(transaction, &record)?;
    let canceled = JobState::Canceled.as_str();
    metrics::counter!("bowerbird_jobs_finished_total", "state" => canceled, "outcome" => canceled)
        .increment(1);
    Ok(())
}

pub(crate) fn replaced_file(file: &media_file::MediaFile) -> ReplacedFile {
    ReplacedFile {
        media_path_id: Some(file.media_path_id.clone()),
        path: file.path.clone(),
        quality: file.quality,
        bytes: file.bytes,
    }
}

/// Adds `file` unless it is already there: a multi-episode file is one row per Part. The
/// same relative path in two Media paths is two files.
pub(crate) fn add_replaced(replaced: &mut Vec<ReplacedFile>, file: ReplacedFile) {
    if !replaced
        .iter()
        .any(|r| r.media_path_id == file.media_path_id && r.path == file.path)
    {
        replaced.push(file);
    }
}

/// Asks each running Job of `ids` to judge its Download again ([`ProfileCheck::Asked`]).
pub(crate) fn ask_profile_check(connection: &Connection, ids: &[JobId]) -> Result<(), StoreError> {
    for id in ids {
        let mut record = read(connection, id)?;
        record.profile_check = Some(ProfileCheck::Asked);
        write(connection, &record)?;
    }
    Ok(())
}

/// Its Profile's check of the Job's Release is over, while that is still `release_id`: a
/// replace may land in between.
pub(crate) fn profile_checked(
    connection: &Connection,
    job_id: &JobId,
    release_id: &ReleaseId,
) -> Result<(), StoreError> {
    let mut record = read(connection, job_id)?;
    if record.release.as_ref().map(|release| &release.id) != Some(release_id) {
        return Ok(());
    }
    record.profile_check = None;
    write(connection, &record)
}

/// A queued Task that sets a renamed Profile sets the new name.
pub fn rename_profile(
    connection: &Connection,
    from: &ProfileId,
    to: &ProfileId,
) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE task SET body = json_set(body, '$.change.profile_id', ?2)
         WHERE json_extract(body, '$.state') = 'queued'
           AND json_extract(body, '$.change.profile_id') = ?1",
        [from.as_str(), to.as_str()],
    )?;
    Ok(())
}

/// Whether a Decide judged on `job` under `profile_id` no longer holds: the Title's Profile
/// id or the Job's `choose_at` changed since. Read in the writing transaction. An
/// edit to the same Profile's contents is not seen.
pub(crate) fn judged_stale(
    transaction: &Connection,
    job: &Job,
    profile_id: Option<&ProfileId>,
) -> Result<bool, StoreError> {
    let title = want::title(transaction, &job.title_id)?;
    Ok(title.profile_id.as_ref() != profile_id
        || read(transaction, &job.id)?.choose_at != job.choose_at)
}

/// Folds the Job, just ended failed with nothing chosen, into the previous Job for any of
/// its Parts when that one ended the same way for the same Parts: this Job takes over its
/// count and first start, and the earlier one goes with its step results. The latest
/// search's step results are the ones kept. Returns the Job that went.
fn fold(connection: &Connection, job: &Job) -> Result<Option<JobId>, StoreError> {
    let mut parts: Vec<&str> = job.part_ids.iter().map(PartId::as_str).collect();
    parts.sort_unstable();
    let found: Option<(JobId, String, String, bool)> = connection
        .query_row(
            "SELECT id, body,
                 (SELECT json_group_array(part_id) FROM (SELECT part_id FROM job_part
                     WHERE job_id = job.id ORDER BY part_id)),
                 EXISTS (SELECT 1 FROM refusal WHERE refusal.job_id = job.id)
             FROM job
             -- Ids sort by creation: they start with milliseconds in an ASCII-ordered base62.
             WHERE id < ?1 AND id IN (SELECT job_id FROM job_part
                 WHERE part_id IN (SELECT value FROM json_each(?2)))
             ORDER BY id DESC LIMIT 1",
            (&job.id, serde_json::to_string(&parts)?),
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    let Some((previous, body, previous_parts, refused)) = found else {
        return Ok(None);
    };
    let earlier: JobRecord = record::decode("job", previous.as_str(), &body)?;
    let previous_parts: Vec<String> = serde_json::from_str(&previous_parts)?;
    // A Job from before a change of match searched for the old entry.
    let matched_at = match &job.want_id {
        Some(want_id) => want::matched_at(connection, want_id)?,
        None => None,
    };
    let same = earlier.state == JobState::Failed
        && earlier.release.is_none()
        && earlier.client_download_id.is_none()
        && earlier.want_id == job.want_id
        && previous_parts == parts
        && !refused
        && matched_at.is_none_or(|at| earlier.updated_at >= at);
    if !same {
        return Ok(None);
    }
    let mut record = read(connection, &job.id)?;
    record.searches = record.searches.saturating_add(earlier.searches);
    record.started_at = earlier.started_at;
    write(connection, &record)?;
    connection.execute("DELETE FROM step_result WHERE job_id = ?1", [&previous])?;
    connection.execute("DELETE FROM job_part WHERE job_id = ?1", [&previous])?;
    record::delete(connection, "job", "id", previous.as_str())?;
    Ok(Some(previous))
}

/// `trackers`, which the Job's search left out, answered since: its Missed names them no more.
pub(crate) fn answered_later(
    connection: &Connection,
    job_id: &JobId,
    trackers: &BTreeSet<IndexerId>,
) -> Result<(), StoreError> {
    let stored: Option<(String, String)> = connection
        .query_row(
            "SELECT id, body FROM step_result WHERE job_id = ?1
                 AND json_extract(body, '$.detail.name') = 'missed' ORDER BY id DESC LIMIT 1",
            [job_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((id, body)) = stored else {
        return Ok(());
    };
    let mut record: StepRecord = record::decode("step_result", &id, &body)?;
    if let Some(StepDetail::Missed { missed }) = &mut record.step.detail {
        let named = missed.unsearched.len();
        missed.unsearched.retain(|id| !trackers.contains(id));
        missed.asked += named - missed.unsearched.len();
        (missed.terms).retain(|one| one.failed.is_none() || !trackers.contains(&one.indexer_id));
        missed.write_words();
    }
    connection.execute(
        "UPDATE step_result SET body = ?2 WHERE id = ?1",
        params![record.id.as_str(), record::encode(&record)?],
    )?;
    Ok(())
}

/// The last Trackers the Job's search waited for answered: it is the one a flag asked for, unless
/// another Tracker failed it.
pub(crate) fn answered_at_last(
    connection: &Connection,
    job_id: &JobId,
    title_id: &TitleId,
    parts: &[PartId],
) -> Result<(), StoreError> {
    let waits = [
        SearchFailure::Unanswered,
        SearchFailure::RateLimited,
        SearchFailure::QuotaSpent,
    ];
    let failed = (steps(connection, job_id)?.iter())
        .filter_map(|step| match &step.detail {
            Some(StepDetail::Searched { failed, .. }) => *failed,
            _ => None,
        })
        .any(|failure| !waits.contains(&failure));
    if failed {
        return Ok(());
    }
    want::clear_flag(connection, title_id, TitleFlag::SearchAgain, parts)
}

pub(crate) fn record_step(
    connection: &Connection,
    job_id: &JobId,
    step: &NewStepResult,
) -> Result<(), StoreError> {
    let step = StepRecord {
        id: StepResultId::generate(),
        job_id: job_id.clone(),
        step: StepResult {
            stage: step.stage,
            step: step.step.clone(),
            outcome: step.outcome,
            reason: step.reason.clone(),
            error_kind: step.error_kind,
            release_name: step.release_name.clone(),
            detail: step.detail.as_deref().cloned(),
            happened_at: date::timestamp(date::now_seconds()),
        },
    };
    connection.execute(
        "INSERT INTO step_result (id, job_id, body) VALUES (?1, ?2, ?3)",
        params![
            step.id.as_str(),
            step.job_id.as_str(),
            record::encode(&step)?
        ],
    )?;
    Ok(())
}

/// A Download left in the client for its Job: placed from, or seeding out its rule.
#[derive(Debug, Clone)]
pub(crate) struct Seeding {
    pub job_id: JobId,
    pub title_id: TitleId,
    /// The Stage the Job ended in, for the step result of removing it.
    pub stage: Stage,
    pub client_download_id: ClientDownloadId,
    /// Unix seconds: since the Job placed, or let go of it.
    pub since: i64,
    /// From `since`.
    pub seeded: Duration,
    /// Its Release's: whose Tracker's rule it follows.
    pub indexer_id: Option<IndexerId>,
    /// Its Release's, which names it on Downloads.
    pub release_name: Option<String>,
    pub hold: Hold,
    /// Its files were not placed and may be yet, as once the drive is back: the next search
    /// takes the same Release, so its Tracker's rule does not remove it meanwhile.
    pub placeable: bool,
    /// [`SeedingOut::removal_unanswered`]: not seeding, only waiting to be removed.
    pub removal_unanswered: bool,
    pub cross_seed: Option<CrossSeed>,
    /// [`SeedingOut::to_fetch`].
    pub to_fetch: Option<u64>,
}

/// One of a Job's holds on a Download. A Job may hold the same Download both ways.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hold {
    /// Its `client_download_id`: running with it, succeeded with it, or placed from it.
    Own,
    /// Seeding it out since this time, Unix seconds: one entry of `seeding_out`, keyed by
    /// Download and `since`. Two entries of one Job for one Download in the same second
    /// would let go together.
    SeedingOut(i64),
}

/// Oldest Job first, each one's placed Download before those it seeds out; `seeded` runs to
/// `now`, Unix seconds.
pub(crate) fn seeding(connection: &Connection, now: i64) -> Result<Vec<Seeding>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT id, body FROM job WHERE json_extract(body, '$.seeding_since') IS NOT NULL
             OR json_extract(body, '$.seeding_out') IS NOT NULL
         ORDER BY id",
    )?;
    let bodies = statement.query_map([], |row| {
        Ok((row.get::<_, JobId>(0)?, row.get::<_, String>(1)?))
    })?;
    let seeded = |since: i64| Duration::from_secs(now.saturating_sub(since).max(0).unsigned_abs());
    let mut seeding = Vec::new();
    for body in bodies {
        let (id, body) = body?;
        let job: JobRecord = record::decode("job", id.as_str(), &body)?;
        let since = job.seeding_since.as_deref().and_then(date::seconds);
        let own = since.zip(job.client_download_id.clone());
        if let Some((since, client_download_id)) = own {
            seeding.push(Seeding {
                job_id: job.id.clone(),
                title_id: job.title_id.clone(),
                stage: job.stage,
                client_download_id,
                since,
                seeded: seeded(since),
                indexer_id: job.release.as_ref().map(|r| r.indexer_id.clone()),
                release_name: job.release.as_ref().map(|r| r.name.clone()),
                hold: Hold::Own,
                placeable: false,
                removal_unanswered: false,
                cross_seed: None,
                to_fetch: None,
            });
        }
        for out in job.seeding_out {
            seeding.push(Seeding {
                job_id: job.id.clone(),
                title_id: job.title_id.clone(),
                stage: job.stage,
                client_download_id: out.client_download_id,
                since: out.since,
                seeded: seeded(out.since),
                indexer_id: Some(out.indexer_id),
                release_name: out.release_name,
                hold: Hold::SeedingOut(out.since),
                placeable: out.unplaced
                    && !unplaced_parts(connection, (&job.id, job.picked), out.since)?.is_empty(),
                removal_unanswered: out.removal_unanswered,
                cross_seed: out.cross_seed,
                to_fetch: out.to_fetch,
            });
        }
    }
    Ok(seeding)
}

/// The Parts of the Title that ever had a file from `release`, replaced and gone files included.
pub(crate) fn placed_from(
    connection: &Connection,
    title_id: &TitleId,
    release: &Release,
) -> Result<HashSet<PartId>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT media_file.id, media_file.body FROM media_file
         JOIN part ON part.id = media_file.part_id WHERE part.title_id = ?1",
    )?;
    let rows = statement.query_map([title_id], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut placed = HashSet::new();
    for row in rows {
        let (id, body) = row?;
        let file: MediaFile = record::decode("media_file", &id, &body)?;
        if PlacedFrom::of_path(&file).is_some_and(|from| from.is(release)) {
            placed.insert(file.part_id);
        }
    }
    Ok(placed)
}

/// The Release of each finished Download the client still has for the Title.
pub(crate) fn in_client(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<Vec<(ClientDownloadId, Release)>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT id, body FROM job WHERE title_id = ?1
             AND (json_extract(body, '$.seeding_since') IS NOT NULL
                 OR json_extract(body, '$.seeding_out') IS NOT NULL)",
    )?;
    let bodies = statement.query_map([title_id], |row| {
        Ok((row.get::<_, JobId>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut releases = Vec::new();
    for body in bodies {
        let (id, body) = body?;
        let job: JobRecord = record::decode("job", id.as_str(), &body)?;
        let Some(release) = job.release else {
            continue;
        };
        let own = job
            .client_download_id
            .filter(|_| job.seeding_since.is_some());
        let out = || {
            (job.seeding_out.into_iter())
                .find(|out| out.is_of(&release))
                .map(|out| out.client_download_id)
        };
        if let Some(download) = own.or_else(out) {
            releases.push((download, release));
        }
    }
    Ok(releases)
}

/// The Job's Parts still wanted, with no file since its Download was let go at
/// `since` and none a later Job placed. A Locked Title wants no better file unless a person
/// picked it.
fn unplaced_parts(
    connection: &Connection,
    (id, picked): (&JobId, bool),
    since: i64,
) -> Result<Vec<PartId>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT own.part_id FROM job_part AS own JOIN part ON part.id = own.part_id
             WHERE own.job_id = ?1 AND json_extract(part.body, '$.state') != ?2
                 AND (?3 OR json_extract(part.body, '$.state') != ?4
                     OR NOT EXISTS (SELECT 1 FROM title WHERE id = part.title_id
                         AND json_extract(body, '$.never_upgrade')))
                 AND NOT EXISTS (SELECT 1 FROM media_file WHERE part_id = own.part_id
                     AND json_extract(body, '$.replaced_by') IS NULL
                     AND json_extract(body, '$.gone_at') IS NULL
                     AND json_extract(body, '$.added_at') >= ?5)
                 AND NOT EXISTS (SELECT 1 FROM job_part AS later
                     JOIN job ON job.id = later.job_id
                     WHERE later.part_id = own.part_id AND later.job_id > ?1
                         AND json_extract(job.body, '$.state') = 'succeeded')",
    )?;
    let of = (
        id,
        PartState::Skipped.as_str(),
        picked,
        PartState::Available.as_str(),
        date::timestamp(since),
    );
    Ok(statement
        .query_map(of, |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

/// A Download the client has for a running Job, whose files are not placed yet.
#[derive(Debug, Clone)]
pub(crate) struct Underway {
    pub job_id: JobId,
    pub title: Title,
    pub bytes: u64,
    /// Of `bytes`, those still to be downloaded.
    pub left: u64,
}

/// One of no known size is left out.
pub(crate) fn underway(connection: &Connection) -> Result<Vec<Underway>, StoreError> {
    let mut found = Vec::new();
    for row in running(connection)? {
        let job = row.job;
        let Some(id) = job.client_download_id else {
            continue;
        };
        let said = want::download_of(connection, &job.part_ids)?
            .filter(|progress| progress.client_download_id == id)
            .map(|progress| progress.figures);
        let size = said.as_ref().and_then(|figures| figures.bytes);
        let size = match (size, &row.release) {
            (None, Some(release)) => same_file::own_bytes(connection, &job.title_id, release)?,
            (size, _) => size,
        };
        let Some(bytes) = size else {
            continue;
        };
        let done = said.and_then(|figures| figures.bytes_done).unwrap_or(0);
        found.push(Underway {
            title: want::title(connection, &job.title_id)?,
            job_id: job.id,
            bytes,
            left: match job.stage {
                Stage::Fetch => bytes.saturating_sub(done),
                _ => 0,
            },
        });
    }
    Ok(found)
}

/// A Job waiting at Fetch for room on its Title's Media path.
#[derive(Debug, Clone)]
pub(crate) struct WaitsForRoom {
    pub job_id: JobId,
    pub title: Title,
    /// What its Release takes; `None` when that is not known.
    pub bytes: Option<u64>,
}

pub(crate) fn waiting_for_room(connection: &Connection) -> Result<Vec<WaitsForRoom>, StoreError> {
    let mut waiting = Vec::new();
    for row in running(connection)? {
        if let Some(release) = row.release.filter(|_| row.job.no_room.is_some()) {
            waiting.push(WaitsForRoom {
                title: want::title(connection, &row.job.title_id)?,
                bytes: same_file::own_bytes(connection, &row.job.title_id, &release)?,
                job_id: row.job.id,
            });
        }
    }
    Ok(waiting)
}

/// There is room: Fetch takes the Job on.
pub(crate) fn room_found(connection: &Connection, job_id: &JobId) -> Result<(), StoreError> {
    let mut record = read(connection, job_id)?;
    record.no_room = None;
    write(connection, &record)
}

/// A Download kept in the client because the Media path had no room for a file of it.
#[derive(Debug, Clone)]
pub(crate) struct KeptForRoom {
    pub job_id: JobId,
    pub title: Title,
    pub client_download_id: ClientDownloadId,
    pub release: Release,
    pub picked: bool,
    /// Those still to be placed from it.
    pub parts: Vec<PartId>,
    /// As [`SeedingOut::no_room`].
    pub no_room: u64,
}

pub(crate) fn kept_for_room(connection: &Connection) -> Result<Vec<KeptForRoom>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT id, body FROM job WHERE json_extract(body, '$.seeding_out') IS NOT NULL
         ORDER BY id",
    )?;
    let bodies = statement
        .query_map([], |row| {
            Ok((row.get::<_, JobId>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut kept = Vec::new();
    for (id, body) in bodies {
        let job: JobRecord = record::decode("job", id.as_str(), &body)?;
        let Some(release) = job.release else {
            continue;
        };
        let mut of = job.seeding_out.iter().filter(|out| out.is_of(&release));
        let Some((out, no_room)) = of.find_map(|out| Some((out, out.no_room?))) else {
            continue;
        };
        let parts = unplaced_parts(connection, (&id, job.picked), out.since)?;
        if !parts.is_empty() {
            kept.push(KeptForRoom {
                title: want::title(connection, &job.title_id)?,
                client_download_id: out.client_download_id.clone(),
                release,
                picked: job.picked,
                parts,
                no_room,
                job_id: id,
            });
        }
    }
    Ok(kept)
}

/// Starts a Job that places from `kept` once more: Decide judges its Release again, unless a
/// person picked it. None while another Job holds its Parts.
pub(crate) fn place_again(
    transaction: &Connection,
    kept: &KeptForRoom,
) -> Result<Vec<Job>, StoreError> {
    let offered = std::slice::from_ref(&kept.release);
    let jobs = start_found(transaction, &kept.title.id, kept.parts.clone(), offered)?;
    if jobs.is_empty() {
        return Ok(jobs);
    }
    for job in jobs.iter().filter(|_| kept.picked) {
        let mut record = read(transaction, &job.id)?;
        record.stage = Stage::Fetch;
        record.release = Some(kept.release.clone());
        record.offered.clear();
        record.picked = true;
        write(transaction, &record)?;
    }
    let mut record = read(transaction, &kept.job_id)?;
    for out in &mut record.seeding_out {
        if out.client_download_id == kept.client_download_id {
            out.no_room = None;
        }
    }
    write(transaction, &record)?;
    Ok(jobs)
}

/// The Downloads the Jobs seed out.
pub(crate) fn seeding_out(
    connection: &Connection,
    job_ids: &[JobId],
) -> Result<Vec<ClientDownloadId>, StoreError> {
    let mut ids = Vec::new();
    for job_id in job_ids {
        ids.extend(
            read(connection, job_id)?
                .seeding_out
                .into_iter()
                .filter(|out| !out.removal_unanswered && out.cross_seed.is_none())
                .map(|out| out.client_download_id),
        );
    }
    Ok(ids)
}

/// The Indexer of the Release behind each Download a Job holds: a running Job's, or a
/// placed one's while it seeds.
pub(crate) fn held_download_indexers(
    connection: &Connection,
) -> Result<HashMap<ClientDownloadId, IndexerId>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT json_extract(body, '$.client_download_id'),
             json_extract(body, '$.release.indexer_id')
         FROM job WHERE json_extract(body, '$.client_download_id') IS NOT NULL
             AND json_extract(body, '$.release.indexer_id') IS NOT NULL
             AND (json_extract(body, '$.state') = ?1
                 OR json_extract(body, '$.seeding_since') IS NOT NULL)",
    )?;
    let rows = statement.query_map([JobState::Running.as_str()], |row| {
        let id: String = row.get(0)?;
        let indexer: String = row.get(1)?;
        Ok((ClientDownloadId::new(id), IndexerId::new(indexer)))
    })?;
    let mut held: HashMap<ClientDownloadId, IndexerId> =
        rows.collect::<Result<_, rusqlite::Error>>()?;
    let mut statement = connection.prepare(
        "SELECT json_extract(out.value, '$.client_download_id'),
             json_extract(out.value, '$.indexer_id')
         FROM job, json_each(job.body, '$.seeding_out') AS out",
    )?;
    let rows = statement.query_map([], |row| {
        let id: String = row.get(0)?;
        let indexer: String = row.get(1)?;
        Ok((ClientDownloadId::new(id), IndexerId::new(indexer)))
    })?;
    for row in rows {
        let (id, indexer) = row?;
        held.insert(id, indexer);
    }
    Ok(held)
}

/// The Job's `hold` on the Download `id` is no longer its to remove; `step` says why.
pub(crate) fn stop_seeding(
    connection: &mut Connection,
    job_id: &JobId,
    id: &ClientDownloadId,
    hold: Hold,
    step: Option<&NewStepResult>,
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    let mut record = read(&transaction, job_id)?;
    match hold {
        Hold::SeedingOut(since) => record
            .seeding_out
            .retain(|out| out.client_download_id != *id || out.since != since),
        Hold::Own if record.client_download_id.as_ref() == Some(id) => {
            record.seeding_since = None;
            record.cross_seeds = None;
            // A record from before `placed` was stored keeps guarding once `seeding_since` is
            // cleared. Only records still seeding at upgrade are covered.
            record.placed = true;
        }
        Hold::Own => {}
    }
    write(&transaction, &record)?;
    if let Some(step) = step {
        record_step(&transaction, job_id, step)?;
    }
    transaction.commit()?;
    Ok(())
}

/// A Part skipped mid-Job stays skipped, its stopping Download let go, and one
/// [`media_file::holds_whole`] stays available.
pub(crate) fn settle(
    connection: &Connection,
    part_id: &PartId,
    state: PartState,
) -> Result<(), StoreError> {
    if want::part(connection, part_id)?.state == PartState::Skipped {
        return want::forget_download(connection, part_id);
    }
    let held = media_file::holds_whole(connection, part_id)?;
    let state = if held { PartState::Available } else { state };
    want::set_part_state(connection, part_id, state)
}

/// One Job's hold on a Download, from [`download_holders`].
#[derive(Debug)]
pub(crate) struct DownloadHolder {
    pub job_id: JobId,
    pub title_id: TitleId,
    pub state: JobState,
    pub hold: Hold,
    /// `Own` only: placed from it, and the client still has it.
    pub seeding: bool,
    /// The client the Job's Download is in.
    pub client: DownloadClientKind,
    /// [`SeedingOut::removal_unanswered`].
    pub removal_unanswered: bool,
}

impl DownloadHolder {
    /// Still needs the Download in the client. A Job that placed from it and stopped seeding
    /// holds it only as placed.
    pub(crate) fn in_client(&self) -> bool {
        match self.hold {
            Hold::Own => self.state == JobState::Running || self.seeding,
            Hold::SeedingOut(_) => true,
        }
    }

    /// Placed it as its Title, or may yet. Seeding out never counts: nothing was placed from
    /// it. Any Title: the caller leaves out its own.
    pub(crate) fn placed_as(&self) -> Option<OtherTitleHolds> {
        match (self.hold, self.state) {
            (Hold::SeedingOut(_), _) => None,
            (Hold::Own, JobState::Running) => Some(OtherTitleHolds::Running),
            (Hold::Own, _) => Some(OtherTitleHolds::Placed),
        }
    }
}

/// Every Job's hold on the Download: running with it, succeeded with it, placed from it,
/// or each entry seeding it out. A torrent client keeps one Download per info hash, so
/// Jobs that took the same torrent from different Indexers share it, each under
/// its own Tracker's rule. A placed hold counts until retention prunes its record.
pub(crate) fn download_holders(
    connection: &Connection,
    client_download_id: &ClientDownloadId,
) -> Result<Vec<DownloadHolder>, StoreError> {
    // `seeding_since` covers a record stored before `placed`.
    let mut statement = connection.prepare(
        "SELECT id, title_id, json_extract(body, '$.state'), NULL,
             json_extract(body, '$.seeding_since') IS NOT NULL, json_extract(body, '$.client')
         FROM job WHERE json_extract(body, '$.client_download_id') = ?1
             AND (json_extract(body, '$.state') IN (?2, ?3)
                 OR json_extract(body, '$.placed') = 1
                 OR json_extract(body, '$.seeding_since') IS NOT NULL)
         UNION ALL
         SELECT job.id, job.title_id, json_extract(job.body, '$.state'), out.value, 0,
             json_extract(job.body, '$.client')
         FROM job, json_each(job.body, '$.seeding_out') AS out
         WHERE json_extract(out.value, '$.client_download_id') = ?1",
    )?;
    let rows = statement
        .query_map(
            (
                client_download_id.as_str(),
                JobState::Running.as_str(),
                JobState::Succeeded.as_str(),
            ),
            |row| {
                let holder = DownloadHolder {
                    job_id: row.get(0)?,
                    title_id: row.get(1)?,
                    state: record::parsed(row, 2)?,
                    hold: Hold::Own,
                    seeding: row.get(4)?,
                    client: match row.get::<_, Option<String>>(5)? {
                        Some(_) => record::parsed(row, 5)?,
                        None => DownloadClientKind::default(),
                    },
                    removal_unanswered: false,
                };
                Ok((holder, row.get::<_, Option<String>>(3)?))
            },
        )?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(holder, out)| {
            let Some(out) = out else {
                return Ok(holder);
            };
            let out: SeedingOut = record::decode("job", holder.job_id.as_str(), &out)?;
            Ok(DownloadHolder {
                hold: Hold::SeedingOut(out.since),
                removal_unanswered: out.removal_unanswered,
                ..holder
            })
        })
        .collect()
}

/// What a Job of another Title has done with a Download, as Fetch reads it. Placed sorts
/// first: of several holders, a placed one decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum OtherTitleHolds {
    /// Its Job succeeded with it, or ended with files placed from it.
    Placed,
    /// Its Job runs with it, so whether it places from it is not known yet.
    Running,
}

/// A Title other than `title_id` whose running Job has chosen a Release of this name, case
/// aside. A pick checks it before it starts: the Download is not known until Fetch, and
/// the same name is the same upload.
pub(crate) fn other_title_running(
    connection: &Connection,
    title_id: &TitleId,
    release_name: &str,
) -> Result<Option<TitleId>, StoreError> {
    Ok(connection
        .query_row(
            "SELECT title_id FROM job
             WHERE title_id != ?1 AND json_extract(body, '$.state') = ?2
                 AND json_extract(body, '$.stage') NOT IN ('search', 'decide')
                 AND lower(json_extract(body, '$.release.name')) = lower(?3)
             LIMIT 1",
            (title_id, JobState::Running.as_str(), release_name),
            |row| row.get(0),
        )
        .optional()?)
}

/// The one write of a Job: `title_id` is copied from the record.
pub(crate) fn write(connection: &Connection, job: &JobRecord) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO job (id, title_id, body) VALUES (?1, ?2, ?3)
         ON CONFLICT (id) DO UPDATE SET body = excluded.body",
        params![job.id.as_str(), job.title_id.as_str(), record::encode(job)?],
    )?;
    Ok(())
}

pub(crate) fn read(connection: &Connection, id: &JobId) -> Result<JobRecord, StoreError> {
    record::get(connection, "job", "id", id.as_str())?
        .ok_or_else(|| StoreError::NotFound(format!("job {id}")))
}

/// A Job's id, body and Parts, for [`rows`].
const SELECT: &str = "SELECT id, body,
        (SELECT json_group_array(part_id) FROM job_part WHERE job_id = job.id)
    FROM job";

fn rows(
    connection: &Connection,
    sql: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<JobRow>, StoreError> {
    let mut statement = connection.prepare(&format!("{SELECT} {sql}"))?;
    let found = statement
        .query_map(params, |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut jobs = Vec::new();
    for (id, body, parts) in found {
        let job: JobRecord = record::decode("job", &id, &body)?;
        let mut part_ids: Vec<PartId> = serde_json::from_str(&parts)?;
        part_ids.sort_unstable();
        jobs.push(job.into_row(part_ids));
    }
    Ok(jobs)
}

pub(crate) fn get(connection: &Connection, id: &JobId) -> Result<JobRow, StoreError> {
    let mut row = rows(connection, "WHERE id = ?1", [id])?
        .pop()
        .ok_or_else(|| StoreError::NotFound(format!("job {id}")))?;
    with_download(connection, &mut row.job)?;
    Ok(row)
}

/// The progress lives on the Parts (the store owns it), so `title_read` reads it too.
fn with_download(connection: &Connection, job: &mut Job) -> Result<(), StoreError> {
    if job.state == JobState::Running {
        job.download = want::download_of(connection, &job.part_ids)?;
    }
    Ok(())
}

/// Oldest first, so the worker takes Jobs in the order they started. A stored Move to Job
/// ([`Stage::Move`]) is not the worker's.
pub(crate) fn running(connection: &Connection) -> Result<Vec<JobRow>, StoreError> {
    rows(
        connection,
        // The state is spelled out: SQLite takes the partial index `job_running` for no parameter.
        "WHERE json_extract(body, '$.state') = 'running' AND json_extract(body, '$.stage') != ?1
         ORDER BY id",
        [Stage::Move.as_str()],
    )
}

/// A Part's latest Jobs that pacing reads: enough to find its last search behind canceled
/// ones.
const HISTORY: i64 = 16;

/// Each Part's latest Jobs, newest first; a Part with none is left out.
pub fn history(
    connection: &Connection,
    parts: &[PartId],
) -> Result<HashMap<PartId, Vec<PastJob>>, StoreError> {
    let ids: Vec<&str> = parts.iter().map(|id| id.as_str()).collect();
    let mut statement = connection.prepare(
        "SELECT part_id, state, unixepoch(updated_at) FROM (
             SELECT job_part.part_id, json_extract(job.body, '$.state') AS state,
                 json_extract(job.body, '$.updated_at') AS updated_at, job.id,
                 row_number() OVER (PARTITION BY job_part.part_id ORDER BY job.id DESC) AS n
             FROM job_part JOIN job ON job.id = job_part.job_id
             WHERE job_part.part_id IN (SELECT value FROM json_each(?1)))
         WHERE n <= ?2 ORDER BY part_id, id DESC",
    )?;
    let rows = statement.query_map((serde_json::to_string(&ids)?, HISTORY), |row| {
        let job = PastJob {
            state: record::parsed(row, 1)?,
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
) -> Result<(Vec<JobRow>, u32), StoreError> {
    let mut sql = String::from("WHERE 1 = 1");
    let mut params: Vec<rusqlite::types::Value> = Vec::new();
    if let Some(want_id) = &filter.want_id {
        sql.push_str(" AND json_extract(body, '$.want_id') = ?");
        params.push(want_id.as_str().to_owned().into());
    }
    if let Some(title_id) = &filter.title_id {
        sql.push_str(" AND title_id = ?");
        params.push(title_id.as_str().to_owned().into());
    }
    if let Some(state) = filter.state {
        sql.push_str(" AND json_extract(body, '$.state') = ?");
        params.push(state.as_str().to_owned().into());
    }
    let total = connection.query_row(
        &format!("SELECT count(*) FROM job {sql}"),
        params_from_iter(&params),
        |row| row.get(0),
    )?;
    params.push(i64::from(filter.limit).into());
    params.push(i64::from(filter.offset).into());
    let page =
        format!("{sql} ORDER BY json_extract(body, '$.updated_at') DESC, id DESC LIMIT ? OFFSET ?");
    let mut jobs = Vec::new();
    for mut row in rows(connection, &page, params_from_iter(params))? {
        with_download(connection, &mut row.job)?;
        jobs.push(row);
    }
    Ok((jobs, total))
}

/// A refusal recorded by a job.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct JobRefusal {
    pub release_name: String,
    pub reason: String,
    /// No refusal of this job names the release now, so `decide` may take it again.
    pub forgotten: bool,
}

/// Oldest first. Each refuse step counts, forgotten or not: a Job's tries are its refusals.
pub(crate) fn refusals(connection: &Connection, id: &JobId) -> Result<Vec<JobRefusal>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT EXISTS (SELECT 1 FROM refusal WHERE job_id = ?1
             AND json_extract(body, '$.link.ended') IS NOT TRUE
             AND lower(json_extract(body, '$.release_name')) = lower(?2))",
    )?;
    let mut refusals = Vec::new();
    for step in steps_of(connection, id, Some(REFUSE_STEP))? {
        let release_name = step.release_name.unwrap_or_default();
        let kept: bool = statement.query_row((id, &release_name), |row| row.get(0))?;
        // Some older builds stored no Refusal for a canceled Download.
        if !kept && matches!(step.detail, Some(StepDetail::Canceled { .. })) {
            continue;
        }
        refusals.push(JobRefusal {
            release_name,
            reason: step.reason,
            forgotten: !kept,
        });
    }
    Ok(refusals)
}

/// Whether a Job of the Title started after `id` placed the Part. Ids are in order of
/// creation; `started_at` is to the second, which two Jobs can share.
pub(crate) fn placed_after(
    connection: &Connection,
    title_id: &TitleId,
    part_id: &PartId,
    id: &JobId,
) -> Result<bool, StoreError> {
    let found = connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM job JOIN job_part ON job_part.job_id = job.id
             WHERE job.title_id = ?1 AND job_part.part_id = ?2 AND job.id > ?3
                 AND json_extract(job.body, '$.state') = 'succeeded')",
        (title_id, part_id, id),
        |row| row.get(0),
    )?;
    Ok(found)
}

/// Whether a Job of the Title started after `id` replaced a file of the Part. A replaced row
/// that is gone counts for each Part that Job placed: see docs/architecture/library.md.
pub(crate) fn replaced_after(
    connection: &Connection,
    title_id: &TitleId,
    part_id: &PartId,
    id: &JobId,
) -> Result<bool, StoreError> {
    let found = connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM job, json_each(job.body, '$.replaced') AS replaced
             LEFT JOIN media_file ON media_file.id = replaced.value
             WHERE job.title_id = ?1 AND job.id > ?3
                 AND (media_file.part_id = ?2
                     OR (media_file.id IS NULL AND EXISTS (SELECT 1 FROM job_part
                         WHERE job_part.job_id = job.id AND job_part.part_id = ?2))))",
        (title_id, part_id, id),
        |row| row.get(0),
    )?;
    Ok(found)
}

/// The newest step result other than the bare [`NEEDS_HELP_STEP`] marker, which carries no reason,
/// and one about a cross-seed, which comes after the Job ended.
pub(crate) fn last_step(
    connection: &Connection,
    id: &JobId,
) -> Result<Option<StepResult>, StoreError> {
    let found: Option<(String, String)> = connection
        .query_row(
            "SELECT id, body FROM step_result
             WHERE job_id = ?1 AND json_extract(body, '$.step') NOT IN (?2, ?3)
             ORDER BY id DESC LIMIT 1",
            (id, NEEDS_HELP_STEP, CROSS_SEED_STEP),
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(found.and_then(|(id, body): (String, String)| decode_step(&id, &body)))
}

/// What the Job's newest `rule chain` step about `release_name` judged.
pub(crate) fn judged(
    connection: &Connection,
    id: &JobId,
    release_name: &str,
) -> Result<Option<StepDetail>, StoreError> {
    Ok(latest_judged(connection, id, release_name)?.and_then(|step| step.detail))
}

/// The Job's newest `rule chain` step about `release_name`.
pub(crate) fn latest_judged(
    connection: &Connection,
    id: &JobId,
    release_name: &str,
) -> Result<Option<StepResult>, StoreError> {
    Ok(steps_of(connection, id, Some("rule chain"))?
        .into_iter()
        .rev()
        .find(|step| step.release_name.as_deref() == Some(release_name)))
}

/// The label of a one-episode Job's search for its season, after the episode found nothing.
pub(crate) const SEASON_LABEL: &str = "Sxx";
/// The reason a one-episode Job did not ask a Tracker for the season.
pub(crate) const SEASON_ASKED: &str = "season asked lately";

/// The Trackers that answered a search for the Title's `season` after `since`:
/// a Job's first search when it held more than one Part of it, or a one-episode Job's `Sxx`
/// search. A season Job whose Release held one Part reads as an episode search. Its time is
/// the Job's last change, as pacing reads a search ([`crate::pacing::Searched::of`]).
pub(crate) fn season_asked(
    connection: &Connection,
    title_id: &TitleId,
    season: u32,
    since: i64,
) -> Result<HashSet<IndexerId>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT DISTINCT json_extract(step_result.body, '$.detail.indexer_ids[0]') AS indexer
         FROM job JOIN step_result ON step_result.job_id = job.id
         WHERE job.title_id = ?1
             AND unixepoch(json_extract(job.body, '$.updated_at')) > ?3
             AND json_extract(step_result.body, '$.outcome') = 'ok'
             AND json_extract(step_result.body, '$.detail.name') = 'searched'
             AND json_extract(step_result.body, '$.detail.feed') = 0
             AND EXISTS (SELECT 1 FROM job_part JOIN part ON part.id = job_part.part_id
                 WHERE job_part.job_id = job.id AND json_extract(part.body, '$.season') = ?2)
             AND (json_extract(step_result.body, '$.step') = 'indexer ' || indexer || ' (' || ?4 || ')'
                 OR (json_extract(step_result.body, '$.step') = 'indexer ' || indexer
                     AND (SELECT count(*) FROM job_part WHERE job_part.job_id = job.id) > 1))",
    )?;
    let asked = statement
        .query_map((title_id, season, since, SEASON_LABEL), |row| {
            row.get::<_, String>(0)
        })?
        .map(|id| id.map(IndexerId::new))
        .collect::<Result<_, _>>()?;
    Ok(asked)
}

/// The Trackers that answered a search for the Part after `since`.
pub(crate) fn answered_since(
    connection: &Connection,
    part_id: &PartId,
    since: i64,
) -> Result<HashSet<IndexerId>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT DISTINCT json_extract(step_result.body, '$.detail.indexer_ids[0]')
         FROM job_part JOIN step_result ON step_result.job_id = job_part.job_id
         WHERE job_part.part_id = ?1
             AND unixepoch(json_extract(step_result.body, '$.happened_at')) > ?2
             AND json_extract(step_result.body, '$.outcome') = 'ok'
             AND json_extract(step_result.body, '$.detail.name') = 'searched'
             AND json_extract(step_result.body, '$.detail.feed') = 0",
    )?;
    let answered = statement
        .query_map((part_id, since), |row| row.get::<_, String>(0))?
        .map(|id| id.map(IndexerId::new))
        .collect::<Result<_, _>>()?;
    Ok(answered)
}

/// In the order they were recorded.
pub(crate) fn steps(connection: &Connection, id: &JobId) -> Result<Vec<StepResult>, StoreError> {
    steps_of(connection, id, None)
}

/// In the order they were recorded; only those of `step` when given.
fn steps_of(
    connection: &Connection,
    id: &JobId,
    step: Option<&str>,
) -> Result<Vec<StepResult>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT id, body FROM step_result
         WHERE job_id = ?1 AND (?2 IS NULL OR json_extract(body, '$.step') = ?2) ORDER BY id",
    )?;
    let found = statement
        .query_map((id, step), |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(found
        .iter()
        .filter_map(|(id, body)| decode_step(id, body))
        .collect())
}

/// A stored step as served: its words written. One that cannot be read is left out.
fn decode_step(id: &str, body: &str) -> Option<StepResult> {
    let mut step: StepRecord = record::decode_listed("step_result", id, body)?;
    if let Some(detail) = &mut step.step.detail {
        detail.write_words();
    }
    Some(step.step)
}

/// Kept per Part at most, the best by [`Ranking`]. A choice needs few, and a Feed that
/// floods one title must not grow the store.
const COLLECTED_PER_PART: usize = 100;

/// Keeps `collect`'s Releases for each of `parts` and moves the Job's choice to
/// `choose_at`, or leaves it where it was if that is earlier.
pub(crate) fn collect(
    connection: &Connection,
    job_id: &JobId,
    parts: &[PartId],
    collect: &Collect,
) -> Result<(), StoreError> {
    let mut job = read(connection, job_id)?;
    let later = match job.choose_at.as_deref() {
        None => true,
        Some(at) => date::seconds(at).is_some_and(|at| at > collect.choose_at),
    };
    if later {
        job.choose_at = Some(date::timestamp(collect.choose_at));
        write(connection, &job)?;
    }
    let mut insert = connection.prepare(
        "INSERT INTO collected_release (part_id, release_id, body) VALUES (?1, ?2, ?3)
         ON CONFLICT DO NOTHING",
    )?;
    for part_id in parts {
        for collected in &collect.releases {
            let kept = CollectedRecord {
                part_id: part_id.clone(),
                collected: collected.clone(),
            };
            insert.execute(params![
                kept.part_id.as_str(),
                kept.collected.release.id.as_str(),
                record::encode(&kept)?,
            ])?;
        }
    }
    let mut by_part: HashMap<PartId, Vec<Rank>> = HashMap::new();
    for kept in kept_for(connection, parts)? {
        let rank = collect.ranking.rank(&kept.collected);
        by_part.entry(kept.part_id).or_default().push(rank);
    }
    let mut delete = connection
        .prepare("DELETE FROM collected_release WHERE part_id = ?1 AND release_id = ?2")?;
    for (part_id, mut ranks) in by_part {
        if ranks.len() <= COLLECTED_PER_PART {
            continue;
        }
        ranks.sort_by(|a, b| b.cmp(a));
        for rank in &ranks[COLLECTED_PER_PART..] {
            delete.execute((&part_id, &rank.release_id))?;
        }
    }
    Ok(())
}

/// What the Parts collected, as stored.
fn kept_for(connection: &Connection, parts: &[PartId]) -> Result<Vec<CollectedRecord>, StoreError> {
    let ids: Vec<&str> = parts.iter().map(PartId::as_str).collect();
    let mut statement = connection.prepare(
        "SELECT release_id, body FROM collected_release
         WHERE part_id IN (SELECT value FROM json_each(?1))",
    )?;
    let rows = statement
        .query_map([serde_json::to_string(&ids)?], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.iter()
        .map(|(id, body)| record::decode("collected_release", id, body))
        .collect()
}

/// The Releases the Parts collected, by id.
pub(crate) fn collected_ids(
    connection: &Connection,
    parts: &[PartId],
) -> Result<HashSet<ReleaseId>, StoreError> {
    let kept = kept_for(connection, parts)?;
    Ok(kept
        .into_iter()
        .map(|kept| kept.collected.release.id)
        .collect())
}

/// What the Parts collected, each Release once with its first publish time, best first by
/// `ranking` of its first row's fit.
pub(crate) fn collected(
    connection: &Connection,
    parts: &[PartId],
    ranking: &Ranking,
) -> Result<Vec<Collected>, StoreError> {
    let mut first: HashMap<ReleaseId, Collected> = HashMap::new();
    for kept in kept_for(connection, parts)? {
        let kept = kept.collected;
        match first.get_mut(&kept.release.id) {
            Some(seen) => seen.published_at = seen.published_at.min(kept.published_at),
            None => {
                first.insert(kept.release.id.clone(), kept);
            }
        }
    }
    let mut ranked: Vec<(Rank, Collected)> = first
        .into_values()
        .map(|kept| (ranking.rank(&kept), kept))
        .collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(ranked.into_iter().map(|(_, kept)| kept).collect())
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

/// Running, in Search or Decide, with a choice set: `Job::choosing`, in SQL over `job`.
const CHOOSING: &str = "json_extract(job.body, '$.state') = 'running'
    AND json_extract(job.body, '$.choose_at') IS NOT NULL
    AND json_extract(job.body, '$.stage') IN ('search', 'decide')";

/// Forgets what no choosing Job holds any more, as when a Job ended outside `apply`.
pub(crate) fn forget_stale_collected(connection: &Connection) -> Result<usize, StoreError> {
    Ok(connection.execute(
        &format!(
            "DELETE FROM collected_release WHERE part_id NOT IN (
                 SELECT job_part.part_id FROM job_part JOIN job ON job.id = job_part.job_id
                 WHERE {CHOOSING})"
        ),
        [],
    )?)
}

/// Running Jobs [`JobRow::rejudged_by_new_profile`].
pub(crate) fn choosing_or_unjudged(connection: &Connection) -> Result<Vec<JobRow>, StoreError> {
    rows(
        connection,
        &format!("WHERE ({CHOOSING}) OR ({UNJUDGED}) ORDER BY id"),
        [],
    )
}

/// [`JobRow::unjudged`], in SQL over `job`.
const UNJUDGED: &str = "json_extract(job.body, '$.state') = 'running'
    AND json_extract(job.body, '$.choose_at') IS NULL
    AND json_extract(job.body, '$.stage') = 'search'
    AND json_array_length(job.body, '$.offered') > 0";

/// [`JobRow::unsearched`], in SQL over `job`. The last clause is `!fed`.
const UNSEARCHED: &str = "json_extract(job.body, '$.state') = 'running'
    AND json_extract(job.body, '$.choose_at') IS NULL
    AND json_extract(job.body, '$.stage') = 'search'
    AND (json_array_length(job.body, '$.offered') = 0
         OR json_extract(job.body, '$.found_by') IS NOT NULL)";

/// Whether a Job of the Title is [`JobRow::unsearched`]: a search asked for has not ended.
pub(crate) fn searching(connection: &Connection, title_id: &TitleId) -> Result<bool, StoreError> {
    Ok(connection
        .query_row(
            &format!("SELECT 1 FROM job WHERE title_id = ?1 AND {UNSEARCHED} LIMIT 1"),
            [title_id],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// [`JobRow::chosen`], in SQL over `job`.
const CHOSEN: &str = "json_extract(job.body, '$.state') = 'running'
    AND json_extract(job.body, '$.stage') IN ('fetch', 'process', 'place')
    AND json_extract(job.body, '$.release') IS NOT NULL";

/// Running Jobs a Feed's Release joins: choosing, [`JobRow::unjudged`],
/// [`JobRow::unsearched`] or [`JobRow::chosen`].
pub(crate) fn joinable(connection: &Connection) -> Result<Vec<JobRow>, StoreError> {
    rows(
        connection,
        &format!("WHERE ({CHOOSING}) OR ({UNJUDGED}) OR ({UNSEARCHED}) OR ({CHOSEN}) ORDER BY id"),
        [],
    )
}

impl JobRow {
    /// Its Releases came from a Feed: only these wait before choosing (BEHAVIORS.md 4.6).
    pub(crate) fn fed(&self) -> bool {
        !self.offered.is_empty() && self.found_by.is_none()
    }

    /// A Feed started it and the worker has not yet written what it judged.
    pub(crate) fn unjudged(&self) -> bool {
        self.job.state == JobState::Running
            && self.job.stage == Stage::Search
            && self.job.choose_at.is_none()
            && self.fed()
    }

    /// Choosing or [`JobRow::unjudged`]: what a new Profile judges again at once.
    pub(crate) fn rejudged_by_new_profile(&self) -> bool {
        self.job.choosing() || self.unjudged()
    }

    /// At Search, yet to judge, and no Feed started it: a Feed's Releases join `from_feed`.
    pub(crate) fn unsearched(&self) -> bool {
        self.job.state == JobState::Running
            && self.job.stage == Stage::Search
            && self.job.choose_at.is_none()
            && !self.fed()
    }

    /// Downloading or placing its Release: a Feed's Releases become its `alternatives`.
    pub(crate) fn chosen(&self) -> bool {
        self.job.state == JobState::Running
            && matches!(self.job.stage, Stage::Fetch | Stage::Process | Stage::Place)
            && self.release.is_some()
    }
}

/// Adds `releases` to what a Feed offered the Job while it is [`JobRow::unjudged`], to its
/// `from_feed` while [`JobRow::unsearched`], or to its `alternatives` while
/// [`JobRow::chosen`]; answers whether it still was one. A worker that read them before
/// this sees them moved ([`offered_moved`]) and judges again. `alternatives` stay best first
/// by `ranks`, unranked last; past [`ALTERNATIVES_KEPT`] the worst go, whichever came first.
pub(crate) fn offer(
    connection: &Connection,
    job_id: &JobId,
    releases: &[Release],
    ranks: &HashMap<ReleaseId, Rank>,
) -> Result<bool, StoreError> {
    let row = get(connection, job_id)?;
    let chosen = row.chosen();
    let unsearched = row.unsearched();
    let list = if chosen {
        row.alternatives
    } else if row.unjudged() {
        row.offered
    } else if unsearched {
        row.from_feed
    } else {
        return Ok(false);
    };
    let mut added = list.clone();
    add_unknown(&mut added, releases.iter().cloned());
    if chosen {
        added.sort_by(|a, b| ranks.get(&b.id).cmp(&ranks.get(&a.id)));
        added.truncate(ALTERNATIVES_KEPT);
    }
    let ids = |list: &[Release]| list.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
    if ids(&added) != ids(&list) {
        let mut record = read(connection, job_id)?;
        if chosen {
            let new = (added.iter()).filter(|new| !list.iter().any(|known| known.id == new.id));
            record.newly_offered.extend(new.map(|new| new.id.clone()));
            record.alternatives = added;
        } else if unsearched {
            record.from_feed = added;
        } else {
            record.offered = added;
        }
        write(connection, &record)?;
    }
    Ok(true)
}

/// Takes `judged` from the Job's `newly_offered`.
pub(crate) fn judged_offers(
    connection: &Connection,
    job_id: &JobId,
    judged: &[ReleaseId],
) -> Result<(), StoreError> {
    let mut record = read(connection, job_id)?;
    record.newly_offered.retain(|id| !judged.contains(id));
    write(connection, &record)
}

/// Adds each of `releases` that `list` does not hold yet.
fn add_unknown(list: &mut Vec<Release>, releases: impl IntoIterator<Item = Release>) {
    for release in releases {
        if !list.iter().any(|known| known.id == release.id) {
            list.push(release);
        }
    }
}

/// Ended Jobs that placed and still hold `alternatives`: each is to be judged as a Feed's
/// Release against what is now held, then forgotten ([`forget_alternatives`]). Those of one
/// with a Part flagged [`TitleFlag::SearchAgain`] are forgotten here: that search finds them.
pub(crate) fn left_alternatives(
    connection: &Connection,
) -> Result<Vec<(JobId, Vec<Release>)>, StoreError> {
    let left = rows(
        connection,
        "WHERE json_extract(body, '$.state') != ?1
           AND json_array_length(body, '$.alternatives') > 0 ORDER BY id",
        [JobState::Running.as_str()],
    )?;
    if left.is_empty() {
        return Ok(Vec::new());
    }
    let flagged: HashSet<PartId> = (want::flagged(connection, TitleFlag::SearchAgain)?)
        .into_iter()
        .flat_map(|(_, parts)| parts)
        .collect();
    let (searched, judged): (Vec<JobRow>, Vec<JobRow>) = (left.into_iter())
        .partition(|row| row.job.part_ids.iter().any(|part| flagged.contains(part)));
    for row in searched {
        forget_alternatives(connection, &row.job.id)?;
    }
    Ok((judged.into_iter())
        .map(|row| (row.job.id, row.alternatives))
        .collect())
}

/// Clears an ended Job's `alternatives` once they are judged.
pub(crate) fn forget_alternatives(
    connection: &Connection,
    job_id: &JobId,
) -> Result<(), StoreError> {
    let mut record = read(connection, job_id)?;
    record.alternatives.clear();
    write(connection, &record)
}

/// Asks the worker to cancel the running Job's Download, for `by`; `false` when it was
/// asked already.
pub(crate) fn ask_cancel(
    connection: &Connection,
    job_id: &JobId,
    by: String,
) -> Result<(Job, bool), StoreError> {
    let mut record = read(connection, job_id)?;
    let id = record.client_download_id.clone();
    // Its Release chosen, not in the client yet: a Shadow choice never will be.
    let on_its_way = record.stage == Stage::Fetch && record.shadowed_at.is_none();
    if record.state != JobState::Running || (id.is_none() && !on_its_way) {
        return Err(StoreError::Conflict(format!(
            "job {job_id} has no download to cancel"
        )));
    }
    if record
        .cancel
        .as_ref()
        .is_some_and(|cancel| cancel.client_download_id == id)
    {
        return Ok((get(connection, job_id)?.job, false));
    }
    record.cancel = Some(DownloadCancel {
        client_download_id: id,
        by,
        pick: None,
    });
    let parts = get(connection, job_id)?.job.part_ids;
    // What comes next is the person's to ask (BEHAVIORS.md 5.15), also when a Feed brought the
    // Download before the Part's own search.
    for part_id in &parts {
        want::set_asked(connection, part_id, false)?;
    }
    // A canceled pick is no longer the person's choice. Only a Part with no file carries the
    // pick's mark; a held file keeps its own.
    if record.picked {
        record.picked = false;
        want::set_picked(connection, &fileless(connection, &parts)?, false)?;
    }
    write(connection, &record)?;
    Ok((get(connection, job_id)?.job, true))
}

/// Drops a cancel whose Download completed before the worker read it.
pub(crate) fn forget_cancel(connection: &Connection, job_id: &JobId) -> Result<(), StoreError> {
    let mut record = read(connection, job_id)?;
    record.cancel = None;
    write(connection, &record)
}

/// A person or an agent asked for a search while the Feed's Job waits to choose or to judge:
/// what the Feed offered moves to `from_feed`, so it searches now and chooses at once among
/// what it finds, the Feed's Releases and what it collected. A Tracker's search often does
/// not list a new Release yet, and a Feed shows it once. Answers whether it was such
/// a Job.
pub(crate) fn ask(connection: &Connection, job_id: &JobId) -> Result<bool, StoreError> {
    let row = get(connection, job_id)?;
    let waiting = row.job.choosing() || row.unjudged();
    if !waiting || !row.fed() {
        return Ok(false);
    }
    let mut record = read(connection, job_id)?;
    record.followed_only = false;
    record.from_feed.append(&mut record.offered);
    write(connection, &record)?;
    Ok(true)
}

/// The Title is asked for: a search of it under way that leaves out the Trackers whose Feed is
/// off asks every one, again if it has asked already ([`offered_moved`]). `only`: its Jobs that
/// hold one of these Parts.
pub(crate) fn ask_every(
    connection: &Connection,
    title_id: &TitleId,
    only: Option<&HashSet<PartId>>,
) -> Result<(), StoreError> {
    for row in running(connection)? {
        let searching = row.unsearched() && row.offered.is_empty();
        let asked = row.job.title_id == *title_id && row.job.holds_any(only);
        if asked && row.followed_only && searching {
            let mut record = read(connection, &row.job.id)?;
            record.followed_only = false;
            write(connection, &record)?;
        }
    }
    Ok(())
}

/// Forgets the Title's picks for an ask for the best again, but a running pick's: its Job
/// marks its Parts picked again when it places, so the mark stays while it runs. A recorded
/// Shadow choice places nothing: it stands for the file, and is forgotten like one. `only`: the
/// picks of these Parts.
pub(crate) fn forget_picks(
    connection: &Connection,
    title_id: &TitleId,
    only: Option<&HashSet<PartId>>,
) -> Result<(), StoreError> {
    let mut kept = HashSet::new();
    for row in running(connection)? {
        if row.job.title_id != *title_id || !row.job.picked || !row.job.holds_any(only) {
            continue;
        }
        let mut record = read(connection, &row.job.id)?;
        if record.is_shadow_choice() {
            record.picked = false;
            write(connection, &record)?;
        } else {
            kept.extend(row.job.part_ids);
        }
    }
    let mut forgotten = want::picked(connection, title_id)?;
    forgotten.retain(|id| !kept.contains(id) && only.is_none_or(|only| only.contains(id)));
    want::set_picked(connection, &forgotten, false)
}

/// Whether what a Feed offered the Job, or brought it to judge with its search, or whom it asks,
/// moved since they were read. Read in the writing transaction.
pub(crate) fn offered_moved(
    connection: &Connection,
    job_id: &JobId,
    read_offered: &[Release],
    read_from_feed: &[Release],
    read_followed_only: bool,
) -> Result<bool, StoreError> {
    let stored = read(connection, job_id)?;
    let moved = |stored: &[Release], read: &[Release]| {
        stored.len() != read.len() || stored.iter().zip(read).any(|(a, b)| a.id != b.id)
    };
    Ok(moved(&stored.offered, read_offered)
        || moved(&stored.from_feed, read_from_feed)
        || stored.followed_only != read_followed_only)
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::MediaPathId;
    use bowerbird_core::{DownloadLink, ExternalIds, InfoHash, LibraryPath};
    use bowerbird_wants::testing;

    use super::*;

    fn release(name: &str) -> Release {
        let indexer = IndexerId::new("tracker");
        Release {
            id: ReleaseId::of(&indexer, name),
            indexer_id: indexer,
            name: name.into(),
            link: DownloadLink::marked("magnet:?", &bowerbird_core::Access::default()),
            bytes: Some(8_000_000_000),
            seeders: Some(12),
            peers: Some(15),
            published_at: Some("2026-12-11T10:00:00Z".into()),
            ids: ExternalIds::default(),
            info_url: None,
            info_hash: Some("0123456789abcdef0123456789abcdef01234567".parse().unwrap()),
            category_language: None,
            added_dub: None,
            category: None,
            site_id: None,
        }
    }

    #[test]
    fn a_replaced_path_is_one_file_per_media_path() {
        let file = |media_path: &str| ReplacedFile {
            media_path_id: Some(MediaPathId::new(media_path)),
            path: LibraryPath::new("Show/Season 01/Show - S01E01-E02.mkv"),
            quality: Quality::default(),
            bytes: 1,
        };
        let mut replaced = Vec::new();
        add_replaced(&mut replaced, file("tv"));
        add_replaced(&mut replaced, file("tv"));
        add_replaced(&mut replaced, file("tv-4k"));
        assert_eq!(replaced, vec![file("tv"), file("tv-4k")]);
    }

    /// A stored step of a choosing Job, as the kept store holds it, reads back and is written
    /// again under the same stored name.
    #[test]
    fn a_kept_choosing_step_reads_and_keeps_its_stored_name() {
        let body = r#"{"id":"step_result_0VdiYHxRNZ87wngKF","job_id":"job_0VdiYHxQU2XywSZjz","stage":"decide","step":"rule chain","outcome":"accepted","reason":"made up","error_kind":"unavailable","release_name":"Salt.Meridian.2021.1080p.WEB-DL-GRP","detail":{"name":"collecting","choose_at":"2026-12-13T05:00:00Z","releases":2,"best":"Salt.Meridian.2021.1080p.BluRay-GRP","level_name":"Level 1, 1080p"},"happened_at":"2026-12-13T20:46:54Z"}"#;
        let step: StepRecord = record::decode("step_result", "kept", body).unwrap();
        let Some(detail @ StepDetail::Choosing { releases: 2, .. }) = &step.step.detail else {
            panic!("{:?}", step.step.detail);
        };
        assert_eq!(serde_json::to_value(detail).unwrap()["name"], "collecting");
    }

    /// A downloading Job's full list of alternatives keeps the best by rank. A better
    /// newcomer replaces the worst kept; a worse one is not kept; one no longer ranked goes
    /// first.
    #[tokio::test]
    async fn a_full_list_of_alternatives_keeps_the_best() {
        let dir = tempfile::tempdir().unwrap();
        let store = testing::store(&dir);
        let names = store
            .call(|c| {
                let (id, _) = started(c)?;
                let mut record = read(c, &id)?;
                record.stage = Stage::Fetch;
                record.release = Some(release("Dune.Taken"));
                record.alternatives = (0..ALTERNATIVES_KEPT)
                    .map(|n| release(&format!("Dune.Kept{n:02}")))
                    .collect();
                write(c, &record)?;
                // The revision ranks them, higher first; the last kept is not ranked.
                let rank = |release: &Release, revision: u8| {
                    let rank = Rank {
                        level: 0,
                        score: bowerbird_core::Score::default(),
                        bytes_per_hour: None,
                        revision,
                        seeders: Some(12),
                        release_id: release.id.clone(),
                    };
                    (release.id.clone(), rank)
                };
                let kept = &record.alternatives;
                let mut ranks: HashMap<ReleaseId, Rank> = (kept.iter().enumerate())
                    .take(ALTERNATIVES_KEPT - 1)
                    .map(|(n, kept)| rank(kept, u8::try_from(n + 1).unwrap()))
                    .collect();
                let (better, worse) = (release("Dune.Better"), release("Dune.Worse"));
                ranks.extend([rank(&better, 100), rank(&worse, 0)]);
                assert!(offer(c, &id, &[worse, better], &ranks)?);
                Ok(read(c, &id)?.alternatives)
            })
            .await
            .unwrap();
        let names: Vec<&str> = names.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names.len(), ALTERNATIVES_KEPT);
        assert_eq!(names[..2], ["Dune.Better", "Dune.Kept18"]);
        assert_eq!(names.last(), Some(&"Dune.Kept00"));
        assert!(!names.contains(&"Dune.Worse") && !names.contains(&"Dune.Kept19"));
    }

    fn ranking() -> Ranking {
        let (id, profile) = bowerbird_profiles::shipped_profiles()
            .into_iter()
            .next()
            .unwrap();
        Ranking {
            profile: CompiledProfile::new(&id, &profile).unwrap(),
            kind: Kind::Film,
            languages: Languages::default(),
            order: TrackerOrder::default(),
        }
    }

    fn transition(stage: Stage) -> Transition {
        Transition {
            stage,
            state: JobState::Running,
            part_state: PartState::Searching,
            release: None,
            client_download_id: None,
            client: DownloadClientKind::default(),
            client_address: None,
            steps: Vec::new(),
            events: Vec::new(),
            parts: None,
            media_files: Vec::new(),
            retire: false,
            placed_in: None,
            unconfirmed: BTreeMap::new(),
            judged: JudgedFiles::default(),
            refused: None,
            let_go: false,
            collect: None,
            seed_out: None,
            alternatives: Alternatives::Keep,
            starts: None,
            warning: None,
            shadowed: false,
            put_off: None,
            link_tries: None,
            no_room: None,
            listed: false,
            torrent_name: None,
            waits_with: None,
            owed: None,
        }
    }

    /// A running Job for a new film's one Part, offered one Release.
    fn started(c: &mut Connection) -> Result<(JobId, PartId), StoreError> {
        let ids = ExternalIds::default();
        let (title_id, _) = want::title_for(c, Kind::Film, "Dune", Some(2021), &ids)?.unwrap();
        let part_id = want::film_part(c, &title_id)?;
        let parts = [vec![part_id.clone()]];
        let jobs = start(
            c,
            &title_id,
            &parts,
            &[release("Dune.Offered")],
            Asks::Every,
        )?;
        Ok((jobs[0].id.clone(), part_id))
    }

    /// Fetches `release` as `client_id` at `grabbed`, places one file at `placed`, then
    /// deletes every Job: the file is all that is left.
    async fn placed_then_pruned(
        release: Release,
        client_id: &'static str,
        grabbed: i64,
        placed: i64,
    ) -> bowerbird_library::MediaFile {
        let dir = tempfile::tempdir().unwrap();
        testing::store(&dir)
            .call(move |c| {
                let (id, part_id) = started(c)?;
                let client_download_id = Some(ClientDownloadId::new(client_id));
                let fetched = Transition {
                    release: Some(release),
                    client_download_id: client_download_id.clone(),
                    torrent_name: Some("Dune 2021 [GRP]".into()),
                    part_state: PartState::Downloading,
                    ..transition(Stage::Fetch)
                };
                apply(c, &get(c, &id)?.job, fetched, None, grabbed)?;
                let file = NewMediaFile::new(
                    part_id.clone(),
                    MediaPathId::new("movies"),
                    LibraryPath::new("Dune (2021)/Dune.2021.1080p.WEB-DL-GRP.mkv"),
                    8_000_000_000,
                );
                // Place states the same Download again: the grab keeps its time.
                let ended = Transition {
                    state: JobState::Succeeded,
                    part_state: PartState::Available,
                    client_download_id,
                    media_files: vec![file],
                    ..transition(Stage::Place)
                };
                apply(c, &get(c, &id)?.job, ended, None, placed)?;
                c.execute_batch("DELETE FROM step_result; DELETE FROM job_part; DELETE FROM job;")?;
                Ok(media_file::live(c, &part_id)?.remove(0))
            })
            .await
            .unwrap()
    }

    /// A placed file keeps its Release, Tracker, info hash, details page and grab time
    /// once its Job is gone.
    #[tokio::test]
    async fn a_placed_file_keeps_where_it_came_from_after_its_job_is_pruned() {
        let release = Release {
            info_url: Some("https://tracker.example/details/42".into()),
            site_id: Some("42".into()),
            bytes: Some(9_000_000_000),
            ..release("Dune.2021.1080p.WEB-DL-GRP")
        };
        let file = placed_then_pruned(release, "client-id", 1_781_258_115, 1_781_260_000).await;
        assert_eq!(
            file.release_name.as_deref(),
            Some("Dune.2021.1080p.WEB-DL-GRP")
        );
        assert_eq!(file.indexer_id, Some(IndexerId::new("tracker")));
        assert_eq!(
            file.info_hash.as_ref().map(InfoHash::as_str),
            Some("0123456789abcdef0123456789abcdef01234567"),
            "the tracker's hash, not the client's id"
        );
        assert_eq!(
            file.info_url.as_deref(),
            Some("https://tracker.example/details/42")
        );
        assert_eq!(
            file.grabbed_at,
            Some(date::timestamp(1_781_258_115)),
            "when Fetch added it, not when it was placed"
        );
        assert_eq!(file.site_id.as_deref(), Some("42"));
        assert_eq!(file.release_bytes, Some(9_000_000_000));
        assert_eq!(file.torrent_name.as_deref(), Some("Dune 2021 [GRP]"));
    }

    /// A Tracker that states no hash: a torrent client's id for the Download is it.
    #[tokio::test]
    async fn a_placed_file_takes_its_info_hash_from_the_client_when_the_tracker_gave_none() {
        let hash = "89abcdef0123456789abcdef0123456789abcdef";
        let unhashed = Release {
            info_hash: None,
            ..release("Dune.2021.1080p.WEB-DL-GRP")
        };
        let file = placed_then_pruned(unhashed.clone(), hash, 1, 2).await;
        assert_eq!(file.info_hash.as_ref().map(InfoHash::as_str), Some(hash));
        let file = placed_then_pruned(unhashed, "not-a-hash", 1, 2).await;
        assert_eq!(file.info_hash, None, "another client's id is no hash");
        assert_eq!(file.info_url, None);
    }

    /// A cancel reads back as stored, and a record without one has none.
    #[tokio::test]
    async fn a_download_cancel_reads_back_and_an_older_record_has_none() {
        let dir = tempfile::tempdir().unwrap();
        let store = testing::store(&dir);
        let (older, asked) = store
            .call(|c| {
                let (id, _) = started(c)?;
                let older = read(c, &id)?;
                c.execute(
                    r#"UPDATE job SET body = json_set(body, '$.cancel',
                           json('{"client_download_id": "fake-1", "by": "user_x"}'))
                       WHERE id = ?1"#,
                    [&id],
                )?;
                Ok((older, read(c, &id)?))
            })
            .await
            .unwrap();
        assert_eq!(older.cancel, None);
        let cancel = DownloadCancel {
            client_download_id: Some(ClientDownloadId::new("fake-1")),
            by: "user_x".into(),
            pick: None,
        };
        assert_eq!(asked.cancel, Some(cancel));
    }

    /// A Job recorded by an older build has no `replaced_files` and still reads.
    #[tokio::test]
    async fn an_older_job_record_reads() {
        let dir = tempfile::tempdir().unwrap();
        let store = testing::store(&dir);
        let record = store
            .call(|c| {
                let (id, _) = started(c)?;
                c.execute(
                    "UPDATE job SET body = json_remove(body, '$.replaced_files') WHERE id = ?1",
                    [&id],
                )?;
                read(c, &id)
            })
            .await
            .unwrap();
        assert!(record.replaced_files.is_empty());
    }

    /// A Failed Job stored before `placed`, seeding a Download it placed from, still holds it
    /// for its Title once it stops seeding.
    #[tokio::test]
    async fn an_older_seeding_job_holds_its_download_after_seeding() {
        let dir = tempfile::tempdir().unwrap();
        let store = testing::store(&dir);
        let (older, holders) = store
            .call(|c| {
                let (id, _) = started(c)?;
                c.execute(
                    "UPDATE job SET body = json_remove(json_set(body, '$.state', 'failed',
                         '$.client_download_id', 'abc',
                         '$.seeding_since', '2026-12-14T10:00:00Z'), '$.placed')
                     WHERE id = ?1",
                    [&id],
                )?;
                let older = read(c, &id)?;
                let download = ClientDownloadId::new("abc");
                stop_seeding(c, &id, &download, Hold::Own, None)?;
                Ok((older, download_holders(c, &download)?))
            })
            .await
            .unwrap();
        assert!(!older.placed);
        let placed: Vec<_> = holders.iter().map(DownloadHolder::placed_as).collect();
        assert_eq!(placed, [Some(OtherTitleHolds::Placed)]);
        assert!(!holders[0].in_client());
    }

    /// A Shadow choice's `shadowed_at` and `shadowed_over` read back; a record written before
    /// Shadow has neither. One decided over no file says so.
    #[tokio::test]
    async fn a_shadow_choice_reads_back_and_an_older_record_has_none() {
        let dir = tempfile::tempdir().unwrap();
        let store = testing::store(&dir);
        let (older, shadowed, decided) = store
            .call(|c| {
                let (id, _) = started(c)?;
                let older = read(c, &id)?;
                let set = |body: &str| {
                    let sql = format!("UPDATE job SET body = json_set(body, {body}) WHERE id = ?1");
                    c.execute(&sql, [&id])?;
                    read(c, &id)
                };
                let shadowed = set(r#"'$.shadowed_at', '2026-12-14T10:00:00Z',
                       '$.shadowed_over', json('["media_file_0VdmV2s9Qk3RtYbZa"]')"#)?;
                let decided = set(r#"'$.shadowed_at', NULL, '$.shadowed_over', json('[]')"#)?;
                Ok((older, shadowed, decided))
            })
            .await
            .unwrap();
        assert_eq!((older.shadowed_at, older.shadowed_over), (None, None));
        assert_eq!(
            (shadowed.shadowed_at, shadowed.shadowed_over),
            (
                Some("2026-12-14T10:00:00Z".to_owned()),
                Some(vec![
                    "media_file_0VdmV2s9Qk3RtYbZa"
                        .parse::<MediaFileId>()
                        .unwrap()
                ])
            )
        );
        assert_eq!(decided.shadowed_over, Some(Vec::new()));
    }

    /// A record without the key had no file list read at Fetch; a stored one reads back.
    #[tokio::test]
    async fn a_stored_listed_reads_back_and_an_older_record_has_none() {
        let dir = tempfile::tempdir().unwrap();
        let store = testing::store(&dir);
        let (older, listed) = store
            .call(|c| {
                let (id, _) = started(c)?;
                let older = read(c, &id)?;
                c.execute(
                    "UPDATE job SET body = json_set(body, '$.listed', 'hash-1') WHERE id = ?1",
                    [&id],
                )?;
                Ok((older, read(c, &id)?))
            })
            .await
            .unwrap();
        assert_eq!(older.listed, None);
        assert_eq!(listed.listed, Some(ClientDownloadId::new("hash-1")));
    }

    /// A record without the key waits on nothing; a stored wait reads back.
    #[tokio::test]
    async fn a_stored_put_off_reads_back_and_an_older_record_has_none() {
        let dir = tempfile::tempdir().unwrap();
        let store = testing::store(&dir);
        let (older, waiting) = store
            .call(|c| {
                let (id, _) = started(c)?;
                let older = read(c, &id)?;
                c.execute(
                    "UPDATE job SET body = json_set(body, '$.put_off', 'hash-1') WHERE id = ?1",
                    [&id],
                )?;
                Ok((older, read(c, &id)?))
            })
            .await
            .unwrap();
        assert_eq!(older.put_off, None);
        assert_eq!(waiting.put_off, Some(ClientDownloadId::new("hash-1")));
    }

    /// What a Job seeds out is read back after a restart in the shape it is stored,
    /// a `seed_rule` from an older build on it and its Release ignored, and gone once written.
    #[tokio::test]
    async fn a_download_seeding_out_reads_back() {
        let dir = tempfile::tempdir().unwrap();
        let store = testing::store(&dir);
        let (record, left) = store
            .call(|c| {
                let (id, _) = started(c)?;
                c.execute(
                    r#"UPDATE job SET body = json_set(body,
                         '$.release', json_set(json_extract(body, '$.offered[0]'),
                             '$.seed_rule', json('{"min_ratio": null, "min_hours": 72.0}')),
                         '$.seeding_out', json('[{
                         "client_download_id": "abc", "indexer_id": "tracker",
                         "seed_rule": {"min_ratio": null, "min_hours": 72.0},
                         "since": "2026-01-01T00:00:00Z"}]')) WHERE id = ?1"#,
                    [&id],
                )?;
                let record = read(c, &id)?;
                write(c, &record)?;
                let left: bool = c.query_row(
                    "SELECT json_extract(body, '$.seeding_out[0].seed_rule') IS NOT NULL
                         OR json_extract(body, '$.release.seed_rule') IS NOT NULL
                     FROM job WHERE id = ?1",
                    [&id],
                    |row| row.get(0),
                )?;
                Ok((record, left))
            })
            .await
            .unwrap();
        assert!(record.release.is_some());
        assert_eq!(
            record.seeding_out,
            [SeedingOut {
                client_download_id: ClientDownloadId::new("abc"),
                indexer_id: IndexerId::new("tracker"),
                release_name: None,
                since: date::seconds("2026-01-01T00:00:00Z").unwrap(),
                removal_unanswered: false,
                unplaced: false,
                no_room: None,
                cross_seed: None,
                to_fetch: None,
            }]
        );
        assert!(!left);
    }

    /// A Job seeds out one Download twice, refused under two Trackers' rules. Each
    /// entry is its own hold, and letting go of one leaves the other.
    #[tokio::test]
    async fn each_entry_a_job_seeds_out_holds_the_download_on_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let store = testing::store(&dir);
        let first = date::seconds("2026-01-01T00:00:00Z").unwrap();
        let second = date::seconds("2026-01-02T00:00:00Z").unwrap();
        let (holders, left, last) = store
            .call(move |c| {
                let (id, _) = started(c)?;
                c.execute(
                    r#"UPDATE job SET body = json_set(body, '$.state', 'failed',
                         '$.seeding_out', json('[
                         {"client_download_id": "abc", "indexer_id": "one",
                          "since": "2026-01-01T00:00:00Z"},
                         {"client_download_id": "abc", "indexer_id": "two",
                          "since": "2026-01-02T00:00:00Z"}]')) WHERE id = ?1"#,
                    [&id],
                )?;
                let abc = ClientDownloadId::new("abc");
                let holds = |c: &Connection| -> Result<Vec<_>, StoreError> {
                    let holders = download_holders(c, &abc)?;
                    Ok(holders.into_iter().map(|holder| holder.hold).collect())
                };
                let holders = holds(c)?;
                stop_seeding(c, &id, &abc, Hold::SeedingOut(first), None)?;
                let left = read(c, &id)?.seeding_out;
                let last = holds(c)?;
                Ok((holders, left, last))
            })
            .await
            .unwrap();
        assert_eq!(
            holders,
            [Hold::SeedingOut(first), Hold::SeedingOut(second)],
            "each entry holds it"
        );
        assert_eq!(left.len(), 1, "{left:?}");
        assert_eq!(left[0].indexer_id, IndexerId::new("two"));
        assert_eq!(last, [Hold::SeedingOut(second)], "the last entry holds it");
    }

    /// Which Releases the client still has: the one a Job placed from while it seeds, and the
    /// one it let go of with files unplaced.
    #[tokio::test]
    async fn a_release_is_in_the_client_while_its_job_holds_its_download() {
        let hash = "0123456789abcdef0123456789abcdef01234567";
        let own = |since: &str| format!(r#"{{"client_download_id": "{hash}"{since}}}"#);
        let out = |name: &str, more: &str| {
            format!(
                r#"{{"seeding_out": [{{"client_download_id": "{hash}", "indexer_id": "tracker",
                     "release_name": "{name}", "since": "2026-01-01T00:00:00Z"{more}}}]}}"#
            )
        };
        let cases = [
            (
                "seeding",
                own(r#", "seeding_since": "2026-01-01T00:00:00Z""#),
                true,
            ),
            ("no longer seeding", own(""), false),
            ("let go of", out("Dune.Taken", ""), true),
            (
                "let go of before this release",
                out("Dune.Earlier", ""),
                false,
            ),
            (
                "being removed",
                out("Dune.Taken", r#", "removal_unanswered": true"#),
                false,
            ),
        ];
        for (case, holds, expected) in cases {
            let dir = tempfile::tempdir().unwrap();
            let store = testing::store(&dir);
            let releases = store
                .call(move |c| {
                    let (id, _) = started(c)?;
                    let mut record = read(c, &id)?;
                    record.release = Some(Release {
                        indexer_id: IndexerId::new("tracker"),
                        info_hash: None,
                        ..release("Dune.Taken")
                    });
                    write(c, &record)?;
                    c.execute(
                        "UPDATE job SET body = json_patch(body, ?2) WHERE id = ?1",
                        (&id, &holds),
                    )?;
                    in_client(c, &record.title_id)
                })
                .await
                .unwrap();
            let hashes: Vec<Option<InfoHash>> = (releases.into_iter())
                .map(|kept| PlacedFrom::in_client(kept).info_hash)
                .collect();
            let known: &[Option<InfoHash>] = if expected {
                &[Some(hash.parse().unwrap())]
            } else {
                &[]
            };
            assert_eq!(hashes, known, "{case}");
        }
    }

    #[tokio::test]
    async fn a_job_reads_back_after_a_restart_with_its_release_and_steps_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let chosen = release("Dune.2021.2160p.WEB-DL-GRP");
        let store = testing::store(&dir);
        let (job, steps_written) = store
            .call(move |c| {
                let (id, _) = started(c)?;
                let job = get(c, &id)?.job;
                let mut search =
                    NewStepResult::new(Stage::Search, "indexer tracker", StepOutcome::Ok, "1");
                search.detail = Some(Box::new(StepDetail::Searched {
                    indexer_ids: vec![IndexerId::new("tracker")],
                    releases: 1,
                    feed: false,
                    terms: None,
                    failed: None,
                }));
                let mut choose =
                    NewStepResult::new(Stage::Decide, "choose", StepOutcome::Accepted, "best");
                choose.release_name = Some(chosen.name.clone());
                let error = OperationError::new(ErrorKind::Unavailable, "connection refused");
                let failed = NewStepResult::failed(Stage::Fetch, "client", error);
                let fetching = Transition {
                    release: Some(chosen),
                    client_download_id: Some(ClientDownloadId::new("abc")),
                    steps: vec![search, choose, failed],
                    ..transition(Stage::Fetch)
                };
                apply(c, &job, fetching, None, 1_781_258_115)?;
                Ok((read(c, &id)?, steps(c, &id)?))
            })
            .await
            .unwrap();
        drop(store);

        let id = job.id.clone();
        let (after, steps_after) = testing::store(&dir)
            .call(move |c| Ok((read(c, &id)?, steps(c, &id)?)))
            .await
            .unwrap();
        assert_eq!(after, job);
        assert_eq!(after.release, Some(release("Dune.2021.2160p.WEB-DL-GRP")));
        assert!(
            after.offered.is_empty(),
            "a choice forgets what was offered"
        );
        assert_eq!(after.client_download_id, Some(ClientDownloadId::new("abc")));
        assert_eq!(after.updated_at, "2026-06-12T09:55:15Z");
        assert_eq!(steps_after, steps_written);
        let names: Vec<&str> = steps_after.iter().map(|step| step.step.as_str()).collect();
        assert_eq!(names, ["indexer tracker", "choose", "client"]);
        assert_eq!(steps_after[2].error_kind, Some(ErrorKind::Unavailable));
    }

    /// Retention's `trim_jobs`, which cannot see `StepDetail`, on the steps Decide writes.
    #[tokio::test]
    async fn a_trimmed_job_keeps_its_story_without_the_judged_releases() {
        let dir = tempfile::tempdir().unwrap();
        let ended_at = 1_781_258_115;
        let (job, steps) = testing::store(&dir)
            .call(move |c| {
                let (id, _) = started(c)?;
                let job = get(c, &id)?.job;
                let search =
                    NewStepResult::new(Stage::Search, "indexer tracker", StepOutcome::Ok, "2");
                let (profile_id, profile) = bowerbird_profiles::shipped_profiles()
                    .into_iter()
                    .next()
                    .unwrap();
                let profile =
                    bowerbird_profiles::CompiledProfile::new(&profile_id, &profile).unwrap();
                let judged = |name: &str, outcome| {
                    let judged = crate::decide::Judged {
                        release: release(name),
                        outcome,
                        reason: String::new(),
                        ruled_out: None,
                        decision: None,
                        held: Vec::new(),
                        readings: Vec::new(),
                        fit: None,
                        unmet: None,
                        lacked: None,
                        revision: 1,
                        spoken: bowerbird_core::Spoken {
                            language: bowerbird_core::Language::Original,
                            points: Some(100),
                            alone: true,
                        },
                        audio: vec![bowerbird_core::Language::Original],
                        quality: Quality::default(),
                        sized_over: 1,
                        measured: bowerbird_profiles::Measured {
                            bytes: None,
                            running: bowerbird_profiles::Running::known(120),
                            hdr_unread: false,
                        },
                        compared: Vec::new(),
                        score: bowerbird_core::Score::default(),
                        several_seasons: false,
                        waits: false,
                        same: Default::default(),
                    };
                    crate::engine::judged_step(&judged, &profile)
                };
                let mut choose =
                    NewStepResult::new(Stage::Decide, "choose", StepOutcome::Ok, "best of 2");
                choose.release_name = Some("Dune.Chosen".into());
                let placed = NewStepResult::new(Stage::Place, "placer", StepOutcome::Ok, "placed");
                let ended = Transition {
                    state: JobState::Succeeded,
                    steps: vec![
                        search,
                        judged("Dune.Chosen", StepOutcome::Accepted),
                        judged("Dune.Other", StepOutcome::Rejected),
                        choose,
                        placed,
                    ],
                    ..transition(Stage::Place)
                };
                apply(c, &job, ended, None, ended_at)?;
                let trimmed = bowerbird_wants::retention::trim_jobs(c, ended_at + 1, 500)?;
                assert_eq!(trimmed, 1);
                assert_eq!(
                    bowerbird_wants::retention::trim_jobs(c, ended_at + 1, 500)?,
                    0,
                    "nothing left to trim"
                );
                Ok((get(c, &id)?.job, super::steps(c, &id)?))
            })
            .await
            .unwrap();
        assert_eq!(job.state, JobState::Succeeded);
        let names: Vec<&str> = steps.iter().map(|step| step.step.as_str()).collect();
        assert_eq!(names, ["indexer tracker", "choose", "placer"]);
        assert_eq!(steps[1].release_name.as_deref(), Some("Dune.Chosen"));
    }

    #[tokio::test]
    async fn a_choosing_jobs_releases_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let kept = |name: &str, level: usize| Collected {
            release: release(name),
            published_at: 1_781_258_115,
            level,
            on_target: level == 0,
            bytes_per_hour: Some(4_000_000_000),
            hdr_preferred: false,
            quality: Quality::default(),
        };
        let releases = vec![kept("Dune.2021.1080p-B", 1), kept("Dune.2021.2160p-A", 0)];
        let store = testing::store(&dir);
        let written = releases.clone();
        let part_id = store
            .call(move |c| {
                let (id, part_id) = started(c)?;
                let job = get(c, &id)?.job;
                let choosing = Transition {
                    collect: Some(Collect {
                        choose_at: 1_781_300_000,
                        releases: written,
                        ranking: ranking(),
                    }),
                    ..transition(Stage::Decide)
                };
                apply(c, &job, choosing, None, 1_781_258_115)?;
                Ok(part_id)
            })
            .await
            .unwrap();
        drop(store);

        let (jobs, collected) = testing::store(&dir)
            .call(move |c| {
                Ok((
                    choosing_or_unjudged(c)?,
                    collected(c, &[part_id], &ranking())?,
                ))
            })
            .await
            .unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(
            jobs[0].job.choose_at.as_deref(),
            Some("2026-06-12T21:33:20Z")
        );
        assert_eq!(
            collected,
            [releases[1].clone(), releases[0].clone()],
            "best first"
        );
    }

    #[tokio::test]
    async fn a_release_kept_for_two_parts_reads_back_as_first_published_across_a_year() {
        let dir = tempfile::tempdir().unwrap();
        let kept = |published_at: i64| Collected {
            release: release("Dune.2021.2160p-A"),
            published_at,
            level: 0,
            on_target: true,
            bytes_per_hour: None,
            hdr_preferred: false,
            quality: Quality::default(),
        };
        let collected = testing::store(&dir)
            .call(move |c| {
                let (id, part_a) = started(c)?;
                let ids = ExternalIds::default();
                let (other, _) =
                    want::title_for(c, Kind::Film, "Arrival", Some(2016), &ids)?.unwrap();
                let part_b = want::film_part(c, &other)?;
                // 2026-01-01T00:00:00Z, then 2025-12-31T23:59:59Z.
                for (part, at) in [(&part_a, 1_767_225_600), (&part_b, 1_767_225_599)] {
                    let keep = Collect {
                        choose_at: 1_767_300_000,
                        releases: vec![kept(at)],
                        ranking: ranking(),
                    };
                    collect(c, &id, std::slice::from_ref(part), &keep)?;
                }
                collected(c, &[part_a, part_b], &ranking())
            })
            .await
            .unwrap();
        assert_eq!(collected, [kept(1_767_225_599)]);
    }
}
