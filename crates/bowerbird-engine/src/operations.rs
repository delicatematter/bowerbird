use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use crate::EngineSettings;
use bowerbird_auth::{CallerName, caller_names};
use bowerbird_core::SeedingRule;
use bowerbird_core::id::{
    IndexerId, JobId, MediaPathId, PartId, ProfileId, RefusalId, TitleId, WantId, WarningId,
};
use bowerbird_core::plugin::{
    ClientDownload, ClientDownloadId, ClientState, EpisodeOrder, Rating, ReleaseDates, Stuck,
};
use bowerbird_core::{
    CallContext, ErrorKind, EventBus, HdrSeen, JobOutcome, Kind, Language, LibraryPath, Limit,
    NoInput, NotSearched, Offset, Operation, OperationError, Page, Part, PartNumber, PartState,
    Quality, Registry, RegistryError, ReplacedFile, Resolution, Size, Tag, Title, Want, Warning,
    WarningAnswer, WarningKind, date,
};
use bowerbird_library::LibraryConfig;
use bowerbird_library::doctor::{self, Finding};
use bowerbird_library::media_file::{self, MediaFile};
use bowerbird_library::media_path_choice;
use bowerbird_library::media_path_storage::{self, unplaceable_of};
use bowerbird_rules::{Profiles, WhenDone};
use bowerbird_settings::Live;
use bowerbird_store::{Store, StoreError};
use bowerbird_wants::want::{PartCounts, Served, TitleFilter, TitleSort, TitleSummary, WantedPart};
use bowerbird_wants::{DatedPart, PartGroup, by_season, want, warning};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::engine::{Changed, Engine, FolderCheck, JudgedThrough, Looking, PageFiles, judge_held};
use crate::feed::Feed;
use crate::held_rate::held_rates;
use crate::job::{self, Job, JobRow, JobState, StepDetail, StepResult};
use crate::match_attempt::{self, MatchAttempt};
use crate::moving::{MoveFile, TitleMoveOutput};
use crate::plugins::SeedingRules;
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
        .register(ReleaseList {
            engine: engine.clone(),
        })?
        .register(ReleaseRank {
            engine: engine.clone(),
        })?
        .register(TitleSet {
            engine: engine.clone(),
        })?
        .register(WarningAnswerOp {
            engine: engine.clone(),
        })?
        .register(TitleList {
            store: store.clone(),
            library_config: engine.inner.library_config.clone(),
            served: engine.served(),
            judging: crate::engine::judging(
                engine.inner.plugins.profiles.clone(),
                engine.inner.settings.clone(),
            ),
            profiles: engine.inner.plugins.profiles.clone(),
        })?
        .register(TitleGet {
            store: store.clone(),
            served: engine.served(),
            profiles: engine.inner.plugins.profiles.clone(),
            settings: engine.inner.settings.clone(),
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
        })?
        .register(TitleMove {
            engine: engine.clone(),
        })?
        .register(DownloadList {
            engine: engine.clone(),
        })?
        .register(DownloadCancelOp {
            engine: engine.clone(),
        })?
        .register(MediaPathCheck {
            engine: engine.clone(),
        })?
        .register(crate::task::TaskAdd {
            engine: engine.clone(),
        })?
        .register(crate::task::TaskList {
            engine: engine.clone(),
        })?
        .register(crate::task::TaskCancel {
            engine: engine.clone(),
        })?
        .register(crate::task_handlers::LibraryScanOp {
            engine: engine.clone(),
        })?;
    Ok(())
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct DownloadListOutput {
    pub client: ClientState,
    /// Why the client is `down`, `refused` or `off` with a url set.
    pub error: Option<String>,
    /// Empty unless `ready`. By name.
    pub items: Vec<DownloadSummary>,
    /// Across every page.
    pub total: u32,
    /// The `offset` of the next page; null on the last.
    pub next_offset: Option<u32>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DownloadListInput {
    #[serde(default)]
    pub offset: Offset,
    #[serde(default)]
    pub limit: Limit,
}

/// A Download in the client, with the Job that holds it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DownloadSummary {
    #[serde(flatten)]
    pub download: ClientDownload,
    /// The running or seeding Job that added it; none when no Job holds it any more.
    pub job_id: Option<JobId>,
    pub title: Option<Title>,
    /// Its Release's name as its Tracker listed it; `name` is the client's. Null when no Job
    /// holds it.
    pub release_name: Option<String>,
    /// RFC 3339, UTC: when it began seeding for its Job, placed from or let go of once
    /// complete.
    pub seeding_since: Option<String>,
    /// While it seeds for its Job: its Tracker's rule, which removes it.
    pub seeding: Option<SeedingRule>,
    /// While it seeds for its Job: the Tracker it came from, whose rule `seeding` is.
    pub indexer_id: Option<IndexerId>,
    /// Kept while its Job's question is open.
    pub needs_help: bool,
    /// Every running Job holding it has no wanted Part left: they let go of it at the worker's
    /// next round.
    pub stopping: bool,
    /// As its running Job's Parts last stored it.
    pub stuck: Option<Stuck>,
}

pub struct DownloadList {
    engine: Engine,
}

impl Operation for DownloadList {
    const NAME: &'static str = "download_list";
    const DESCRIPTION: &'static str = "Whether the download client answers, and the \
        Downloads in its category by name, a page at a time, each with the Job and Title that \
        hold it, and the `seeding` rule of a seeding one's Tracker. `client`: `off` with no \
        qbittorrent.url or no password for its login, `down` for any other failure (no answer, \
        an error status, or an answer it cannot read), `refused` when it refuses the login.";
    const READ_ONLY: bool = true;
    type Input = DownloadListInput;
    type Output = DownloadListOutput;

    async fn call(
        &self,
        _: CallContext,
        input: DownloadListInput,
    ) -> Result<DownloadListOutput, OperationError> {
        let none = |client, error| DownloadListOutput {
            client,
            error,
            items: Vec::new(),
            total: 0,
            next_offset: None,
        };
        let Some(client) = (self.engine.inner.plugins.download_client)() else {
            return Ok(none(ClientState::Off, None));
        };
        let mut listed = match client.list().await {
            Ok(listed) => listed,
            Err(error) => return Ok(none(ClientState::of(&error), Some(error.message))),
        };
        // Stored first, so each row and its Want read one word. Still read-only to a caller:
        // it stores only what the client already says.
        self.engine.keep_states(&listed, date::now_seconds()).await;
        let rules = Arc::clone(&self.engine.inner.plugins.seeding_rules);
        // The client lists in no set order; pages need one.
        listed.sort_by(|a, b| {
            (&a.name, a.client_download_id.as_str()).cmp(&(&b.name, b.client_download_id.as_str()))
        });
        let page = Page::of(listed, input.offset, input.limit);
        let listed = page.items;
        let items = self
            .engine
            .inner
            .store
            .call(move |connection| held_by(connection, &*rules, listed))
            .await?;
        Ok(DownloadListOutput {
            client: ClientState::Ready,
            error: None,
            items,
            total: page.total,
            next_offset: page.next_offset,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DownloadCancelInput {
    /// The running Job whose Download to cancel, as download_list gives it.
    pub job_id: JobId,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct DownloadCancelOutput {
    pub job: Job,
    /// `cancel asked`; null when it was asked already.
    pub change: Option<String>,
}

pub struct DownloadCancelOp {
    engine: Engine,
}

impl Operation for DownloadCancelOp {
    const NAME: &'static str = "download_cancel";
    const DESCRIPTION: &'static str = "Cancel a running Job's Download. The worker removes it \
        from the client with its files at its next round, even a complete one, and blocks its \
        Release for its Parts, which read `stopped` until a pick or want_search. release_list \
        marks a blocked Release `Blocked`, and a pick may still take it. A canceled pick is no \
        longer picked. Refused (a conflict) for a Job with no Download in the client: one \
        seeding after placing, or ended. Answers the Job, and `change` null when this cancel \
        was asked already.";
    type Input = DownloadCancelInput;
    type Output = DownloadCancelOutput;

    async fn call(
        &self,
        context: CallContext,
        input: DownloadCancelInput,
    ) -> Result<DownloadCancelOutput, OperationError> {
        let by = context.caller.to_string();
        let (job, asked) = self
            .engine
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                let asked = job::ask_cancel(&transaction, &input.job_id, by)?;
                transaction.commit()?;
                Ok(asked)
            })
            .await?;
        if asked {
            self.engine.started([&job.id]);
        }
        Ok(DownloadCancelOutput {
            job,
            change: asked.then(|| "cancel asked".to_owned()),
        })
    }
}

/// Each Download with the running Job that holds it, or the placed one it seeds for.
fn held_by(
    connection: &Connection,
    rules: &SeedingRules,
    listed: Vec<ClientDownload>,
) -> Result<Vec<DownloadSummary>, StoreError> {
    struct Holder {
        job_id: JobId,
        title_id: TitleId,
        release_name: Option<String>,
        /// Unix seconds.
        seeding_since: Option<i64>,
        seeding: Option<SeedingRule>,
        indexer_id: Option<IndexerId>,
        needs_help: bool,
        /// Every running Job holding it stops.
        stopping: bool,
        stuck: Option<Stuck>,
    }
    let mut holders: HashMap<ClientDownloadId, Holder> = HashMap::new();
    for row in job::running(connection)? {
        let Some(id) = row.job.client_download_id else {
            continue;
        };
        // Jobs share a Download (#1954): the row names one that goes on, so Cancel acts.
        if holders.get(&id).is_some_and(|other| !other.stopping) {
            continue;
        }
        let stored = want::download_of(connection, &row.job.part_ids)?;
        holders.insert(
            id,
            Holder {
                job_id: row.job.id,
                title_id: row.job.title_id,
                release_name: row.job.release_name,
                seeding_since: None,
                seeding: None,
                indexer_id: None,
                needs_help: false,
                stopping: stored.as_ref().is_some_and(|progress| progress.stopping),
                stuck: stored.and_then(|progress| progress.stuck),
            },
        );
    }
    for seeding in job::seeding(connection, date::now_seconds())? {
        if seeding.removal_unanswered {
            continue;
        }
        // A later Job holding the Download keeps when its seeding began (#2781).
        let earlier = (holders.get(&seeding.client_download_id)).and_then(|h| h.seeding_since);
        let since = earlier.map_or(seeding.since, |earlier| earlier.min(seeding.since));
        holders.insert(
            seeding.client_download_id,
            Holder {
                job_id: seeding.job_id,
                title_id: seeding.title_id,
                release_name: seeding.release_name,
                seeding_since: Some(since),
                seeding: Some((seeding.indexer_id.as_ref()).map_or(SeedingRule::UNMANAGED, rules)),
                indexer_id: seeding.indexer_id,
                needs_help: seeding.needs_help,
                stopping: false,
                stuck: None,
            },
        );
    }
    let mut titles = BTreeMap::new();
    let mut summaries = Vec::with_capacity(listed.len());
    for download in listed {
        let Some(holder) = holders.remove(&download.client_download_id) else {
            summaries.push(DownloadSummary {
                download,
                job_id: None,
                title: None,
                release_name: None,
                seeding_since: None,
                seeding: None,
                indexer_id: None,
                needs_help: false,
                stopping: false,
                stuck: None,
            });
            continue;
        };
        summaries.push(DownloadSummary {
            title: Some(title_of(connection, &mut titles, &holder.title_id)?),
            job_id: Some(holder.job_id),
            release_name: holder.release_name,
            seeding_since: holder.seeding_since.map(date::timestamp),
            seeding: holder.seeding,
            indexer_id: holder.indexer_id,
            needs_help: holder.needs_help,
            stopping: holder.stopping,
            stuck: holder.stuck,
            download,
        });
    }
    Ok(summaries)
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
    /// The `client_download_id`s of those still seeding out in the client.
    pub seeding: Vec<ClientDownloadId>,
}

pub struct RefusalList {
    store: Store,
}

impl Operation for RefusalList {
    const NAME: &'static str = "refusal_list";
    const DESCRIPTION: &'static str = "List the Releases given up on for a Title's Parts, \
        with why. Decide skips them; clear with refusal_clear.";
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
                let jobs: BTreeSet<JobId> = refusals
                    .iter()
                    .map(|refusal| refusal.job_id.clone())
                    .collect();
                let jobs: Vec<JobId> = jobs.into_iter().collect();
                let seeding = job::seeding_out(c, &jobs)?;
                Ok((refusals, seeding))
            })
            .await?;
        let (refusals, seeding) = refusals;
        Ok(RefusalListOutput { refusals, seeding })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RefusalClearInput {
    pub part_id: PartId,
    /// Only this one; every Refusal of the Part when absent.
    #[serde(default)]
    pub refusal_id: Option<RefusalId>,
    /// Forget nothing; only take the Part out of needs_help, once its cause is fixed.
    #[serde(default)]
    pub keep: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RefusalClearOutput {
    pub cleared: u32,
    pub part: Part,
    /// What changed, e.g. `2 refusals forgotten · needs help → missing`; null when nothing
    /// did: nothing is logged.
    pub change: Option<String>,
}

pub struct RefusalClear {
    store: Store,
    bus: EventBus,
}

impl Operation for RefusalClear {
    const NAME: &'static str = "refusal_clear";
    const DESCRIPTION: &'static str = "Forget one or every refused Release of a Part, so \
        Decide may pick it again, and take the Part out of needs_help. With keep, forget none: \
        only take it out of needs_help, once a person fixed the cause. The worker searches \
        it again on its schedule; want_search does it now. A Part with nothing to forget, \
        out of needs_help already, answers `change` null.";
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
        let change = logged.map(|(logged, change)| {
            self.bus.publish(logged);
            change
        });
        Ok(RefusalClearOutput {
            cleared,
            part,
            change,
        })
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
    /// first, at most 100 metadata source calls a minute.
    pub adopted_waiting: u32,
    /// Of `adopted_waiting`, the ones whose name fits several Titles.
    pub adopted_needs_pick: u32,
    /// Wants not matched and not canceled.
    pub wants_waiting: u32,
    /// Titles in the Library with metadata and no Want: a scan's matched since, and one a
    /// canceled Want left. Not a count of adopted Titles matched: once matched, a scan's
    /// Title and a Want's look alike.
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
                    wants_waiting: want::wants_waiting(c)?,
                    library_matched: adopted.library_matched,
                })
            })
            .await?;
        Ok(output)
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct FeedListOutput {
    /// One per Tracker in Config, by id.
    pub feeds: Vec<Feed>,
}

