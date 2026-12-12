use std::collections::BTreeMap;

use bowerbird_core::id::{JobId, PartId, RefusalId, TitleId, WantId};
use bowerbird_core::{
    CallContext, ErrorKind, EventBus, NoInput, Operation, OperationError, Part, PartNumber,
    Registry, RegistryError, Title,
};
use bowerbird_store::{Store, StoreError, want};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::engine::Engine;
use crate::feed::Feed;
use crate::job::{self, Job, JobState, StepResult};
use crate::match_attempt::{self, MatchAttempt};
use crate::refusal::{self, Refusal};

const MAX_LIMIT: u32 = 500;

pub fn register(
    registry: &mut Registry,
    engine: &Engine,
    store: &Store,
) -> Result<(), RegistryError> {
    registry
        .register(WantSearch {
            engine: engine.clone(),
        })?
        .register(FeedList {
            engine: engine.clone(),
        })?
        .register(JobList {
            store: store.clone(),
        })?
        .register(JobGet {
            store: store.clone(),
        })?
        .register(MatchAttemptList {
            store: store.clone(),
        })?
        .register(RefusalList {
            store: store.clone(),
        })?
        .register(RefusalClear {
            store: store.clone(),
            bus: engine.inner.bus.clone(),
        })?
        .register(TitleRemove {
            engine: engine.clone(),
        })?;
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RefusalListInput {
    /// One of `want_id` and `title_id`.
    #[serde(default)]
    pub want_id: Option<WantId>,
    #[serde(default)]
    pub title_id: Option<TitleId>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RefusalListOutput {
    /// Newest first.
    pub refusals: Vec<Refusal>,
}

pub struct RefusalList {
    store: Store,
}

impl Operation for RefusalList {
    const NAME: &'static str = "refusal_list";
    const DESCRIPTION: &'static str = "List the Releases given up on for a Title's Parts, \
        with why: a Download that failed, stalled or vanished, or held no video for the Part. \
        Decide skips them. Clear them with refusal_clear.";
    const READ_ONLY: bool = true;
    type Input = RefusalListInput;
    type Output = RefusalListOutput;

    async fn call(
        &self,
        _: CallContext,
        input: RefusalListInput,
    ) -> Result<RefusalListOutput, OperationError> {
        enum Of {
            Want(WantId),
            Title(TitleId),
        }
        let of = match (input.want_id, input.title_id) {
            (Some(want_id), None) => Of::Want(want_id),
            (None, Some(title_id)) => Of::Title(title_id),
            _ => {
                return Err(OperationError::new(
                    ErrorKind::InvalidInput,
                    "give one of want_id and title_id",
                ));
            }
        };
        let refusals = self
            .store
            .call(move |c| {
                let title_id = match of {
                    Of::Want(want_id) => want::get(c, &want_id)?.title.id,
                    Of::Title(title_id) => title_id,
                };
                let parts: Vec<PartId> = want::parts(c, &title_id)?
                    .into_iter()
                    .map(|part| part.id)
                    .collect();
                refusal::list(c, &parts)
            })
            .await?;
        Ok(RefusalListOutput { refusals })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RefusalClearInput {
    pub part_id: PartId,
    /// Only this one; every Refusal of the Part when absent.
    #[serde(default)]
    pub refusal_id: Option<RefusalId>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RefusalClearOutput {
    pub cleared: u32,
    pub part: Part,
}

pub struct RefusalClear {
    store: Store,
    bus: EventBus,
}

impl Operation for RefusalClear {
    const NAME: &'static str = "refusal_clear";
    const DESCRIPTION: &'static str = "Forget one or every refused Release of a Part, so \
        Decide may pick it again, and take the Part out of needs_help. The worker searches it \
        again on its schedule; want_search does it now.";
    type Input = RefusalClearInput;
    type Output = RefusalClearOutput;

    async fn call(
        &self,
        context: CallContext,
        input: RefusalClearInput,
    ) -> Result<RefusalClearOutput, OperationError> {
        let by = context.caller.to_string();
        let (cleared, part, logged) = self
            .store
            .call(move |c| refusal::clear(c, &input.part_id, input.refusal_id.as_ref(), by))
            .await?;
        if let Some(logged) = logged {
            self.bus.publish(logged);
        }
        Ok(RefusalClearOutput { cleared, part })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MatchAttemptListInput {
    /// Only Titles a scan adopted whose name fits several Titles.
    #[serde(default)]
    pub needs_pick: bool,
    /// Only Titles a scan adopted that the metadata source found nothing for, not those
    /// it failed to answer for: the worker asks again about those soon.
    #[serde(default)]
    pub not_found: bool,
    /// Only this Title's attempt, if it has one.
    #[serde(default)]
    pub title_id: Option<TitleId>,
    /// Skip this many; with `limit`, pages through the list.
    #[serde(default)]
    pub offset: u32,
    /// At most this many, up to 500. Default 100.
    #[serde(default = "default_limit")]
    pub limit: u32,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct MatchAttemptListOutput {
    pub match_attempts: Vec<MatchAttempt>,
    /// Match attempts across every page.
    pub total: u32,
    /// Titles a scan adopted that have no metadata yet; the worker matches them oldest
    /// first, at `engine.adopted_calls_per_minute`.
    pub adopted_waiting: u32,
    /// Of `adopted_waiting`, the ones whose name fits several Titles.
    pub adopted_needs_pick: u32,
    /// Titles in the Library with metadata and no Want: those matched so far, and any a
    /// fulfilled Want left.
    pub adopted_matched: u32,
}

pub struct MatchAttemptList {
    store: Store,
}

impl Operation for MatchAttemptList {
    const NAME: &'static str = "match_attempt_list";
    const DESCRIPTION: &'static str = "List the Titles the engine would not match to metadata \
        on its own, a pending Want's or one a library scan adopted, with why and the \
        candidates, and how many adopted Titles still wait for metadata. Pass a candidate's \
        tmdb_id to want_match, or for a Title with no Want to title_refresh.";
    const READ_ONLY: bool = true;
    type Input = MatchAttemptListInput;
    type Output = MatchAttemptListOutput;

    async fn call(
        &self,
        _: CallContext,
        input: MatchAttemptListInput,
    ) -> Result<MatchAttemptListOutput, OperationError> {
        if input.limit == 0 || input.limit > MAX_LIMIT {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("limit must be 1 to {MAX_LIMIT}"),
            ));
        }
        let filter = match_attempt::Filter {
            needs_pick: input.needs_pick,
            not_found: input.not_found,
            title_id: input.title_id,
            offset: input.offset,
            limit: input.limit,
        };
        let output = self
            .store
            .call(move |c| {
                let adopted = want::adopted_progress(c)?;
                let (match_attempts, total) = match_attempt::list(c, filter)?;
                Ok(MatchAttemptListOutput {
                    match_attempts,
                    total,
                    adopted_waiting: adopted.waiting,
                    adopted_needs_pick: adopted.needs_pick,
                    adopted_matched: adopted.matched,
                })
            })
            .await?;
        Ok(output)
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct FeedListOutput {
    /// One per Indexer in Config, by id.
    pub feeds: Vec<Feed>,
}

pub struct FeedList {
    engine: Engine,
}

impl Operation for FeedList {
    const NAME: &'static str = "feed_list";
    const DESCRIPTION: &'static str = "List each Indexer's Feed: whether the worker follows \
        it, when it last polled, how many new Releases that poll saw and matched, and whether \
        a gap is open (Releases may have been missed, so the comb is catching up).";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = FeedListOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<FeedListOutput, OperationError> {
        let feeds = self.engine.feeds().await?;
        Ok(FeedListOutput { feeds })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WantSearchInput {
    pub want_id: WantId,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct WantSearchOutput {
    /// One per Part started; Parts already being worked on are left out.
    pub jobs: Vec<Job>,
}

pub struct WantSearch {
    engine: Engine,
}

impl Operation for WantSearch {
    const NAME: &'static str = "want_search";
    const DESCRIPTION: &'static str = "Start a Job now for each missing Part of a Want, \
        and for each available Part whose Profile still wants better: search, decide and, unless \
        in shadow mode, grab. The worker does the same on its own schedule. Follow it with job_get.";
    type Input = WantSearchInput;
    type Output = WantSearchOutput;

    async fn call(
        &self,
        _: CallContext,
        input: WantSearchInput,
    ) -> Result<WantSearchOutput, OperationError> {
        let jobs = self.engine.search(input.want_id).await?;
        Ok(WantSearchOutput { jobs })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JobListInput {
    #[serde(default)]
    pub want_id: Option<WantId>,
    #[serde(default)]
    pub title_id: Option<TitleId>,
    #[serde(default)]
    pub state: Option<JobState>,
    /// Only Jobs older than this id; pass the last id of a page to get the next.
    #[serde(default)]
    pub before: Option<JobId>,
    /// At most this many, up to 500. Default 50.
    #[serde(default = "default_limit")]
    pub limit: u32,
}

fn default_limit() -> u32 {
    50
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct JobListOutput {
    pub jobs: Vec<JobSummary>,
}

/// A Job with what it is for, so a list can name it without reading each Title.
#[derive(Debug, Serialize, JsonSchema)]
pub struct JobSummary {
    #[serde(flatten)]
    pub job: Job,
    pub title: Title,
    /// Where its Parts sit in a show, in order; empty for a film.
    pub part_numbers: Vec<PartNumber>,
}

fn summarize(connection: &Connection, jobs: Vec<Job>) -> Result<Vec<JobSummary>, StoreError> {
    let mut titles: BTreeMap<TitleId, Title> = BTreeMap::new();
    let mut summaries = Vec::with_capacity(jobs.len());
    for job in jobs {
        let title = match titles.get(&job.title_id) {
            Some(title) => title.clone(),
            None => {
                let title = want::title(connection, &job.title_id)?;
                titles.insert(job.title_id.clone(), title.clone());
                title
            }
        };
        let mut part_numbers = Vec::new();
        for id in &job.part_ids {
            let part = want::part(connection, id)?;
            if let (Some(season), Some(number)) = (part.season, part.number) {
                part_numbers.push(PartNumber { season, number });
            }
        }
        part_numbers.sort();
        summaries.push(JobSummary {
            job,
            title,
            part_numbers,
        });
    }
    Ok(summaries)
}

pub struct JobList {
    store: Store,
}

impl Operation for JobList {
    const NAME: &'static str = "job_list";
    const DESCRIPTION: &'static str =
        "List Jobs, newest first, each with its Title and its Parts' season and number.";
    const READ_ONLY: bool = true;
    type Input = JobListInput;
    type Output = JobListOutput;

    async fn call(
        &self,
        _: CallContext,
        input: JobListInput,
    ) -> Result<JobListOutput, OperationError> {
        if input.limit == 0 || input.limit > MAX_LIMIT {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("limit must be 1 to {MAX_LIMIT}"),
            ));
        }
        let filter = job::Filter {
            want_id: input.want_id,
            title_id: input.title_id,
            state: input.state,
            before: input.before,
            limit: input.limit,
        };
        let jobs = self
            .store
            .call(move |connection| summarize(connection, job::list(connection, &filter)?))
            .await?;
        Ok(JobListOutput { jobs })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JobGetInput {
    pub job_id: JobId,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct JobGetOutput {
    pub job: Job,
    /// Every Step, in order: what each plugin did and why.
    pub steps: Vec<StepResult>,
}

pub struct JobGet {
    store: Store,
}

impl Operation for JobGet {
    const NAME: &'static str = "job_get";
    const DESCRIPTION: &'static str =
        "Get one Job with its step results: what each Step did and why.";
    const READ_ONLY: bool = true;
    type Input = JobGetInput;
    type Output = JobGetOutput;

    async fn call(
        &self,
        _: CallContext,
        input: JobGetInput,
    ) -> Result<JobGetOutput, OperationError> {
        let output = self
            .store
            .call(move |connection| {
                let job = job::get(connection, &input.job_id)?.job;
                let steps = job::steps(connection, &input.job_id)?;
                Ok(JobGetOutput { job, steps })
            })
            .await?;
        Ok(output)
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleRemoveInput {
    pub title_id: TitleId,
    /// Say what removing would do, change nothing.
    #[serde(default)]
    pub plan: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleRemoveOutput {
    pub title: Title,
    /// Its files on disk.
    pub files: u32,
    /// Whether removing deletes those files: only with `engine.delete_removed_files` on.
    /// Otherwise they stay on disk.
    pub deletes_files: bool,
    /// Files the Guard would not delete, each with why: shared with another Title, a
    /// symlink, outside its Root. They stay on disk for a person to clear.
    pub kept: Vec<String>,
    /// False for a plan.
    pub applied: bool,
}

pub struct TitleRemove {
    engine: Engine,
}

impl Operation for TitleRemove {
    const NAME: &'static str = "title_remove";
    const DESCRIPTION: &'static str = "Take a film or show out of the Library: it is hidden \
        from lists, its Want is cancelled, and a scan no longer takes its files in. Its files \
        are deleted only when engine.delete_removed_files is on; otherwise they stay on disk. \
        Call with plan: true first to tell the person which. want_add brings it back.";
    type Input = TitleRemoveInput;
    type Output = TitleRemoveOutput;

    async fn call(
        &self,
        _: CallContext,
        input: TitleRemoveInput,
    ) -> Result<TitleRemoveOutput, OperationError> {
        let commit = if input.plan {
            want::Commit::Plan
        } else {
            want::Commit::Apply
        };
        let removal = self.engine.remove_title(input.title_id, commit).await?;
        Ok(TitleRemoveOutput {
            title: removal.title,
            files: removal.files,
            deletes_files: removal.deletes_files,
            kept: removal.kept,
            applied: commit == want::Commit::Apply,
        })
    }
}
