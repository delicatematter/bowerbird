use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use bowerbird_auth::{CallerName, caller_names};
use bowerbird_config::config::{Change, Config};
use bowerbird_core::SeedingRule;
use bowerbird_core::id::{
    JobId, MediaPathId, PartId, ProfileId, RefusalId, ReleaseId, TitleId, TrackerId, WantId,
    WarningId,
};
use bowerbird_core::plugin::{
    ClientDownload, ClientDownloadId, ClientState, DownloadFile, DownloadState, EpisodeOrder,
    Rating, ReleaseDates, Stuck,
};
use bowerbird_core::store::{Store, StoreError};
use bowerbird_core::want::{Seeks, season_airing};
use bowerbird_core::{
    CallContext, ErrorKind, HdrSeen, JobOutcome, Kind, Library, LibraryPath, Limit, MediaPath,
    NoInput, NotSearched, Offset, Operation, OperationError, Page, PartNumber, PartState, Quality,
    Registry, RegistryError, ReplacedFile, Resolution, Size, Tag, Title, TitleFlag, TokenScope,
    ToolClass, Want, WantDetail, Warning, WarningAnswer, WarningKind, date,
};
use bowerbird_library::LiveLibrary;
use bowerbird_library::doctor::{self, Finding};
use bowerbird_library::media_file::{self, MediaFile};
use bowerbird_library::media_path_choice;
use bowerbird_library::media_path_storage::{self, unplaceable_of};
use bowerbird_profiles::Profiles;
use bowerbird_titles::cleanup::{self, CleanupState};
use bowerbird_titles::want::{
    PartCounts, Served, TitleFilter, TitleSort, TitleSummary, WantedPart,
};
use bowerbird_titles::{DatedPart, PartGroup, by_season, tag, want, warning};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::cleanup::{CleanupApprove, CleanupList};
use crate::cross_seed::{self, CrossSeed};
use crate::engine::{
    Engine, FolderCheck, JudgedThrough, Looking, Owes, PageFiles, SeasonAsk, TitleFiles,
    judge_held, measured_over, stops_now,
};
use crate::feed::Feed;
use crate::held_rate::held_rates;
use crate::job::{self, Job, JobRow, JobState, StepDetail, StepResult};
use crate::judged_library::KeptPageOf;
use crate::match_attempt::{self, MatchAttempt};
use crate::moving::{MoveFile, TitleMoveOutput};
use crate::plugins::SeedingRules;
use crate::refusal::{self, Refusal};
use crate::same_file;

