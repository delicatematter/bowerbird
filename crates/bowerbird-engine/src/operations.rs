use std::collections::BTreeMap;

use bowerbird_core::id::{IndexerId, JobId, PartId, ProfileId, RefusalId, TitleId, WantId};
use bowerbird_core::{
    CallContext, ErrorKind, EventBus, Limit, NoInput, Offset, Operation, OperationError, Page,
    Part, PartNumber, Registry, RegistryError, Title, Want, WouldTake, date,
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

pub fn register(
    registry: &mut Registry,
    engine: &Engine,
    store: &Store,
) -> Result<(), RegistryError> {
    registry
        .register(WantSet {
            engine: engine.clone(),
        })?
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
        .register(WouldTakeList {
            store: store.clone(),
            shadow: engine.inner.settings.shadow,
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
    /// For each Part with Refusals: the acceptable Releases the Job that last gave up on
    /// one found and never tried. `refusal_clear` with `keep` tries them.
    pub untried: Vec<Untried>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Untried {
    pub part_id: PartId,
    pub release_names: Vec<String>,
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
                let refusals = refusal::list(c, &parts)?;
                let mut untried = Vec::new();
                for (part_id, refused) in refusal::refused(c, &parts)? {
                    let Some(newest) = refused.first() else {
                        continue;
                    };
                    let release_names = refusal::untried(c, &newest.job_id, &refused)?;
                    if !release_names.is_empty() {
                        untried.push(Untried {
                            part_id,
                            release_names,
                        });
                    }
                }
                untried.sort_by(|a, b| a.part_id.cmp(&b.part_id));
                Ok((refusals, untried))
            })
            .await?;
        let (refusals, untried) = refusals;
        Ok(RefusalListOutput { refusals, untried })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RefusalClearInput {
    pub part_id: PartId,
    /// Only this one; every Refusal of the Part when absent.
    #[serde(default)]
    pub refusal_id: Option<RefusalId>,
    /// Forget nothing: Decide still skips the Releases given up on, so the next search
    /// tries those `refusal_list` says were never tried. Only takes the Part out of
    /// needs_help.
    #[serde(default)]
    pub keep: bool,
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
        Decide may pick it again, and take the Part out of needs_help. With keep, forget none: \
        the next search tries the Releases refusal_list lists as untried. The worker searches \
        it again on its schedule; want_search does it now.";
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
            .call(move |c| {
                refusal::clear(c, &input.part_id, input.refusal_id.as_ref(), input.keep, by)
            })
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
    #[serde(default)]
    pub offset: Offset,
    #[serde(default)]
    pub limit: Limit,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct MatchAttemptListOutput {
    #[serde(flatten)]
    pub page: Page<MatchAttempt>,
    /// Titles a scan adopted that have no metadata yet; the worker matches them oldest
    /// first, at `engine.adopted_calls_per_minute`.
    pub adopted_waiting: u32,
    /// Of `adopted_waiting`, the ones whose name fits several Titles.
    pub adopted_needs_pick: u32,
    /// Titles in the Library with metadata and no Want: a scan's matched since, and every
    /// one a fulfilled Want left. Not a count of adopted Titles matched: once matched, a
    /// scan's Title and a Want's look alike.
    pub library_matched: u32,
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
        let filter = match_attempt::Filter {
            needs_pick: input.needs_pick,
            not_found: input.not_found,
            title_id: input.title_id,
            offset: input.offset.get(),
            limit: input.limit.get(),
        };
        let output = self
            .store
            .call(move |c| {
                let adopted = want::adopted_progress(c)?;
                let (match_attempts, total) = match_attempt::list(c, filter)?;
                Ok(MatchAttemptListOutput {
                    page: Page::new(match_attempts, total, input.offset),
                    adopted_waiting: adopted.waiting,
                    adopted_needs_pick: adopted.needs_pick,
                    library_matched: adopted.library_matched,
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
pub struct WantSetInput {
    pub want_id: WantId,
    /// The Profile to look for; its Title keeps it after the Want is gone.
    pub profile_id: ProfileId,
}

pub struct WantSet {
    engine: Engine,
}

impl Operation for WantSet {
    const NAME: &'static str = "want_set";
    const DESCRIPTION: &'static str = "Change a Want's Profile, and with it its Title's, in \
        effect at once: a choice being collected for is judged again under the new Profile, \
        and missing Parts are searched. A running download keeps going. For a Want already \
        fulfilled, its Title takes the Profile. want_changed says what it did.";
    type Input = WantSetInput;
    type Output = Want;

    async fn call(&self, _: CallContext, input: WantSetInput) -> Result<Want, OperationError> {
        self.engine
            .set_profile(input.want_id, input.profile_id)
            .await
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WantSearchInput {
    pub want_id: WantId,
    /// Take this Release by its name, as a Job's steps list it: one Job searches for it and
    /// judges it alone, and a season pack is taken even for one missing episode.
    #[serde(default)]
    pub release_name: Option<String>,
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
        in shadow mode, grab. The worker does the same on its own schedule. With release_name, \
        take that one Release by hand, e.g. a full season Bowerbird will not take for one \
        missing episode. Follow it with job_get.";
    type Input = WantSearchInput;
    type Output = WantSearchOutput;

    async fn call(
        &self,
        _: CallContext,
        input: WantSearchInput,
    ) -> Result<WantSearchOutput, OperationError> {
        let jobs = match input.release_name {
            Some(name) => self.engine.take(input.want_id, name).await?,
            None => self.engine.search(input.want_id).await?,
        };
        Ok(WantSearchOutput { jobs })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JobListInput {
    /// Only this Want's Jobs.
    #[serde(default)]
    pub want_id: Option<WantId>,
    /// Only this Title's Jobs.
    #[serde(default)]
    pub title_id: Option<TitleId>,
    /// Only Jobs in this state.
    #[serde(default)]
    pub state: Option<JobState>,
    #[serde(default)]
    pub offset: Offset,
    #[serde(default)]
    pub limit: Limit,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct JobListOutput {
    #[serde(flatten)]
    pub page: Page<JobSummary>,
}

/// A Job with what it is for, so a list can name it without reading each Title.
#[derive(Debug, Serialize, JsonSchema)]
pub struct JobSummary {
    #[serde(flatten)]
    pub job: Job,
    pub title: Title,
    /// Where its Parts sit in a show, in order; empty for a film.
    pub part_numbers: Vec<PartNumber>,
    /// Its Refusals, oldest first.
    pub refusals: Vec<job::JobRefusal>,
    /// It left a Part `needs_help`: a failed Job reads Needs help, else Missing.
    pub needs_help: bool,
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
        let refusals = job::refusals(connection, &job.id)?;
        let needs_help = job::left_needs_help(connection, &job.id)?;
        summaries.push(JobSummary {
            part_numbers: part_numbers(connection, &job.part_ids)?,
            job,
            title,
            refusals,
            needs_help,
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
        "List Jobs, last changed first, each with its Title and its Parts' season and number.";
    const READ_ONLY: bool = true;
    type Input = JobListInput;
    type Output = JobListOutput;

    async fn call(
        &self,
        _: CallContext,
        input: JobListInput,
    ) -> Result<JobListOutput, OperationError> {
        let filter = job::Filter {
            want_id: input.want_id,
            title_id: input.title_id,
            state: input.state,
            offset: input.offset.get(),
            limit: input.limit.get(),
        };
        let page = self
            .store
            .call(move |connection| {
                let (jobs, total) = job::list(connection, &filter)?;
                Ok(Page::new(summarize(connection, jobs)?, total, input.offset))
            })
            .await?;
        Ok(JobListOutput { page })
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
pub struct WouldTakeListInput {
    /// RFC 3339 in UTC, e.g. `2026-12-01T00:00:00Z`: only choices made since. Leave out for
    /// every one kept.
    #[serde(default)]
    pub since: Option<String>,
    #[serde(default)]
    pub offset: Offset,
    #[serde(default)]
    pub limit: Limit,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct WouldTakeListOutput {
    /// `engine.shadow`: off, nothing new is added.
    pub shadow: bool,
    #[serde(flatten)]
    pub page: Page<WouldTakeSummary>,
    /// What grabbing every one would have downloaded, by the Indexers' sizes.
    pub bytes: u64,
    pub by_level: BTreeMap<String, WouldTakeTotal>,
    pub by_indexer: BTreeMap<IndexerId, WouldTakeTotal>,
}

/// A shadowed Job's choice with what it was for, so a list can name it without reading
/// each Title.
#[derive(Debug, Serialize, JsonSchema)]
pub struct WouldTakeSummary {
    #[serde(flatten)]
    pub would_take: WouldTake,
    pub title: Title,
    /// None for an upgrade of what is on disk.
    pub want_id: Option<WantId>,
    /// Where its Parts sit in a show, in order; empty for a film.
    pub part_numbers: Vec<PartNumber>,
    pub indexer_id: IndexerId,
    /// The Release's size, when the Indexer gave one.
    pub bytes: Option<u64>,
}

#[derive(Debug, Default, Serialize, JsonSchema)]
pub struct WouldTakeTotal {
    pub jobs: u32,
    pub bytes: u64,
}

pub struct WouldTakeList {
    store: Store,
    shadow: bool,
}

impl Operation for WouldTakeList {
    const NAME: &'static str = "would_take_list";
    const DESCRIPTION: &'static str = "List what shadow mode would have grabbed: every \
        shadowed Job's choice (Release, Level, Quality, Indexer, size, when), for Wants and \
        upgrades alike, newest first, a page at a time, with totals by Level and by Indexer \
        and the bytes it would have downloaded. Give `since` to read one stretch of a shadow \
        run. Each choice is kept after its Part gets a file or its Want ends.";
    const READ_ONLY: bool = true;
    type Input = WouldTakeListInput;
    type Output = WouldTakeListOutput;

    async fn call(
        &self,
        _: CallContext,
        input: WouldTakeListInput,
    ) -> Result<WouldTakeListOutput, OperationError> {
        let since = match &input.since {
            None => None,
            Some(text) => Some(date::timestamp(date::seconds(text).ok_or_else(|| {
                OperationError::new(
                    ErrorKind::InvalidInput,
                    format!("since: {text:?} is not a time like 2026-12-01T00:00:00Z"),
                )
            })?)),
        };
        let (page, totals) = self
            .store
            .call(move |connection| {
                let (page, totals) = job::shadowed(
                    connection,
                    since.as_deref(),
                    input.offset.get(),
                    input.limit.get(),
                )?;
                let mut titles: BTreeMap<TitleId, Title> = BTreeMap::new();
                let mut summaries = Vec::with_capacity(page.len());
                for shadowed in page {
                    let title = match titles.get(&shadowed.title_id) {
                        Some(title) => title.clone(),
                        None => {
                            let title = want::title(connection, &shadowed.title_id)?;
                            titles.insert(shadowed.title_id.clone(), title.clone());
                            title
                        }
                    };
                    summaries.push(WouldTakeSummary {
                        part_numbers: part_numbers(connection, &shadowed.would_take.part_ids)?,
                        would_take: shadowed.would_take,
                        title,
                        want_id: shadowed.want_id,
                        indexer_id: shadowed.indexer_id,
                        bytes: shadowed.bytes,
                    });
                }
                Ok((summaries, totals))
            })
            .await?;
        let total = totals.iter().map(|group| group.jobs).sum();
        let mut output = WouldTakeListOutput {
            shadow: self.shadow,
            page: Page::new(page, total, input.offset),
            bytes: 0,
            by_level: BTreeMap::new(),
            by_indexer: BTreeMap::new(),
        };
        for group in totals {
            output.bytes += group.bytes;
            for total in [
                output.by_level.entry(group.level).or_default(),
                output.by_indexer.entry(group.indexer_id).or_default(),
            ] {
                total.jobs += group.jobs;
                total.bytes += group.bytes;
            }
        }
        Ok(output)
    }
}

/// Where Parts sit in a show, in order; empty for a film.
fn part_numbers(connection: &Connection, ids: &[PartId]) -> Result<Vec<PartNumber>, StoreError> {
    let mut numbers = Vec::new();
    for id in ids {
        let part = want::part(connection, id)?;
        if let (Some(season), Some(number)) = (part.season, part.number) {
            numbers.push(PartNumber { season, number });
        }
    }
    numbers.sort();
    Ok(numbers)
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