pub struct FeedList {
    engine: Engine,
}

impl Operation for FeedList {
    const NAME: &'static str = "feed_list";
    const DESCRIPTION: &'static str = "List each Tracker's Feed: whether the worker follows \
        it, when it last polled, how many new Releases that poll saw and matched, the Listings \
        it dropped, its `error`, why the Tracker is `failing`, and whether a gap is open \
        (Releases may have been missed, so the backlog search is catching up).";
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
    /// The Profile to look for; its Title keeps it if the Want is canceled.
    pub profile_id: ProfileId,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct WantSetOutput {
    /// As it is now.
    pub want: Want,
    #[serde(flatten)]
    pub changed: Changed,
}

pub struct WantSet {
    engine: Engine,
}

impl Operation for WantSet {
    const NAME: &'static str = "want_set";
    const DESCRIPTION: &'static str = "Change a Want's Profile, and with it its Title's, in \
        effect at once: a choice being collected for is judged again under the new Profile, \
        and missing Parts are searched. A running download the new Profile rules out is \
        replaced once another is found. For a Want already \
        fulfilled, its Title takes the Profile. Answers the Want with what it did as \
        want_changed says it (`change`, null when the Profile was already that), the Jobs it \
        judged again or started, and `not_searched` (`no_tracker`, `read_only`, `no_place`) when it \
        searched nothing.";
    type Input = WantSetInput;
    type Output = WantSetOutput;