pub fn register(
    registry: &mut Registry,
    engine: &Engine,
    store: &Store,
    config: &Config,
) -> Result<(), RegistryError> {
    registry
        .register(TitleSearch {
            engine: engine.clone(),
        })?
        .register(TitleSetPick {
            engine: engine.clone(),
        })?
        .register(TitleListReleases {
            engine: engine.clone(),
        })?
        .register(ReleaseRank {
            engine: engine.clone(),
        })?
        .register(crate::title_update::TitleUpdate {
            engine: engine.clone(),
        })?
        .register(CleanupList {
            engine: engine.clone(),
        })?
        .register(CleanupApprove {
            engine: engine.clone(),
        })?
        .register(WarningAnswerOp {
            config: config.clone(),
            engine: engine.clone(),
        })?
        .register(TitleList {
            store: store.clone(),
            live_library: engine.inner.live_library.clone(),
            served: engine.served(),
            judging: crate::engine::judging(engine.inner.plugins.profiles.clone()),
            profiles: engine.inner.plugins.profiles.clone(),
            facts_of: engine.facts_of(),
            kept_page: engine.kept_page_of(),
        })?
        .register(TitleRead {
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
        .register(TitleListRefusals {
            store: store.clone(),
        })?
        .register(TitleClearRefusals {
            engine: engine.clone(),
        })?
        .register(TitleDelete {
            engine: engine.clone(),
        })?
        .register(TitleMove {
            engine: engine.clone(),
        })?
        .register(DownloadList {
            engine: engine.clone(),
        })?
        .register(TitleCancel {
            engine: engine.clone(),
        })?
        .register(TitleCancelDownload {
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
        .register(crate::task::TaskRun {
            engine: engine.clone(),
        })?
        .register(crate::task::TaskCancel {
            engine: engine.clone(),
        })?
        .register(crate::library_search::LibrarySearchGet {
            engine: engine.clone(),
        })?
        .register(crate::library_search::LibrarySearchOp {
            engine: engine.clone(),
        })?
        .register(crate::task_handlers::LibraryScanOp {
            engine: engine.clone(),
        })?
        .register(crate::shadow_plan::ShadowPlan {
            engine: engine.clone(),
        })?
        .register(crate::shadow_plan::ShadowLeave {
            engine: engine.clone(),
        })?;
    Ok(())
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct DownloadListOutput {
    pub client: ClientState,
    /// Why the client is `down`, `refused` or `off` with a url set.
    #[schemars(with = "Option<bowerbird_core::FreeText>")]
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

/// A download in the client, with the job that holds it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DownloadSummary {
    #[serde(flatten)]
    pub download: ClientDownload,
    /// The running or seeding job that added it; none when no job holds it any more.
    pub job_id: Option<JobId>,
    pub title: Option<Title>,
    /// Its release's name as its tracker listed it; `name` is the client's. Null when no job
    /// holds it.
    pub release_name: Option<String>,
    /// RFC 3339, UTC: when it began seeding for its job, placed from or let go of once
    /// complete.
    #[schemars(with = "Option<bowerbird_core::Timestamp>")]
    pub seeding_since: Option<String>,
    /// While it seeds for its job: its tracker's rule, which removes it.
    pub remove_seeded: Option<SeedingRule>,
    /// The tracker it came from, whose rule `remove_seeded` is.
    pub tracker_id: Option<TrackerId>,
    /// Every running job holding it has no wanted part left: they let go of it at the worker's
    /// next round.
    pub stopping: bool,
    /// Complete, and its running job places it: nothing cancels it now.
    pub moving: bool,
    /// A cross-seed whose files the client still checks: it seeds once every piece is there.
    pub checking: bool,
    /// Added over the files of a download from another tracker. title_cancel_download takes its
    /// `client_download_id` as `cross_seed`.
    pub cross_seed: bool,
    /// As its running job's parts last stored it.
    pub stuck: Option<Stuck>,
}

pub struct DownloadList {
    engine: Engine,
}

impl Operation for DownloadList {
    const NAME: &'static str = "download_list";
    const DESCRIPTION: &'static str = "Whether the download client answers, and the downloads in \
        its category by name, each with its job and title, and a seeding one's tracker `remove_seeded` \
        rule. `client`: `off` with no address for the one downloads.client names or no \
        password for its login, `refused` when it refuses the login, `down` for any other failure.";
    const READ_ONLY: bool = true;
    const CLASS: ToolClass = ToolClass::LiveRead;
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
        let unplaceable_of = self.engine.unplaceable_of();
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
            .read(move |connection| held_by(connection, &*rules, &unplaceable_of, listed))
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
pub struct TitleCancelInput {
    pub title_id: TitleId,
    /// Say what canceling would do, change nothing.
    #[serde(default)]
    pub plan: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleCancelOutput {
    /// For a plan, as it would be.
    #[serde(flatten)]
    pub want: Want,
    /// To tell the person first: a tracker likely counts a download this stops a hit and run.
    pub hit_and_run: Vec<String>,
    /// `canceled`; null when it was already, and for a plan.
    pub change: Option<String>,
}

pub struct TitleCancel {
    engine: Engine,
}

impl Operation for TitleCancel {
    const NAME: &'static str = "title_cancel";
    const DESCRIPTION: &'static str = "Stop getting a title: its want's scope becomes empty and \
        new episodes are no longer taken. A running job, an upgrade's included, stops at the \
        worker's next round: its download leaves the client with its files and reads `stopping` \
        until then. Refused (a conflict) while a complete one is moving into the library. Files \
        already in the library stay; title_delete takes the title out. title_create asks for it \
        again. Tell the person the plan's `hit_and_run`.";
    type Input = TitleCancelInput;
    type Output = TitleCancelOutput;

    async fn call(
        &self,
        context: CallContext,
        input: TitleCancelInput,
    ) -> Result<TitleCancelOutput, OperationError> {
        let by = context.caller.to_string();
        let unplaceable_of = self.engine.unplaceable_of();
        let hit_and_runs = self.engine.hit_and_runs();
        let (want, hit_and_run, logged) = (self.engine.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                let title_id = input.title_id;
                let want = want::of_title(&transaction, &title_id)?
                    .ok_or_else(|| StoreError::NotFound(format!("a want of {title_id}")))?;
                let (want, logged) =
                    want::cancel_unless_moving(&transaction, &unplaceable_of, &want.id, &by)?;
                let hit_and_run = hit_and_runs.of_title(&transaction, &title_id, stops_now)?;
                if input.plan {
                    // Dropping the transaction rolls it back.
                    return Ok((want, hit_and_run, Vec::new()));
                }
                transaction.commit()?;
                Ok((want, hit_and_run, logged))
            })
            .await?;
        let change = (!logged.is_empty()).then(|| "canceled".to_owned());
        for event in logged {
            self.engine.inner.bus.publish(event);
        }
        Ok(TitleCancelOutput {
            want,
            hit_and_run,
            change,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleCancelDownloadInput {
    /// As download_list gives it.
    pub job_id: JobId,
    /// A cross-seed's `client_download_id`: cancel it alone.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    pub cross_seed: Option<ClientDownloadId>,
    /// Say what canceling would do, change nothing.
    #[serde(default)]
    pub plan: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleCancelDownloadOutput {
    pub job: Job,
    /// To tell the person first: its tracker likely counts this a hit and run.
    pub hit_and_run: Option<String>,
    /// `cancel asked`; null when it was asked already, and for a plan.
    pub change: Option<String>,
}

pub struct TitleCancelDownload {
    engine: Engine,
}

impl Operation for TitleCancelDownload {
    const NAME: &'static str = "title_cancel_download";
    const DESCRIPTION: &'static str = "Cancel a running job's download, in the client or on its \
        way there. The worker's next round removes it from the client with its files. Nothing in \
        the library changes. The release is blocked for its title: only a pick takes it again, \
        or Bowerbird after title_clear_refusals. Refused (a conflict) for a complete one moving \
        into the library, and for a job with none: one still searching, seeding after placing, \
        or ended. An unfinished cross-seed goes with only the files downloaded for it. `change` \
        is null when this cancel was asked already. Tell the person the plan's `hit_and_run`.";
    type Input = TitleCancelDownloadInput;
    type Output = TitleCancelDownloadOutput;

    async fn call(
        &self,
        context: CallContext,
        input: TitleCancelDownloadInput,
    ) -> Result<TitleCancelDownloadOutput, OperationError> {
        if let Some(id) = input.cross_seed {
            return self.cancel_cross_seed(input.job_id, id, input.plan).await;
        }
        let by = context.caller.to_string();
        self.read_state(input.job_id.clone()).await?;
        let unplaceable_of = self.engine.unplaceable_of();
        let hit_and_runs = self.engine.hit_and_runs();
        let (job, hit_and_run, asked) = self
            .engine
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                let title_id = job::get(&transaction, &input.job_id)?.job.title_id;
                let moving = want::moving(&transaction, &unplaceable_of, &title_id)?;
                if moving.iter().any(|job| job.job_id == input.job_id) {
                    return Err(StoreError::Conflict(want::MOVING.into()));
                }
                let hit_and_run = hit_and_runs.of(&transaction, &input.job_id)?;
                let (job, asked) = job::ask_cancel(&transaction, &input.job_id, by)?;
                if input.plan {
                    // Dropping the transaction rolls it back.
                    return Ok((job, hit_and_run, false));
                }
                transaction.commit()?;
                Ok((job, hit_and_run, asked))
            })
            .await?;
        if asked {
            self.engine.started([&job.id]);
        }
        Ok(TitleCancelDownloadOutput {
            job,
            hit_and_run,
            change: asked.then(|| "cancel asked".to_owned()),
        })
    }
}

impl TitleCancelDownload {
    async fn cancel_cross_seed(
        &self,
        job_id: JobId,
        id: ClientDownloadId,
        plan: bool,
    ) -> Result<TitleCancelDownloadOutput, OperationError> {
        let inner = &self.engine.inner;
        let read = match (inner.plugins.download_client)() {
            Some(client) => (client.downloads(std::slice::from_ref(&id)).await).unwrap_or_default(),
            None => Vec::new(),
        };
        let figures = read.into_iter().next().map(|download| download.figures);
        let hit_and_runs = self.engine.hit_and_runs();
        let (job, hit_and_run, asked) = (inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                let from = cross_seed::fetching_from(&transaction, &job_id, &id)?;
                let hit_and_run = (from.zip(figures))
                    .and_then(|(tracker, figures)| hit_and_runs.on(&tracker, &figures));
                let asked = cross_seed::ask_cancel(&transaction, &job_id, &id)?;
                let job = job::get(&transaction, &job_id)?.job;
                // Dropping the transaction rolls it back.
                if !plan {
                    transaction.commit()?;
                }
                Ok((job, hit_and_run, asked && !plan))
            })
            .await?;
        if asked {
            self.engine.started([&job.id]);
        }
        Ok(TitleCancelDownloadOutput {
            job,
            hit_and_run,
            change: asked.then(|| "cancel asked".to_owned()),
        })
    }

    /// Stores what the client says now: the last read may be from before its last byte. A
    /// client that does not answer leaves the stored state.
    async fn read_state(&self, job_id: JobId) -> Result<(), OperationError> {
        let inner = &self.engine.inner;
        let job = inner.store.call(move |c| job::get(c, &job_id)).await?.job;
        if let (Some(id), Some(client)) =
            (job.client_download_id, (inner.plugins.download_client)())
            && let Ok(read) = client.downloads(std::slice::from_ref(&id)).await
        {
            self.engine.keep_states(&read, date::now_seconds()).await;
        }
        Ok(())
    }
}

/// Each Download with the running Job that holds it, or the placed one it seeds for.
fn held_by(
    connection: &Connection,
    rules: &SeedingRules,
    unplaceable_of: &want::UnplaceableOf,
    listed: Vec<ClientDownload>,
) -> Result<Vec<DownloadSummary>, StoreError> {
    struct Holder {
        job_id: JobId,
        title_id: TitleId,
        release_name: Option<String>,
        /// Unix seconds.
        seeding_since: Option<i64>,
        remove_seeded: Option<SeedingRule>,
        tracker_id: Option<TrackerId>,
        /// Every running Job holding it stops.
        stopping: bool,
        checking: bool,
        cross_seed: bool,
        stuck: Option<Stuck>,
    }
    let mut holders: HashMap<ClientDownloadId, Holder> = HashMap::new();
    for row in job::running(connection)? {
        let Some(id) = row.job.client_download_id else {
            continue;
        };
        // Jobs share a Download: the row names one that goes on, so Cancel acts.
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
                remove_seeded: None,
                tracker_id: row.release.map(|release| release.tracker_id),
                checking: false,
                cross_seed: false,
                stopping: stored.as_ref().is_some_and(|progress| progress.stopping),
                stuck: stored.and_then(|progress| progress.stuck),
            },
        );
    }
    for seeding in job::seeding(connection, date::now_seconds())? {
        if seeding.removal_unanswered {
            continue;
        }
        let checking = seeding.cross_seed.is_some_and(CrossSeed::is_checked);
        let seeds = !seeding.cross_seed.is_some_and(CrossSeed::is_unfinished);
        // A later Job holding the Download keeps when its seeding began.
        let earlier = (holders.get(&seeding.client_download_id)).and_then(|h| h.seeding_since);
        let since = earlier.map_or(seeding.since, |earlier| earlier.min(seeding.since));
        holders.insert(
            seeding.client_download_id,
            Holder {
                job_id: seeding.job_id,
                title_id: seeding.title_id,
                release_name: seeding.release_name,
                seeding_since: seeds.then_some(since),
                remove_seeded: seeds
                    .then(|| (seeding.tracker_id.as_ref()).map_or(SeedingRule::UNMANAGED, rules)),
                checking,
                cross_seed: seeding.cross_seed.is_some(),
                tracker_id: seeding.tracker_id,
                stopping: seeding.cross_seed == Some(CrossSeed::Canceled),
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
                remove_seeded: None,
                tracker_id: None,
                stopping: false,
                moving: false,
                checking: false,
                cross_seed: false,
                stuck: None,
            });
            continue;
        };
        let moving = download.state == DownloadState::Completed
            && holder.seeding_since.is_none()
            && (want::moving(connection, unplaceable_of, &holder.title_id)?.iter())
                .any(|job| job.job_id == holder.job_id);
        summaries.push(DownloadSummary {
            title: Some(title_of(connection, &mut titles, &holder.title_id)?),
            job_id: Some(holder.job_id),
            release_name: holder.release_name,
            seeding_since: holder.seeding_since.map(date::timestamp),
            remove_seeded: holder.remove_seeded,
            tracker_id: holder.tracker_id,
            stopping: holder.stopping,
            moving,
            checking: holder.checking,
            cross_seed: holder.cross_seed,
            stuck: holder.stuck,
            download,
        });
    }
    Ok(summaries)
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleListRefusalsInput {
    pub title_id: TitleId,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleListRefusalsOutput {
    /// Newest first.
    pub refusals: Vec<Refusal>,
    /// The `client_download_id`s of those still seeding out in the client.
    pub seeding: Vec<ClientDownloadId>,
}

pub struct TitleListRefusals {
    store: Store,
}

impl Operation for TitleListRefusals {
    const NAME: &'static str = "title_list_refusals";
    const DESCRIPTION: &'static str = "The releases given up on for a title's parts, with why. \
        Bowerbird never chooses them until title_clear_refusals; a pick may still take one when \
        title_list_releases says `pickable`.";
    const READ_ONLY: bool = true;
    type Input = TitleListRefusalsInput;
    type Output = TitleListRefusalsOutput;

    async fn call(
        &self,
        _: CallContext,
        input: TitleListRefusalsInput,
    ) -> Result<TitleListRefusalsOutput, OperationError> {
        let refusals = self
            .store
            .call(move |c| {
                want::title(c, &input.title_id)?;
                let parts: Vec<PartId> = want::parts(c, &input.title_id)?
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
        Ok(TitleListRefusalsOutput { refusals, seeding })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleClearRefusalsInput {
    pub title_id: TitleId,
    /// As title_list_refusals gives them. Default: every one of the title.
    #[serde(default)]
    pub refusal_ids: Vec<RefusalId>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleClearRefusalsOutput {
    pub cleared: u32,
    /// What changed, e.g. `2 refusals forgotten`; null when there was none: nothing is logged
    /// or searched.
    pub change: Option<String>,
    /// The jobs started.
    pub jobs: Vec<Job>,
    /// Why it searched nothing.
    pub not_searched: Option<NotSearched>,
}

pub struct TitleClearRefusals {
    engine: Engine,
}

impl Operation for TitleClearRefusals {
    const NAME: &'static str = "title_clear_refusals";
    const DESCRIPTION: &'static str = "Forget the refused releases of a title, or those named, \
        so they may be taken again, and search the title now as title_search does. With nothing \
        to forget, `change` is null and it searches nothing.";
    const CLASS: ToolClass = ToolClass::Download;
    type Input = TitleClearRefusalsInput;
    type Output = TitleClearRefusalsOutput;

    async fn call(
        &self,
        context: CallContext,
        input: TitleClearRefusalsInput,
    ) -> Result<TitleClearRefusalsOutput, OperationError> {
        let by = context.caller.to_string();
        let title_id = input.title_id.clone();
        let (cleared, logged) = (self.engine.inner.store)
            .call(move |c| refusal::clear(c, &input.title_id, &input.refusal_ids, &by))
            .await?;
        for event in logged {
            self.engine.inner.bus.publish(event);
        }
        if cleared == 0 {
            return Ok(TitleClearRefusalsOutput {
                cleared,
                change: None,
                jobs: Vec::new(),
                not_searched: None,
            });
        }
        let searched = self.engine.search_asked_title(title_id, None).await?;
        let s = if cleared == 1 { "" } else { "s" };
        Ok(TitleClearRefusalsOutput {
            cleared,
            change: Some(format!("{cleared} refusal{s} forgotten")),
            jobs: searched.jobs,
            not_searched: searched.not_searched,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MatchAttemptListInput {
    /// Only titles with a file on disk whose name fits several titles.
    #[serde(default)]
    pub needs_pick: bool,
    /// Only titles with a file on disk that the metadata source found nothing for, not
    /// those it failed to answer for.
    #[serde(default)]
    pub not_found: bool,
    /// Only this title's attempt.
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
    /// Of `adopted_waiting`, the ones whose name fits several titles.
    pub adopted_needs_pick: u32,
    /// Wants not matched and not canceled.
    pub wants_waiting: u32,
    /// Titles in the library with metadata and no want: a scan's matched since, and one a
    /// canceled want left. Not a count of adopted titles matched: once matched, a scan's
    /// title and a want's look alike.
    pub library_matched: u32,
}

pub struct MatchAttemptList {
    store: Store,
}

impl Operation for MatchAttemptList {
    const NAME: &'static str = "match_attempt_list";
    const DESCRIPTION: &'static str = "The titles the engine would not match to metadata on its \
        own, with why and the candidates, and how many adopted titles still wait for metadata. \
        Pass a candidate's id to title_update as match_ids.";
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
                if let Some(title_id) = &filter.title_id {
                    want::title(c, title_id)?;
                }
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
    /// One per tracker in config, by id.
    pub feeds: Vec<Feed>,
}

pub struct FeedList {
    engine: Engine,
}

impl Operation for FeedList {
    const NAME: &'static str = "feed_list";
    const DESCRIPTION: &'static str = "Each tracker's feed: whether the worker follows it, its \
        last poll with the new releases seen and matched and the listings dropped, its `error`, \
        why the tracker is `failing`, and whether a gap is open (releases may have been missed).";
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
pub struct TitleSearchInput {
    /// With or without a want.
    pub title_id: TitleId,
    /// Search only this season of a show, and want it.
    #[serde(default)]
    pub season: Option<u32>,
    /// Say which parts it would search, start nothing.
    #[serde(default)]
    pub plan: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleSearchOutput {
    /// The jobs started; none for a plan.
    pub jobs: Vec<Job>,
    /// The parts searched, or for a plan those it would search.
    pub part_ids: Vec<PartId>,
    /// Why it searched nothing, or for a plan would: no job started.
    pub not_searched: Option<NotSearched>,
}

impl TitleSearchOutput {
    fn nothing(why: NotSearched) -> Self {
        Self {
            jobs: Vec::new(),
            part_ids: Vec::new(),
            not_searched: Some(why),
        }
    }
}

impl Engine {
    /// What a person's or an agent's ask to search a Title does.
    async fn search_asked_title(
        &self,
        title_id: TitleId,
        ask: Option<SeasonAsk>,
    ) -> Result<TitleSearchOutput, OperationError> {
        // Not in `Engine::not_searched`: title_read would answer it there, and a canceled
        // Want's state already says Canceled. Asking for a season reopens it.
        if ask.is_none() && self.is_canceled(&title_id).await? {
            return Ok(TitleSearchOutput::nothing(NotSearched::Canceled));
        }
        // The plan's refusal: no Job is started only to fail.
        if let Some(why) = self.not_searched(&title_id).await? {
            // As a pick, a season nothing can search is not made wanted.
            if ask.is_none() || why.waits() {
                self.owe(&title_id, why, Owes::Whole(ask)).await?;
            }
            return Ok(TitleSearchOutput::nothing(why));
        }
        let jobs = self.search_within(title_id, ask).await?;
        Ok(TitleSearchOutput {
            part_ids: jobs.iter().flat_map(|job| job.part_ids.clone()).collect(),
            jobs,
            not_searched: None,
        })
    }
}

pub struct TitleSearch {
    engine: Engine,
}

impl Operation for TitleSearch {
    const NAME: &'static str = "title_search";
    const DESCRIPTION: &'static str = "Search the trackers for a title now, and download: starts \
        jobs for its missing parts, and for each available part, whose file a better release \
        replaces. A part a running job holds is left out. It forgets every pick of the title. A \
        held file goes only once the new one passes `verify`. Follow it with job_get. With no \
        tracker, a read-only media path or none that takes it, it starts nothing and answers \
        `not_searched`. A canceled want searches nothing and answers `canceled`: title_create \
        asks for it again. A season nobody wants, named, is wanted by it. What is marked \
        for cleanup is refused until it is kept. To take one release, title_set_pick.";
    const CLASS: ToolClass = ToolClass::Download;
    type Input = TitleSearchInput;
    type Output = TitleSearchOutput;

    async fn call(
        &self,
        context: CallContext,
        input: TitleSearchInput,
    ) -> Result<TitleSearchOutput, OperationError> {
        let ask = input.season.map(|season| SeasonAsk {
            season,
            by: context.caller.to_string(),
        });
        if !input.plan {
            if ask.is_none() {
                self.engine.refuse_marked_search(&input.title_id).await?;
            }
            return self.engine.search_asked_title(input.title_id, ask).await;
        }
        if ask.is_none() && self.engine.is_canceled(&input.title_id).await? {
            return Ok(TitleSearchOutput::nothing(NotSearched::Canceled));
        }
        let (part_ids, not_searched) = self.engine.plan_within(input.title_id, ask).await?;
        Ok(TitleSearchOutput {
            jobs: Vec::new(),
            part_ids,
            not_searched,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleSetPickInput {
    /// With or without a want.
    pub title_id: TitleId,
    /// The release's name, as title_list_releases or a job's steps list it.
    pub release_name: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleSetPickOutput {
    /// The job that takes it; none when `not_searched` says why.
    pub jobs: Vec<Job>,
    /// The parts it takes.
    pub part_ids: Vec<PartId>,
    /// Why it took nothing.
    pub not_searched: Option<NotSearched>,
    /// The episodes the pick widened the title's want by, in order.
    pub widened: Vec<PartNumber>,
}

pub struct TitleSetPick {
    engine: Engine,
}

impl Operation for TitleSetPick {
    const NAME: &'static str = "title_set_pick";
    const DESCRIPTION: &'static str = "Take one release for a title by hand (Choose). Its \
        job starts at once, even when the profile rules the release out, and its file replaces \
        the held one and is kept as your choice; if it is refused the next best is taken. It \
        reopens the title's want for the parts it takes, or makes one. With no tracker, a \
        read-only media path or none that takes it, it starts nothing and answers \
        `not_searched`.";
    type Input = TitleSetPickInput;
    type Output = TitleSetPickOutput;

    async fn call(
        &self,
        context: CallContext,
        input: TitleSetPickInput,
    ) -> Result<TitleSetPickOutput, OperationError> {
        let not_searched = self.engine.not_searched(&input.title_id).await?;
        let (jobs, widened) = match not_searched {
            Some(_) => (Vec::new(), Vec::new()),
            None => {
                let (job, widened) = (self.engine)
                    .pick(input.title_id, input.release_name, &context.caller)
                    .await?;
                (vec![job], widened)
            }
        };
        Ok(TitleSetPickOutput {
            part_ids: jobs.iter().flat_map(|job| job.part_ids.clone()).collect(),
            jobs,
            not_searched,
            widened,
        })
    }
}

pub struct TitleListReleases {
    engine: Engine,
}

impl Operation for TitleListReleases {
    const NAME: &'static str = "title_list_releases";
    const DESCRIPTION: &'static str = "Choose: search every tracker once for a film, or a show's \
        season or episode, and list each release found, best first, the one Best would take \
        marked `best`. Starts nothing. A row the profile or a rule rules out \
        says why and can still be picked; `pickable` is false only for other episodes, a release \
        refused before for a fault, a shared file, or to an agent another film or show and extras. Give title_id, or for one \
        not added yet kind, ids and profile_id. `held` marks the release a held file came from. \
        A title with no profile is judged under your new want profile. With nothing asked for \
        out yet, it asks no tracker and `out` is false. The answers are kept half an hour: \
        title_create or title_set_pick with a release_name takes them with no second search. \
        `running_release` names a running download of all that is asked; picking another \
        replaces it.";
    const READ_ONLY: bool = true;
    const CLASS: ToolClass = ToolClass::LiveRead;
    type Input = crate::pick::TitleListReleasesInput;
    type Output = crate::pick::TitleListReleasesOutput;

    async fn call(
        &self,
        context: CallContext,
        input: crate::pick::TitleListReleasesInput,
    ) -> Result<crate::pick::TitleListReleasesOutput, OperationError> {
        self.engine
            .title_list_releases(&context.caller, input)
            .await
    }
}

pub struct ReleaseRank {
    engine: Engine,
}

impl Operation for ReleaseRank {
    const NAME: &'static str = "release_rank";
    const DESCRIPTION: &'static str = "Rank a title's last stored search as `decide` would, \
        under `engine` settings, tracker numbers and profiles to try; `saved_best` is what the \
        saved ones take. Writes no setting. Without `search` it asks no tracker; with it, \
        it asks each one once.";
    const READ_ONLY: bool = true;
    const CLASS: ToolClass = ToolClass::LiveRead;
    type Input = crate::release_rank::ReleaseRankInput;
    type Output = crate::release_rank::ReleaseRankOutput;

    /// As `title_list_releases` does.
    async fn also_needs(
        &self,
        input: &crate::release_rank::ReleaseRankInput,
    ) -> Result<Vec<TokenScope>, OperationError> {
        Ok(input
            .search
            .then_some(TokenScope::Request)
            .into_iter()
            .collect())
    }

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
    /// One of the warning's `answers`.
    pub answer: WarningAnswer,
    /// For `want`: the profile to look with. Default: the title's, else the caller's
    /// new want profile.
    #[serde(default)]
    pub profile_id: Option<ProfileId>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct WarningAnswerOutput {
    #[serde(flatten)]
    pub answered: warning::Answered,
    /// `want`: the jobs started for its parts.
    pub jobs: Vec<Job>,
    /// `want` that searched nothing: why.
    pub not_searched: Option<NotSearched>,
}

pub struct WarningAnswerOp {
    config: Config,
    engine: Engine,
}

impl WarningAnswerOp {
    /// The save `ours` on this Warning is.
    async fn ours(&self, id: &WarningId) -> Result<(Warning, Change), OperationError> {
        let (config, id) = (self.config.clone(), id.clone());
        let store = &self.engine.inner.store;
        let warning = store
            .read(move |connection| warning::get(connection, &id))
            .await?;
        let Some((item, field)) = (warning.item.clone())
            .and_then(|item| Some((item.clone(), item.field?)))
            .filter(|_| warning.answers.contains(&WarningAnswer::Ours))
        else {
            let message = format!("a {} warning does not take ours", warning.kind);
            return Err(OperationError::new(ErrorKind::Conflict, message));
        };
        let change = bowerbird_core::blocking(move || config.ours(&item.kind, &item.id, &field));
        Ok((warning, change.await??))
    }
}

impl Operation for WarningAnswerOp {
    const NAME: &'static str = "warning_answer";
    const DESCRIPTION: &'static str = "Answer a warning, which closes it; a `file_incomplete` \
        closes once the new file is placed. `want` is refused (a conflict) while the media path \
        its files were in is read-only. Answers the warning as it was, the `want_id` its parts \
        are now under, `title_removed` for a `remove` that took the title out of the library, and \
        for `want` the jobs started, or `not_searched`.";
    type Input = WarningAnswerInput;
    type Output = WarningAnswerOutput;

    /// As `settings_save` does.
    async fn also_needs(
        &self,
        input: &WarningAnswerInput,
    ) -> Result<Vec<TokenScope>, OperationError> {
        if input.answer != WarningAnswer::Ours {
            return Ok(Vec::new());
        }
        let (config, (_, change)) = (self.config.clone(), self.ours(&input.warning_id).await?);
        let deletes =
            bowerbird_core::blocking(move || config.deletes_files(vec![change])).await??;
        Ok(deletes.then_some(TokenScope::Delete).into_iter().collect())
    }

    async fn call(
        &self,
        context: CallContext,
        input: WarningAnswerInput,
    ) -> Result<WarningAnswerOutput, OperationError> {
        let inner = &self.engine.inner;
        if let Some(profile_id) = &input.profile_id {
            bowerbird_titles::check_profile(&inner.plugins.profiles, profile_id)?;
        }
        let saved = match input.answer {
            WarningAnswer::Ours => {
                let (warning, change) = self.ours(&input.warning_id).await?;
                (self.config)
                    .save(
                        vec![change],
                        None,
                        BTreeMap::new(),
                        BTreeSet::new(),
                        &context.caller,
                    )
                    .await?;
                Some(warning)
            }
            _ => None,
        };
        let bus = inner.bus.clone();
        let by = context.caller.to_string();
        let unplaceable_of = unplaceable_of(inner.live_library.clone(), inner.mode);
        let answer = input.answer;
        let profiles = inner.plugins.profiles.clone();
        let caller = context.caller.clone();
        let answered = inner
            .store
            .call(move |connection| {
                if let Some(profile_id) = &input.profile_id {
                    bowerbird_titles::recheck_profile(&profiles, profile_id)?;
                }
                let fallback = want::new_want_profile(connection, &profiles, &caller)?;
                let answered = warning::answer(
                    connection,
                    &bus,
                    &input.warning_id,
                    input.answer,
                    input.profile_id,
                    fallback,
                    &unplaceable_of,
                    &media_path_storage::keep_read_only(),
                    &by,
                );
                match (answered, saved) {
                    // The check after the save closed it first.
                    (Err(StoreError::NotFound(_)), Some(warning)) => Ok(warning::Answered {
                        warning,
                        want_id: None,
                        title_removed: false,
                    }),
                    (answered, _) => answered,
                }
            })
            .await?;
        let wanted = match (&answered.warning.title, answer) {
            (Some(title), WarningAnswer::Want) => Some(title.id.clone()),
            _ => None,
        };
        let (jobs, not_searched) = match wanted {
            None => (Vec::new(), None),
            Some(title_id) => match self.engine.not_searched(&title_id).await? {
                Some(why) => {
                    self.engine.owe_title(&title_id, why).await?;
                    (Vec::new(), Some(why))
                }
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
pub struct TitleListInput {
    /// Default: both.
    #[serde(default)]
    pub kinds: Vec<Kind>,
    /// Only titles whose name contains this, case and punctuation aside.
    #[serde(default)]
    pub name: Option<String>,
    /// true: only titles with a file on disk; false: only those with none; null: both.
    #[serde(default = "held_default")]
    pub held: Option<bool>,
    /// Only titles with every one of these.
    #[serde(default)]
    pub tags: Vec<Tag>,
    /// Only titles whose files go to this media path, as title_explain_placement says.
    #[serde(default)]
    pub media_path_id: Option<MediaPathId>,
    /// Only titles whose every file on disk is at least this resolution; unknown is
    /// below every one.
    #[serde(default)]
    pub min_resolution: Option<Resolution>,
    /// Only titles with a file on disk below this resolution, or of unknown resolution.
    #[serde(default)]
    pub below_resolution: Option<Resolution>,
    /// true: only titles with a file on disk of unknown resolution.
    #[serde(default)]
    pub resolution_unknown: bool,
    /// true: only titles whose want has a `wants_better_reason`.
    #[serde(default)]
    pub wants_better: bool,
    /// Only titles upgraded with this profile.
    #[serde(default)]
    pub profile_id: Option<ProfileId>,
    /// One with no year is left out.
    #[serde(default)]
    pub min_year: Option<u16>,
    /// One with no year is left out.
    #[serde(default)]
    pub max_year: Option<u16>,
    /// One with no rating is left out.
    #[serde(default)]
    pub min_rating: Option<Rating>,
    /// true: only locked titles.
    #[serde(default)]
    pub locked: bool,
    /// true: only titles with an open warning, dismissed or not.
    #[serde(default)]
    pub warned: bool,
    /// true: only titles never `watched`.
    #[serde(default)]
    pub unwatched: bool,
    /// true: only titles holding every part of `parts_out_all`, wanted or not; false:
    /// only those holding fewer.
    #[serde(default)]
    pub complete: Option<bool>,
    /// Orders the whole list before paging.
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
    /// Every media path in order, with how many titles the filter lists under it with
    /// `media_path_id` left out.
    pub media_paths: Vec<MediaPathTitles>,
    /// What `total` is with `media_path_id` left out, titles under no media path included;
    /// first page only.
    pub all: Option<u32>,
}

/// A title as `title_list` lists it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ListedTitle {
    #[serde(flatten)]
    pub summary: TitleSummary,
    /// The media path `media_paths` counts it under.
    pub media_path_id: Option<MediaPathId>,
    /// RFC 3339, UTC: when its newest file arrived; null when it holds none.
    #[schemars(with = "Option<bowerbird_core::Timestamp>")]
    pub added_at: Option<String>,
    /// Of its files on disk: `unread` when one is, else `sdr` when one has none; null with
    /// none on disk.
    pub hdr: Option<HdrSeen>,
    /// Bytes per hour of its files on disk at the levels of its profile they meet, else at the
    /// first, a show's averaged over its episodes; null when none of those has a `target`.
    pub per_hour: Option<u64>,
    /// Those levels' `target` in bytes per hour, averaged as `per_hour` is.
    pub target: Option<u64>,
    /// What those files would weigh at their targets, a multi-episode file once.
    pub target_bytes: Option<u64>,
    /// The `wants_better` filter keeps it.
    pub wants_better: bool,
    /// The `warned` filter keeps it.
    pub warned: bool,
    /// Library doctor's findings on its held files, by file.
    pub findings: Vec<Finding>,
}

/// A media path and how many titles `title_list` lists under it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct MediaPathTitles {
    pub media_path_id: MediaPathId,
    /// On the first page (`offset` 0) only.
    pub titles: Option<u32>,
}

pub struct TitleList {
    store: Store,
    live_library: LiveLibrary,
    served: Served,
    judging: JudgedThrough,
    profiles: Profiles,
    facts_of: doctor::FactsOf,
    kept_page: KeptPageOf,
}

impl TitleList {
    /// Refuses a filter by a Media path, Profile or Tag there is none of.
    async fn refuse_unknown(
        &self,
        (media_path_id, profile_id, tags): (Option<MediaPathId>, Option<ProfileId>, Vec<Tag>),
    ) -> Result<(), OperationError> {
        if let Some(id) = &media_path_id {
            self.live_library.media_path(id)?;
        }
        if let Some(id) = &profile_id {
            self.profiles.get(id)?;
        }
        if tags.is_empty() {
            return Ok(());
        }
        let used = self.store.read(|c| tag::in_use(c)).await?;
        let Some(unused) = tags.iter().find(|tag| !used.contains(tag)) else {
            return Ok(());
        };
        let known: Vec<&str> = used.iter().map(Tag::as_str).collect();
        Err(OperationError::new(
            ErrorKind::NotFound,
            format!("no title has the tag {unused}"),
        )
        .with_hint(format!("known: {}", known.join(", "))))
    }
}

impl Operation for TitleList {
    const NAME: &'static str = "title_list";
    const DESCRIPTION: &'static str = "The library's titles with a file on disk (`held` asks for \
        others), each with its part counts, download progress, the `bytes` and lowest \
        `resolution` of its files on disk, and whether a running job is `upgrading` one. Filters \
        narrow together. Titles adopted by library_scan are here without a want.";
    const READ_ONLY: bool = true;
    type Input = TitleListInput;
    type Output = TitleListOutput;

    async fn call(
        &self,
        _: CallContext,
        input: TitleListInput,
    ) -> Result<TitleListOutput, OperationError> {
        let offset = input.offset;
        let named = (
            input.media_path_id.clone(),
            input.profile_id.clone(),
            input.tags.clone(),
        );
        let library = self.live_library.library();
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
        let facts_of = self.facts_of.clone();
        let kept = (self.kept_page)();
        let order: Vec<MediaPathId> = library
            .iter()
            .flat_map(|library| library.media_path_ids().cloned())
            .collect();
        // On its own connection: the Library's longest read keeps no other request waiting.
        let (page, counts) = self
            .store
            .read(move |connection| {
                // Only this filter judges the whole library: a row's own flag is judged with its
                // page, so the Library read page by page judges each Title once.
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
                // for a tab's filter, not on every page the Library reads.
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
                // Judged and measured from one read of each row's files.
                let files = PageFiles::of(kept.on_disk.clone());
                let served = Served {
                    judged_of: judging(Some(files.clone())),
                    ..served
                };
                let (parts, wanted) = (kept.parts.as_ref(), kept.titles.as_ref());
                let page = want::titles_from(connection, &served, &filter, parts, wanted)?;
                let held: Vec<&Title> = (page.titles.iter())
                    .filter(|summary| summary.held)
                    .map(|summary| &summary.title)
                    .collect();
                let mut rates =
                    held_rates(connection, &profiles, &held, &files, &page.parts.stored)?;
                let ids: Vec<&TitleId> = page
                    .titles
                    .iter()
                    .map(|summary| &summary.title.id)
                    .collect();
                let warned = want::warned(connection, &ids)?;
                let held_ids: Vec<&TitleId> = held.iter().map(|title| &title.id).collect();
                let mut running = page.parts.stored.title_parts(&held_ids);
                let listed: media_file::Listed = (held.iter())
                    .map(|title| {
                        let parts = running.remove(&title.id).unwrap_or_default();
                        (title.id.clone(), (title.kind, parts.running))
                    })
                    .collect();
                // Read already for the rates.
                let stored = Some(page.parts.stored.as_ref());
                let on_disk = TitleFiles::of_titles(Some(&files), connection, &held, stored)?;
                let rows: Vec<_> = (on_disk.iter())
                    .flat_map(|(id, files)| {
                        (files.on_disk.values().flat_map(|part| &part.rows))
                            .map(|row| (id.clone(), Arc::clone(row)))
                    })
                    .collect();
                let mut findings =
                    doctor::findings(connection, &held_ids, &rows, &listed, &facts_of)?;
                let wanting = page.wanting_better;
                let mut figures = page.figures;
                let titles = (page.titles.into_iter())
                    .map(|summary| {
                        let id = &summary.title.id;
                        let rate = rates.remove(id).unwrap_or_default();
                        ListedTitle {
                            media_path_id: (figures.placed.remove(id))
                                .and_then(|placed| place(&summary.title, &placed)),
                            added_at: figures.added.remove(id).map(date::timestamp),
                            hdr: rate.hdr,
                            per_hour: rate.per_hour,
                            target: rate.target,
                            target_bytes: rate.target_bytes,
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
        // Only then: a Profile that does not load still has its Titles.
        if total == 0 {
            self.refuse_unknown(named).await?;
        }
        Ok(TitleListOutput {
            page: Page::new(titles, total, offset),
            media_paths,
            all,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleReadInput {
    /// This or `want_id`.
    #[serde(default)]
    pub title_id: Option<TitleId>,
    /// The title of a want, as a job, a warning or an event names it.
    #[serde(default)]
    pub want_id: Option<WantId>,
    /// Serve these seasons' parts and media files.
    #[serde(default)]
    pub seasons: Vec<u32>,
    /// Serve the parts and media files of every season with a part held or wanted: one
    /// not `skipped`.
    #[serde(default)]
    pub held_or_wanted: bool,
    /// Serve `file_lists`.
    #[serde(default)]
    pub file_lists: bool,
}

/// What a release's torrent holds, as read to tell whether it is a held file.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ReleaseFiles {
    pub release_id: ReleaseId,
    /// Each path under the torrent's name. Empty for a magnet, or a torrent that did not read.
    pub files: Vec<DownloadFile>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleReadOutput {
    /// As `title_list` gives it, counts and downloads included.
    #[serde(flatten)]
    pub summary: want::TitleSummary,
    /// Its seasons, newest last: every one, or those asked for. A film's one has no season
    /// and always its part.
    pub seasons: Vec<TitleSeason>,
    /// Live media files of the parts served, by part.
    pub media_files: Vec<TitleFile>,
    /// Its want, done and canceled too: its scope, progress, and in `missed` why the last search
    /// of a missing film or episode took nothing.
    pub want: Option<WantDetail>,
    /// Its running jobs, last changed first, an upgrade's among them.
    pub jobs: Vec<Job>,
    /// Each served part a running job upgrades, with that job: `upgrading`'s rule, per part.
    pub upgrades: Vec<want::PartUpgrade>,
    /// Its open `file_gone` warnings: the parts whose file went, until someone answers.
    pub file_gone: Vec<Warning>,
    /// Its open `file_incomplete` warnings: the parts whose file never finished, until a
    /// new one is placed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub file_incomplete: Vec<Warning>,
    /// Its open `file_longer` warnings: the films that run half again their listed time.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub file_longer: Vec<Warning>,
    /// A show's other episode orders, each episode by its `tvdb_id`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub orders: Vec<EpisodeOrder>,
    /// The file lists read of its releases' torrents, when asked for.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub file_lists: Vec<ReleaseFiles>,
    /// Another media path whose tags it has: a move to offer. Null when its
    /// files are there, or where a person put them.
    pub suggested_media_path_id: Option<MediaPathId>,
    /// Each file a move left in its old place, with why, until it is gone from there.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unmoved: Vec<String>,
    /// Each old file a move copied and could not delete, with why, until it is gone.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub undeleted: Vec<String>,
    /// `search_again`: what it wants had to wait for a download to finish, or for its media path
    /// or its profile to load. The schedule of that name searches for it once it can be.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<TitleFlag>,
    /// What of it is marked for cleanup, approved or kept.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cleanup: Vec<CleanupState>,
}

/// One season as `title_read` serves it: its counts and bytes, and its parts when asked.
#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleSeason {
    pub season: Option<u32>,
    #[serde(flatten)]
    pub counts: PartCounts,
    /// Its parts, `skipped` ones too.
    pub parts_total: u32,
    /// Bytes of its live files, a multi-episode file once.
    pub bytes: u64,
    /// The earliest `out_date` of its parts; null with none known.
    pub first_out_date: Option<String>,
    /// The latest `out_date` of its parts; null with none known.
    pub last_out_date: Option<String>,
    /// Its want covers it whole, chosen or joined as announced later: title_update's `seasons_wanted` and `seasons_unwanted` change it. A
    /// film's one is its want being on.
    pub wanted: bool,
    /// Its parts the want covers: with `wanted` false, those announced later that joined.
    pub parts_wanted: u32,
    /// Still airing: taking it out of the want also stops new episodes.
    pub airing: bool,
    /// Every part, `skipped` ones too; absent unless the season was asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parts: Option<Vec<DatedPart>>,
}

impl TitleSeason {
    /// `files` are the Title's live files. A multi-episode file counts once in `bytes`, as
    /// in the store's Title total (`DISTINCT media_path_id, path`); one spanning two
    /// seasons counts in each.
    fn of(
        group: PartGroup,
        files: &[MediaFile],
        served: bool,
        wanted: (bool, usize),
        airing: bool,
    ) -> Self {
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
            wanted: wanted.0,
            parts_wanted: count(wanted.1),
            airing,
            parts: served.then_some(group.parts),
        }
    }
}

/// A live media file, judged under its title's profile as a search judges it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleFile {
    #[serde(flatten)]
    pub file: MediaFile,
    /// The level of the title's profile its part's file meets, 1 the best; null without a
    /// profile, or when it meets none.
    pub level: Option<u32>,
    /// The minutes its size is measured over: its container's, else the metadata source's, else a
    /// usual length; of every part the file holds.
    pub measured_minutes: u32,
    /// Its want's profile still looks for better than it: an open want's for any upgrade,
    /// a done one's only for a higher level, from a feed.
    pub wants_better: bool,
    /// What it looks for in its place; null unless `wants_better`.
    pub seeks: Option<Seeks>,
    /// Why it is below every level of the profile, when it is.
    pub unmet: Option<String>,
    /// Its HDR is not known: no read of its headers has worked, and its name states none.
    /// `quality.hdr` is then null without meaning SDR.
    pub hdr_unread: bool,
}

pub struct TitleRead {
    engine: Engine,
}

impl Operation for TitleRead {
    const NAME: &'static str = "title_read";
    const DESCRIPTION: &'static str = "One title with each season's counts, its want and why its \
        last search took nothing, its running jobs and downloads and its `file_gone` and \
        `file_incomplete` warnings. A season's parts and media files are served only when \
        `seasons` or `held_or_wanted` asks; a film's always. Each media file has what its \
        headers say, why it was not read, and how the title's profile judges it.";
    const READ_ONLY: bool = true;
    type Input = TitleReadInput;
    type Output = TitleReadOutput;

    async fn call(
        &self,
        _: CallContext,
        input: TitleReadInput,
    ) -> Result<TitleReadOutput, OperationError> {
        let inner = &self.engine.inner;
        let served = self.engine.served();
        let profiles = inner.plugins.profiles.clone();
        let live_library = inner.live_library.clone();
        let order_of = Arc::clone(&inner.plugins.tracker_order);
        let languages = self.engine.listed_languages();
        let approves_after = inner.cleanup.get().approves_after();
        let due = want::Due::of(&self.engine.match_at_of(), &self.engine.search_at_of()).await?;
        let (title_id, want_id) = (input.title_id, input.want_id);
        if title_id.is_some() == want_id.is_some() {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "give title_id or want_id",
            ));
        }
        let (mut read, left) = inner
            .store
            .read(move |connection| {
                let id = match (title_id, want_id) {
                    (Some(title_id), _) => title_id,
                    (None, Some(want_id)) => want::title_of_want(connection, &want_id)?,
                    (None, None) => return Err(StoreError::NotFound("a title".to_owned())),
                };
                let mut want =
                    want::wants_of_titles(connection, &served, std::slice::from_ref(&id))?
                        .remove(&id);
                let wants = want.as_mut_slice();
                want::with_detail(connection, &profiles, &order_of, &languages, wants)?;
                want::with_out_date(connection, wants)?;
                due.fill(wants);
                let summary = want::summary(connection, &served, &id)?;
                let mut parts = want::shown_parts(connection, &id)?;
                let (status, today) = (summary.title.status, date::today());
                let airing: HashSet<u32> = (parts.iter().filter_map(|part| part.season))
                    .collect::<HashSet<u32>>()
                    .into_iter()
                    .filter(|season| season_airing(*season, status, &parts, &today))
                    .collect();
                let files = media_file::live_of_title(connection, &id)?;
                let left = crate::moving::left_behind(connection, &id)?;
                let scope = want.as_ref().map(|detail| &detail.want.scope);
                let wanted: HashMap<Option<u32>, (bool, usize)> =
                    (parts.iter().map(|part| part.season))
                        .collect::<HashSet<_>>()
                        .into_iter()
                        .filter_map(|season| {
                            let scope = scope?;
                            let whole = scope.covers_season(season, &parts);
                            Some((season, (whole, scope.wanted_of(season, &parts))))
                        })
                        .collect();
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
                    &today,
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
                    let airing = group.season.is_some_and(|season| airing.contains(&season));
                    let wanted = wanted.get(&group.season).copied().unwrap_or_default();
                    TitleSeason::of(group, &files, served, wanted, airing)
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
                let mut file_lists = Vec::new();
                if input.file_lists {
                    file_lists.extend(
                        (same_file::file_lists(connection, &id)?.into_iter())
                            .map(|(release_id, files)| ReleaseFiles { release_id, files }),
                    );
                    file_lists.sort_by(|a, b| a.release_id.cmp(&b.release_id));
                }
                let at = want::media_paths_of_title(connection, &id)?;
                let current = at.current.as_ref().filter(|_| at.current != at.picked);
                let suggested_media_path_id = live_library.library().and_then(|library| {
                    media_path_choice::suggested(&library, &summary.title, current)
                });
                let read = TitleReadOutput {
                    suggested_media_path_id,
                    unmoved: Vec::new(),
                    undeleted: Vec::new(),
                    seasons,
                    media_files,
                    summary,
                    want,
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
                    flags: want::flags(connection, &id)?,
                    cleanup: cleanup::of_title(connection, &id, approves_after)?,
                    file_lists,
                };
                Ok((read, left))
            })
            .await?;
        for file in self.engine.still_left(left).await? {
            let list = if file.moved {
                &mut read.undeleted
            } else {
                &mut read.unmoved
            };
            list.push(file.why);
        }
        Ok(read)
    }
}

/// `files`, live files of `parts`, each judged with its Part's file on disk. `outside` are
/// the Parts stored `skipped`, outside the Want's Scope.
fn judged(
    connection: &Connection,
    profiles: &Profiles,
    title: &Title,
    parts: &[&DatedPart],
    outside: &HashSet<PartId>,
    files: Vec<MediaFile>,
) -> Result<Vec<TitleFile>, StoreError> {
    let mut judgments = HashMap::new();
    let looking = Looking::of(connection, &title.id)?;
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
            let mut judgment = judge_held(connection, profiles, &mut compiled, &wanted)?;
            // Nothing looks for better outside the Scope.
            if outside.contains(&part.id) {
                judgment.want_nothing_better();
            }
            judgments.insert(part.id.clone(), judgment);
        }
    }
    let running = want::running_minutes(connection, &title.id)?;
    let mut holds: HashMap<_, Vec<PartId>> = HashMap::new();
    for file in &files {
        (holds.entry((file.media_path_id.clone(), file.path.clone())))
            .or_default()
            .push(file.part_id.clone());
    }
    Ok(files
        .into_iter()
        .map(|file| {
            let judgment = judgments.get(&file.part_id).cloned().unwrap_or_default();
            let parts = holds.get(&(file.media_path_id.clone(), file.path.clone()));
            let parts = parts.map_or(&[][..], Vec::as_slice);
            TitleFile {
                measured_minutes: measured_over(&file, title.kind, &running, parts).minutes(),
                hdr_unread: file.hdr_unread(),
                file: MediaFile {
                    added_at: file.arrived().to_owned(),
                    arrived_at: None,
                    arrival_kept: false,
                    ..file
                },
                level: judgment
                    .level
                    .map(|level| u32::try_from(level + 1).unwrap_or(u32::MAX)),
                wants_better: judgment.wants_better(looking),
                seeks: judgment.seeks(looking),
                unmet: judgment.unmet,
            }
        })
        .collect())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JobListInput {
    #[serde(default)]
    pub want_id: Option<WantId>,
    #[serde(default)]
    pub title_id: Option<TitleId>,
    /// Only jobs in this state.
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

/// A job with what it is for, so a list can name it without reading each title.
#[derive(Debug, Serialize, JsonSchema)]
pub struct JobSummary {
    #[serde(flatten)]
    pub job: Job,
    pub title: Title,
    /// Where its parts sit in a show, in order; empty for a film.
    pub part_numbers: Vec<PartNumber>,
    /// Its refusals, oldest first, forgotten ones too.
    pub refusals: Vec<job::JobRefusal>,
    /// What a failed job came to; null for any other.
    pub outcome: Option<JobOutcome>,
    /// A job a person's Cancel and remove ended. It reads Canceled, then who canceled.
    pub canceled: Option<JobCanceled>,
    /// A canceled job whose parts another job took (its `step aside` step). It reads Taken
    /// over, not Canceled.
    pub taken_over: Option<JobTakenOver>,
    /// Its newest step result but those of cross-seeds: what an ended job ended on, and why.
    pub last_step: Option<StepResult>,
    /// The chosen release's tracker.
    pub tracker_id: Option<TrackerId>,
    /// The chosen release's whole size, when the tracker said.
    pub release_size: Option<Size>,
    /// The chosen release's quality, as its name says.
    pub release_quality: Option<Quality>,
    /// The files its placements replaced, as they were: what an upgrade took the place of.
    pub replaced: Vec<ReplacedFile>,
    /// A succeeded job's files now; null for any other.
    pub placed: Option<Placed>,
}

/// Who canceled the download a job ended on.
#[derive(Debug, Serialize, JsonSchema)]
pub struct JobCanceled {
    /// Absent when the caller is no longer known by name.
    pub by: Option<CallerName>,
}

/// What took a canceled job's parts.
#[derive(Debug, Serialize, JsonSchema)]
pub struct JobTakenOver {
    /// The job that took them.
    pub job_id: JobId,
    /// A person picked that job's release.
    pub picked: bool,
    /// Who picked it; absent when no one did, or the caller is no longer known by name.
    pub by: Option<CallerName>,
}

/// What became of the files a succeeded job placed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Placed {
    /// A part still holds the file it placed: in the library.
    Held,
    /// A later job placed its parts and replaced a file of one.
    Replaced,
    /// No part holds its file, and no later job replaced one.
    Gone,
}

/// The Job is held while any Part holds the file it placed, whatever later Jobs placed there: a
/// person can keep the older file. Else it is replaced when a later Job replaced a file of a Part.
fn placed(connection: &Connection, job: &Job) -> Result<Option<Placed>, StoreError> {
    if job.state != JobState::Succeeded || job.part_ids.is_empty() {
        return Ok(None);
    }
    let mut any_replaced = false;
    for part_id in &job.part_ids {
        for file in media_file::live(connection, part_id)? {
            if job::placed_by(connection, &job.title_id, &file)?.as_ref() == Some(&job.id) {
                return Ok(Some(Placed::Held));
            }
        }
        any_replaced |= job::placed_after(connection, &job.title_id, part_id, &job.id)?
            && job::replaced_after(connection, &job.title_id, part_id, &job.id)?;
    }
    Ok(Some(if any_replaced {
        Placed::Replaced
    } else {
        Placed::Gone
    }))
}

/// A failed Job a person's download cancel ended: its newest step is that cancel's refuse
/// step.
fn canceled(
    connection: &Connection,
    job: &Job,
    last_step: Option<&StepResult>,
) -> Result<Option<JobCanceled>, StoreError> {
    if job.state != JobState::Failed {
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
        replaced_files,
        ..
    } in rows
    {
        let title = title_of(connection, &mut titles, &job.title_id)?;
        let parser = bowerbird_profiles::parser::for_kind(title.kind);
        let last_step = job::last_step(connection, &job.id)?;
        let outcome = outcome(connection, &job)?;
        summaries.push(JobSummary {
            placed: placed(connection, &job)?,
            tracker_id: release.as_ref().map(|release| release.tracker_id.clone()),
            release_size: release
                .as_ref()
                .and_then(|release| release.bytes)
                .map(Size::from_bytes),
            release_quality: release.map(|release| parser.parse_release(&release).quality),
            replaced: replaced_files,
            refusals: job::refusals(connection, &job.id)?,
            canceled: canceled(connection, &job, last_step.as_ref())?,
            taken_over: taken_over(connection, &job, last_step.as_ref())?,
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
    const DESCRIPTION: &'static str = "List jobs, last changed first, each with its title, \
        parts, chosen release, the files it replaced (`replaced`), and for a succeeded job what \
        became of its files (`placed`: `held`, still in the library; `replaced` by a later job; \
        `gone` from disk).";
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
            .read(move |connection| {
                let (jobs, total) = job::list(connection, &filter)?;
                // A job outlives its want.
                if total == 0 {
                    if let Some(title_id) = &filter.title_id {
                        want::title(connection, title_id)?;
                    }
                    if let Some(want_id) = &filter.want_id {
                        want::get(connection, want_id)?;
                    }
                }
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
    /// The previous page's `next_offset`: it counts judged releases.
    #[serde(default)]
    pub offset: Offset,
    #[serde(default = "releases_default")]
    pub limit: Limit,
}

/// A search finds dozens, each about 700 bytes.
fn releases_default() -> Limit {
    Limit::SHORT
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct JobGetOutput {
    pub job: Job,
    /// What a failed job came to; null for any other.
    pub outcome: Option<JobOutcome>,
    /// What each plugin did and why, in order: of the `judged` ones this page's, and every other
    /// one on each page.
    pub steps: Vec<StepResult>,
    /// Releases judged, across every page.
    pub total: u32,
    /// The `offset` of the next page; null on the last.
    pub next_offset: Option<u32>,
    /// Its refusals, oldest first, forgotten ones too.
    pub refusals: Vec<job::JobRefusal>,
    /// The releases its parts' files on disk came from, where known.
    pub held: Vec<String>,
}

pub struct JobGet {
    store: Store,
}

impl Operation for JobGet {
    const NAME: &'static str = "job_get";
    const DESCRIPTION: &'static str = "One job with what each step did and why, its judged \
        releases in pages. One ruled out says why in `ruled_out_words`; a missed choice in its \
        `lead` and `words`.";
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
            .read(move |connection| {
                let job = job::get(connection, &input.job_id)?.job;
                let steps = job::steps(connection, &input.job_id)?;
                let (steps, total, next_offset) = judged_page(steps, input.offset, input.limit);
                let refusals = job::refusals(connection, &input.job_id)?;
                let mut held = Vec::new();
                for part_id in &job.part_ids {
                    for file in media_file::live(connection, part_id)? {
                        held.extend(file.release_name.filter(|name| !held.contains(name)));
                    }
                }
                Ok(JobGetOutput {
                    held,
                    outcome: outcome(connection, &job)?,
                    job,
                    steps,
                    total,
                    next_offset,
                    refusals,
                })
            })
            .await?;
        Ok(output)
    }
}

/// `steps` with only the page's judged ones, how many were judged, and the next page's offset.
fn judged_page(
    steps: Vec<StepResult>,
    offset: Offset,
    limit: Limit,
) -> (Vec<StepResult>, u32, Option<u32>) {
    let (from, to) = (offset.get(), offset.get().saturating_add(limit.get()));
    let mut total = 0;
    let steps = (steps.into_iter())
        .filter(|step| {
            if !matches!(step.detail, Some(job::StepDetail::Judged { .. })) {
                return true;
            }
            let at = total;
            total += 1;
            (from..to).contains(&at)
        })
        .collect();
    (steps, total, (to < total).then_some(to))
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
pub struct TitleDeleteInput {
    pub title_id: TitleId,
    /// Say what removing would do, change nothing.
    #[serde(default)]
    pub plan: bool,
    /// The plan's, required to apply: refused when deleting changed since.
    pub deletes_files: Option<bool>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TitleDeleteOutput {
    pub title: Title,
    /// Its files on disk.
    pub files: u32,
    /// Whether removing deletes those files: unless `storage.delete_files_of_removed_titles` is off.
    /// Otherwise they stay on disk.
    pub deletes_files: bool,
    /// Files the guard would not delete, each with why: shared with another title, a
    /// symlink, outside its media path. They stay on disk for a person to clear.
    pub kept: Vec<String>,
    /// With deleting, its files not on disk; with apply, after a scan looked for them.
    pub files_not_found: Vec<LibraryPath>,
    /// To tell the person first: a tracker likely counts a download this stops a hit and run.
    pub hit_and_run: Vec<String>,
    /// False for a plan.
    pub applied: bool,
    /// `removed`, with `n files deleted` when it deleted any; for a plan, what saving would
    /// log. Null for a title removed already: nothing is logged.
    pub change: Option<String>,
}

pub struct TitleDelete {
    engine: Engine,
}

impl Operation for TitleDelete {
    const NAME: &'static str = "title_delete";
    const DESCRIPTION: &'static str = "Take a film or show out of the library: it is hidden from \
        lists, its want is canceled, and a scan no longer takes its files in. Its files are \
        deleted unless storage.delete_files_of_removed_titles is off (on by default). The plan \
        says which: tell the person, then apply with its `deletes_files`. When it has files to \
        delete, it is refused in shadow and while a media path of its files is empty or \
        unreadable, which may be a drive not mounted. title_create brings it back. On a title \
        removed already `change` is null.";
    type Input = TitleDeleteInput;
    type Output = TitleDeleteOutput;

    async fn call(
        &self,
        context: CallContext,
        input: TitleDeleteInput,
    ) -> Result<TitleDeleteOutput, OperationError> {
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
        Ok(TitleDeleteOutput {
            title: removal.title,
            files: removal.files,
            deletes_files: removal.deletes_files,
            kept: removal.kept,
            files_not_found: removal.files_not_found,
            hit_and_run: removal.hit_and_run,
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
    const DESCRIPTION: &'static str = "Move a title's files to another media path. Call \
        with plan: true first; apply with the plan's files, which refuses when they changed, \
        and queues a task per file. Same filesystem renames, keeping hard links; another \
        copies, checks, then deletes the old file. With no file, only its media path changes.";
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
    /// The media path being moved to `path`.
    #[serde(default)]
    pub media_path_id: Option<MediaPathId>,
    /// The media path's own `download_folder`.
    #[serde(default)]
    pub download_folder: Option<std::path::PathBuf>,
    /// `path` is a `download_folder`.
    #[serde(default)]
    pub downloads: bool,
    /// Every media path as an edit not saved yet has it. Absent: those saved.
    #[serde(default)]
    pub media_paths: Option<Vec<EditedMediaPath>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EditedMediaPath {
    pub id: MediaPathId,
    pub path: std::path::PathBuf,
    #[serde(default)]
    pub download_folder: Option<std::path::PathBuf>,
}

impl From<EditedMediaPath> for MediaPath {
    fn from(edited: EditedMediaPath) -> Self {
        Self {
            id: edited.id,
            path: edited.path,
            download_folder: edited.download_folder,
            films: false,
            shows: false,
            tags: Vec::new(),
        }
    }
}

pub struct MediaPathCheck {
    engine: Engine,
}

impl Operation for MediaPathCheck {
    const NAME: &'static str = "media_path_check";
    const DESCRIPTION: &'static str = "Say whether a folder is there and takes files, before it is \
        a media path. In active it writes small test files there and removes \
        them; with `download_folder`, in shadow too. Saves nothing.";
    const CLASS: ToolClass = ToolClass::LiveRead;
    const OPEN_WORLD: bool = false;
    type Input = MediaPathCheckInput;
    type Output = FolderCheck;

    async fn call(
        &self,
        _: CallContext,
        input: MediaPathCheckInput,
    ) -> Result<FolderCheck, OperationError> {
        let edited = input.media_paths.map(|edited| Library {
            media_paths: edited.into_iter().map(MediaPath::from).collect(),
        });
        if input.downloads {
            return Ok((self.engine)
                .check_download_folder(input.path, edited)
                .await);
        }
        Ok((self.engine)
            .check_folder(
                input.path,
                input.media_path_id,
                input.download_folder,
                edited,
            )
            .await)
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::LibraryPath;
    use bowerbird_core::id::MediaPathId;
    use bowerbird_core::plugin::{PartMetadata, ReleaseDates};
    use bowerbird_core::{Caller, EventBus, FileNumbering, Kind, Part, PartState, Scope};
    use bowerbird_library::media_file::NewMediaFile;
    use bowerbird_titles::want::NewWant;

    use super::*;
    use crate::judged_library::KeptPage;

    /// A show no metadata source knows: two held episodes, no dates.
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
        let season = TitleSeason::of(
            groups.into_iter().next().unwrap(),
            &[],
            true,
            (false, 0),
            false,
        );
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

    /// The Library reads every held Title page by page. Over the whole read each Title
    /// is judged once, and each row says what the Wants better filter keeps, whatever its Want.
    /// A row is judged from the Parts its page read, the filter from the store, and a
    /// pick and a Locked Title keep their file on both.
    #[tokio::test]
    async fn reading_the_library_page_by_page_judges_each_title_once() {
        const TITLES: usize = 40;
        let dir = tempfile::tempdir().unwrap();
        let store = bowerbird_titles::testing::store(&dir);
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
                            quality: serde_json::from_value(serde_json::json!({
                                "source": "blu_ray", "resolution": resolution,
                                "three_d": false, "interlaced": false,
                            }))?,
                            ..NewMediaFile::new(
                                part_id.clone(),
                                MediaPathId::new("films"),
                                LibraryPath::new(format!("Film {n}/a.mkv")),
                                100,
                            )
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
            crate::engine::judging(profiles.clone()),
            Arc::clone(&judged),
        );
        let list = TitleList {
            store,
            live_library: LiveLibrary::new(
                tokio::sync::watch::channel(Arc::new(BTreeMap::new())).1,
            ),
            served: Served {
                unplaceable_of: want::all_placeable(),
                has_tracker: Arc::new(|_| true),
                is_searched: Arc::new(|_| true),
                judged_of: judging(None),
            },
            judging,
            profiles,
            facts_of: Arc::new(|_, _, _| Ok(None)),
            kept_page: Arc::new(KeptPage::default),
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
        assert!(judged <= TITLES, "{judged} titles judged for {TITLES}");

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
        // The 480p films of open Wants: not picked or Locked.
        let open: BTreeSet<String> = [4, 8, 24, 28].iter().map(|n| format!("Film {n}")).collect();
        assert_eq!(flagged, open);
        assert_eq!(flagged, kept);
    }

    /// Read page by page, each held Title's files are read once, though its page both
    /// judges and measures them, and every Title is placed for the counts once, on the first
    /// page. The rows are what one whole read gives.
    #[tokio::test]
    async fn reading_the_library_page_by_page_reads_each_file_once_and_places_once() {
        const FILMS: usize = 12;
        const SHOWS: usize = 4;
        let dir = tempfile::tempdir().unwrap();
        let store = bowerbird_titles::testing::store(&dir);
        store
            .call(|connection| {
                let file = |connection: &rusqlite::Connection, part_id, path: String, n| {
                    want::set_part_state(connection, &part_id, PartState::Available)?;
                    let resolution = if n % 3 == 0 { "720p" } else { "1080p" };
                    media_file::record(
                        connection,
                        &NewMediaFile {
                            quality: serde_json::from_value(serde_json::json!({
                                "source": "web_dl", "resolution": resolution,
                                "three_d": false, "interlaced": false,
                            }))?,
                            ..NewMediaFile::new(
                                part_id,
                                MediaPathId::new("media"),
                                LibraryPath::new(path),
                                2_000_000_000,
                            )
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
        let judging = crate::engine::judging(profiles.clone());
        let list = TitleList {
            store: store.clone(),
            live_library: LiveLibrary::new(
                tokio::sync::watch::channel(Arc::new(BTreeMap::new())).1,
            ),
            served: Served {
                unplaceable_of: want::all_placeable(),
                has_tracker: Arc::new(|_| true),
                is_searched: Arc::new(|_| true),
                judged_of: judging(None),
            },
            judging,
            profiles,
            facts_of: Arc::new(|_, _, _| Ok(None)),
            kept_page: Arc::new(KeptPage::default),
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
        const FILES: &str = "ORDER BY file.part_id, file.id DESC";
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
            // A page reads its rows' files together, the Titles judged then those not.
            assert!(
                (1..=2).contains(&(files_read() - before)),
                "each title's files read once, a page's together"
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

        // Asked without counts, the first page places no Title and lists the same rows.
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
            "every title placed once"
        );
    }

    /// Read page by page, a page reads its Wants in one statement and counts the filter
    /// with its rows, never per row or in a second walk. Each page still says the whole total,
    /// a page past the end too.
    #[tokio::test]
    async fn a_library_page_reads_its_wants_together_and_counts_with_its_rows() {
        const TITLES: usize = 10;
        const PAGE: usize = 4;
        let dir = tempfile::tempdir().unwrap();
        let store = bowerbird_titles::testing::store(&dir);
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
                            quality: serde_json::from_value(serde_json::json!({
                                "source": "blu_ray", "resolution": "1080p",
                                "three_d": false, "interlaced": false,
                            }))?,
                            ..NewMediaFile::new(
                                part_id,
                                MediaPathId::new("films"),
                                LibraryPath::new(format!("Film {n}/a.mkv")),
                                100,
                            )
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
        let judging = crate::engine::judging(profiles.clone());
        let list = TitleList {
            store: store.clone(),
            live_library: LiveLibrary::new(
                tokio::sync::watch::channel(Arc::new(BTreeMap::new())).1,
            ),
            served: Served {
                unplaceable_of: want::all_placeable(),
                has_tracker: Arc::new(|_| true),
                is_searched: Arc::new(|_| true),
                judged_of: judging(None),
            },
            judging,
            profiles,
            facts_of: Arc::new(|_, _, _| Ok(None)),
            kept_page: Arc::new(KeptPage::default),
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
                "no want read per row"
            );
            assert_eq!(
                runs(
                    "SELECT want.id, want.body, title.id, title.body \
                     FROM want JOIN title ON title.id = want.title_id WHERE want.title_id IN"
                ),
                pages,
                "each page's wants in one statement"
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

    /// A Library page works out its rows' states, placement and counts in
    /// statements for the whole page, so a page of shows runs as many statements for 6 rows as
    /// for 2, and never reads a Title's Parts, files or Warnings on their own. The rows are those
    /// one whole read gives.
    #[tokio::test]
    async fn a_library_page_runs_as_many_statements_for_many_rows_as_for_few() {
        const SHOWS: usize = 6;
        let dir = tempfile::tempdir().unwrap();
        let store = bowerbird_titles::testing::store(&dir);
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
                                    part_ids: vec![part_id],
                                    ..warning::NewWarning::new(
                                        bowerbird_core::WarningKind::FileGone,
                                        warning::Subject::Title(want.title.id.clone()),
                                        "gone".into(),
                                    )
                                },
                            )?;
                            continue;
                        }
                        want::set_part_state(connection, &part_id, PartState::Available)?;
                        let resolution = if episode == 1 { "720p" } else { "1080p" };
                        media_file::record(
                            connection,
                            &NewMediaFile { quality: serde_json::from_value(serde_json::json!({
                                    "source": "web_dl", "resolution": resolution,
                                    "three_d": false, "interlaced": false,
                                }))?, ..NewMediaFile::new(part_id, MediaPathId::new("tv"), LibraryPath::new(format!(
                                    "Show {n}/Show.{n}.S01E0{episode}.{resolution}.WEB-DL-GRP.mkv"
                                )), 1_000_000_000) },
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
        let judging = crate::engine::judging(profiles.clone());
        // Only films have a Media path: the shows' files sit in one the Library no longer
        // has, so each row's Want is placed and found to have no place.
        let library = bowerbird_core::Library {
            media_paths: vec![bowerbird_core::MediaPath {
                id: MediaPathId::new("films"),
                path: "/films".into(),
                download_folder: None,
                films: true,
                shows: false,
                tags: Vec::new(),
            }],
        };
        let live_library = LiveLibrary::new(
            tokio::sync::watch::channel(Arc::new(BTreeMap::from([(
                bowerbird_core::id::LibraryId::new(bowerbird_core::Library::ID),
                library,
            )])))
            .1,
        );
        let list = TitleList {
            store: store.clone(),
            live_library: live_library.clone(),
            served: Served {
                unplaceable_of: unplaceable_of(live_library, bowerbird_core::Mode::Active),
                has_tracker: Arc::new(|_| true),
                is_searched: Arc::new(|_| true),
                judged_of: judging(None),
            },
            judging,
            profiles,
            facts_of: Arc::new(|_, _, _| Ok(None)),
            kept_page: Arc::new(KeptPage::default),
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
                assert!(per_row.is_empty(), "read a title at a time: {per_row:#?}");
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

    /// A Library page runs as many statements for shows of 20 episodes as of 2. It
    /// reads the Parts once, for its counts, states and judging, and the Titles' Media paths
    /// once, for its placement and its rows.
    #[tokio::test]
    async fn a_library_page_runs_as_many_statements_for_long_shows_as_for_short() {
        let mut ran = Vec::new();
        for episodes in [2, 20] {
            let dir = tempfile::tempdir().unwrap();
            let store = bowerbird_titles::testing::store(&dir);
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
                                    quality: serde_json::from_value(serde_json::json!({
                                        "source": "web_dl", "resolution": "720p",
                                        "three_d": false, "interlaced": false,
                                    }))?,
                                    ..NewMediaFile::new(
                                        part_id,
                                        MediaPathId::new("tv"),
                                        LibraryPath::new(format!("Show {n}/S01E{number:02}.mkv")),
                                        1_000_000_000,
                                    )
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
            let judging = crate::engine::judging(profiles.clone());
            let library = bowerbird_core::Library {
                media_paths: vec![bowerbird_core::MediaPath {
                    id: MediaPathId::new("tv"),
                    path: "/tv".into(),
                    download_folder: None,
                    films: false,
                    shows: true,
                    tags: Vec::new(),
                }],
            };
            let live_library = LiveLibrary::new(
                tokio::sync::watch::channel(Arc::new(BTreeMap::from([(
                    bowerbird_core::id::LibraryId::new(bowerbird_core::Library::ID),
                    library,
                )])))
                .1,
            );
            let list = TitleList {
                store: store.clone(),
                live_library: live_library.clone(),
                served: Served {
                    unplaceable_of: unplaceable_of(live_library, bowerbird_core::Mode::Active),
                    has_tracker: Arc::new(|_| true),
                    is_searched: Arc::new(|_| true),
                    judged_of: judging(None),
                },
                judging,
                profiles,
                facts_of: Arc::new(|_, _, _| Ok(None)),
                kept_page: Arc::new(KeptPage::default),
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