    async fn call(
        &self,
        context: CallContext,
        input: WantSetInput,
    ) -> Result<WantSetOutput, OperationError> {
        let (want, changed) = self
            .engine
            .set_profile(input.want_id, input.profile_id, context.caller.to_string())
            .await?;
        Ok(WantSetOutput { want, changed })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WantSearchInput {
    /// The Want whose Title is searched. Give this or `title_id`.
    #[serde(default)]
    pub want_id: Option<WantId>,
    /// A Title, with or without a Want: how a held Title's better copy is searched for on
    /// request.
    #[serde(default)]
    pub title_id: Option<TitleId>,
    /// Pick Release: take this Release by its name, as release_list or a Job's steps list
    /// it, from release_list's answers while they are good, else from one more search. Its
    /// Job starts at once, even when the Profile rules it out, and its file replaces the
    /// held one and is kept as your choice.
    #[serde(default)]
    pub release_name: Option<String>,
    /// Say which Parts it would search, start nothing. Not with `release_name`.
    #[serde(default)]
    pub plan: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct WantSearchOutput {
    /// The Jobs started; none for a plan.
    pub jobs: Vec<Job>,
    /// The Parts searched, or for a plan those it would search.
    pub part_ids: Vec<PartId>,
    /// Why it searched nothing, or for a plan would: no Job started.
    pub not_searched: Option<NotSearched>,
    /// The episodes a pick widened the Title's Want by, in order.
    pub widened: Vec<PartNumber>,
}

pub struct WantSearch {
    engine: Engine,
}

impl Operation for WantSearch {
    const NAME: &'static str = "want_search";
    const DESCRIPTION: &'static str = "Start Jobs now for the missing Parts of a Want's or \
        a Title's (a season's together), and for each available Part whose Profile still wants \
        better than its file: search, decide and grab. A Part a running Job holds is left out; \
        the worker does the same on its own schedule. It forgets every pick and `stopped` mark \
        of the Title. With release_name (Pick Release), take that one Release by hand, even \
        one the Profile rules out: nothing replaces it, and if it fails its Parts read \
        needs_help until you search again; it reopens the Title's Want for the Parts it takes, \
        or makes one. A held file goes only once the new one passes Verify. Follow it with \
        job_get. A plan starts nothing and lists the Parts it would search. With no Tracker, a \
        read-only Media path or none that takes it, it starts nothing and answers \
        `not_searched`. A canceled Want searches nothing and answers `canceled`: ask for it \
        again first.";
    type Input = WantSearchInput;
    type Output = WantSearchOutput;

    async fn call(
        &self,
        context: CallContext,
        input: WantSearchInput,
    ) -> Result<WantSearchOutput, OperationError> {
        let invalid = |message| Err(OperationError::new(ErrorKind::InvalidInput, message));
        if input.plan && input.release_name.is_some() {
            return invalid("plan searches nothing to take release_name with");
        }
        let title_id = match (&input.want_id, input.title_id) {
            (Some(want_id), None) => self.engine.matched_title(want_id.clone()).await?,
            (None, Some(title_id)) => title_id,
            _ => return invalid("give want_id or title_id"),
        };
        // A pick reopens the Want (4.8). Not in `Engine::not_searched`: want_get would
        // answer it there, and a canceled Want's state already says Canceled.
        if input.release_name.is_none() && self.engine.is_canceled(&title_id).await? {
            return Ok(WantSearchOutput {
                jobs: Vec::new(),
                part_ids: Vec::new(),
                not_searched: Some(NotSearched::Canceled),
                widened: Vec::new(),
            });
        }
        if input.plan {
            let (part_ids, not_searched) = self.engine.search_plan(title_id).await?;
            return Ok(WantSearchOutput {
                jobs: Vec::new(),
                part_ids,
                not_searched,
                widened: Vec::new(),
            });
        }
        // The plan's refusal: no Job is started only to fail.
        if let Some(why) = self.engine.not_searched(&title_id).await? {
            return Ok(WantSearchOutput {
                jobs: Vec::new(),
                part_ids: Vec::new(),
                not_searched: Some(why),
                widened: Vec::new(),
            });
        }
        let (jobs, widened) = match input.release_name {
            Some(name) => {
                let (job, widened) = (self.engine).pick(title_id, name, &context.caller).await?;
                (vec![job], widened)
            }
            None => (self.engine.search_title(title_id).await?, Vec::new()),
        };
        let part_ids = jobs.iter().flat_map(|job| job.part_ids.clone()).collect();
        Ok(WantSearchOutput {
            jobs,
            part_ids,
            not_searched: None,
            widened,
        })
    }
}

pub struct ReleaseList {
    engine: Engine,
}

impl Operation for ReleaseList {
    const NAME: &'static str = "release_list";
    const DESCRIPTION: &'static str = "Pick Release: search every Tracker once for a film, \
        or a show's season or episode, and list each Release found, best first, the one \
        Best Release would take marked `best`. A row the Profile or a Rule rules out says \
        why in a word or two and can still be picked; `pickable` is false only for another \
        film or show, other episodes, a Release refused before, or a shared file. Give \
        title_id, or for one not added yet kind, ids and profile_id. `held` marks the Release \
        a held file came from, when known. A Title with no Profile is judged under your New \
        Want Profile. Starts nothing. With nothing asked for out yet, or a season with no \
        episodes yet, it asks no Tracker and lists nothing, `out` false. The answers are \
        kept for half an hour: want_add or want_search with release_name takes them with no \
        second search. While one running download holds all that is asked, `running_release` names \
        its Release, and a pick of another replaces it.";
    const READ_ONLY: bool = true;
    type Input = crate::pick::ReleaseListInput;
    type Output = crate::pick::ReleaseListOutput;

    async fn call(
        &self,
        context: CallContext,
        input: crate::pick::ReleaseListInput,
    ) -> Result<crate::pick::ReleaseListOutput, OperationError> {
        self.engine.release_list(&context.caller, input).await
    }
}

pub struct ReleaseRank {
    engine: Engine,
}

impl Operation for ReleaseRank {
    const NAME: &'static str = "release_rank";
    const DESCRIPTION: &'static str = "Rank a Title's last stored search as Decide would, \
        under `engine` settings, Tracker numbers and Profiles to try; `saved_best` is what the \
        saved ones take. Writes no setting. Without `search` it asks no Tracker.";
    const READ_ONLY: bool = true;
    type Input = crate::release_rank::ReleaseRankInput;
    type Output = crate::release_rank::ReleaseRankOutput;

    async fn call(
        &self,
        context: CallContext,
        input: crate::release_rank::ReleaseRankInput,
    ) -> Result<crate::release_rank::ReleaseRankOutput, OperationError> {
        self.engine.rank_releases(&context.caller, input).await
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WarningAnswerInput {
    pub warning_id: WarningId,
    /// One of the Warning's `answers`.
    pub answer: WarningAnswer,
    /// For `want`: the Profile to look with. A Title with no Profile yet, such as one only a
    /// scan adopted, takes the caller's New Want Profile without it.
    #[serde(default)]
    pub profile_id: Option<ProfileId>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct WarningAnswerOutput {
    #[serde(flatten)]
    pub answered: warning::Answered,
    /// `want`: the Jobs started for its Parts.
    pub jobs: Vec<Job>,
    /// `want` that searched nothing: why.
    pub not_searched: Option<NotSearched>,
}

pub struct WarningAnswerOp {
    engine: Engine,
}

impl Operation for WarningAnswerOp {
    const NAME: &'static str = "warning_answer";
    const DESCRIPTION: &'static str = "Answer a Warning with one of its `answers`, which closes \
        it; a `file_incomplete` closes once the new file is placed. `want` wants the Parts \
        again and searches for them now, under the Title's Profile, else the caller's New Want \
        Profile; a `file_gone`'s in the Media path their files were in. It is refused (a \
        conflict, as want_add's) while that Media path is read-only. Answers the Warning as it \
        was, the `want_id` its Parts are now under, `title_removed` for a `remove` that took \
        the Title out of the Library, and for `want` the Jobs started, or `not_searched` \
        (`no_tracker`, `read_only`, `no_place`) when none was.";
    type Input = WarningAnswerInput;
    type Output = WarningAnswerOutput;

    async fn call(
        &self,
        context: CallContext,
        input: WarningAnswerInput,
    ) -> Result<WarningAnswerOutput, OperationError> {
        let inner = &self.engine.inner;
        if let Some(profile_id) = &input.profile_id {
            bowerbird_wants::check_profile(&inner.plugins.profiles, profile_id)?;
        }
        let bus = inner.bus.clone();
        let by = context.caller.to_string();
        let unplaceable_of = unplaceable_of(inner.library_config.clone(), inner.mode);
        let answer = input.answer;
        let profiles = inner.plugins.profiles.clone();
        let caller = context.caller.clone();
        let answered = inner
            .store
            .call(move |connection| {
                if let Some(profile_id) = &input.profile_id {
                    bowerbird_wants::recheck_profile(&profiles, profile_id)?;
                }
                let fallback = want::new_want_profile(connection, &profiles, &caller)?;
                warning::answer(
                    connection,
                    &bus,
                    &input.warning_id,
                    input.answer,
                    input.profile_id,
                    fallback,
                    &unplaceable_of,
                    &media_path_storage::keep_read_only(),
                    &by,
                )
            })
            .await?;
        let wanted = match (&answered.warning.title, answer) {
            (Some(title), WarningAnswer::Want) => Some(title.id.clone()),
            _ => None,
        };
        let (jobs, not_searched) = match wanted {
            None => (Vec::new(), None),
            Some(title_id) => match self.engine.not_searched(&title_id).await? {
                Some(why) => (Vec::new(), Some(why)),
                None => (self.engine.search_title(title_id).await?, None),
            },
        };
        Ok(WarningAnswerOutput {
            answered,
            jobs,
            not_searched,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleSetInput {
    pub title_id: TitleId,
    /// The Profile upgrades and new episodes are looked for with. A Title with no Want
    /// gets one over the Parts it holds, as the Library's `adopted_profile` gives it. null
    /// takes a held Title's Profile away and cancels its Want.
    #[serde(default, deserialize_with = "given")]
    #[schemars(with = "Option<ProfileId>")]
    pub profile_id: Option<Option<ProfileId>>,
    /// True: Locked: no Release replaces a held file but by file.replace. Missing Parts are
    /// still fetched under its Profile, which it keeps, and no scan gives it `adopted_profile`.
    /// False clears that; an Import then leaves it as set.
    #[serde(default)]
    pub locked: Option<bool>,
}

/// A field given, null included: `Some(None)` apart from a field left out, which `default`
/// reads as `None`.
fn given<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleSetOutput {
    pub title: Title,
    #[serde(flatten)]
    pub changed: Changed,
    /// The Want a Profile gave a Title that had none.
    pub want_added: Option<WantId>,
}

pub struct TitleSet {
    engine: Engine,
}

impl Operation for TitleSet {
    const NAME: &'static str = "title_set";
    const DESCRIPTION: &'static str = "Change the Profile of a Title in the Library, its Locked, or \
        both; each leaves the other as it is. A new Profile is in effect at once, as with want_set: a choice being \
        collected for is judged again under it, and missing Parts and each held file it wants \
        better than are searched for now. Unlocking searches the same way. Leave out what stays. Answers the Title with what it \
        did as want_changed (with a Want) or title_changed says it (`change`, null when \
        nothing changed), the Jobs it judged again or started, and `not_searched` (`no_tracker`, \
        `read_only`, `no_place`) when a new Profile, or unlocking, searched nothing.";
    type Input = TitleSetInput;
    type Output = TitleSetOutput;

    async fn call(
        &self,
        context: CallContext,
        input: TitleSetInput,
    ) -> Result<TitleSetOutput, OperationError> {
        let by = context.caller.to_string();
        let profile_id = match input.profile_id {
            Some(None) => {
                let (title, changed) = self
                    .engine
                    .set_no_profile(input.title_id, input.locked, by)
                    .await?;
                return Ok(TitleSetOutput {
                    title,
                    changed,
                    want_added: None,
                });
            }
            Some(Some(profile_id)) => Some(profile_id),
            None => None,
        };
        let change = want::TitleChange {
            profile_id,
            locked: input.locked,
        };
        let (title, changed, want_added) =
            self.engine.set_title(input.title_id, change, by).await?;
        Ok(TitleSetOutput {
            title,
            changed,
            want_added,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleListInput {
    /// Only Titles of these Kinds, `film` or `show`. Default: both.
    #[serde(default)]
    pub kinds: Vec<Kind>,
    /// Only Titles whose name contains this, case and punctuation aside.
    #[serde(default)]
    pub name: Option<String>,
    /// true: only the Library, Titles with a file on disk; false: only those with none, as
    /// a Want nothing has arrived for yet; null: both. Default true.
    #[serde(default = "held_default")]
    pub held: Option<bool>,
    /// Only Titles with every one of these Tags.
    #[serde(default)]
    pub tags: Vec<Tag>,
    /// Only Titles under this Media path: the one their files are in, else the one picked at
    /// want_add, else the first with a placement rule they match.
    #[serde(default)]
    pub media_path_id: Option<MediaPathId>,
    /// Only Titles whose every file on disk is at least this resolution; a file whose
    /// resolution is unknown is below every one.
    #[serde(default)]
    pub min_resolution: Option<Resolution>,
    /// Only Titles with a file on disk below this resolution, one whose resolution is
    /// unknown included: the held Titles `min_resolution` leaves out.
    #[serde(default)]
    pub below_resolution: Option<Resolution>,
    /// true: only Titles with a file on disk whose resolution is unknown.
    #[serde(default)]
    pub resolution_unknown: bool,
    /// true: only Titles whose Want has a `wants_better_reason`; `title_get` says which file.
    #[serde(default)]
    pub wants_better: bool,
    /// Only Titles upgraded with this Profile.
    #[serde(default)]
    pub profile_id: Option<ProfileId>,
    /// Only Titles of this year or later; one with no year is left out.
    #[serde(default)]
    pub min_year: Option<u16>,
    /// Only Titles of this year or earlier; one with no year is left out.
    #[serde(default)]
    pub max_year: Option<u16>,
    /// Only Titles rated at least this; one with no rating is left out.
    #[serde(default)]
    pub min_rating: Option<Rating>,
    /// true: only Locked Titles.
    #[serde(default)]
    pub locked: bool,
    /// true: only Titles with an open Warning, a dismissed one included.
    #[serde(default)]
    pub warned: bool,
    /// true: only Titles never `watched`.
    #[serde(default)]
    pub unwatched: bool,
    /// true: only Titles holding every Part of `parts_out_all`, wanted or not; false: only
    /// those holding fewer, as their card counts them.
    #[serde(default)]
    pub complete: Option<bool>,
    /// The order of the whole list before paging.
    #[serde(default)]
    pub sort: TitleSort,
    #[serde(default)]
    pub offset: Offset,
    #[serde(default)]
    pub limit: Limit,
    /// false: `media_paths` and `all` count nothing.
    #[serde(default = "counts_default")]
    pub counts: bool,
}

fn held_default() -> Option<bool> {
    Some(true)
}

fn counts_default() -> bool {
    true
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleListOutput {
    #[serde(flatten)]
    pub page: Page<ListedTitle>,
    /// Every Media path in order, with how many Titles the filter lists under it with
    /// `media_path_id` left out.
    pub media_paths: Vec<MediaPathTitles>,
    /// What `total` is with `media_path_id` left out, Titles under no Media path included;
    /// first page only.
    pub all: Option<u32>,
}

/// A Title as `title_list` lists it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ListedTitle {
    #[serde(flatten)]
    pub summary: TitleSummary,
    /// The Media path `media_paths` counts it under.
    pub media_path_id: Option<MediaPathId>,
    /// RFC 3339, UTC: when its first file arrived; null when it never held one.
    pub added_at: Option<String>,
    /// Of its files on disk: `unread` when one is, else `sdr` when one has none; null with
    /// none on disk.
    pub hdr: Option<HdrSeen>,
    /// Bytes per hour of its files on disk at the Levels of its Profile they meet, a show's
    /// averaged over its episodes; null when none meets a Level with a `target`.
    pub per_hour: Option<u64>,
    /// Those Levels' `target` in bytes per hour, averaged as `per_hour` is.
    pub target: Option<u64>,
    /// The `wants_better` filter keeps it.
    pub wants_better: bool,
    /// The `warned` filter keeps it.
    pub warned: bool,
    /// Library Doctor's findings on its held files, by file (#2928).
    pub findings: Vec<Finding>,
}

/// A Media path and how many Titles `title_list` lists under it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct MediaPathTitles {
    pub media_path_id: MediaPathId,
    /// On the first page (`offset` 0) only.
    pub titles: Option<u32>,
}

pub struct TitleList {
    store: Store,
    library_config: LibraryConfig,
    served: Served,
    judging: JudgedThrough,
    profiles: Profiles,
}

impl Operation for TitleList {
    const NAME: &'static str = "title_list";
    const DESCRIPTION: &'static str = "List the Library's Titles with a file on disk, in \
        `sort` order, or only those whose name contains `name`; `held: false` lists those with \
        nothing on disk instead, `held: null` both. The other filters narrow it further, all \
        together. Each comes with its Part counts, Download progress, the `bytes` and lowest \
        `resolution` of its files on disk, and whether a running Job is `upgrading` one. \
        Titles adopted by library_scan are here without a Want. The first page's `media_paths` \
        counts the Titles under each Media path.";
    const READ_ONLY: bool = true;
    type Input = TitleListInput;
    type Output = TitleListOutput;

    async fn call(
        &self,
        _: CallContext,
        input: TitleListInput,
    ) -> Result<TitleListOutput, OperationError> {
        let offset = input.offset;
        let library = self.library_config.library();
        let asked = input.media_path_id;
        let mut filter = TitleFilter {
            kinds: input.kinds,
            name: input.name.filter(|name| !name.trim().is_empty()),
            held: input.held,
            tags: input.tags,
            min_resolution: input.min_resolution,
            below_resolution: input.below_resolution,
            resolution_unknown: input.resolution_unknown,
            profile_id: input.profile_id,
            min_year: input.min_year,
            max_year: input.max_year,
            min_rating: input.min_rating,
            locked: input.locked,
            warned: input.warned,
            unwatched: input.unwatched,
            complete: input.complete,
            title_ids: None,
            sort: input.sort,
            offset: input.offset.get(),
            limit: input.limit.get(),
        };
        let first = input.offset.get() == 0 && input.counts;
        let served = self.served.clone();
        let judging = Arc::clone(&self.judging);
        let profiles = self.profiles.clone();
        let order: Vec<MediaPathId> = library
            .iter()
            .flat_map(|library| library.media_path_ids().cloned())
            .collect();
        // On its own connection: the Library's longest read keeps no other request waiting (#2830).
        let (page, counts) = self
            .store
            .read(move |connection| {
                // Only this filter judges the whole library: a row's own flag is judged with its
                // page, so the Library read page by page judges each Title once (#2812).
                if input.wants_better {
                    filter.title_ids =
                        Some(want::wanting_better_titles(connection, &served, None)?);
                }
                // Placed here, not in SQL, so a tab never disagrees with where files go.
                let place = |title: &Title, placed: &want::TitleMediaPaths| {
                    library
                        .as_ref()
                        .and_then(|library| media_path_choice::listed_under(library, title, placed))
                };
                // Every Title the filter matches is placed only for the first page's counts and
                // for a tab's filter, not on every page the Library reads (#2813).
                let mut counts = None;
                if first || asked.is_some() {
                    let mut counted: HashMap<Option<MediaPathId>, u32> = HashMap::new();
                    let mut under = Vec::new();
                    for (title, placed) in want::titles_to_place(connection, &filter)? {
                        let chosen = place(&title, &placed);
                        if chosen == asked {
                            under.push(title.id);
                        }
                        *counted.entry(chosen).or_default() += 1;
                    }
                    if asked.is_some() {
                        filter.title_ids = Some(under);
                    }
                    counts = first.then_some(counted);
                }
                // Judged and measured from one read of each row's files (#2813).
                let files = PageFiles::default();
                let served = Served {
                    judged_of: judging(Some(files.clone())),
                    ..served
                };
                let page = want::titles(connection, &served, &filter)?;
                let held: Vec<&Title> = (page.titles.iter())
                    .filter(|summary| summary.held)
                    .map(|summary| &summary.title)
                    .collect();
                let mut rates = held_rates(connection, &profiles, &held, &files, &page.parts)?;
                let ids: Vec<&TitleId> = page
                    .titles
                    .iter()
                    .map(|summary| &summary.title.id)
                    .collect();
                let mut added = want::added_at(connection, &ids)?;
                let warned = want::warned(connection, &ids)?;
                let held_ids: Vec<&TitleId> = held.iter().map(|title| &title.id).collect();
                let mut running = page.parts.title_parts(&held_ids);
                let listed: media_file::Listed = (held.iter())
                    .map(|title| {
                        let parts = running.remove(&title.id).unwrap_or_default();
                        (title.id.clone(), (title.kind, parts.running))
                    })
                    .collect();
                let mut findings = doctor::findings(connection, &held_ids, &listed)?;
                let wanting = page.wanting_better;
                let mut placed = page.placed;
                let titles = (page.titles.into_iter())
                    .map(|summary| {
                        let id = &summary.title.id;
                        let rate = rates.remove(id).unwrap_or_default();
                        ListedTitle {
                            media_path_id: (placed.remove(id))
                                .and_then(|placed| place(&summary.title, &placed)),
                            added_at: added.remove(id).map(date::timestamp),
                            hdr: rate.hdr,
                            per_hour: rate.per_hour,
                            target: rate.target,
                            wants_better: wanting.contains(id),
                            warned: warned.contains(id),
                            findings: findings.remove(id).unwrap_or_default(),
                            summary,
                        }
                    })
                    .collect();
                Ok(((titles, page.total), counts))
            })
            .await?;
        let all = counts.as_ref().map(|counts| counts.values().sum());
        let media_paths = order
            .into_iter()
            .map(|media_path_id| MediaPathTitles {
                titles: (counts.as_ref()).map(|counts| {
                    counts
                        .get(&Some(media_path_id.clone()))
                        .copied()
                        .unwrap_or(0)
                }),
                media_path_id,
            })
            .collect();
        let (titles, total) = page;
        Ok(TitleListOutput {
            page: Page::new(titles, total, offset),
            media_paths,
            all,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleGetInput {
    pub title_id: TitleId,
    /// Only these seasons, each with its Parts and their media files.
    #[serde(default)]
    pub seasons: Vec<u32>,
    /// Every season, with the Parts and media files of each with a Part held or wanted:
    /// one not `skipped`.
    #[serde(default)]
    pub held_or_wanted: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleGetOutput {
    /// As `title_list` gives it, counts and Downloads included.
    #[serde(flatten)]
    pub summary: want::TitleSummary,
    /// Its seasons, newest last: every one, or those asked for. A film's one has no season
    /// and always its Part.
    pub seasons: Vec<TitleSeason>,
    /// Live media files of the Parts served, by Part.
    pub media_files: Vec<TitleFile>,
    /// Its open Want: what is still missing or on its way.
    pub want: Option<Want>,
    /// The read-only Media path its Want waits on, while the Want's `state` is `read_only`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_only_media_path: Option<MediaPathId>,
    /// Its running Jobs, last changed first, an upgrade's among them.
    pub jobs: Vec<Job>,
    /// Each served Part a running Job upgrades, with that Job: `upgrading`'s rule, per Part.
    pub upgrades: Vec<want::PartUpgrade>,
    /// Its open `file_gone` Warnings: the Parts whose file went, until someone answers.
    pub file_gone: Vec<Warning>,
    /// Its open `file_incomplete` Warnings: the Parts whose file never finished, until a
    /// new one is placed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub file_incomplete: Vec<Warning>,
    /// Its open `file_longer` Warnings: the films that run half again their listed time.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub file_longer: Vec<Warning>,
    /// A show's other Episode orders, each episode by its `tvdb_id`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub orders: Vec<EpisodeOrder>,
}

/// One season as `title_get` serves it: its counts and bytes, and its Parts when asked.
#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleSeason {
    pub season: Option<u32>,
    #[serde(flatten)]
    pub counts: PartCounts,
    /// Its Parts, `skipped` ones too.
    pub parts_total: u32,
    /// Bytes of its live files, a multi-episode file once.
    pub bytes: u64,
    /// The earliest `out_date` of its Parts; null with none known.
    pub first_out_date: Option<String>,
    /// The latest `out_date` of its Parts; null with none known.
    pub last_out_date: Option<String>,
    /// Every Part, `skipped` ones too; absent unless the season was asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parts: Option<Vec<DatedPart>>,
}

impl TitleSeason {
    /// `files` are the Title's live files. A multi-episode file counts once in `bytes`, as
    /// in the store's Title total (`DISTINCT media_path_id, path`); one spanning two
    /// seasons counts in each.
    fn of(group: PartGroup, files: &[MediaFile], served: bool) -> Self {
        let mut distinct_files = HashSet::new();
        for file in files {
            if group
                .parts
                .iter()
                .any(|dated| dated.part.id == file.part_id)
            {
                distinct_files.insert((&file.media_path_id, &file.path, file.bytes));
            }
        }
        let dates = || {
            group
                .parts
                .iter()
                .filter_map(|dated| dated.out_date.clone())
        };
        let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        Self {
            season: group.season,
            counts: group.counts,
            parts_total: count(group.parts.len()),
            bytes: distinct_files.iter().map(|(_, _, bytes)| bytes).sum(),
            first_out_date: dates().min(),
            last_out_date: dates().max(),
            parts: served.then_some(group.parts),
        }
    }
}

/// A live media file, judged under its Title's Profile as the backlog search judges it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleFile {
    #[serde(flatten)]
    pub file: MediaFile,
    /// The Level of the Title's Profile its Part's file meets, 1 the best; null without a
    /// Profile, or when it meets none.
    pub level: Option<u32>,
    /// Its Want's Profile still looks for better than it: an open Want's for any upgrade,
    /// which the backlog search looks for; a done one's only for a higher Level, from a Feed.
    pub wants_better: bool,
    /// Why it meets no Level of the Profile, when it meets none.
    pub unmet: Option<String>,
    /// Its HDR is not known: no read of its headers has worked, and its name states none.
    /// `quality.hdr` is then null without meaning SDR (#2391).
    pub hdr_unread: bool,
}

pub struct TitleGet {
    store: Store,
    served: Served,
    profiles: Profiles,
    settings: Live<EngineSettings>,
}

impl Operation for TitleGet {
    const NAME: &'static str = "title_get";
    const DESCRIPTION: &'static str = "Get one Title with each season's counts, its open \
        Want, its running Jobs and Downloads and its `file_gone` and `file_incomplete` \
        Warnings. A season's Parts and their media files are served only when asked: \
        `seasons` names the seasons, `held_or_wanted` serves every season with a Part not \
        `skipped`; a film's one Part is always served. Each media file has what its headers \
        say, why it was not read, and how the Title's Profile judges it. A show read from \
        TheTVDB has its other episode `orders`.";
    const READ_ONLY: bool = true;
    type Input = TitleGetInput;
    type Output = TitleGetOutput;

    async fn call(
        &self,
        _: CallContext,
        input: TitleGetInput,
    ) -> Result<TitleGetOutput, OperationError> {
        let id = input.title_id;
        let served = self.served.clone();
        let profiles = self.profiles.clone();
        let settings = self.settings.get();
        let (languages, when_done) = (settings.languages.clone(), settings.when_done());
        Ok(self
            .store
            .call(move |connection| {
                let detail = want::wants_of_titles(connection, &served, std::slice::from_ref(&id))?
                    .remove(&id);
                let read_only_media_path = detail
                    .as_ref()
                    .and_then(|detail| detail.read_only_media_path.clone());
                let want = detail.map(|detail| detail.want);
                let summary = want::summary(connection, &served, &id)?;
                let mut parts = want::parts(connection, &id)?;
                let files = media_file::live_of_title(connection, &id)?;
                let outside: HashSet<PartId> = (parts.iter())
                    .filter(|part| part.state == PartState::Skipped)
                    .map(|part| part.id.clone())
                    .collect();
                let holding: HashSet<&PartId> = files.iter().map(|file| &file.part_id).collect();
                for part in &mut parts {
                    part.state = want::held_state(part, holding.contains(&part.id));
                }
                let running_minutes = want::running_minutes(connection, &id)?;
                let activity = want::activity(connection, &id)?;
                let unsure = want::unsure(&want::missed(connection, &id)?);
                let seasons: Vec<TitleSeason> = by_season(
                    parts,
                    true,
                    &running_minutes,
                    &activity,
                    &unsure,
                    ReleaseDates::film_year(summary.title.kind, summary.title.year),
                    &date::today(),
                )
                .into_iter()
                .filter(|group| {
                    let asked = |season| input.seasons.contains(&season);
                    input.seasons.is_empty() || group.season.is_none_or(asked)
                })
                .map(|group| {
                    let served = group.season.is_none_or(|season| {
                        input.seasons.contains(&season)
                            || (input.held_or_wanted
                                && group
                                    .parts
                                    .iter()
                                    .any(|dated| dated.part.state != PartState::Skipped))
                    });
                    TitleSeason::of(group, &files, served)
                })
                .collect();
                let served: Vec<&DatedPart> = seasons
                    .iter()
                    .flat_map(|season| season.parts.iter().flatten())
                    .collect();
                let files = files
                    .into_iter()
                    .filter(|file| served.iter().any(|dated| dated.part.id == file.part_id))
                    .collect();
                let media_files = judged(
                    connection,
                    &profiles,
                    (&languages, when_done),
                    &summary.title,
                    &served,
                    &outside,
                    files,
                )?;
                let upgrades = want::upgrades(connection, std::slice::from_ref(&id))?
                    .into_iter()
                    .filter(|upgrade| served.iter().any(|dated| dated.part.id == upgrade.part_id))
                    .collect();
                let running = job::Filter {
                    title_id: Some(id.clone()),
                    state: Some(JobState::Running),
                    limit: u32::MAX,
                    ..job::Filter::default()
                };
                Ok(TitleGetOutput {
                    seasons,
                    media_files,
                    summary,
                    want,
                    read_only_media_path,
                    upgrades,
                    jobs: job::list(connection, &running)?
                        .0
                        .into_iter()
                        .map(|row| row.job)
                        .collect(),
                    file_gone: warning::open_about(
                        connection,
                        &warning::Subject::Title(id.clone()),
                        WarningKind::FileGone,
                    )?,
                    file_incomplete: warning::open_about(
                        connection,
                        &warning::Subject::Title(id.clone()),
                        WarningKind::FileIncomplete,
                    )?,
                    file_longer: warning::open_about(
                        connection,
                        &warning::Subject::Title(id.clone()),
                        WarningKind::FileLonger,
                    )?,
                    orders: want::orders(connection, &id)?,
                })
            })
            .await?)
    }
}

/// `files`, live files of `parts`, each judged with its Part's file on disk. `outside` are
/// the Parts stored `skipped`, outside the Want's Scope.
fn judged(
    connection: &Connection,
    profiles: &Profiles,
    (order, when_done): (&[Language], WhenDone),
    title: &Title,
    parts: &[&DatedPart],
    outside: &HashSet<PartId>,
    files: Vec<MediaFile>,
) -> Result<Vec<TitleFile>, StoreError> {
    let mut judgments = HashMap::new();
    let looking = Looking::of(connection, &title.id, when_done)?;
    if let Some(profile_id) = title.profile_id.as_ref().filter(|_| !title.removed) {
        let mut compiled = HashMap::new();
        for DatedPart { part, .. } in parts.iter().copied() {
            if !files.iter().any(|file| file.part_id == part.id) {
                continue;
            }
            let wanted = WantedPart {
                profile_id: profile_id.clone(),
                part: part.clone(),
            };
            let mut judgment = judge_held(connection, profiles, order, &mut compiled, &wanted)?;
            // Nothing looks for better outside the Scope (#1898).
            if outside.contains(&part.id) {
                judgment.want_nothing_better();
            }
            judgments.insert(part.id.clone(), judgment);
        }
    }
    Ok(files
        .into_iter()
        .map(|file| {
            let judgment = judgments.get(&file.part_id).cloned().unwrap_or_default();
            TitleFile {
                hdr_unread: file.hdr_unread(),
                file,
                level: judgment
                    .level
                    .map(|level| u32::try_from(level + 1).unwrap_or(u32::MAX)),
                wants_better: judgment.wants_better(looking),
                unmet: judgment.unmet,
            }
        })
        .collect())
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
    /// Its Refusals, oldest first, forgotten ones too.
    pub refusals: Vec<job::JobRefusal>,
    /// It left a Part `needs_help`: a failed Job reads Needs help, else by `outcome`.
    pub needs_help: bool,
    /// What a failed Job came to; null for any other.
    pub outcome: Option<JobOutcome>,
    /// A Job a person's Cancel and remove ended. It reads Canceled, then who canceled.
    pub canceled: Option<JobCanceled>,
    /// A canceled Job whose Parts another Job took (its `step aside` step). It reads Taken
    /// over, not Canceled.
    pub taken_over: Option<JobTakenOver>,
    /// Its newest step result other than the bare `needs help` marker: what an ended Job
    /// ended on, and why.
    pub last_step: Option<StepResult>,
    /// The chosen Release's Tracker.
    pub indexer_id: Option<IndexerId>,
    /// The chosen Release's whole size, when the Tracker said.
    pub release_size: Option<Size>,
    /// The chosen Release's Quality, as its name says.
    pub release_quality: Option<Quality>,
    /// The files its placements replaced, as they were: what an upgrade took the place of.
    pub replaced: Vec<ReplacedFile>,
    /// A succeeded Job's files now; null for any other.
    pub placed: Option<Placed>,
}

/// Who canceled the Download a Job ended on.
#[derive(Debug, Serialize, JsonSchema)]
pub struct JobCanceled {
    /// Absent when the Caller is no longer known by name.
    pub by: Option<CallerName>,
}

/// What took a canceled Job's Parts.
#[derive(Debug, Serialize, JsonSchema)]
pub struct JobTakenOver {
    /// The Job that took them.
    pub job_id: JobId,
    /// A person picked that Job's Release.
    pub picked: bool,
    /// Who picked it; absent when no one did, or the Caller is no longer known by name.
    pub by: Option<CallerName>,
}

/// What became of the files a succeeded Job placed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Placed {
    /// A Part it placed has a live file and no later Job placed that Part: in the Library.
    Held,
    /// A later Job placed its Parts and replaced a file of one.
    Replaced,
    /// No Part it placed has a live file: gone from disk.
    Gone,
}

/// Per Part: a later Job placed it (replaced when that one's `replaced` names a file of
/// it), else it has a live file, else it is gone. The Job is held while any Part is.
fn placed(connection: &Connection, job: &Job) -> Result<Option<Placed>, StoreError> {
    if job.state != JobState::Succeeded || job.part_ids.is_empty() {
        return Ok(None);
    }
    let mut any_replaced = false;
    for part_id in &job.part_ids {
        // Media files name no placing Job: a Part's live file is this Job's only while no
        // later Job placed the Part.
        if job::placed_after(connection, &job.title_id, part_id, &job.id)? {
            any_replaced |= job::replaced_after(connection, &job.title_id, part_id, &job.id)?;
        } else if !media_file::live(connection, part_id)?.is_empty() {
            return Ok(Some(Placed::Held));
        }
    }
    Ok(Some(if any_replaced {
        Placed::Replaced
    } else {
        Placed::Gone
    }))
}

/// A failed Job a person's Cancel and remove ended: its newest step is that cancel's refuse
/// step.
fn canceled(
    connection: &Connection,
    job: &Job,
    needs_help: bool,
    last_step: Option<&StepResult>,
) -> Result<Option<JobCanceled>, StoreError> {
    if job.state != JobState::Failed || needs_help {
        return Ok(None);
    }
    let Some(StepDetail::Canceled { by }) = last_step.and_then(|step| step.detail.as_ref()) else {
        return Ok(None);
    };
    let mut names = caller_names(connection, date::now_seconds(), Some(by.as_str()))?;
    Ok(Some(JobCanceled {
        by: names.remove(by),
    }))
}

/// What took a canceled Job's Parts, from its last step.
fn taken_over(
    connection: &Connection,
    job: &Job,
    last: Option<&StepResult>,
) -> Result<Option<JobTakenOver>, StoreError> {
    let Some(job::StepDetail::TakenOver { job_id, by }) = last
        .filter(|_| job.state == JobState::Canceled)
        .and_then(|step| step.detail.as_ref())
    else {
        return Ok(None);
    };
    let picked = by.is_some();
    let by_name = match by {
        Some(caller) => {
            caller_names(connection, date::now_seconds(), Some(caller.as_str()))?.remove(caller)
        }
        None => None,
    };
    Ok(Some(JobTakenOver {
        job_id: job_id.clone(),
        picked,
        by: by_name,
    }))
}

/// A failed Job's [`want::ended_outcome`].
fn outcome(connection: &Connection, job: &Job) -> Result<Option<JobOutcome>, StoreError> {
    if job.state != JobState::Failed {
        return Ok(None);
    }
    want::ended_outcome(connection, &job.id).map(Some)
}

/// The Title, read once per list.
fn title_of(
    connection: &Connection,
    titles: &mut BTreeMap<TitleId, Title>,
    title_id: &TitleId,
) -> Result<Title, StoreError> {
    if let Some(title) = titles.get(title_id) {
        return Ok(title.clone());
    }
    let title = want::title(connection, title_id)?;
    titles.insert(title_id.clone(), title.clone());
    Ok(title)
}

fn summarize(connection: &Connection, rows: Vec<JobRow>) -> Result<Vec<JobSummary>, StoreError> {
    let mut titles = BTreeMap::new();
    let mut summaries = Vec::with_capacity(rows.len());
    for JobRow {
        job,
        release,
        replaced,
        replaced_files,
        ..
    } in rows
    {
        let title = title_of(connection, &mut titles, &job.title_id)?;
        let parser = bowerbird_parser::for_kind(title.kind);
        let needs_help = job::left_needs_help(connection, &job.id)?;
        let last_step = job::last_step(connection, &job.id)?;
        let outcome = outcome(connection, &job)?;
        summaries.push(JobSummary {
            placed: placed(connection, &job)?,
            indexer_id: release.as_ref().map(|release| release.indexer_id.clone()),
            release_size: release
                .as_ref()
                .and_then(|release| release.bytes)
                .map(Size::from_bytes),
            release_quality: release.map(|release| parser.parse_release(&release).quality),
            replaced: if replaced_files.is_empty() {
                // A Job recorded before #893: its rows, none taken over.
                let mut files = Vec::new();
                for file in media_file::of_ids(connection, &replaced)? {
                    job::add_replaced(&mut files, job::replaced_file(&file));
                }
                files
            } else {
                replaced_files
            },
            refusals: job::refusals(connection, &job.id)?,
            canceled: canceled(connection, &job, needs_help, last_step.as_ref())?,
            taken_over: taken_over(connection, &job, last_step.as_ref())?,
            needs_help,
            outcome,
            last_step,
            part_numbers: part_numbers(connection, &job.part_ids)?,
            job,
            title,
        });
    }
    Ok(summaries)
}

pub struct JobList {
    store: Store,
}

impl Operation for JobList {
    const NAME: &'static str = "job_list";
    const DESCRIPTION: &'static str = "List Jobs, last changed first, each with its Title, its Parts' season and number, \
        its chosen Release's Tracker, size and Quality, the files it replaced \
        (`replaced`: an upgrade's old files as they were, each with its path in its Media path, \
        Quality and size), and for a succeeded \
        Job what became of its files (`placed`: `held`, still in the Library; `replaced` by a \
        later Job; `gone` from disk).";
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
    /// What a failed Job came to; null for any other.
    pub outcome: Option<JobOutcome>,
    /// Every Step, in order: what each plugin did and why.
    pub steps: Vec<StepResult>,
    /// Its Refusals, oldest first, forgotten ones too.
    pub refusals: Vec<job::JobRefusal>,
}

pub struct JobGet {
    store: Store,
}

impl Operation for JobGet {
    const NAME: &'static str = "job_get";
    const DESCRIPTION: &'static str = "Get one Job with its step results: what each Step did and why. A judged Release \
        ruled out says why in `ruled_out_words`; a missed choice in its `lead` and `words`.";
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
                let refusals = job::refusals(connection, &input.job_id)?;
                Ok(JobGetOutput {
                    outcome: outcome(connection, &job)?,
                    job,
                    steps,
                    refusals,
                })
            })
            .await?;
        Ok(output)
    }
}

/// Where Parts sit in a show, in order; empty for a film.
fn part_numbers(connection: &Connection, ids: &[PartId]) -> Result<Vec<PartNumber>, StoreError> {
    let mut numbers = Vec::new();
    for id in ids {
        numbers.extend(want::part(connection, id)?.part_number());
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
    /// The plan's `deletes_files`: the apply refuses when deleting changed since.
    pub deletes_files: Option<bool>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleRemoveOutput {
    pub title: Title,
    /// Its files on disk.
    pub files: u32,
    /// Whether removing deletes those files: unless `engine.delete_removed_files` is off.
    /// Otherwise they stay on disk.
    pub deletes_files: bool,
    /// Files the Guard would not delete, each with why: shared with another Title, a
    /// symlink, outside its Media path. They stay on disk for a person to clear.
    pub kept: Vec<String>,
    /// With deleting, its files not on disk; with apply, after a scan looked for them.
    pub files_not_found: Vec<LibraryPath>,
    /// False for a plan.
    pub applied: bool,
    /// `removed`, with `n files deleted` when it deleted any; for a plan, what saving would
    /// log. Null for a Title removed already: nothing is logged.
    pub change: Option<String>,
}

pub struct TitleRemove {
    engine: Engine,
}

impl Operation for TitleRemove {
    const NAME: &'static str = "title_remove";
    const DESCRIPTION: &'static str = "Take a film or show out of the Library: it is hidden \
        from lists, its Want is canceled, and a scan no longer takes its files in. Its files \
        are deleted unless engine.delete_removed_files is off (on by default); then they stay on disk. \
        Call with plan: true first to tell the person which, then apply with the plan's \
        deletes_files: it refuses if deleting changed since. With deleting on, it is refused \
        in Shadow and while a Media path of its files is empty or unreadable, which may be a \
        drive not mounted. want_add brings it back. On a Title removed already it changes \
        nothing: `change` null.";
    type Input = TitleRemoveInput;
    type Output = TitleRemoveOutput;

    async fn call(
        &self,
        context: CallContext,
        input: TitleRemoveInput,
    ) -> Result<TitleRemoveOutput, OperationError> {
        let commit = if input.plan {
            want::Commit::Plan
        } else {
            want::Commit::Apply
        };
        let removal = self
            .engine
            .remove_title(
                input.title_id,
                commit,
                context.caller.to_string(),
                input.deletes_files,
            )
            .await?;
        Ok(TitleRemoveOutput {
            title: removal.title,
            files: removal.files,
            deletes_files: removal.deletes_files,
            kept: removal.kept,
            files_not_found: removal.files_not_found,
            applied: removal.applied,
            change: removal.change,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleMoveInput {
    pub title_id: TitleId,
    /// Required to apply; a plan without one plans for the rules' pick.
    pub media_path_id: Option<MediaPathId>,
    /// Say what moving would do, change nothing.
    #[serde(default)]
    pub plan: bool,
    /// The plan's `files`, required to apply: refused when they differ now.
    pub files: Option<Vec<MoveFile>>,
}

pub struct TitleMove {
    engine: Engine,
}

impl Operation for TitleMove {
    const NAME: &'static str = "title_move";
    const DESCRIPTION: &'static str = "Move a Title's files to another Media path. Call \
        with plan: true first; apply with the plan's files, which refuses when they changed, \
        and queues a Task per file. Same filesystem renames, keeping hard links; another \
        copies, checks, then deletes the old file.";
    type Input = TitleMoveInput;
    type Output = TitleMoveOutput;

    async fn call(
        &self,
        context: CallContext,
        input: TitleMoveInput,
    ) -> Result<TitleMoveOutput, OperationError> {
        let commit = if input.plan {
            want::Commit::Plan
        } else {
            want::Commit::Apply
        };
        self.engine
            .move_title(
                input.title_id,
                input.media_path_id,
                commit,
                input.files,
                context.caller.to_string(),
            )
            .await
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MediaPathCheckInput {
    /// As Bowerbird sees it.
    pub path: std::path::PathBuf,
    /// The Media path being moved to `path`: it is not another Media path to overlap.
    #[serde(default)]
    pub media_path_id: Option<MediaPathId>,
}

pub struct MediaPathCheck {
    engine: Engine,
}

impl Operation for MediaPathCheck {
    const NAME: &'static str = "media_path_check";
    const DESCRIPTION: &'static str = "Say whether a folder is at a path and what placing a \
        file there can do, by media_path_list's probe, before it is a Media path. Records \
        nothing; the probe's files are removed.";
    const READ_ONLY: bool = true;
    type Input = MediaPathCheckInput;
    type Output = FolderCheck;

    async fn call(
        &self,
        _: CallContext,
        input: MediaPathCheckInput,
    ) -> Result<FolderCheck, OperationError> {
        Ok(self
            .engine
            .check_folder(input.path, input.media_path_id)
            .await)
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::LibraryPath;
    use bowerbird_core::id::MediaPathId;
    use bowerbird_core::plugin::{PartMetadata, ReleaseDates, ShowStatus, TitleMetadata};
    use bowerbird_core::{
        Caller, ExternalIds, FileNumbering, Kind, PartState, Quality, Revision, Scope, Selection,
    };
    use bowerbird_library::media_file::NewMediaFile;
    use bowerbird_wants::want::NewWant;

    use super::*;

    /// A long show's page reads summaries, then the seasons it opens (#779).
    #[tokio::test]
    async fn title_get_serves_the_parts_and_files_of_the_seasons_asked_for() {
        let dir = tempfile::tempdir().unwrap();
        let store = bowerbird_wants::testing::store(&dir);
        let title_id = store
            .call(|connection| {
                let want = want::add(
                    connection,
                    &EventBus::default(),
                    NewWant {
                        kind: Kind::Show,
                        name: "Severance".into(),
                        year: Some(2022),
                        ids: Default::default(),
                        scope: Scope::default(),
                        profile_id: ProfileId::new("hd"),
                    },
                    "local",
                )?;
                let title_id = want.title.id;
                let mut s1e1 = None;
                for (season, number, state) in [
                    (2, 1, PartState::Available),
                    (1, 1, PartState::Available),
                    (1, 2, PartState::Missing),
                    (3, 1, PartState::Skipped),
                ] {
                    let at = FileNumbering::Numbered(PartNumber { season, number });
                    let id = want::show_part(connection, &title_id, &at)?;
                    want::set_part_state(connection, &id, state)?;
                    if (season, number) == (1, 1) {
                        s1e1 = Some(id);
                    }
                }
                let s1e1 = s1e1.unwrap();
                let file = |path: &str| NewMediaFile {
                    part_id: s1e1.clone(),
                    media_path_id: MediaPathId::new("shows"),
                    path: LibraryPath::new(path),
                    bytes: 100,
                    quality: Quality::default(),
                    revision: Revision::default(),
                    unchecked: None,
                    judged_bytes: None,
                    header: Default::default(),
                    tracks: None,
                    piece: None,
                };
                media_file::record(connection, &file("old.mkv"))?;
                let new = media_file::record(connection, &file("new.mkv"))?;
                for old in media_file::retiring(connection, &s1e1, &new)? {
                    media_file::replace(connection, &old.id, &new)?;
                }
                Ok(title_id)
            })
            .await
            .unwrap();

        let get = |seasons: Vec<u32>, held_or_wanted| {
            let operation = TitleGet {
                store: store.clone(),
                served: bowerbird_wants::testing::served(),
                profiles: Profiles::builtin(),
                settings: Live::fixed(crate::EngineSettings::default()),
            };
            let input = TitleGetInput {
                title_id: title_id.clone(),
                seasons,
                held_or_wanted,
            };
            async move {
                let context = CallContext {
                    caller: Caller::User(bowerbird_core::id::UserId::generate()),
                };
                operation.call(context, input).await.unwrap()
            }
        };
        let served = |got: &TitleGetOutput| -> Vec<(Option<u32>, u32, u64, Option<usize>)> {
            got.seasons
                .iter()
                .map(|group| {
                    let parts = group.parts.as_ref().map(Vec::len);
                    (group.season, group.parts_total, group.bytes, parts)
                })
                .collect()
        };
        let paths = |got: &TitleGetOutput| -> Vec<String> {
            got.media_files
                .iter()
                .map(|f| f.file.path.as_str().to_owned())
                .collect()
        };

        let summaries = get(Vec::new(), false).await;
        assert_eq!(
            served(&summaries),
            vec![
                (Some(1), 2, 100, None),
                (Some(2), 1, 0, None),
                (Some(3), 1, 0, None)
            ],
            "the replaced file is not counted"
        );
        assert!(paths(&summaries).is_empty());
        assert_eq!(summaries.summary.counts.parts_out_all, 3);
        assert!(summaries.want.is_some());
        assert!(summaries.jobs.is_empty());

        let page = get(Vec::new(), true).await;
        assert_eq!(
            served(&page),
            vec![
                (Some(1), 2, 100, Some(2)),
                (Some(2), 1, 0, Some(1)),
                (Some(3), 1, 0, None)
            ],
            "season 3 is all skipped"
        );
        assert_eq!(paths(&page), ["new.mkv"], "the replaced file is not live");

        let third = get(vec![3], false).await;
        assert_eq!(served(&third), vec![(Some(3), 1, 0, Some(1))]);
        assert!(paths(&third).is_empty());
    }

    /// The Library card (`title_list`), the Title page's head and its season rows count
    /// one way: unaired episodes left out, a wanted special counted once out, held or not,
    /// an unwanted special only once held.
    #[tokio::test]
    async fn title_get_counts_as_title_list_and_its_seasons_add_up() {
        let dir = tempfile::tempdir().unwrap();
        let store = bowerbird_wants::testing::store(&dir);
        // A run across UTC midnight can fail: TitleGet reads today() again.
        let now = date::now_seconds();
        let day = |seconds: i64| date::timestamp(seconds)[..10].to_owned();
        let today = day(now);
        let yesterday = day(now - 86_400);
        let tomorrow = day(now + 86_400);
        let aired = move |season: u32, number: u32, air: &str| PartMetadata {
            season: Some(season),
            number: Some(number),
            name: None,
            release_dates: ReleaseDates {
                air: Some(air.to_owned()),
                ..ReleaseDates::default()
            },
            running_minutes: None,
            absolute: None,
            tvdb_id: None,
        };
        let metadata = TitleMetadata {
            kind: Kind::Show,
            name: "Severance".into(),
            year: Some(2022),
            ids: ExternalIds {
                tmdb_id: Some(95396),
                ..ExternalIds::default()
            },
            parts: vec![
                aired(1, 1, "2022-02-18"),
                aired(1, 2, &yesterday),
                aired(1, 3, &today),
                aired(1, 4, "2099-01-01"),
                aired(0, 1, "2021-12-01"),
                aired(0, 2, "2021-12-02"),
                aired(0, 3, "2021-12-03"),
                aired(0, 4, "2099-01-01"),
            ],
            poster: None,
            aliases: Vec::new(),
            original_name: None,
            overview: None,
            status: Some(ShowStatus::Ended),
            facts: Default::default(),
            orders: Vec::new(),
            language_names: Vec::new(),
        };
        let at = |season, number| PartNumber { season, number };
        let scope = Scope {
            selection: Selection::Chosen {
                seasons: [1].into(),
                parts: [at(0, 1), at(0, 4)].into(),
                seasonless: false,
            },
            future: false,
            specials: false,
        };
        let match_today = today.clone();
        let (title_id, listed) = store
            .call(move |connection| {
                let bus = EventBus::default();
                let want = want::add(
                    connection,
                    &bus,
                    NewWant {
                        kind: Kind::Show,
                        name: "Severance".into(),
                        year: Some(2022),
                        ids: metadata.ids.clone(),
                        scope,
                        profile_id: ProfileId::new("hd"),
                    },
                    "local",
                )?;
                let want = want::match_title(
                    connection,
                    &bus,
                    &want.id,
                    &metadata,
                    None,
                    &match_today,
                    bowerbird_core::date::now_seconds(),
                    &want::adopts_nothing(),
                    None,
                )?;
                for part in want::parts(connection, &want.title.id)? {
                    // S1E1 held as wanted; S0E2 held though nobody wanted it.
                    if matches!(
                        (part.season, part.number),
                        (Some(1), Some(1)) | (Some(0), Some(2))
                    ) {
                        want::set_part_state(connection, &part.id, PartState::Available)?;
                    }
                }
                let every = want::TitleFilter {
                    held: None,
                    limit: 10,
                    ..want::TitleFilter::default()
                };
                Ok((
                    want.title.id,
                    want::titles(connection, &bowerbird_wants::testing::served(), &every)?.titles,
                ))
            })
            .await
            .unwrap();

        let context = CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let got = TitleGet {
            store,
            served: bowerbird_wants::testing::served(),
            profiles: Profiles::builtin(),
            settings: Live::fixed(crate::EngineSettings::default()),
        }
        .call(
            context,
            TitleGetInput {
                title_id,
                seasons: Vec::new(),
                held_or_wanted: true,
            },
        )
        .await
        .unwrap();
        assert_eq!(listed, vec![got.summary.clone()], "card and page agree");
        assert_eq!(got.summary.title.status, Some(ShowStatus::Ended));

        // S1E1, S1E2 aired yesterday, the wanted S0E1 and the held S0E2; not S1E3 airing
        // today, the unwanted S0E3 or anything in 2099.
        assert_eq!(
            (
                got.summary.counts.parts_out_all,
                got.summary.counts.parts_available
            ),
            (4, 2)
        );
        let seasons: Vec<(Option<u32>, u32, u32)> = got
            .seasons
            .iter()
            .map(|group| {
                (
                    group.season,
                    group.counts.parts_available,
                    group.counts.parts_out_all,
                )
            })
            .collect();
        assert_eq!(seasons, vec![(Some(0), 1, 2), (Some(1), 1, 2)]);

        let s1 = got
            .seasons
            .iter()
            .find(|group| group.season == Some(1))
            .unwrap();
        assert_eq!(s1.parts_total, 4);
        assert_eq!(
            (s1.first_out_date.as_deref(), s1.last_out_date.as_deref()),
            (Some("2022-02-19"), Some("2099-01-02"))
        );
        let dated: Vec<(bool, Option<&str>)> = s1
            .parts
            .iter()
            .flatten()
            .map(|dated| (dated.out, dated.out_date.as_deref()))
            .collect();
        assert_eq!(
            dated,
            vec![
                (true, Some("2022-02-19")),
                (true, Some(today.as_str())),
                (false, Some(tomorrow.as_str())),
                (false, Some("2099-01-02")),
            ],
            "out the day after it airs"
        );
    }

    /// A show no metadata source knows: two held episodes, no dates (#1471).
    #[test]
    fn a_season_of_held_episodes_with_no_dates_counts_them_out() {
        let title_id = TitleId::generate();
        let episode = |number, state| Part {
            id: PartId::generate(),
            title_id: title_id.clone(),
            state,
            season: Some(1),
            number: Some(number),
            name: None,
            release_dates: ReleaseDates::default(),
            absolute: None,
            tvdb_id: None,
        };
        let parts = vec![
            episode(1, PartState::Available),
            episode(2, PartState::Available),
            episode(3, PartState::Unreleased),
        ];
        let groups = by_season(
            parts,
            true,
            &HashMap::new(),
            &HashMap::new(),
            &HashSet::new(),
            None,
            &date::today(),
        );
        // Served, so the season carries its Parts to read `out` from.
        let season = TitleSeason::of(groups.into_iter().next().unwrap(), &[], true);
        let out: Vec<bool> = season
            .parts
            .iter()
            .flatten()
            .map(|dated| dated.out)
            .collect();
        assert_eq!(season.counts.parts_available, 2);
        assert_eq!(out, vec![true, true, false]);
    }

    /// `judging`, adding the Titles each judgment is handed to `judged`.
    fn counting(
        judging: JudgedThrough,
        judged: Arc<std::sync::atomic::AtomicUsize>,
    ) -> JudgedThrough {
        Arc::new(move |files| {
            let judged_of = judging(files);
            let judged = Arc::clone(&judged);
            Arc::new(move |connection, titles, page| {
                judged.fetch_add(titles.len(), std::sync::atomic::Ordering::Relaxed);
                judged_of(connection, titles, page)
            })
        })
    }

    /// #2812: the Library reads every held Title page by page. Over the whole read each Title
    /// is judged once, and each row says what the Wants better filter keeps, whatever its Want.
    /// #2842: a row is judged from the Parts its page read, the filter from the store, and a
    /// pick, a stopped upgrade and a Locked Title keep their file on both.
    #[tokio::test]
    async fn reading_the_library_page_by_page_judges_each_title_once() {
        const TITLES: usize = 40;
        let dir = tempfile::tempdir().unwrap();
        let store = bowerbird_wants::testing::store(&dir);
        store
            .call(|connection| {
                for n in 0..TITLES {
                    let want = want::add(
                        connection,
                        &EventBus::default(),
                        NewWant {
                            kind: Kind::Film,
                            name: format!("Film {n}"),
                            year: Some(2000),
                            ids: Default::default(),
                            scope: Scope::default(),
                            profile_id: ProfileId::new("full"),
                        },
                        "local",
                    )?;
                    let part_id = want::film_part(connection, &want.title.id)?;
                    want::set_part_state(connection, &part_id, PartState::Available)?;
                    let resolution = if n % 4 == 0 || n % 10 == 3 {
                        "480p"
                    } else {
                        "1080p"
                    };
                    media_file::record(
                        connection,
                        &NewMediaFile {
                            part_id: part_id.clone(),
                            media_path_id: MediaPathId::new("films"),
                            path: LibraryPath::new(format!("Film {n}/a.mkv")),
                            bytes: 100,
                            quality: serde_json::from_value(serde_json::json!({
                                "source": "blu_ray", "resolution": resolution,
                            }))?,
                            revision: Revision::default(),
                            unchecked: None,
                            judged_bytes: None,
                            header: Default::default(),
                            tracks: None,
                            piece: None,
                        },
                    )?;
                    match n % 10 {
                        // As library_scan adopts: the Title and its Profile, no Want.
                        0 | 5 => {
                            connection.execute("DELETE FROM want WHERE id = ?1", [&want.id])?;
                        }
                        1 | 6 => {
                            want::cancel(connection, &EventBus::default(), &want.id, "local")?;
                        }
                        2 => {
                            want::set_locked_in(connection, &want.title.id, true)?;
                        }
                        3 => want::set_picked(connection, &[part_id], true)?,
                        4 => want::set_stopped(connection, &[part_id], true)?,
                        _ => {}
                    }
                }
                Ok(())
            })
            .await
            .unwrap();
        let profiles: BTreeMap<ProfileId, bowerbird_core::Profile> =
            serde_json::from_value(serde_json::json!({
                "full": { "levels": [{ "resolution": "1080p" }] },
            }))
            .unwrap();
        let profiles = Profiles::new(tokio::sync::watch::channel(Arc::new(profiles)).1);
        let judged = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let judging = counting(
            crate::engine::judging(
                profiles.clone(),
                Live::fixed(crate::EngineSettings::default()),
            ),
            Arc::clone(&judged),
        );
        let list = TitleList {
            store,
            library_config: LibraryConfig::new(
                tokio::sync::watch::channel(Arc::new(BTreeMap::new())).1,
            ),
            served: Served {
                unplaceable_of: want::all_placeable(),
                has_indexer: Arc::new(|_| true),
                judged_of: judging(None),
            },
            judging,
            profiles,
        };
        let context = || CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let input = |value| serde_json::from_value::<TitleListInput>(value).unwrap();

        let mut rows = BTreeMap::new();
        let mut offset = 0;
        loop {
            let page = list
                .call(
                    context(),
                    input(serde_json::json!({ "limit": 15, "offset": offset })),
                )
                .await
                .unwrap();
            for row in page.page.items {
                rows.insert(row.summary.title.name.clone(), row.wants_better);
            }
            match page.page.next_offset {
                Some(next) => offset = next,
                None => break,
            }
        }
        assert_eq!(rows.len(), TITLES);
        let judged = judged.load(std::sync::atomic::Ordering::Relaxed);
        assert!(judged <= TITLES, "{judged} Titles judged for {TITLES}");

        let filtered = list
            .call(
                context(),
                input(serde_json::json!({ "wants_better": true })),
            )
            .await
            .unwrap();
        let kept: BTreeSet<String> = (filtered.page.items.into_iter())
            .map(|row| row.summary.title.name)
            .collect();
        let flagged: BTreeSet<String> = (rows.into_iter())
            .filter_map(|(name, wants_better)| wants_better.then_some(name))
            .collect();
        // The 480p films of open Wants: not picked, stopped or Locked.
        let open: BTreeSet<String> = [8, 28].iter().map(|n| format!("Film {n}")).collect();
        assert_eq!(flagged, open);
        assert_eq!(flagged, kept);
    }

    /// #2813: read page by page, each held Title's files are read once, though its page both
    /// judges and measures them, and every Title is placed for the counts once, on the first
    /// page. The rows are what one whole read gives.
    #[tokio::test]
    async fn reading_the_library_page_by_page_reads_each_file_once_and_places_once() {
        const FILMS: usize = 12;
        const SHOWS: usize = 4;
        let dir = tempfile::tempdir().unwrap();
        let store = bowerbird_wants::testing::store(&dir);
        store
            .call(|connection| {
                let file = |connection: &rusqlite::Connection, part_id, path: String, n| {
                    want::set_part_state(connection, &part_id, PartState::Available)?;
                    let resolution = if n % 3 == 0 { "720p" } else { "1080p" };
                    media_file::record(
                        connection,
                        &NewMediaFile {
                            part_id,
                            media_path_id: MediaPathId::new("media"),
                            path: LibraryPath::new(path),
                            bytes: 2_000_000_000,
                            quality: serde_json::from_value(serde_json::json!({
                                "source": "web_dl", "resolution": resolution,
                            }))?,
                            revision: Revision::default(),
                            unchecked: None,
                            judged_bytes: None,
                            header: Default::default(),
                            tracks: None,
                            piece: None,
                        },
                    )
                };
                for n in 0..FILMS + SHOWS {
                    let kind = if n < FILMS { Kind::Film } else { Kind::Show };
                    let want = want::add(
                        connection,
                        &EventBus::default(),
                        NewWant {
                            kind,
                            name: format!("Title {n}"),
                            year: Some(2000),
                            ids: Default::default(),
                            scope: Scope::default(),
                            profile_id: ProfileId::new("full"),
                        },
                        "local",
                    )?;
                    if kind == Kind::Film {
                        let part_id = want::film_part(connection, &want.title.id)?;
                        file(connection, part_id, format!("Title {n}/a.mkv"), n)?;
                    } else {
                        for episode in 1..=3 {
                            let metadata = PartMetadata {
                                season: Some(1),
                                number: Some(episode),
                                name: None,
                                release_dates: ReleaseDates::default(),
                                running_minutes: Some(45),
                                absolute: None,
                                tvdb_id: None,
                            };
                            let part_id = want::add_part(
                                connection,
                                &want.title.id,
                                &Scope::default(),
                                &metadata,
                                &[],
                                None,
                                bowerbird_core::Announced::Before,
                                "2026-01-01",
                            )?;
                            file(
                                connection,
                                part_id,
                                format!("Title {n}/S01E0{episode}.mkv"),
                                n,
                            )?;
                        }
                    }
                    // Half have no Want, as library_scan adopts them: only `held_rates` reads those.
                    if n % 2 == 0 {
                        connection.execute("DELETE FROM want WHERE id = ?1", [&want.id])?;
                    }
                }
                Ok(())
            })
            .await
            .unwrap();
        let profiles: BTreeMap<ProfileId, bowerbird_core::Profile> =
            serde_json::from_value(serde_json::json!({
                "full": { "levels": [
                    { "resolution": "2160p", "target": "8GB/h" },
                    { "resolution": "1080p", "target": "4GB/h" },
                ] },
            }))
            .unwrap();
        let profiles = Profiles::new(tokio::sync::watch::channel(Arc::new(profiles)).1);
        let judging = crate::engine::judging(
            profiles.clone(),
            Live::fixed(crate::EngineSettings::default()),
        );
        let list = TitleList {
            store: store.clone(),
            library_config: LibraryConfig::new(
                tokio::sync::watch::channel(Arc::new(BTreeMap::new())).1,
            ),
            served: Served {
                unplaceable_of: want::all_placeable(),
                has_indexer: Arc::new(|_| true),
                judged_of: judging(None),
            },
            judging,
            profiles,
        };
        let context = || CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let input = |value| serde_json::from_value::<TitleListInput>(value).unwrap();
        let shown = |row: &ListedTitle| {
            serde_json::json!([
                row.summary.title.id,
                row.media_path_id,
                row.hdr,
                row.per_hour,
                row.target,
                row.wants_better,
                row.warned
            ])
        };
        let whole = list
            .call(context(), input(serde_json::json!({ "sort": "added" })))
            .await
            .unwrap();
        let whole: Vec<serde_json::Value> = whole.page.items.iter().map(shown).collect();
        assert_eq!(whole.len(), FILMS + SHOWS);
        assert!(whole.iter().any(|row| row[3].is_u64()), "{whole:#?}");

        // Each statement run, whitespace collapsed.
        let ran = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let sink = Arc::clone(&ran);
        store
            .read(move |connection| {
                connection.trace_v2(
                    rusqlite::trace::TraceEventCodes::SQLITE_TRACE_STMT,
                    Some(move |event: rusqlite::trace::TraceEvent<'_>| {
                        if let rusqlite::trace::TraceEvent::Stmt(statement, _) = event {
                            let sql = statement.sql();
                            let sql = sql.split_whitespace().collect::<Vec<_>>().join(" ");
                            sink.lock().unwrap().push(sql);
                        }
                    }),
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let mut paged = Vec::new();
        let mut counted = Vec::new();
        const FILES: &str = "ORDER BY part.id, media_file.id DESC";
        let files_read = || {
            (ran.lock().unwrap().iter())
                .filter(|sql| sql.contains(FILES))
                .count()
        };
        let mut offset = 0;
        loop {
            let before = files_read();
            let page = list
                .call(
                    context(),
                    input(serde_json::json!({ "sort": "added", "limit": 5, "offset": offset })),
                )
                .await
                .unwrap();
            // #2830: a page reads its rows' files together, the Titles judged then those not.
            assert!(
                (1..=2).contains(&(files_read() - before)),
                "each Title's files read once, a page's together"
            );
            paged.extend(page.page.items.iter().map(shown));
            counted.push(page.all);
            match page.page.next_offset {
                Some(next) => offset = next,
                None => break,
            }
        }
        assert_eq!(paged, whole);
        assert_eq!(counted[0], Some(u32::try_from(FILMS + SHOWS).unwrap()));
        assert!(counted[1..].iter().all(Option::is_none), "{counted:?}");

        // #2842: asked without counts, the first page places no Title and lists the same rows.
        let uncounted = list
            .call(
                context(),
                input(serde_json::json!({ "sort": "added", "counts": false })),
            )
            .await
            .unwrap();
        assert_eq!(uncounted.all, None);
        assert!((uncounted.media_paths.iter()).all(|tab| tab.titles.is_none()));
        let rows: Vec<serde_json::Value> = uncounted.page.items.iter().map(shown).collect();
        assert_eq!(rows, whole);

        let ran = ran.lock().unwrap();
        let runs = |of: &str| ran.iter().filter(|sql| sql.contains(of)).count();
        assert_eq!(
            runs("SELECT title.id, title.body, (SELECT media_file.media_path_id"),
            1,
            "every Title placed once"
        );
    }

    /// #2824: read page by page, a page reads its Wants in one statement and counts the filter
    /// with its rows, never per row or in a second walk. Each page still says the whole total,
    /// a page past the end too.
    #[tokio::test]
    async fn a_library_page_reads_its_wants_together_and_counts_with_its_rows() {
        const TITLES: usize = 10;
        const PAGE: usize = 4;
        let dir = tempfile::tempdir().unwrap();
        let store = bowerbird_wants::testing::store(&dir);
        store
            .call(|connection| {
                for n in 0..TITLES {
                    let want = want::add(
                        connection,
                        &EventBus::default(),
                        NewWant {
                            kind: Kind::Film,
                            name: format!("Film {n}"),
                            year: Some(2000),
                            ids: Default::default(),
                            scope: Scope::default(),
                            profile_id: ProfileId::new("full"),
                        },
                        "local",
                    )?;
                    let part_id = want::film_part(connection, &want.title.id)?;
                    want::set_part_state(connection, &part_id, PartState::Available)?;
                    media_file::record(
                        connection,
                        &NewMediaFile {
                            part_id,
                            media_path_id: MediaPathId::new("films"),
                            path: LibraryPath::new(format!("Film {n}/a.mkv")),
                            bytes: 100,
                            quality: serde_json::from_value(serde_json::json!({
                                "source": "blu_ray", "resolution": "1080p",
                            }))?,
                            revision: Revision::default(),
                            unchecked: None,
                            judged_bytes: None,
                            header: Default::default(),
                            tracks: None,
                            piece: None,
                        },
                    )?;
                    // As library_scan adopts: no Want.
                    if n % 3 == 0 {
                        connection.execute("DELETE FROM want WHERE id = ?1", [&want.id])?;
                    }
                }
                Ok(())
            })
            .await
            .unwrap();
        let profiles: BTreeMap<ProfileId, bowerbird_core::Profile> =
            serde_json::from_value(serde_json::json!({
                "full": { "levels": [{ "resolution": "2160p" }, { "resolution": "1080p" }] },
            }))
            .unwrap();
        let profiles = Profiles::new(tokio::sync::watch::channel(Arc::new(profiles)).1);
        let judging = crate::engine::judging(
            profiles.clone(),
            Live::fixed(crate::EngineSettings::default()),
        );
        let list = TitleList {
            store: store.clone(),
            library_config: LibraryConfig::new(
                tokio::sync::watch::channel(Arc::new(BTreeMap::new())).1,
            ),
            served: Served {
                unplaceable_of: want::all_placeable(),
                has_indexer: Arc::new(|_| true),
                judged_of: judging(None),
            },
            judging,
            profiles,
        };
        let context = || CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let input = |value| serde_json::from_value::<TitleListInput>(value).unwrap();
        let shown = |row: &ListedTitle| serde_json::to_value(row).unwrap();
        let whole = list
            .call(context(), input(serde_json::json!({ "held": true })))
            .await
            .unwrap();
        let whole: Vec<serde_json::Value> = whole.page.items.iter().map(shown).collect();
        assert_eq!(whole.len(), TITLES);

        // Each statement run, whitespace collapsed.
        let ran = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let sink = Arc::clone(&ran);
        store
            .read(move |connection| {
                connection.trace_v2(
                    rusqlite::trace::TraceEventCodes::SQLITE_TRACE_STMT,
                    Some(move |event: rusqlite::trace::TraceEvent<'_>| {
                        if let rusqlite::trace::TraceEvent::Stmt(statement, _) = event {
                            let sql = statement.sql();
                            let sql = sql.split_whitespace().collect::<Vec<_>>().join(" ");
                            sink.lock().unwrap().push(sql);
                        }
                    }),
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let mut paged = Vec::new();
        let mut pages = 0;
        let mut offset = 0;
        loop {
            let page = list
                .call(
                    context(),
                    input(serde_json::json!({ "held": true, "limit": PAGE, "offset": offset })),
                )
                .await
                .unwrap();
            pages += 1;
            assert_eq!(page.page.total, u32::try_from(TITLES).unwrap());
            paged.extend(page.page.items.iter().map(shown));
            match page.page.next_offset {
                Some(next) => offset = next,
                None => break,
            }
        }
        assert_eq!(paged, whole);
        assert_eq!(pages, TITLES.div_ceil(PAGE));
        {
            let ran = ran.lock().unwrap();
            let runs = |of: &str| ran.iter().filter(|sql| sql.contains(of)).count();
            assert_eq!(
                runs("FROM want WHERE title_id = ?1"),
                0,
                "no Want read per row"
            );
            assert_eq!(
                runs(
                    "SELECT want.id, want.body, title.id, title.body \
                     FROM want JOIN title ON title.id = want.title_id WHERE want.title_id IN"
                ),
                pages,
                "each page's Wants in one statement"
            );
            assert_eq!(
                runs("SELECT count(*) FROM title"),
                0,
                "counted with the rows"
            );
        }

        let past = list
            .call(
                context(),
                input(serde_json::json!({ "held": true, "offset": TITLES + 5 })),
            )
            .await
            .unwrap();
        assert!(past.page.items.is_empty());
        assert_eq!(past.page.total, u32::try_from(TITLES).unwrap());
    }

    /// #2830, #2836: a Library page works out its rows' states, placement and counts in
    /// statements for the whole page, so a page of shows runs as many statements for 6 rows as
    /// for 2, and never reads a Title's Parts, files or Warnings on their own. The rows are those
    /// one whole read gives.
    #[tokio::test]
    async fn a_library_page_runs_as_many_statements_for_many_rows_as_for_few() {
        const SHOWS: usize = 6;
        let dir = tempfile::tempdir().unwrap();
        let store = bowerbird_wants::testing::store(&dir);
        store
            .call(|connection| {
                for n in 0..SHOWS {
                    let want = want::add(
                        connection,
                        &EventBus::default(),
                        NewWant {
                            kind: Kind::Show,
                            name: format!("Show {n}"),
                            year: Some(2000),
                            ids: Default::default(),
                            scope: Scope::default(),
                            profile_id: ProfileId::new("full"),
                        },
                        "local",
                    )?;
                    for episode in 1..=4 {
                        let metadata = PartMetadata {
                            season: Some(1),
                            number: Some(episode),
                            name: None,
                            release_dates: ReleaseDates {
                                air: Some(format!("2001-01-0{episode}")),
                                ..ReleaseDates::default()
                            },
                            running_minutes: Some(45),
                            absolute: None,
                            tvdb_id: None,
                        };
                        let part_id = want::add_part(
                            connection,
                            &want.title.id,
                            &Scope::default(),
                            &metadata,
                            &[],
                            None,
                            bowerbird_core::Announced::Before,
                            "2026-01-01",
                        )?;
                        // The last episode is missing, so each row counts one Part short, and
                        // a `file_gone` names it, so the page reads Warnings too.
                        if episode == 4 {
                            warning::raise(
                                connection,
                                &warning::NewWarning {
                                    kind: bowerbird_core::WarningKind::FileGone,
                                    subject: warning::Subject::Title(want.title.id.clone()),
                                    want_id: None,
                                    part_ids: vec![part_id],
                                    paths: Vec::new(),
                                    reason: None,
                                    client: None,
                                    release_id: None,
                                    release_name: None,
                                    message: "gone".into(),
                                },
                            )?;
                            continue;
                        }
                        want::set_part_state(connection, &part_id, PartState::Available)?;
                        let resolution = if episode == 1 { "720p" } else { "1080p" };
                        media_file::record(
                            connection,
                            &NewMediaFile {
                                part_id,
                                media_path_id: MediaPathId::new("tv"),
                                path: LibraryPath::new(format!(
                                    "Show {n}/Show.{n}.S01E0{episode}.{resolution}.WEB-DL-GRP.mkv"
                                )),
                                bytes: 1_000_000_000,
                                quality: serde_json::from_value(serde_json::json!({
                                    "source": "web_dl", "resolution": resolution,
                                }))?,
                                revision: Revision::default(),
                                unchecked: None,
                                judged_bytes: None,
                                header: Default::default(),
                                tracks: None,
                                piece: None,
                            },
                        )?;
                    }
                    // As library_scan adopts: no Want. The rest are matched, so their state says
                    // where their files go.
                    if n % 3 == 0 {
                        connection.execute("DELETE FROM want WHERE id = ?1", [&want.id])?;
                    } else {
                        connection.execute(
                            "UPDATE want SET body = json_set(body, '$.matched_at', '2026-01-01T00:00:00Z')
                             WHERE id = ?1",
                            [&want.id],
                        )?;
                        connection.execute(
                            "UPDATE title SET body = json_set(body, '$.ids.tmdb_id', ?2)
                             WHERE id = ?1",
                            (&want.title.id, i64::try_from(n).unwrap()),
                        )?;
                    }
                }
                Ok(())
            })
            .await
            .unwrap();
        let profiles: BTreeMap<ProfileId, bowerbird_core::Profile> =
            serde_json::from_value(serde_json::json!({
                "full": { "levels": [
                    { "resolution": "1080p", "target": "2GB/h" },
                    { "resolution": "720p", "target": "1GB/h" },
                ] },
            }))
            .unwrap();
        let profiles = Profiles::new(tokio::sync::watch::channel(Arc::new(profiles)).1);
        let judging = crate::engine::judging(
            profiles.clone(),
            Live::fixed(crate::EngineSettings::default()),
        );
        // Only films have a Media path: the shows' files sit in one the Library no longer
        // has, so each row's Want is placed and found to have no place.
        let library = bowerbird_core::Library {
            media_paths: vec![bowerbird_core::MediaPath {
                id: MediaPathId::new("films"),
                path: "/films".into(),
                storage: bowerbird_core::Storage::default(),
                placement: vec![bowerbird_core::PlacementRule {
                    kind: Kind::Film,
                    tags: Vec::new(),
                }],
            }],
            max_gone: bowerbird_core::Percent::whole(10),
            auto_adopt: true,
            adopted_profile: None,
            adopted_follow: false,
            default_for_films: None,
            default_for_shows: None,
        };
        let library_config = LibraryConfig::new(
            tokio::sync::watch::channel(Arc::new(BTreeMap::from([(
                bowerbird_core::id::LibraryId::new(bowerbird_core::Library::ID),
                library,
            )])))
            .1,
        );
        let list = TitleList {
            store: store.clone(),
            library_config: library_config.clone(),
            served: Served {
                unplaceable_of: unplaceable_of(library_config, bowerbird_core::Mode::Active),
                has_indexer: Arc::new(|_| true),
                judged_of: judging(None),
            },
            judging,
            profiles,
        };
        let context = || CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let input = |value| serde_json::from_value::<TitleListInput>(value).unwrap();

        let ran = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let sink = Arc::clone(&ran);
        store
            .read(move |connection| {
                connection.trace_v2(
                    rusqlite::trace::TraceEventCodes::SQLITE_TRACE_STMT,
                    Some(move |event: rusqlite::trace::TraceEvent<'_>| {
                        if let rusqlite::trace::TraceEvent::Stmt(statement, _) = event {
                            let sql = statement.sql();
                            let sql = sql.split_whitespace().collect::<Vec<_>>().join(" ");
                            sink.lock().unwrap().push(sql);
                        }
                    }),
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let mut statements = Vec::new();
        let mut rows = Vec::new();
        for limit in [2, SHOWS] {
            ran.lock().unwrap().clear();
            let page = list
                .call(context(), input(serde_json::json!({ "limit": limit })))
                .await
                .unwrap();
            assert_eq!(page.page.items.len(), limit);
            rows.push(serde_json::to_value(&page.page.items).unwrap());
            let ran = ran.lock().unwrap();
            for one_title in [
                "title_id = ?1",
                "FROM title WHERE id = ?1",
                "FROM warning WHERE id = ?1",
            ] {
                let per_row: Vec<&String> =
                    ran.iter().filter(|sql| sql.contains(one_title)).collect();
                assert!(per_row.is_empty(), "read a Title at a time: {per_row:#?}");
            }
            // Open Warnings by subject: only the download client's, once.
            let subject = ran.iter().filter(|sql| sql.contains("title_id IS ?2"));
            assert_eq!(subject.count(), 1);
            statements.push(ran.len());
        }
        assert_eq!(
            statements[0], statements[1],
            "statements for 2 rows, then 6"
        );
        // Nothing a row shows changed: the first rows of the long page are the short page.
        let whole = rows[1].as_array().unwrap();
        assert_eq!(rows[0].as_array().unwrap()[..], whole[..2]);
        assert!(
            (whole.iter()).all(|row| row["parts_available"] == 3 && row["parts_out_all"] == 4),
            "{whole:#?}"
        );
        assert!(
            (whole.iter()).any(|row| row["want_state"] == "no_place"),
            "{whole:#?}"
        );
        assert!(
            (whole.iter()).any(|row| row["wants_better"] == true),
            "{whole:#?}"
        );
    }

    /// #2842: a Library page runs as many statements for shows of 20 episodes as of 2. It
    /// reads the Parts once, for its counts, states and judging, and the Titles' Media paths
    /// once, for its placement and its rows.
    #[tokio::test]
    async fn a_library_page_runs_as_many_statements_for_long_shows_as_for_short() {
        let mut ran = Vec::new();
        for episodes in [2, 20] {
            let dir = tempfile::tempdir().unwrap();
            let store = bowerbird_wants::testing::store(&dir);
            store
                .call(move |connection| {
                    for n in 0..3 {
                        let want = want::add(
                            connection,
                            &EventBus::default(),
                            NewWant {
                                kind: Kind::Show,
                                name: format!("Show {n}"),
                                year: Some(2000),
                                ids: Default::default(),
                                scope: Scope::default(),
                                profile_id: ProfileId::new("full"),
                            },
                            "local",
                        )?;
                        for number in 1..=episodes {
                            let at = FileNumbering::Numbered(PartNumber { season: 1, number });
                            let part_id = want::show_part(connection, &want.title.id, &at)?;
                            want::set_part_state(connection, &part_id, PartState::Available)?;
                            media_file::record(
                                connection,
                                &NewMediaFile {
                                    part_id,
                                    media_path_id: MediaPathId::new("tv"),
                                    path: LibraryPath::new(format!("Show {n}/S01E{number:02}.mkv")),
                                    bytes: 1_000_000_000,
                                    quality: serde_json::from_value(serde_json::json!({
                                        "source": "web_dl", "resolution": "720p",
                                    }))?,
                                    revision: Revision::default(),
                                    unchecked: None,
                                    judged_bytes: None,
                                    header: Default::default(),
                                    tracks: None,
                                    piece: None,
                                },
                            )?;
                        }
                    }
                    Ok(())
                })
                .await
                .unwrap();
            let profiles: BTreeMap<ProfileId, bowerbird_core::Profile> =
                serde_json::from_value(serde_json::json!({
                    "full": { "levels": [{ "resolution": "1080p" }, { "resolution": "720p" }] },
                }))
                .unwrap();
            let profiles = Profiles::new(tokio::sync::watch::channel(Arc::new(profiles)).1);
            let judging = crate::engine::judging(
                profiles.clone(),
                Live::fixed(crate::EngineSettings::default()),
            );
            let library = bowerbird_core::Library {
                media_paths: vec![bowerbird_core::MediaPath {
                    id: MediaPathId::new("tv"),
                    path: "/tv".into(),
                    storage: bowerbird_core::Storage::default(),
                    placement: vec![bowerbird_core::PlacementRule {
                        kind: Kind::Show,
                        tags: Vec::new(),
                    }],
                }],
                max_gone: bowerbird_core::Percent::whole(10),
                auto_adopt: true,
                adopted_profile: None,
                adopted_follow: false,
                default_for_films: None,
                default_for_shows: None,
            };
            let library_config = LibraryConfig::new(
                tokio::sync::watch::channel(Arc::new(BTreeMap::from([(
                    bowerbird_core::id::LibraryId::new(bowerbird_core::Library::ID),
                    library,
                )])))
                .1,
            );
            let list = TitleList {
                store: store.clone(),
                library_config: library_config.clone(),
                served: Served {
                    unplaceable_of: unplaceable_of(library_config, bowerbird_core::Mode::Active),
                    has_indexer: Arc::new(|_| true),
                    judged_of: judging(None),
                },
                judging,
                profiles,
            };
            let seen = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
            let sink = Arc::clone(&seen);
            store
                .read(move |connection| {
                    connection.trace_v2(
                        rusqlite::trace::TraceEventCodes::SQLITE_TRACE_STMT,
                        Some(move |event: rusqlite::trace::TraceEvent<'_>| {
                            if let rusqlite::trace::TraceEvent::Stmt(statement, _) = event {
                                let sql = statement.sql();
                                let sql = sql.split_whitespace().collect::<Vec<_>>().join(" ");
                                sink.lock().unwrap().push(sql);
                            }
                        }),
                    )?;
                    Ok(())
                })
                .await
                .unwrap();
            let input = serde_json::from_value::<TitleListInput>(serde_json::json!({}));
            let page = list
                .call(
                    CallContext {
                        caller: Caller::User(bowerbird_core::id::UserId::generate()),
                    },
                    input.unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(page.page.items.len(), 3);
            assert!((page.page.items.iter()).all(|row| row.wants_better));
            ran.push(seen.lock().unwrap().clone());
        }
        assert_eq!(ran[0].len(), ran[1].len(), "{:#?}", ran[1]);
        // Each Part's state and kept file came from the page's one read of its Parts.
        for read_again in [
            "json_extract(body, '$.running_minutes')",
            "FROM title CROSS JOIN part",
        ] {
            assert!(
                !ran[1].iter().any(|sql| sql.contains(read_again)),
                "{read_again}"
            );
        }
        let placed = (ran[1].iter())
            .filter(|sql| {
                sql.contains("json_extract(title.body, '$.picked_media_path_id') FROM title")
            })
            .count();
        assert_eq!(placed, 1, "{:#?}", ran[1]);
    }
}
