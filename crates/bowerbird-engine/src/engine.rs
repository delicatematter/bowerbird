use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use bowerbird_core::confined;
use bowerbird_core::id::{
    IndexerId, JobId, MediaFileId, PartId, ProfileId, ReleaseId, RootId, TitleId, WantId,
};
use bowerbird_core::plugin::{
    ClientDownloadId, Container, DestinationPath, DownloadFile, DownloadProgress, DownloadState,
    DownloadStatus, FailingCause, Placed, PlacementMethod, Processed, RemoveFiles, Retire,
    SearchQuery, SourcePath, TitleMetadata, Unchecked, Workspace, unchecked,
};
use bowerbird_core::{
    ErrorKind, Event, EventBus, Kind, Library, Nudge, OperationError, Part, PartState, Quality,
    RefusalCause, Release, Title, Want, WarningKind, WouldTake, date,
};
use bowerbird_library::guard::{self, Clearance, Cleared, Overwrite};
use bowerbird_library::{
    FEATURE_LENGTH, LibraryPath, LibraryScan, LibraryScanInput, LibraryScanOutput, MediaFile,
    NewMediaFile, PlacementScript, RootChoice, media_file, naming, root_storage,
};
use bowerbird_metadata::NoMatch;
use bowerbird_rules::{CompiledProfile, Measured, Profiles, RuleChain};
use bowerbird_store::want::{self, WantedPart};
use bowerbird_store::warning::{self, NewWarning};
use bowerbird_store::{Store, StoreError, WantSettings, event_log};
use tokio::sync::{Mutex, Notify};

use crate::decide::{self, Held, Judged, Wanted};
use crate::download_settings::DownloadSettings;
use crate::engine_settings::EngineSettings;
use crate::feed::{self, Worked};
use crate::indexer_settings::IndexerSettings;
use crate::job::{
    self, Collect, CollectMode, Collected, Job, JobRow, JobState, NewStepResult, Stage, StepDetail,
    StepOutcome, Transition,
};
use crate::match_attempt;
use crate::pacing::{self, CallBudget, Comb, LastRefresh, Pacer, Searched};
use crate::placing;
use crate::plugins::Plugins;
use crate::refusal::{self, NewRefusal, Refused};
use crate::seeding;
use crate::stall::{self, Watch};
use crate::verify;

/// Walks Jobs through the Stages. Cheap to clone.
#[derive(Clone)]
pub struct Engine {
    pub(crate) inner: Arc<Inner>,
}

/// What [`Engine::remove_title`] did, or for a plan would do.
pub struct TitleRemoval {
    pub title: Title,
    pub files: u32,
    pub deletes_files: bool,
    /// The files the Guard refused to delete, each with why; they stay on disk.
    pub kept: Vec<String>,
}

pub(crate) struct Inner {
    pub(crate) settings: EngineSettings,
    downloads: DownloadSettings,
    wants: WantSettings,
    pub(crate) indexer_settings: IndexerSettings,
    pub(crate) store: Store,
    pub(crate) bus: EventBus,
    pub(crate) plugins: Plugins,
    pub(crate) placement: PlacementScript,
    scan: LibraryScan,
    wake: Notify,
    search_pacer: Mutex<Pacer>,
    comb: Mutex<Comb>,
    /// Matches and refreshes both ask the metadata source, so they share its spacing.
    match_pacer: Mutex<Pacer>,
    /// Adopted Titles' matches, paced apart: a whole library waits behind no Want.
    adopted_budget: Mutex<CallBudget>,
    /// This process's last refresh of each show.
    refreshed: Mutex<HashMap<TitleId, LastRefresh>>,
    /// The start of the last `missing_search` run: a missing Part last searched before it
    /// is due.
    missing_search_since: Mutex<Option<i64>>,
    /// The same for `title_refresh` and the shows it refreshes.
    refresh_since: Mutex<Option<i64>>,
    /// Each running Download's progress as the stall check last saw it, by Job.
    watches: Mutex<HashMap<JobId, Watch>>,
    /// Whether shadowed choices left from a shadow run were cleared, with shadow mode off.
    shadow_forgotten: AtomicBool,
}

/// The worker's last probe of each Root, and the Library Config it probed under.
#[derive(Default)]
struct RootProbes {
    library: Option<Library>,
    roots: HashMap<RootId, LastProbe>,
}

struct LastProbe {
    path: PathBuf,
    /// The Library's Config changed since.
    due: bool,
    failed: Option<ProbeFailure>,
}

#[derive(Clone)]
struct ProbeFailure {
    at: Instant,
    /// Whether the folder was there: its appearing is worth a probe at once.
    existed: bool,
    error: String,
}

async fn folder_exists(path: &Path) -> bool {
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || path.is_dir())
        .await
        .unwrap_or(false)
}

/// What one advance did: the worker keeps going while a Job moves.
enum Advanced {
    Moved,
    /// Waiting on something outside: a Download, or a client that is down.
    Waiting,
}

/// A Step that ended the Job. The Part goes to `part_state`.
struct Stop {
    part_state: PartState,
    step: NewStepResult,
}

/// Why `status` has no Download status.
enum Lost {
    Stop(Stop),
    /// The client no longer has the Download.
    Gone(String),
}

/// The Job's Release refused for `parts`.
struct Refusing {
    stage: Stage,
    parts: Vec<PartId>,
    reason: String,
    cause: RefusalCause,
    steps: Vec<NewStepResult>,
    /// What Place put in the Library from it; the Job then ends with it.
    placed: Option<Transition>,
}

/// What [`Engine::search_and_decide`] judges and whether it may go on collecting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Judging {
    /// The Indexers' or the Feed's Releases with what was collected; collects when
    /// something better appeared.
    Search,
    /// `choose_at` has come: chooses from what was collected.
    Choose,
    /// The Profile changed while collecting: judges what was collected under the new one
    /// and chooses, or collects on with `choose_at` from its `choose_after_hours`.
    NewProfile,
}

/// How Place ended.
enum Placing {
    Done(Transition),
    /// Nothing placed, and not the Release's fault.
    NeedsHelp(Vec<NewStepResult>),
    Refuse(Refusing),
}

impl Engine {
    #[allow(
        clippy::too_many_arguments,
        reason = "one per settings section and service; main.rs calls it once"
    )]
    pub fn new(
        settings: EngineSettings,
        downloads: DownloadSettings,
        wants: WantSettings,
        indexer_settings: IndexerSettings,
        store: Store,
        bus: EventBus,
        plugins: Plugins,
        placement: PlacementScript,
    ) -> Self {
        let scan = LibraryScan::new(
            store.clone(),
            bus.clone(),
            placement.clone(),
            plugins.container_reader.clone(),
        );
        Self {
            inner: Arc::new(Inner {
                scan,
                search_pacer: Mutex::new(settings.pacer()),
                comb: Mutex::default(),
                indexer_settings,
                match_pacer: Mutex::new(settings.pacer()),
                adopted_budget: Mutex::new(settings.adopted_budget()),
                refreshed: Mutex::default(),
                missing_search_since: Mutex::default(),
                refresh_since: Mutex::default(),
                watches: Mutex::default(),
                shadow_forgotten: AtomicBool::new(false),
                settings,
                downloads,
                wants,
                store,
                bus,
                plugins,
                placement,
                wake: Notify::new(),
            }),
        }
    }

    /// The worker, for the life of the process. Only `serve` starts it; a Job started by a
    /// CLI process waits for the next poll.
    pub fn start(&self) {
        let poll = Duration::from_secs(self.inner.settings.poll_interval_seconds.max(1));
        // Apart from Jobs: probing a slow disk never holds them up.
        let library = self.clone();
        tokio::spawn(async move {
            let mut probes = RootProbes::default();
            loop {
                library.probe_roots(&mut probes).await;
                tokio::time::sleep(poll).await;
            }
        });
        // Apart too, every second: a large library fills in at the budget's pace, not one
        // batch per poll.
        let adopted = self.clone();
        tokio::spawn(async move {
            loop {
                let now = bowerbird_core::date::now_seconds();
                if let Err(error) = adopted.match_adopted(now).await {
                    tracing::error!(%error, "matching adopted Titles");
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        });
        let engine = self.clone();
        tokio::spawn(async move {
            engine.remove_placing_leftovers().await;
            loop {
                engine.pace().await;
                if let Err(error) = engine.tick().await {
                    tracing::error!(%error, "reading Jobs");
                }
                metrics::counter!("bowerbird_worker_rounds_total").increment(1);
                tokio::select! {
                    () = engine.inner.wake.notified() => {}
                    () = tokio::time::sleep(poll) => {}
                }
            }
        });
    }

    /// Probes each Root at startup, again whenever the Library's Config changes, and a Root
    /// that failed as soon as its folder appears, or else every ten minutes (a disk mounted
    /// later). A missing folder is created first when the Root has never held a file. A
    /// failure is logged once until it changes.
    async fn probe_roots(&self, probes: &mut RootProbes) {
        const RETRY: Duration = Duration::from_secs(600);
        let Some(library) = self.inner.placement.library() else {
            return;
        };
        if probes.library.as_ref() != Some(&library) {
            probes.roots.retain(|id, _| library.roots.contains_key(id));
            for last in probes.roots.values_mut() {
                last.due = true;
            }
            probes.library = Some(library.clone());
        }
        for (root_id, root) in &library.roots {
            let exists = folder_exists(&root.path).await;
            if let Some(last) = probes.roots.get(root_id)
                && !last.due
                && last.path == root.path
                && last
                    .failed
                    .as_ref()
                    .is_none_or(|failed| failed.existed == exists && failed.at.elapsed() < RETRY)
            {
                continue;
            }
            if !exists {
                self.create_root_folder(root_id, &root.path).await;
            }
            let found = self
                .inner
                .plugins
                .placer
                .probe(root.path.clone())
                .await
                .map_err(|error| error.message);
            let before = probes
                .roots
                .get(root_id)
                .and_then(|last| last.failed.clone());
            let failed = match &found {
                // Probed again like a failure, in case it is remounted, but said once.
                Ok(found) if found.read_only => {
                    const READ_ONLY: &str = "read-only";
                    if before
                        .as_ref()
                        .is_none_or(|before| before.error != READ_ONLY)
                    {
                        tracing::info!(root = %root_id, "a Root is read-only; nothing is placed there");
                    }
                    Some(ProbeFailure {
                        at: Instant::now(),
                        existed: true,
                        error: READ_ONLY.to_owned(),
                    })
                }
                Ok(found) => {
                    tracing::info!(root = %root_id, filesystem = %found.filesystem,
                        methods = ?found.methods, "probed a Root's storage");
                    None
                }
                Err(error) => {
                    if before.as_ref().is_none_or(|before| before.error != *error) {
                        tracing::warn!(root = %root_id, %error, "probing a Root's storage");
                    }
                    Some(ProbeFailure {
                        at: Instant::now(),
                        existed: folder_exists(&root.path).await,
                        error: error.clone(),
                    })
                }
            };
            probes.roots.insert(
                root_id.clone(),
                LastProbe {
                    path: root.path.clone(),
                    due: false,
                    failed,
                },
            );
            let (id, path) = (root_id.clone(), root.path.clone());
            let recorded = self
                .inner
                .store
                .call(move |c| root_storage::record(c, &id, &path, &found))
                .await;
            if let Err(error) = recorded {
                tracing::error!(root = %root_id, %error, "recording a Root's probe");
            }
        }
    }

    /// Only for a Root that never held a file: for one that did, a missing folder is a
    /// disk not mounted, and creating it would fill the disk underneath. `create_dir`, not
    /// `create_dir_all`: the parent must be there already.
    async fn create_root_folder(&self, root_id: &RootId, path: &Path) {
        let id = root_id.clone();
        let fresh = self
            .inner
            .store
            .call(move |c| media_file::root_is_new(c, &id))
            .await;
        match fresh {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => {
                tracing::error!(root = %root_id, %error, "reading a Root's files");
                return;
            }
        }
        let folder = path.to_owned();
        let created = tokio::task::spawn_blocking(move || std::fs::create_dir(folder)).await;
        match created {
            Ok(Ok(())) => tracing::info!(root = %root_id, path = %path.display(),
                "created a Root's folder"),
            // The probe that follows says what is wrong.
            Ok(Err(_)) => {}
            Err(error) => tracing::error!(root = %root_id, %error, "creating a Root's folder"),
        }
    }

    /// Scans every Root: the `library_scan` Schedule's run. One refusing Root is logged by
    /// the scan and does not stop the others. `None` while the Library has no Root.
    pub async fn scan_library(&self) -> Result<Option<LibraryScanOutput>, OperationError> {
        if self.inner.placement.library().is_none() {
            return Ok(None);
        }
        self.inner
            .scan
            .scan(LibraryScanInput::default())
            .await
            .map(Some)
    }

    /// The `missing_search` run started at `since`: every missing Part last searched before
    /// it is due, started as the pacer allows. Run on time, it does nothing while every
    /// Indexer has a usable Feed: the Feed and the comb find those. Answers how many
    /// Parts are due, or none when it did nothing.
    pub async fn search_missing(
        &self,
        since: i64,
        asked: bool,
    ) -> Result<Option<usize>, StoreError> {
        if !asked && !self.without_feed().await? {
            return Ok(None);
        }
        *self.inner.missing_search_since.lock().await = Some(since);
        let missing = self.inner.store.call(|c| want::missing(c)).await?;
        self.inner.wake.notify_one();
        Ok(Some(missing.len()))
    }

    /// The `title_refresh` run started at `since`: every followed show not refreshed since
    /// is due, paced with matches. Answers how many shows are followed.
    pub async fn refresh_followed(&self, since: i64) -> Result<usize, StoreError> {
        *self.inner.refresh_since.lock().await = Some(since);
        let shows = self.inner.store.call(|c| want::followed_shows(c)).await?;
        self.inner.wake.notify_one();
        Ok(shows.len())
    }

    /// Advances every running Job as far as it goes now. A failing Job is logged and
    /// left for the next tick; it never holds back the others.
    pub async fn tick(&self) -> Result<(), StoreError> {
        self.tick_at(date::now_seconds()).await
    }

    /// [`Engine::tick`] at `now`, Unix seconds: when a collecting Job chooses is measured
    /// against it.
    pub async fn tick_at(&self, now: i64) -> Result<(), StoreError> {
        if let Err(error) = self
            .inner
            .store
            .call(|c| job::forget_stale_collected(c))
            .await
        {
            tracing::error!(%error, "forgetting collected Releases");
        }
        match self
            .inner
            .store
            .call(|c| want::mark_out(c, &date::today()))
            .await
        {
            Ok(out) if !out.is_empty() => {
                tracing::info!(parts = out.len(), "unreleased Parts are out, now missing");
            }
            Ok(_) => {}
            Err(error) => tracing::error!(%error, "marking out Parts missing"),
        }
        let running = self.inner.store.call(|c| job::running(c)).await?;
        self.inner
            .watches
            .lock()
            .await
            .retain(|id, _| running.iter().any(|row| row.job.id == *id));
        for mut job in running {
            loop {
                let id = job.job.id.clone();
                match self.advance(&job, now).await {
                    Ok(Advanced::Waiting) => break,
                    Ok(Advanced::Moved) => {}
                    Err(error) => {
                        tracing::error!(job_id = %id, %error, "advancing a Job");
                        break;
                    }
                }
                job = self.inner.store.call(move |c| job::get(c, &id)).await?;
                if job.job.state != JobState::Running {
                    break;
                }
            }
        }
        self.settle_wants().await;
        if let Err(error) = self.end_seeding().await {
            tracing::error!(%error, "removing placed Downloads");
        }
        Ok(())
    }

    /// Removes each placed Download that `downloads` says has seeded enough, with its
    /// files. Only Downloads a Job added are tracked, and the client removes only those in
    /// its own category.
    async fn end_seeding(&self) -> Result<(), StoreError> {
        let settings = &self.inner.downloads;
        let Some(client) = &self.inner.plugins.download_client else {
            return Ok(());
        };
        if !settings.removes() {
            return Ok(());
        }
        let placed = self.inner.store.call(|c| job::seeding(c)).await?;
        for seeding in placed {
            let job::Seeding {
                job_id,
                stage,
                client_download_id: id,
                seeded,
            } = seeding;
            let ratio = if settings.remove_at_ratio.is_some() {
                match client.status(&id).await {
                    Ok(status) => status.ratio,
                    Err(error) if error.kind == ErrorKind::NotFound => {
                        self.stop_seeding(&job_id, None).await;
                        continue;
                    }
                    Err(error) if error.kind == ErrorKind::Unavailable => {
                        tracing::warn!(%error, "download client unavailable; retrying");
                        return Ok(());
                    }
                    // One Download failing must not starve the rest of the sweep.
                    Err(error) => {
                        tracing::warn!(%job_id, %error, "reading a seeding Download");
                        continue;
                    }
                }
            } else {
                None
            };
            let Some(reason) = seeding::removal(settings, ratio, seeded) else {
                continue;
            };
            let step = match self.remove_download(&job_id, &id).await {
                Ok(removed) => removed.map(|(outcome, detail)| {
                    NewStepResult::new(
                        stage,
                        "download client",
                        outcome,
                        format!("{detail}: {reason}"),
                    )
                }),
                Err(error) => {
                    tracing::warn!(%error, "download client unavailable; retrying");
                    return Ok(());
                }
            };
            self.stop_seeding(&job_id, step).await;
        }
        Ok(())
    }

    async fn stop_seeding(&self, job_id: &JobId, step: Option<NewStepResult>) {
        let id = job_id.clone();
        let stopped = self
            .inner
            .store
            .call(move |c| job::stop_seeding(c, &id, step.as_ref()))
            .await;
        if let Err(error) = stopped {
            tracing::error!(%job_id, %error, "forgetting a placed Download");
        }
    }

    /// Wants a Library scan filled go, and ones long out with nothing found ask whether
    /// they are still wanted. Errors are logged; the next tick retries.
    async fn settle_wants(&self) {
        let bus = self.inner.bus.clone();
        let after_days = self.inner.wants.ask_after_days;
        let settled = self
            .inner
            .store
            .call(move |c| {
                let fulfilled = want::fulfil_all(c, &bus)?;
                let asked = warning::ask_still_wanted(c, &bus, &date::today(), after_days)?;
                Ok((fulfilled, asked))
            })
            .await;
        match settled {
            Ok((0, 0)) => {}
            Ok((fulfilled, asked)) => tracing::info!(fulfilled, asked, "settled Wants"),
            Err(error) => tracing::error!(%error, "settling Wants"),
        }
    }

    /// What the worker does unasked: match pending Wants, search Parts that are due and
    /// comb, as far as the pacers allow. Errors are logged; the next run retries.
    pub async fn pace(&self) {
        self.pace_at(bowerbird_core::date::now_seconds()).await;
    }

    /// `pace` at `now`, Unix seconds, so tests can run the clock.
    pub async fn pace_at(&self, now: i64) {
        if let Err(error) = self.forget_shadow_run().await {
            tracing::error!(%error, "clearing what shadowed Jobs chose");
        }
        if let Err(error) = self.match_pending(now).await {
            tracing::error!(%error, "matching pending Wants");
        }
        if let Err(error) = self.refresh_shows(now).await {
            tracing::error!(%error, "refreshing shows");
        }
        if let Err(error) = self.match_adopted(now).await {
            tracing::error!(%error, "matching adopted Titles");
        }
        if let Err(error) = self.search_due(now).await {
            tracing::error!(%error, "searching due Parts");
        }
        if let Err(error) = self.comb(now).await {
            tracing::error!(%error, "combing");
        }
    }

    /// Once per process with shadow mode off: a choice left from a shadow run would still
    /// show on the Title page as what Bowerbird would take.
    async fn forget_shadow_run(&self) -> Result<(), StoreError> {
        if self.inner.settings.shadow || self.inner.shadow_forgotten.load(Ordering::Relaxed) {
            return Ok(());
        }
        let forgotten = self
            .inner
            .store
            .call(|c| want::forget_all_would_take(c))
            .await?;
        self.inner.shadow_forgotten.store(true, Ordering::Relaxed);
        if forgotten > 0 {
            tracing::info!(
                parts = forgotten,
                "shadow mode is off: cleared shadowed choices"
            );
        }
        Ok(())
    }

    async fn match_pending(&self, now: i64) -> Result<(), StoreError> {
        let mut pacer = self.inner.match_pacer.lock().await;
        if !pacer.ready(now) {
            return Ok(());
        }
        let backoff = self.inner.settings.match_backoff();
        let (pending, tried) = self
            .inner
            .store
            .call(|c| {
                match_attempt::sweep(c)?;
                let pending = want::to_match(c)?;
                Ok((pending, match_attempt::tried(c)?))
            })
            .await?;
        let due = pacing::due(
            now,
            pending.into_iter().map(|want| {
                let at = tried.get(&want.title.id).map_or(0, |tried| {
                    pacing::match_due_at(tried.attempted_at, tried.attempts, backoff)
                });
                (want, Some(at))
            }),
        );
        let taken = pacer.take(now, due.len());
        drop(pacer);
        for want in due.into_iter().take(taken) {
            self.match_want(want).await?;
        }
        Ok(())
    }

    /// Only what [`bowerbird_metadata::find`] takes; the rest is left for `want_match` with
    /// the candidates recorded. Several fitting results mark the Title as needing a pick,
    /// and it is not tried again.
    async fn match_want(&self, want: Want) -> Result<(), StoreError> {
        let source = self.inner.plugins.metadata_source.as_ref();
        let found = bowerbird_metadata::find(source, &want.title).await;
        let (want_id, title_id) = (want.id, want.title.id);
        let unmatched = match found {
            Ok(metadata) => {
                let bus = self.inner.bus.clone();
                let today = date::today();
                let (id, title) = (want_id.clone(), title_id.clone());
                let matched = self
                    .inner
                    .store
                    .call(move |c| {
                        let want = want::match_title(c, &bus, &id, &metadata, &today)?;
                        match_attempt::clear(c, &title)?;
                        Ok(want)
                    })
                    .await;
                match matched {
                    Ok(want) => {
                        tracing::info!(want_id = %want.id, title = %want.title.name, "matched");
                        return Ok(());
                    }
                    // Matched by an agent meanwhile, or a Kind that disagrees.
                    Err(StoreError::Conflict(reason)) => NoMatch {
                        reason,
                        candidates: Vec::new(),
                        needs_pick: false,
                        not_found: false,
                    },
                    Err(error) => return Err(error),
                }
            }
            Err(unmatched) => unmatched,
        };
        let NoMatch {
            reason,
            candidates,
            needs_pick,
            not_found,
        } = unmatched;
        tracing::info!(%want_id, %reason, needs_pick, "left pending for an agent");
        let bus = self.inner.bus.clone();
        self.inner
            .store
            .call(move |c| {
                bowerbird_metadata::record_attempt(c, &title_id, &reason, &candidates, not_found)?;
                if needs_pick {
                    want::mark_needs_pick(c, &bus, &want_id)?;
                }
                Ok(())
            })
            .await
    }

    /// Titles a scan adopted get their metadata as a Want's would, oldest first, as fast as
    /// their own call budget allows. Wants and show refreshes ask first in `pace_at`, and
    /// the budget stays below the source's rate limit, so they are never queued behind a
    /// library. A Title that failed waits out its own backoff; the rest go on. Who still
    /// waits is in the store, so a restart resumes where it stopped.
    async fn match_adopted(&self, now: i64) -> Result<(), StoreError> {
        // The worker's own loop and `pace_at` both call this; one at a time.
        let Ok(mut budget) = self.inner.adopted_budget.try_lock() else {
            return Ok(());
        };
        if !budget.has_room(now) {
            return Ok(());
        }
        let backoff = self.inner.settings.match_backoff();
        let (adopted, tried) = self
            .inner
            .store
            // No sweep here: `match_pending` sweeps, and a second one in the same second
            // would drop the attempt a Want added that second just recorded.
            .call(|c| Ok((want::adopted_to_match(c)?, match_attempt::tried(c)?)))
            .await?;
        // Oldest adopted first rather than most overdue: a library fills in the order it
        // was taken in.
        let due = adopted.into_iter().filter(|title| {
            tried.get(&title.id).is_none_or(|tried| {
                pacing::match_due_at(tried.attempted_at, tried.attempts, backoff) <= now
            })
        });
        for title in due {
            if !budget.has_room(now) {
                break;
            }
            // Charged whatever the outcome: a failure retried every second would spend the
            // source's whole rate limit.
            let (calls, result) = self.match_one_adopted(title).await;
            budget.spend(calls);
            result?;
        }
        Ok(())
    }

    /// The metadata source calls it took, and how matching went.
    async fn match_one_adopted(&self, title: Title) -> (u32, Result<(), StoreError>) {
        let source = self.inner.plugins.metadata_source.as_ref();
        let found = bowerbird_metadata::find(source, &title).await;
        let calls = bowerbird_metadata::calls(&title, &found);
        (calls, self.settle_adopted(title.id, found).await)
    }

    async fn settle_adopted(
        &self,
        title_id: TitleId,
        found: Result<TitleMetadata, NoMatch>,
    ) -> Result<(), StoreError> {
        let unmatched = match found {
            Ok(metadata) => {
                let bus = self.inner.bus.clone();
                let today = date::today();
                let id = title_id.clone();
                let matched = self
                    .inner
                    .store
                    .call(move |c| {
                        let title = want::match_adopted(c, &bus, &id, &metadata, &today)?;
                        match_attempt::clear(c, &id)?;
                        Ok(title)
                    })
                    .await;
                match matched {
                    Ok(title) => {
                        tracing::info!(title_id = %title.id, title = %title.name,
                            "matched an adopted Title");
                        return Ok(());
                    }
                    // Wanted meanwhile, or the same Title under another row.
                    Err(StoreError::Conflict(reason)) => NoMatch {
                        reason,
                        candidates: Vec::new(),
                        needs_pick: false,
                        not_found: false,
                    },
                    // Backs off like a miss, so the Titles behind it go on.
                    Err(error) => {
                        let reason = error.to_string();
                        self.inner
                            .store
                            .call(move |c| {
                                bowerbird_metadata::record_attempt(
                                    c,
                                    &title_id,
                                    &reason,
                                    &[],
                                    false,
                                )
                            })
                            .await?;
                        return Err(error);
                    }
                }
            }
            Err(unmatched) => unmatched,
        };
        tracing::info!(%title_id, reason = %unmatched.reason, needs_pick = unmatched.needs_pick,
            "adopted Title left unmatched");
        let bus = self.inner.bus.clone();
        self.inner
            .store
            .call(move |c| {
                bowerbird_metadata::leave_adopted_unmatched(c, &bus, &title_id, &unmatched)
            })
            .await
    }

    async fn refresh_shows(&self, now: i64) -> Result<(), StoreError> {
        let mut pacer = self.inner.match_pacer.lock().await;
        if !pacer.ready(now) {
            return Ok(());
        }
        let Some(since) = *self.inner.refresh_since.lock().await else {
            return Ok(());
        };
        let shows = self.inner.store.call(|c| want::followed_shows(c)).await?;
        let mut refreshed = self.inner.refreshed.lock().await;
        refreshed.retain(|id, _| shows.iter().any(|title| title.id == *id));
        let due = pacing::due(
            now,
            shows.into_iter().map(|title| {
                let at = pacing::refresh_due_at(refreshed.get(&title.id).copied(), since, now);
                (title, at)
            }),
        );
        drop(refreshed);
        let taken = pacer.take(now, due.len());
        drop(pacer);
        for title in due.into_iter().take(taken) {
            self.refresh_show(title, now).await?;
        }
        Ok(())
    }

    /// A failed lookup waits a whole interval too, so a source that is down is not asked
    /// at every spacing, keeping the status it last learned.
    async fn refresh_show(&self, title: Title, now: i64) -> Result<(), StoreError> {
        let title_id = title.id;
        self.inner
            .refreshed
            .lock()
            .await
            .entry(title_id.clone())
            .or_insert(LastRefresh {
                at: now,
                status: None,
            })
            .at = now;
        let metadata = match self
            .inner
            .plugins
            .metadata_source
            .lookup(title.kind, &title.ids)
            .await
        {
            Ok(metadata) => {
                if let Some(last) = self.inner.refreshed.lock().await.get_mut(&title_id) {
                    last.status = metadata.status;
                }
                metadata
            }
            Err(error) => {
                tracing::warn!(%title_id, %error, "refreshing a show");
                return Ok(());
            }
        };
        let today = date::today();
        let (id, bus) = (title_id.clone(), self.inner.bus.clone());
        let refreshed = self
            .inner
            .store
            .call(move |c| want::refresh_title(c, &bus, &id, &metadata, &today))
            .await;
        match refreshed {
            Ok(refreshed) if refreshed.added.is_empty() && refreshed.redated.is_empty() => Ok(()),
            Ok(refreshed) => {
                tracing::info!(%title_id, added = refreshed.added.len(),
                    redated = refreshed.redated.len(), wanted = refreshed.wanted.is_some(),
                    "refreshed a show");
                Ok(())
            }
            // A Want asked for again, not matched yet.
            Err(StoreError::Conflict(reason)) => {
                tracing::info!(%title_id, %reason, "show not refreshed");
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    /// Parts never searched for real, and those the last `missing_search` run found last
    /// searched before it started. A shadowed Part counts as in the Library: the comb and
    /// the Feed look for better.
    async fn search_due(&self, now: i64) -> Result<(), StoreError> {
        let mut pacer = self.inner.search_pacer.lock().await;
        if !pacer.ready(now) {
            return Ok(());
        }
        let since = *self.inner.missing_search_since.lock().await;
        let shadow = self.inner.settings.shadow;
        let (missing, history, titles) = self
            .inner
            .store
            .call(move |c| {
                let mut missing = want::missing(c)?;
                if shadow {
                    let shadowed = want::would_take_quality(c, None, true)?;
                    missing.retain(|w| !shadowed.contains_key(&w.part.id));
                }
                let parts: Vec<PartId> = missing.iter().map(|w| w.part.id.clone()).collect();
                let titles = kinds_and_parts(c, &missing)?;
                Ok((missing, job::history(c, &parts)?, titles))
            })
            .await?;
        let searched =
            |id: &PartId| Searched::for_real(history.get(id).map_or(&[][..], Vec::as_slice));
        let due = pacing::due(
            now,
            missing.into_iter().map(|wanted| {
                let at = pacing::search_due_at(searched(&wanted.part.id), since);
                (wanted, at)
            }),
        );
        let starts = job_starts(&due, &titles);
        let taken = pacer.take(now, starts.len());
        drop(pacer);
        let starts: Vec<(TitleId, Vec<PartId>)> = starts.into_iter().take(taken).collect();
        let started = self.start_jobs(starts, Vec::new()).await?;
        if started > 0 {
            tracing::info!(jobs = started, "searching due Parts");
        }
        Ok(())
    }

    /// One search per comb spacing over what is missing or wanting better, oldest
    /// searched first; faster while a gap is open.
    async fn comb(&self, now: i64) -> Result<(), StoreError> {
        let settings = &self.inner.indexer_settings;
        let catch_up = self.catch_up(now).await?;
        let spacing = settings.comb_spacing(catch_up.is_some());
        let mut comb = self.inner.comb.lock().await;
        if catch_up.is_some() {
            comb.hurry(now, spacing);
        }
        if !comb.ready(now) || self.inner.plugins.indexers.indexers().is_empty() {
            return Ok(());
        }
        let profiles = self.inner.plugins.profiles.clone();
        let shadow = self.inner.settings.shadow;
        let (wanted, history, titles) = self
            .inner
            .store
            .call(move |c| {
                let wanted = missing_or_wanting_better(c, &profiles, shadow)?;
                let parts: Vec<PartId> = wanted.iter().map(|w| w.part.id.clone()).collect();
                let titles = kinds_and_parts(c, &wanted)?;
                Ok((wanted, job::history(c, &parts)?, titles))
            })
            .await?;
        let searched = |id: &PartId| Searched::of(history.get(id).map_or(&[][..], Vec::as_slice));
        let queue = pacing::comb_queue(
            now,
            wanted.iter().map(|w| (w, searched(&w.part.id))),
            settings.comb_min_interval(),
            catch_up,
        );
        let Some(first) = queue.first() else {
            return Ok(());
        };
        // With the rest of its Title in the queue, so a season's missing episodes are one search.
        let same: Vec<WantedPart> = queue
            .iter()
            .filter(|w| w.part.title_id == first.part.title_id)
            .map(|w| (*w).clone())
            .collect();
        let Some(start) = job_starts(&same, &titles).into_iter().next() else {
            return Ok(());
        };
        if !comb.take(now, spacing) {
            return Ok(());
        }
        drop(comb);
        tracing::info!(title_id = %start.0, parts = start.1.len(), "combing");
        self.start_jobs(vec![start], Vec::new()).await?;
        Ok(())
    }

    /// Whether some Indexer is searched instead of followed: it has no Feed, or its last
    /// poll failed.
    async fn without_feed(&self) -> Result<bool, StoreError> {
        let indexers = self.inner.plugins.indexers.indexers();
        let followed: Vec<IndexerId> = indexers
            .iter()
            .filter(|(_, indexer)| indexer.has_feed())
            .map(|(id, _)| id.clone())
            .collect();
        if followed.len() < indexers.len() {
            return Ok(true);
        }
        let feeds = self.inner.store.call(|c| feed::all(c)).await?;
        Ok(followed.iter().any(|id| {
            feeds
                .iter()
                .any(|feed| feed.indexer_id == *id && feed.row.error.is_some())
        }))
    }

    /// While a gap is open, when the comb catches up from: the gap's opening, since a Part
    /// searched any time before it may have missed what the Feed skipped.
    async fn catch_up(&self, now: i64) -> Result<Option<i64>, StoreError> {
        let window = self.inner.indexer_settings.catch_up();
        let feeds = self.inner.store.call(|c| feed::all(c)).await?;
        Ok(feeds
            .iter()
            .filter_map(|feed| {
                let opened = feed.row.gap_opened_at?;
                (opened.saturating_add(window) > now).then_some(opened)
            })
            .min())
    }

    /// One Job per entry; returns how many started.
    pub(crate) async fn start_jobs(
        &self,
        starts: Vec<(TitleId, Vec<PartId>)>,
        offered: Vec<Release>,
    ) -> Result<usize, StoreError> {
        if starts.is_empty() {
            return Ok(0);
        }
        let shadow = self.inner.settings.shadow;
        let started = self
            .inner
            .store
            .call(move |c| {
                let mut started = Vec::new();
                for (title_id, parts) in starts {
                    started.extend(job::start(c, &title_id, &[parts], shadow, &offered, None)?);
                }
                Ok(started)
            })
            .await?;
        for job in &started {
            self.inner.bus.nudge(Nudge::Job {
                job_id: job.id.clone(),
            });
        }
        let started = started.len();
        if started > 0 {
            self.inner.wake.notify_one();
        }
        Ok(started)
    }

    /// [`Engine::search_title`] for a matched Want's Title.
    pub async fn search(&self, want_id: WantId) -> Result<Vec<Job>, OperationError> {
        let title_id = self.matched_title(want_id).await?;
        self.search_title(title_id).await
    }

    async fn matched_title(&self, want_id: WantId) -> Result<TitleId, OperationError> {
        let id = want_id.clone();
        let want = self.inner.store.call(move |c| want::get(c, &id)).await?;
        if !want.matched {
            return Err(OperationError::new(
                ErrorKind::Conflict,
                format!("want {want_id} is not matched to a Title yet"),
            ));
        }
        Ok(want.title.id)
    }

    /// One Job for the Want's missing Parts in the seasons the Release's name gives, which
    /// searches and judges only that Release. It goes the usual way from there; only the
    /// rule that a season pack is not taken for one missing episode is lifted.
    pub async fn take(
        &self,
        want_id: WantId,
        release_name: String,
    ) -> Result<Vec<Job>, OperationError> {
        let title_id = self.matched_title(want_id).await?;
        let shadow = self.inner.settings.shadow;
        let id = title_id.clone();
        let (title, parts) = self
            .inner
            .store
            .call(move |c| Ok((want::title(c, &id)?, want::parts(c, &id)?)))
            .await?;
        let parsed = bowerbird_parser::for_kind(title.kind).parse(&release_name);
        let missing: Vec<PartId> = parts
            .iter()
            .filter(|part| part.state == PartState::Missing)
            .filter(|part| {
                parsed.seasons.is_empty()
                    || part.season.is_some_and(|s| parsed.seasons.contains(&s))
            })
            .map(|part| part.id.clone())
            .collect();
        if missing.is_empty() {
            return Err(OperationError::new(
                ErrorKind::Conflict,
                format!(
                    "no missing Part of {} that {release_name} would hold",
                    title.name
                ),
            ));
        }
        let jobs = self
            .inner
            .store
            .call(move |c| job::start(c, &title_id, &[missing], shadow, &[], Some(&release_name)))
            .await?;
        for job in &jobs {
            self.inner.bus.nudge(Nudge::Job {
                job_id: job.id.clone(),
            });
        }
        if !jobs.is_empty() {
            self.inner.wake.notify_one();
        }
        Ok(jobs)
    }

    /// Starts a Job for each `missing` Part, or a season's missing Parts together, and for each
    /// `available` Part whose Profile still wants better, now: the upgrade interval does
    /// not apply. A Title without a Profile gets no upgrades.
    pub async fn search_title(&self, title_id: TitleId) -> Result<Vec<Job>, OperationError> {
        let shadow = self.inner.settings.shadow;
        let id = title_id.clone();
        let (title, parts) = self
            .inner
            .store
            .call(move |c| Ok((want::title(c, &id)?, want::parts(c, &id)?)))
            .await?;
        let mut missing = Vec::new();
        let mut available = Vec::new();
        for part in &parts {
            match part.state {
                PartState::Missing => missing.push(part.id.clone()),
                PartState::Available => available.push(part.clone()),
                _ => {}
            }
        }
        let profile_id = title.profile_id.clone();
        let on_disk = self
            .inner
            .store
            .call(move |connection| {
                let mut on_disk_by_part = Vec::new();
                let Some(profile_id) = profile_id else {
                    return Ok(on_disk_by_part);
                };
                for part in available {
                    let file = on_disk(connection, &part)?;
                    on_disk_by_part.push((profile_id.clone(), file, part.id));
                }
                Ok(on_disk_by_part)
            })
            .await?;
        let mut groups = pacing::search_groups(title.kind, &parts, &missing);
        for (below, part_id) in wanting_better(&self.inner.plugins.profiles, on_disk)
            .await
            .map_err(StoreError::from)?
        {
            if below {
                groups.push(vec![part_id]);
            }
        }
        let jobs = self
            .inner
            .store
            .call(move |connection| job::start(connection, &title_id, &groups, shadow, &[], None))
            .await?;
        for job in &jobs {
            self.inner.bus.nudge(Nudge::Job {
                job_id: job.id.clone(),
            });
        }
        if !jobs.is_empty() {
            self.inner.wake.notify_one();
        }
        Ok(jobs)
    }

    /// Gives the Want's Title `profile_id`, in effect at once: a Job collecting for it is
    /// judged again under the new Profile, which chooses now or moves `choose_at`, and its
    /// missing Parts are searched like any search, through the Indexers' rate limits. A
    /// fulfilled Want's Title only takes the Profile. Left to the project (#370): whether a
    /// running Download the new Profile refuses is stopped, and whether a held file that
    /// meets no Level is replaced; until then neither is touched.
    pub async fn set_profile(
        &self,
        want_id: WantId,
        profile_id: ProfileId,
    ) -> Result<Want, OperationError> {
        bowerbird_store::check_profile(&self.inner.plugins.profiles, &profile_id)?;
        let id = want_id.clone();
        let open = self
            .inner
            .store
            .call(move |c| match want::get(c, &id) {
                Ok(want) => Ok(Some(want)),
                Err(StoreError::NotFound(_)) => Ok(None),
                Err(error) => Err(error),
            })
            .await?;
        let Some(want) = open else {
            let bus = self.inner.bus.clone();
            return Ok(self
                .inner
                .store
                .call(move |c| want::set_fulfilled_profile(c, &bus, &want_id, &profile_id))
                .await?);
        };
        let from = want.title.profile_id.clone();
        if from.as_ref() == Some(&profile_id) {
            return Ok(want);
        }
        let now = date::now_seconds();
        let mut title = want.title;
        title.profile_id = Some(profile_id.clone());
        let title_id = title.id.clone();
        let (collecting, parts) = self
            .inner
            .store
            .call(move |c| {
                let collecting: Vec<JobRow> = job::collecting(c)?
                    .into_iter()
                    .filter(|row| row.job.title_id == title_id)
                    .collect();
                Ok((collecting, want::parts(c, &title_id)?))
            })
            .await?;
        let mut rejudged = Vec::new();
        for running in collecting {
            let held: Vec<Part> = parts
                .iter()
                .filter(|part| running.job.part_ids.contains(&part.id))
                .cloned()
                .collect();
            let transition = self
                .search_and_decide(
                    &running,
                    &title,
                    &held,
                    parts.clone(),
                    now,
                    Judging::NewProfile,
                )
                .await;
            rejudged.push((running, transition));
        }
        let search = !self.inner.plugins.indexers.indexers().is_empty();
        let shadow = self.inner.settings.shadow;
        let library = self.inner.placement.library();
        let (kind, title_id) = (title.kind, title.id);
        let changed = self
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                want::set_profile_in(&transaction, &want_id, &profile_id)?;
                let mut did = Vec::new();
                let mut events = Vec::new();
                let mut nudges = Vec::new();
                for (running, transition) in rejudged {
                    // The worker may have chosen meanwhile; its choice stands.
                    let latest = job::get(&transaction, &running.job.id)?;
                    if !latest.job.collecting() || latest.choose_at != running.choose_at {
                        continue;
                    }
                    did.push(rejudged_words(&transition));
                    // A Decide transition places nothing, so retires no file.
                    let applied =
                        job::apply_in(&transaction, &running.job, transition, library.as_ref())?;
                    events.extend(applied.events);
                    nudges.extend(applied.folded);
                    nudges.push(running.job.id);
                }
                let parts = want::parts(&transaction, &title_id)?;
                let missing: Vec<PartId> = parts
                    .iter()
                    .filter(|part| part.state == PartState::Missing)
                    .map(|part| part.id.clone())
                    .collect();
                if search && !missing.is_empty() {
                    let groups = pacing::search_groups(kind, &parts, &missing);
                    let started =
                        job::start_in(&transaction, &title_id, &groups, shadow, &[], None)?;
                    let searching: usize = started.iter().map(|job| job.part_ids.len()).sum();
                    if searching > 0 {
                        did.push(format!("searching {searching} missing"));
                    }
                    nudges.extend(started.into_iter().map(|job| job.id));
                }
                let downloading = job::running(&transaction)?
                    .iter()
                    .filter(|row| {
                        row.job.title_id == title_id
                            && !matches!(row.job.stage, Stage::Search | Stage::Decide)
                    })
                    .count();
                if downloading > 0 {
                    did.push(format!("{downloading} downloading, unchanged"));
                }
                if did.is_empty() {
                    did.push("nothing to do".into());
                }
                let from = from.as_ref().map_or("none", ProfileId::as_str);
                let change = format!("profile {from} → {profile_id} · {}", did.join(" · "));
                let want = want::get(&transaction, &want_id)?;
                events.push(event_log::append(
                    &transaction,
                    &Event::WantChanged {
                        want: want.clone(),
                        change,
                    },
                )?);
                transaction.commit()?;
                Ok((want, events, nudges))
            })
            .await?;
        let (want, events, nudges) = changed;
        for event in events {
            self.inner.bus.publish(event);
        }
        for job_id in &nudges {
            self.inner.bus.nudge(Nudge::Job {
                job_id: job_id.clone(),
            });
        }
        if !nudges.is_empty() {
            self.inner.wake.notify_one();
        }
        Ok(want)
    }

    async fn advance(&self, running: &JobRow, now: i64) -> Result<Advanced, StoreError> {
        let job = &running.job;
        let title_id = job.title_id.clone();
        let (title, parts) = self
            .inner
            .store
            .call(move |c| Ok((want::title(c, &title_id)?, want::parts(c, &title_id)?)))
            .await?;
        let held: Vec<Part> = parts
            .iter()
            .filter(|part| job.part_ids.contains(&part.id))
            .cloned()
            .collect();
        // Its Parts stay available during an upgrade, so `stop_reason` would never fire.
        let stop = if title.removed {
            Some("its Title was removed from the Library")
        } else {
            stop_reason(&held)
        };
        let transition = match (stop, job.stage, &running.release, &job.client_download_id) {
            (Some(reason), ..) => self.cancel(job, reason).await,
            (_, Stage::Search | Stage::Decide, _, _) => {
                let judging = match running.choose_at {
                    Some(at) if at > now => return Ok(Advanced::Waiting),
                    Some(_) => Judging::Choose,
                    None => Judging::Search,
                };
                Some(
                    self.search_and_decide(running, &title, &held, parts, now, judging)
                        .await,
                )
            }
            (_, Stage::Fetch, Some(release), None) => self.fetch(job, &title, &held, release).await,
            (_, Stage::Fetch, release, Some(id)) => {
                self.watch(job, &title, &held, release.as_ref(), id).await
            }
            (_, Stage::Process | Stage::Place | Stage::Announce, release, Some(id)) => {
                let release_name = release.as_ref().map(|r| r.name.as_str());
                self.process_and_place(job, &title, held, release_name, id)
                    .await
            }
            (_, stage, _, _) => Some(stopped(Stop {
                part_state: PartState::Missing,
                step: NewStepResult::new(
                    stage,
                    "engine",
                    StepOutcome::Failed,
                    "the Job lost its Release or Download; start a new search",
                ),
            })),
        };
        let Some(transition) = transition else {
            return Ok(Advanced::Waiting);
        };
        let job = job.clone();
        let job_id = job.id.clone();
        let library = self.inner.placement.library();
        let applied = self
            .inner
            .store
            .call(move |c| job::apply(c, &job, transition, library.as_ref()))
            .await?;
        for event in applied.events {
            self.inner.bus.publish(event);
        }
        if let Some(job_id) = applied.folded {
            self.inner.bus.nudge(Nudge::Job { job_id });
        }
        self.inner.bus.nudge(Nudge::Job { job_id });
        // Only after the commit: see library.md, "A scan decides what is gone under the
        // store's lock".
        for cleared in applied.retired {
            delete_cleared(cleared).await;
        }
        if title.kind == Kind::Film
            && let Some(file) = applied.upgraded.first()
        {
            // The Job has already succeeded; a failed Warning must not fail it.
            if let Err(error) = self.warn_beside(&title, file).await {
                tracing::warn!(title_id = %title.id, %error, "raising a videos_beside Warning");
            }
        }
        Ok(Advanced::Moved)
    }

    /// Run again from the top after a restart: searching twice is harmless, and the step
    /// results of a half-done run were never written. Once collecting, it searches no more:
    /// at `choose_at` it chooses from what it collected.
    async fn search_and_decide(
        &self,
        running: &JobRow,
        title: &Title,
        held: &[Part],
        parts: Vec<Part>,
        now: i64,
        judging: Judging,
    ) -> Transition {
        let (job, offered, take) = (&running.job, &running.offered, running.take.clone());
        let plugins = &self.inner.plugins;
        let priorities = decide::priorities(plugins.indexers.as_ref());
        let mut steps = Vec::new();
        let mut releases = Vec::new();
        let mut unsearched = Vec::new();
        let job_parts = job.part_ids.clone();
        let collected = match self
            .inner
            .store
            .call(move |c| job::collected(c, &job_parts))
            .await
        {
            Ok(collected) => collected,
            Err(error) => {
                steps.push(NewStepResult::new(
                    Stage::Search,
                    "collected",
                    StepOutcome::Failed,
                    error.to_string(),
                ));
                return ended(Stage::Decide, JobState::Failed, PartState::Missing, steps);
            }
        };
        let first_seen: HashMap<ReleaseId, i64> = collected
            .iter()
            .map(|kept| (kept.release.id.clone(), kept.published_at))
            .collect();
        if judging != Judging::Search {
            steps.push(NewStepResult::new(
                Stage::Search,
                "collected",
                StepOutcome::Ok,
                format!("{} collected", decide::releases_words(collected.len())),
            ));
            releases.extend(collected.into_iter().map(|kept| kept.release));
        } else {
            self.gather(title, held, &parts, offered, take.as_deref(), &mut steps)
                .await
                .into_iter()
                .for_each(|found| match found {
                    Ok(release) => releases.push(release),
                    Err(indexer_id) => unsearched.push(indexer_id),
                });
            for kept in collected {
                if !releases.iter().any(|release| release.id == kept.release.id) {
                    releases.push(kept.release);
                }
            }
        }
        let Some(profile_id) = &title.profile_id else {
            steps.push(NewStepResult::new(
                Stage::Decide,
                "profile",
                StepOutcome::Failed,
                "the Title has no Profile; give it one with title_set",
            ));
            return ended(Stage::Decide, JobState::Failed, PartState::Missing, steps);
        };
        let profile = match plugins.profiles.compiled(profile_id) {
            Ok(compiled) => compiled,
            Err(error) => {
                steps.push(NewStepResult::failed(
                    Stage::Decide,
                    format!("profile {profile_id}"),
                    error,
                ));
                return ended(Stage::Decide, JobState::Failed, PartState::Missing, steps);
            }
        };
        if judging == Judging::NewProfile {
            steps.push(NewStepResult::new(
                Stage::Decide,
                "profile",
                StepOutcome::Ok,
                format!("now {profile_id}"),
            ));
        }
        let choose_after = profile.choose_after_seconds();
        let shadowed = job.shadow;
        let read = self
            .inner
            .store
            .call({
                let parts = parts.clone();
                move |c| decide_inputs(c, &parts, shadowed)
            })
            .await;
        let inputs = match read {
            Ok(read) => read,
            Err(error) => {
                steps.push(NewStepResult::new(
                    Stage::Decide,
                    "media file",
                    StepOutcome::Failed,
                    error.to_string(),
                ));
                return ended(Stage::Decide, JobState::Failed, PartState::Missing, steps);
            }
        };
        if let Some(name) = &take {
            releases.retain(|release| release.name.eq_ignore_ascii_case(name));
            steps.push(NewStepResult::new(
                Stage::Search,
                "by hand",
                StepOutcome::Ok,
                format!("{name}, {} found", decide::releases_words(releases.len())),
            ));
        }
        let found = releases.len();
        let parser = bowerbird_parser::for_kind(title.kind);
        let (decide_title, job_parts) = (title.clone(), job.part_ids.clone());
        let missed_job = job.id.clone();
        let all_parts = parts.clone();
        let by_hand = take.is_some();
        // `except` is CPU-bound up to its wall-time limit.
        let decided = tokio::task::spawn_blocking(move || {
            let wanted = Wanted {
                title: &decide_title,
                job_parts: &job_parts,
                parts: &parts,
                on_disk: &inputs.on_disk,
                sharing: &inputs.sharing,
                refused: &inputs.refused,
                would_take: &inputs.would_take,
                running: &inputs.running,
                by_hand,
            };
            let (judged, best) = decide::decide(
                parser,
                &profile,
                &RuleChain::new(),
                &wanted,
                &priorities,
                releases,
            );
            let steps: Vec<NewStepResult> = judged
                .iter()
                .map(|judged| judged_step(judged, &profile))
                .collect();
            let missed = best
                .is_none()
                .then(|| decide::missed(&judged, &missed_job, &job_parts, &profile, unsearched));
            let chosen = best.and_then(|best| {
                let fit = judged[best].fit?;
                let (decided_by, acceptable) = decide::decided_by(&judged, best, &priorities);
                Some(StepDetail::Chosen {
                    found,
                    distinct: decide::distinct(&judged),
                    acceptable,
                    level: fit.level + 1,
                    level_name: profile.level_name(fit.level),
                    levels: profile.level_count(),
                    on_target: fit.on_target,
                    largest: profile.takes_largest(fit.level),
                    decided_by,
                })
            });
            let best_words = best
                .and_then(|best| judged[best].fit)
                .map(|fit| decide::fit_words(&profile, &fit));
            (judged, best, steps, chosen, missed, best_words)
        })
        .await;
        let (judged, best, judged_steps, chosen_detail, missed, best_words) = match decided {
            Ok(decided) => decided,
            Err(error) => {
                steps.push(NewStepResult::new(
                    Stage::Decide,
                    "rule chain",
                    StepOutcome::Failed,
                    error.to_string(),
                ));
                return ended(Stage::Decide, JobState::Failed, PartState::Missing, steps);
            }
        };
        let (Some(best), Some(chosen_detail)) = (best, chosen_detail) else {
            steps.extend(judged_steps);
            let Some(missed) = missed else {
                return ended(Stage::Decide, JobState::Failed, PartState::Missing, steps);
            };
            let mut choose = NewStepResult::new(
                Stage::Decide,
                "choose",
                StepOutcome::Failed,
                decide::missed_words(&missed),
            );
            choose.detail = Some(Box::new(StepDetail::Missed { missed }));
            steps.push(choose);
            return ended(Stage::Decide, JobState::Failed, PartState::Missing, steps);
        };
        let chosen = &judged[best];
        if judging != Judging::Choose && !by_hand {
            let published = |judged: &Judged| {
                (judged.release.published_at.as_deref())
                    .and_then(date::seconds)
                    .or_else(|| first_seen.get(&judged.release.id).copied())
                    .unwrap_or(now)
            };
            let better: Vec<&Judged> = judged
                .iter()
                .filter(|judged| judged.outcome == StepOutcome::Accepted)
                .collect();
            let first = better.iter().map(|judged| published(judged)).min();
            let choose_at = first.unwrap_or(now).saturating_add(choose_after);
            if choose_at > now {
                let collect = Collect {
                    choose_at,
                    releases: better
                        .iter()
                        .filter_map(|judged| {
                            let fit = judged.fit?;
                            Some(Collected {
                                release: judged.release.clone(),
                                published_at: published(judged),
                                level: fit.level,
                                on_target: fit.on_target,
                                distance: fit.distance,
                                bytes_per_hour: fit.bytes_per_hour,
                                quality: judged.quality,
                            })
                        })
                        .collect(),
                    mode: if judging == Judging::NewProfile {
                        CollectMode::Replace
                    } else {
                        CollectMode::Add
                    },
                };
                let distinct = match &chosen_detail {
                    StepDetail::Chosen { acceptable, .. } => *acceptable,
                    _ => better.len(),
                };
                let level_name = best_words.unwrap_or_default();
                let at = date::timestamp(choose_at);
                let mut step = NewStepResult::new(
                    Stage::Decide,
                    "collect",
                    StepOutcome::Ok,
                    format!(
                        "choosing at {at}: {} seen, best {level_name}",
                        decide::releases_words(distinct)
                    ),
                );
                step.release_name = Some(chosen.release.name.clone());
                step.detail = Some(Box::new(StepDetail::Collecting {
                    choose_at: at,
                    releases: distinct,
                    best: chosen.release.name.clone(),
                    level_name,
                }));
                steps.push(step);
                return Transition {
                    collect: Some(collect),
                    ..ended(
                        Stage::Decide,
                        JobState::Running,
                        PartState::Searching,
                        steps,
                    )
                };
            }
        }
        steps.extend(judged_steps);
        let (level, distinct) = match &chosen_detail {
            StepDetail::Chosen { distinct, .. } => (best_words.unwrap_or_default(), *distinct),
            _ => (String::new(), 0),
        };
        let mut choose = NewStepResult::new(
            Stage::Decide,
            "choose",
            StepOutcome::Ok,
            format!("best of {}: {level}", decide::releases_words(distinct)),
        );
        choose.release_name = Some(chosen.release.name.clone());
        choose.detail = Some(Box::new(chosen_detail));
        if job.shadow {
            choose.reason.push_str("; shadow mode, not grabbed");
            steps.push(choose);
            // Kept so `job_list` shows what a shadow run would have grabbed.
            return Transition {
                release: Some(chosen.release.clone()),
                parts: Some(chosen.held.clone()),
                would_take: Some(WouldTake {
                    job_id: job.id.clone(),
                    part_ids: chosen.held.clone(),
                    release_name: chosen.release.name.clone(),
                    level,
                    quality: chosen.quality,
                    // The store stamps it.
                    decided_at: String::new(),
                }),
                ..ended(Stage::Decide, JobState::Shadowed, PartState::Missing, steps)
            };
        }
        steps.push(choose);
        let event = Event::ReleaseChosen {
            job_id: job.id.clone(),
            title: title.clone(),
            want_id: job.want_id.clone(),
            parts: all_parts
                .into_iter()
                .filter(|part| chosen.held.contains(&part.id))
                .collect(),
            release_id: chosen.release.id.clone(),
            release_name: chosen.release.name.clone(),
        };
        Transition {
            stage: Stage::Fetch,
            state: JobState::Running,
            part_state: PartState::Searching,
            release: Some(chosen.release.clone()),
            client_download_id: None,
            steps,
            events: vec![event],
            parts: Some(chosen.held.clone()),
            media_files: Vec::new(),
            retire: false,
            refused: None,
            needs_help: Vec::new(),
            would_take: None,
            collect: None,
        }
    }

    /// The Releases a Feed offered, or each Indexer's search: `Err` names an Indexer that
    /// could not be searched. Records a Search step for each.
    async fn gather(
        &self,
        title: &Title,
        held: &[Part],
        parts: &[Part],
        offered: &[Release],
        take: Option<&str>,
        steps: &mut Vec<NewStepResult>,
    ) -> Vec<Result<Release, IndexerId>> {
        let plugins = &self.inner.plugins;
        let mut query = search_query(title, held, parts);
        if take.is_some() {
            // A named Release may be a season pack, which an episode's search can miss.
            query.number = None;
            query.absolute = None;
        }
        let mut found = Vec::new();
        let indexers = if offered.is_empty() {
            plugins.indexers.indexers()
        } else {
            let mut from: Vec<String> = offered
                .iter()
                .map(|release| release.indexer_id.to_string())
                .collect();
            from.dedup();
            let mut step = NewStepResult::new(
                Stage::Search,
                format!("feed {}", from.join(", ")),
                StepOutcome::Ok,
                format!("{} Releases from the Feed", offered.len()),
            );
            step.detail = Some(Box::new(StepDetail::Searched {
                indexer_ids: from.iter().map(|id| IndexerId::new(id.as_str())).collect(),
                releases: offered.len(),
                feed: true,
            }));
            steps.push(step);
            found.extend(offered.iter().cloned().map(Ok));
            BTreeMap::new()
        };
        for (id, indexer) in &indexers {
            let step = format!("indexer {id}");
            match indexer.search(&query).await {
                Ok(releases) => {
                    let reason = format!("{} Releases", releases.len());
                    let mut step = NewStepResult::new(Stage::Search, step, StepOutcome::Ok, reason);
                    step.detail = Some(Box::new(StepDetail::Searched {
                        indexer_ids: vec![id.clone()],
                        releases: releases.len(),
                        feed: false,
                    }));
                    steps.push(step);
                    found.extend(releases.into_iter().map(Ok));
                    self.indexer_worked(id, Worked::Read).await;
                }
                Err(error) => {
                    found.push(Err(id.clone()));
                    if let Some(cause) = failing_cause(&error) {
                        self.indexer_failed(id, cause, error.message.clone()).await;
                    }
                    let mut step = NewStepResult::failed(Stage::Search, step, error);
                    step.detail = Some(Box::new(StepDetail::Searched {
                        indexer_ids: vec![id.clone()],
                        releases: 0,
                        feed: false,
                    }));
                    steps.push(step);
                }
            }
        }
        if indexers.is_empty() && offered.is_empty() {
            steps.push(NewStepResult::new(
                Stage::Search,
                "indexers",
                StepOutcome::Failed,
                "no Indexers configured",
            ));
        }
        found
    }

    /// Whether the Indexer turned down a link within the last ten minutes: its Jobs wait
    /// rather than ask again every poll (#159 7.4). Store errors are logged.
    async fn turning_down_links(&self, indexer_id: &IndexerId) -> bool {
        const RETRY_SECONDS: i64 = 600;
        let id = indexer_id.clone();
        match self.inner.store.call(move |c| feed::get(c, &id)).await {
            Ok(stored) => {
                stored.turning_down_links()
                    && stored.failed_at.is_some_and(|at| {
                        at.saturating_add(RETRY_SECONDS) > bowerbird_core::date::now_seconds()
                    })
            }
            Err(error) => {
                tracing::error!(%indexer_id, %error, "reading the Indexer's link failure");
                false
            }
        }
    }

    /// Marks the Indexer failing for `cause`: its `indexer_failing` Warning raised or
    /// reworded, and the first time for this cause, an `indexer_failing` Event.
    pub(crate) async fn indexer_failed(
        &self,
        indexer_id: &IndexerId,
        cause: FailingCause,
        reason: String,
    ) {
        let id = indexer_id.clone();
        let now = bowerbird_core::date::now_seconds();
        let logged = self
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                let mut logged = Vec::new();
                if feed::failed(&transaction, &id, cause, &reason, now)? {
                    let event = Event::IndexerFailing {
                        indexer_id: id.clone(),
                        reason,
                    };
                    logged.push(event_log::append(&transaction, &event)?);
                }
                logged.extend(warning::indexer_failing(
                    &transaction,
                    &id,
                    cause.words(),
                    now,
                )?);
                transaction.commit()?;
                Ok(logged)
            })
            .await;
        match logged {
            Ok(logged) => {
                for logged in logged {
                    self.inner.bus.publish(logged);
                }
            }
            Err(error) => tracing::error!(%indexer_id, %error, "marking the Indexer failing"),
        }
    }

    /// Clears the Indexer's failing, and closes its Warning, if what `worked` disproves
    /// the cause.
    pub(crate) async fn indexer_worked(&self, indexer_id: &IndexerId, worked: Worked) {
        let id = indexer_id.clone();
        let cleared = self
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                if !feed::worked(&transaction, &id, worked)? {
                    return Ok(None);
                }
                let closed = warning::indexer_working(&transaction, &id)?;
                transaction.commit()?;
                Ok(Some(closed))
            })
            .await;
        match cleared {
            Ok(Some(closed)) => {
                for logged in closed {
                    self.inner.bus.publish(logged);
                }
                self.inner.bus.nudge(Nudge::Feed {
                    indexer_id: indexer_id.clone(),
                });
            }
            Ok(None) => {}
            Err(error) => {
                tracing::error!(%indexer_id, %error, "clearing the Indexer's failing");
            }
        }
    }

    /// A crash between `add` and the write below adds the Release again on restart; a
    /// torrent client sees the same info hash and keeps one.
    async fn fetch(
        &self,
        job: &Job,
        title: &Title,
        held: &[Part],
        release: &Release,
    ) -> Option<Transition> {
        let Some(client) = &self.inner.plugins.download_client else {
            return Some(stopped(Stop {
                part_state: PartState::NeedsHelp,
                step: NewStepResult::new(
                    Stage::Fetch,
                    "download client",
                    StepOutcome::Failed,
                    "no download client configured",
                ),
            }));
        };
        let indexer_id = &release.indexer_id;
        if self.turning_down_links(indexer_id).await {
            return None;
        }
        // Its Secret markers are filled from the Indexer's Config, so without the Indexer
        // the link cannot be fetched.
        let indexer = self.inner.plugins.indexers.indexers().remove(indexer_id);
        let fetched = match indexer {
            Some(indexer) => indexer.fetch_link(release).await,
            None => Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("its Indexer {indexer_id} is no longer in Config"),
            )),
        };
        let added = match fetched {
            Ok(fetched) => client.add(release, fetched).await,
            Err(error) => Err(error),
        };
        match added {
            Ok(id) => {
                self.indexer_worked(indexer_id, Worked::Link).await;
                let mut step = NewStepResult::new(
                    Stage::Fetch,
                    "download client",
                    StepOutcome::Ok,
                    "sent to the download client",
                );
                step.release_name = Some(release.name.clone());
                let event = Event::ReleaseGrabbed {
                    job_id: job.id.clone(),
                    title: title.clone(),
                    want_id: job.want_id.clone(),
                    parts: held
                        .iter()
                        .map(|part| Part {
                            state: PartState::Downloading,
                            ..part.clone()
                        })
                        .collect(),
                    release_id: release.id.clone(),
                    release_name: release.name.clone(),
                    client_download_id: id.clone(),
                };
                Some(Transition {
                    stage: Stage::Fetch,
                    state: JobState::Running,
                    part_state: PartState::Downloading,
                    release: None,
                    client_download_id: Some(id),
                    steps: vec![step],
                    events: vec![event],
                    parts: None,
                    media_files: Vec::new(),
                    retire: false,
                    refused: None,
                    needs_help: Vec::new(),
                    would_take: None,
                    collect: None,
                })
            }
            Err(error) if error.kind == ErrorKind::Unavailable => {
                tracing::warn!(%error, "download client unavailable; retrying");
                None
            }
            // A wrong or expired key would refuse every Release from the Indexer in turn.
            Err(error) if error.kind == ErrorKind::Forbidden => {
                tracing::warn!(%indexer_id, %error, "the Indexer turned down a link; waiting");
                self.indexer_failed(indexer_id, FailingCause::LinkRefused, error.message)
                    .await;
                None
            }
            // A plain failure would grab the same Release again at the next search.
            Err(error) => {
                self.refuse_all(
                    job,
                    title,
                    held,
                    Stage::Fetch,
                    (RefusalCause::NotAdded, error.message),
                )
                .await
            }
        }
    }

    /// Keeps the Download's progress on its Parts while it runs: a store write per poll.
    /// A Download that failed, stalled, vanished or came out far smaller than its Release
    /// said gets the Release refused.
    async fn watch(
        &self,
        job: &Job,
        title: &Title,
        held: &[Part],
        release: Option<&Release>,
        id: &ClientDownloadId,
    ) -> Option<Transition> {
        let status = match self.status(Stage::Fetch, id).await {
            Ok(status) => status?,
            Err(Lost::Stop(stop)) => {
                self.inner.watches.lock().await.remove(&job.id);
                return Some(stopped(stop));
            }
            Err(Lost::Gone(reason)) => {
                return self
                    .refuse_all(
                        job,
                        title,
                        held,
                        Stage::Fetch,
                        (RefusalCause::Vanished, reason),
                    )
                    .await;
            }
        };
        if matches!(
            status.state,
            DownloadState::Queued | DownloadState::Downloading | DownloadState::Paused
        ) {
            let progress = DownloadProgress::new(
                id.clone(),
                job.part_ids.clone(),
                &status,
                date::timestamp(date::now_seconds()),
            );
            let download = progress.clone();
            let written = self
                .inner
                .store
                .call(move |c| want::set_download(c, &progress))
                .await;
            match written {
                Ok(()) => self.inner.bus.nudge(Nudge::Download { download }),
                Err(error) => {
                    tracing::warn!(job_id = %job.id, %error, "keeping Download progress");
                }
            }
        }
        let reason = match status.state {
            DownloadState::Completed => match short_of(release, &status.files) {
                Some(reason) => (RefusalCause::Short, reason),
                None => {
                    self.inner.watches.lock().await.remove(&job.id);
                    return Some(Transition {
                        steps: vec![NewStepResult::new(
                            Stage::Fetch,
                            "download client",
                            StepOutcome::Ok,
                            match status.files.len() {
                                1 => "completed, 1 file".to_owned(),
                                n => format!("completed, {n} files"),
                            },
                        )],
                        ..ended(
                            Stage::Process,
                            JobState::Running,
                            PartState::Processing,
                            Vec::new(),
                        )
                    });
                }
            },
            DownloadState::Failed => (
                RefusalCause::Failed,
                status
                    .message
                    .unwrap_or_else(|| "failed in the download client".into()),
            ),
            DownloadState::Queued | DownloadState::Downloading | DownloadState::Paused => {
                let now = Instant::now();
                let mut watches = self.inner.watches.lock().await;
                let watch = stall::observe(
                    watches.get(&job.id).copied(),
                    status.state,
                    stall::done(&status),
                    now,
                );
                watches.insert(job.id.clone(), watch);
                let reason = stall::stalled(&watch, self.inner.downloads.give_up_after(), now)?;
                (RefusalCause::Stalled, reason)
            }
        };
        self.refuse_all(job, title, held, Stage::Fetch, reason)
            .await
    }

    /// Refuses the Release for every Part the Job holds that is still wanted.
    async fn refuse_all(
        &self,
        job: &Job,
        title: &Title,
        held: &[Part],
        stage: Stage,
        (cause, reason): (RefusalCause, String),
    ) -> Option<Transition> {
        let parts = held
            .iter()
            .filter(|part| part.state != PartState::Skipped)
            .map(|part| part.id.clone())
            .collect();
        let refusing = Refusing {
            stage,
            parts,
            reason,
            cause,
            steps: Vec::new(),
            placed: None,
        };
        self.refuse(job, title, held, refusing).await
    }

    /// Records the Refusal, removes the Download when nothing was placed from it, and
    /// sends the Job back to Search at once for the Parts still worth a try. A Part
    /// refused `max_failures` times in a row goes `needs_help` instead. With `placed`
    /// the Job ends: what it placed stays, and the comb searches the rest.
    async fn refuse(
        &self,
        job: &Job,
        title: &Title,
        held: &[Part],
        refusing: Refusing,
    ) -> Option<Transition> {
        let Refusing {
            stage,
            parts,
            reason,
            cause,
            mut steps,
            placed,
        } = refusing;
        self.inner.watches.lock().await.remove(&job.id);
        let release_name = job.release_name.clone().unwrap_or_default();
        let release_id = job.release_id.clone();
        if release_id.is_none() {
            // Refusing comes after Fetch, so the Job should have its Release.
            tracing::warn!(job_id = %job.id, "refusing a Job with no Release: no Event or Refusal is recorded");
        }
        if placed.is_none()
            && let Some(id) = &job.client_download_id
        {
            let removed = match self.remove_download(&job.id, id).await {
                Ok(removed) => removed,
                Err(error) => Some((
                    StepOutcome::Failed,
                    format!("left in the client: {}", error.message),
                )),
            };
            if let Some((outcome, step_reason)) = removed {
                steps.push(NewStepResult::new(
                    stage,
                    "download client",
                    outcome,
                    step_reason,
                ));
            }
        }
        let mut step =
            NewStepResult::new(stage, job::REFUSE_STEP, StepOutcome::Failed, reason.clone());
        step.release_name = Some(release_name.clone());
        steps.push(step);
        let (job_id, max_failures) = (job.id.clone(), self.inner.settings.max_failures);
        let this = Refused {
            job_id: job_id.clone(),
            release_name: release_name.clone(),
            reason: reason.clone(),
        };
        // A failed upgrade leaves the file in place: the Part keeps it, needing no help.
        let counted: Vec<PartId> = held
            .iter()
            .filter(|part| parts.contains(&part.id) && part.state != PartState::Available)
            .map(|part| part.id.clone())
            .collect();
        let help = self
            .inner
            .store
            .call(move |c| {
                let mut help = Vec::new();
                for part_id in counted {
                    let mut refused = refusal::refused(c, std::slice::from_ref(&part_id))?
                        .remove(&part_id)
                        .unwrap_or_default();
                    refused.insert(0, this.clone());
                    let last_success = refusal::last_success(c, &part_id)?;
                    let untried = refusal::untried(c, &this.job_id, &refused)?.len();
                    if let Some(message) =
                        refusal::needs_help(&refused, last_success.as_ref(), max_failures, untried)
                    {
                        help.push((part_id, message));
                    }
                }
                Ok(help)
            })
            .await;
        let help = help.unwrap_or_else(|error| {
            tracing::error!(%job_id, %error, "counting Refusals; no Part goes needs_help");
            Vec::new()
        });
        let mut events: Vec<Event> = release_id
            .iter()
            .map(|release_id| Event::ReleaseRefused {
                job_id: job_id.clone(),
                title: title.clone(),
                want_id: job.want_id.clone(),
                parts: held
                    .iter()
                    .filter(|part| parts.contains(&part.id))
                    .cloned()
                    .collect(),
                release_id: release_id.clone(),
                release_name: release_name.clone(),
                reason: reason.clone(),
                cause,
            })
            .collect();
        for (part_id, help) in &help {
            let Some(part) = held.iter().find(|part| part.id == *part_id) else {
                continue;
            };
            let mut step = NewStepResult::new(
                stage,
                job::NEEDS_HELP_STEP,
                StepOutcome::Failed,
                match part.season {
                    Some(_) => format!("{}: {}", decide::label(part), help.reason),
                    None => help.reason.clone(),
                },
            );
            step.detail = Some(Box::new(StepDetail::NeedsHelp {
                release_names: help.release_names.clone(),
            }));
            steps.push(step);
            events.push(Event::PartNeedsHelp {
                job_id: job_id.clone(),
                title: title.clone(),
                want_id: job.want_id.clone(),
                part: Part {
                    state: PartState::NeedsHelp,
                    ..part.clone()
                },
                reason: help.reason.clone(),
                release_names: help.release_names.clone(),
            });
        }
        let needs_help: Vec<PartId> = help.into_iter().map(|(part_id, _)| part_id).collect();
        let refused = release_id.map(|release_id| NewRefusal {
            parts: parts.clone(),
            release_id,
            release_name,
            client_download_id: job.client_download_id.clone(),
            reason,
        });
        if let Some(mut placed) = placed {
            placed.steps.extend(steps);
            placed.events.extend(events);
            return Some(Transition {
                refused,
                needs_help,
                ..placed
            });
        }
        let next: Vec<PartId> = parts
            .into_iter()
            .filter(|part_id| !needs_help.contains(part_id))
            .collect();
        if next.is_empty() {
            return Some(Transition {
                events,
                refused,
                needs_help,
                ..ended(stage, JobState::Failed, PartState::NeedsHelp, steps)
            });
        }
        Some(Transition {
            events,
            parts: Some(next),
            refused,
            needs_help,
            ..ended(
                Stage::Search,
                JobState::Running,
                PartState::Searching,
                steps,
            )
        })
    }

    /// Ends the Job `cancelled` and deletes its Download, unless another running Job holds
    /// it. Safe: placing ends a Job, so a running one has placed nothing,
    /// and Fetch refuses a Download outside Bowerbird's category. `None` while the client
    /// is unreachable.
    async fn cancel(&self, job: &Job, reason: &str) -> Option<Transition> {
        let mut steps = Vec::new();
        if let Some(id) = &job.client_download_id {
            let removed = match self.remove_download(&job.id, id).await {
                Ok(removed) => removed,
                Err(error) => {
                    tracing::warn!(%error, "download client unavailable; retrying");
                    return None;
                }
            };
            if let Some((outcome, step_reason)) = removed {
                steps.push(NewStepResult::new(
                    job.stage,
                    "download client",
                    outcome,
                    step_reason,
                ));
            }
        }
        steps.push(NewStepResult::new(
            job.stage,
            "cancel",
            StepOutcome::Failed,
            reason,
        ));
        Some(ended(
            job.stage,
            JobState::Cancelled,
            PartState::Missing,
            steps,
        ))
    }

    /// Deletes the Job's Download with its files unless another running Job holds it:
    /// the step result to record, if any. `Err` while the client is unreachable.
    async fn remove_download(
        &self,
        job_id: &JobId,
        id: &ClientDownloadId,
    ) -> Result<Option<(StepOutcome, String)>, OperationError> {
        let (job_id, shared_id) = (job_id.clone(), id.clone());
        let shared = self
            .inner
            .store
            .call(move |c| job::download_shared(c, &job_id, &shared_id))
            .await;
        Ok(match (shared, &self.inner.plugins.download_client) {
            (Ok(true), _) => Some((StepOutcome::Ok, "kept: another Job holds it".into())),
            (Ok(false), Some(client)) => {
                let kept = self.keep_files(id).await?;
                let files = match kept {
                    Some(_) => RemoveFiles::Keep,
                    None => RemoveFiles::Delete,
                };
                match client.remove(id, files).await {
                    Ok(()) => Some(match kept {
                        Some(reason) => (
                            StepOutcome::Ok,
                            format!("removed from the download client, its files kept: {reason}"),
                        ),
                        None => (StepOutcome::Ok, "removed from the download client".into()),
                    }),
                    Err(error) if error.kind == ErrorKind::NotFound => None,
                    Err(error) if error.kind == ErrorKind::Unavailable => return Err(error),
                    Err(error) => Some((StepOutcome::Failed, error.message)),
                }
            }
            (Ok(false), None) => None,
            (Err(error), _) => Some((StepOutcome::Failed, error.to_string())),
        })
    }

    /// Why the client must keep the Download's files when it removes it, if it must: one
    /// is in the Library, or the client cannot say where they are.
    async fn keep_files(&self, id: &ClientDownloadId) -> Result<Option<String>, OperationError> {
        let Some(client) = &self.inner.plugins.download_client else {
            return Ok(None);
        };
        let files = match client.status(id).await {
            Ok(status) => status.files,
            Err(error) if error.kind == ErrorKind::Unavailable => return Err(error),
            Err(error) if error.kind == ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Ok(Some(format!(
                    "where they are is unknown: {}",
                    error.message
                )));
            }
        };
        Ok(self.inside_library(files).await)
    }

    async fn inside_library(&self, files: Vec<DownloadFile>) -> Option<String> {
        let library = self.inner.placement.library()?;
        tokio::task::spawn_blocking(move || {
            guard::inside_library(&library, files.iter().map(|file| file.path.as_path()))
        })
        .await
        .unwrap_or_else(|error| Some(error.to_string()))
    }

    /// `Ok(None)` while the client is unreachable: try again next tick.
    async fn status(
        &self,
        stage: Stage,
        id: &ClientDownloadId,
    ) -> Result<Option<DownloadStatus>, Lost> {
        let Some(client) = &self.inner.plugins.download_client else {
            return Err(Lost::Stop(Stop {
                part_state: PartState::NeedsHelp,
                step: NewStepResult::new(
                    stage,
                    "download client",
                    StepOutcome::Failed,
                    "no download client configured",
                ),
            }));
        };
        match client.status(id).await {
            Ok(status) => Ok(Some(status)),
            Err(error) if error.kind == ErrorKind::Unavailable => {
                tracing::warn!(%error, "download client unavailable; retrying");
                Ok(None)
            }
            Err(error) if error.kind == ErrorKind::NotFound => Err(Lost::Gone(format!(
                "the Download is gone from the client: {}",
                error.message
            ))),
            Err(error) => Err(Lost::Stop(Stop {
                part_state: PartState::Missing,
                step: NewStepResult::failed(stage, "download client", error),
            })),
        }
    }

    /// Process, Place and Announce, run again from the top after a restart: the
    /// Workspace is rebuilt from the Download, which the client still holds.
    async fn process_and_place(
        &self,
        job: &Job,
        title: &Title,
        held: Vec<Part>,
        release_name: Option<&str>,
        id: &ClientDownloadId,
    ) -> Option<Transition> {
        let status = match self.status(Stage::Process, id).await {
            Ok(status) => status?,
            Err(Lost::Stop(stop)) => return Some(stopped(stop)),
            Err(Lost::Gone(reason)) => {
                return self
                    .refuse_all(
                        job,
                        title,
                        &held,
                        Stage::Process,
                        (RefusalCause::Vanished, reason),
                    )
                    .await;
            }
        };
        // A scan would adopt files saved inside a Root, and removing the Download would
        // then delete Library files.
        if let Some(reason) = self.inside_library(status.files.clone()).await {
            return Some(ended(
                Stage::Process,
                JobState::Failed,
                PartState::NeedsHelp,
                vec![NewStepResult::new(
                    Stage::Process,
                    "download client",
                    StepOutcome::Failed,
                    format!("{reason}; set its save path outside every Root"),
                )],
            ));
        }
        let workspace_dir = self.inner.settings.workspace_dir.join(job.id.to_string());
        // Never remove anything in shadow mode. Otherwise the old file goes only because
        // Decide judged this one an upgrade over it.
        let profile = title
            .profile_id
            .as_ref()
            .and_then(|id| self.inner.plugins.profiles.compiled(id).ok());
        let retire = !job.shadow && profile.is_some();
        let placing = self
            .place(
                &job.id,
                title,
                profile.as_ref(),
                held.clone(),
                release_name,
                status.files,
            )
            .await;
        remove_workspace(self.inner.settings.workspace_dir.clone(), workspace_dir).await;
        let with_placed = |mut transition: Transition| {
            let placed: Vec<Part> = held
                .iter()
                .filter(|part| {
                    transition
                        .media_files
                        .iter()
                        .any(|file| file.part_id == part.id)
                })
                .map(|part| Part {
                    state: PartState::Available,
                    ..part.clone()
                })
                .collect();
            if !placed.is_empty() {
                let files = self.absolute(
                    transition
                        .media_files
                        .iter()
                        .map(|file| (&file.root_id, file.path.as_str())),
                );
                transition.events.insert(
                    0,
                    Event::ReleasePlaced {
                        job_id: job.id.clone(),
                        title: title.clone(),
                        want_id: job.want_id.clone(),
                        parts: placed,
                        release_id: job.release_id.clone(),
                        release_name: release_name.map(str::to_owned),
                        files,
                    },
                );
            }
            Transition {
                retire,
                ..transition
            }
        };
        match placing {
            Placing::Done(transition) => Some(with_placed(transition)),
            Placing::NeedsHelp(steps) => Some(ended(
                Stage::Place,
                JobState::Failed,
                PartState::NeedsHelp,
                steps,
            )),
            Placing::Refuse(refusing) => {
                let refusing = Refusing {
                    placed: refusing.placed.map(with_placed),
                    ..refusing
                };
                self.refuse(job, title, &held, refusing).await
            }
        }
    }

    /// Places each matched video once and records it for every Part it holds. Ends well
    /// only when every held Part still wanted has a file. Parts the Matcher found no video
    /// for refuse the Release; any other failure needs help.
    async fn place(
        &self,
        job_id: &JobId,
        title: &Title,
        profile: Option<&CompiledProfile>,
        held: Vec<Part>,
        release_name: Option<&str>,
        files: Vec<DownloadFile>,
    ) -> Placing {
        let workspace_dir = &self.inner.settings.workspace_dir.join(job_id.to_string());
        let plugins = &self.inner.plugins;
        let mut steps = Vec::new();
        let processors: Vec<_> = plugins
            .processors
            .iter()
            .filter(|processor| processor.plugin.applies(&files))
            .collect();
        let files = if processors.is_empty() {
            files
        } else {
            let (download, copied): (Vec<DownloadFile>, Vec<DownloadFile>) =
                files.into_iter().partition(|file| {
                    processors
                        .iter()
                        .any(|processor| processor.plugin.reads_in_place(file))
                });
            let mut workspace = match self.workspace(job_id, workspace_dir, copied).await {
                Ok(files) => Workspace {
                    dir: workspace_dir.to_path_buf(),
                    files,
                    download,
                },
                Err(error) => {
                    steps.push(NewStepResult::failed(Stage::Process, "workspace", error));
                    return Placing::NeedsHelp(steps);
                }
            };
            for processor in processors {
                let step = format!("processor {}", processor.name);
                match processor.plugin.process(&mut workspace).await {
                    Ok(Processed::Done) => steps.push(NewStepResult::new(
                        Stage::Process,
                        step,
                        StepOutcome::Ok,
                        "done",
                    )),
                    Ok(Processed::Refused { reason }) => {
                        steps.push(NewStepResult::new(
                            Stage::Process,
                            step,
                            StepOutcome::Rejected,
                            reason.clone(),
                        ));
                        return refused(
                            Stage::Process,
                            &held,
                            (RefusalCause::Processor, reason),
                            steps,
                        );
                    }
                    Err(error) => {
                        steps.push(NewStepResult::failed(Stage::Process, step, error));
                        return Placing::NeedsHelp(steps);
                    }
                }
            }
            workspace.files
        };
        let Some((library, choice)) = self.choose_root(title).await else {
            steps.push(NewStepResult::new(
                Stage::Place,
                "library",
                StepOutcome::Failed,
                "no Library in config",
            ));
            return Placing::NeedsHelp(steps);
        };
        steps.push(NewStepResult::new(
            Stage::Place,
            "placement script",
            StepOutcome::Ok,
            format!(
                "{} · {} · {}",
                choice.root_id,
                choice.path.display(),
                choice.reason
            ),
        ));
        let Some(root) = library.root(&choice.root_id).cloned() else {
            steps.push(NewStepResult::new(
                Stage::Place,
                "library",
                StepOutcome::Failed,
                format!("no Root {} in config", choice.root_id),
            ));
            return Placing::NeedsHelp(steps);
        };
        let root_id = choice.root_id;
        // A failed check refuses: placing into an overlap is what it guards against.
        let overlap = {
            let (own, library) = (self.inner.placement.own_folders().clone(), library.clone());
            match tokio::task::spawn_blocking(move || own.overlaps(&library)).await {
                Ok(mut overlaps) => overlaps.remove(&root_id),
                Err(error) => Some(format!(
                    "checking Root {root_id} for overlap failed: {error}"
                )),
            }
        };
        if let Some(why) = overlap {
            steps.push(NewStepResult::new(
                Stage::Place,
                job::GUARD_STEP,
                StepOutcome::Failed,
                format!("{why}; nothing is placed there until they are apart"),
            ));
            return Placing::NeedsHelp(steps);
        }
        let probe = {
            let id = root_id.clone();
            self.inner
                .store
                .call(move |c| root_storage::get(c, &id))
                .await
                .unwrap_or_else(|error| {
                    tracing::warn!(%error, root = %root_id, "reading a Root's probe");
                    None
                })
        };
        let methods = root
            .storage
            .methods_with(probe.as_ref().and_then(|p| p.methods_at(&root.path)))
            .to_vec();
        // A Part skipped since the grab is not placed.
        let wanted: Vec<Part> = held
            .into_iter()
            .filter(|part| part.state != PartState::Skipped)
            .collect();
        let matches = plugins.matcher.match_files(title, &wanted, &files);
        // One video per path, with every Part it holds, in the Parts' order.
        let mut videos: Vec<(PathBuf, Vec<&Part>)> = Vec::new();
        for part in &wanted {
            let Some(found) = matches.iter().find(|m| m.part_id == part.id) else {
                continue;
            };
            match videos.iter_mut().find(|(path, _)| *path == found.path) {
                Some((_, parts)) => parts.push(part),
                None => videos.push((found.path.clone(), vec![part])),
            }
        }
        // The Release names quality and edition better than a file inside it; Verify
        // corrects the resolution from the container. Every video is verified before any
        // is placed, so a refused Release leaves nothing in the Library.
        let parser = bowerbird_parser::for_kind(title.kind);
        let running_id = title.id.clone();
        let running = self
            .inner
            .store
            .call(move |c| want::running_minutes(c, &running_id))
            .await
            .unwrap_or_default();
        let mut verified = Vec::with_capacity(videos.len());
        for (path, parts) in videos {
            let labels: Vec<String> = parts.iter().map(|part| decide::label(part)).collect();
            let mut matched = NewStepResult::new(
                Stage::Place,
                "matcher",
                StepOutcome::Ok,
                path.display().to_string(),
            );
            if wanted.len() > 1 {
                matched.reason = format!("{}: {}", labels.join(", "), matched.reason);
            }
            steps.push(matched);
            let mut parsed = match release_name {
                Some(name) => parser.parse(name),
                None => parser.parse(&path.file_name().unwrap_or_default().to_string_lossy()),
            };
            // Per Part, as Decide judged it.
            let parts_in_file = parts.len().max(1) as u64;
            let bytes = files
                .iter()
                .find(|file| file.path == path)
                .map(|file| file.bytes);
            let claimed = parsed
                .quality
                .with_size(bytes.map(|bytes| bytes / parts_in_file));
            let part_ids: Vec<PartId> = parts.iter().map(|part| part.id.clone()).collect();
            let measured = Measured {
                bytes,
                running: decide::running_of(title.kind, &running, &part_ids),
            };
            let mut unchecked_why = None;
            let checked = match plugins.container_reader.read(&path).await {
                Ok(Some(container)) => {
                    verify::verify(title.kind, &container, claimed, measured, profile)
                        .map(|v| {
                            parsed.quality = v.quality;
                            v.reason
                        })
                        .map_err(|reason| (RefusalCause::Verify, reason))
                }
                Ok(None) => {
                    let why = unchecked(&path).unwrap_or(Unchecked::Container);
                    unchecked_why = Some(why);
                    if self.inner.settings.place_unchecked {
                        verify::size_only(why, claimed, measured, profile)
                            .map_err(|reason| (RefusalCause::Verify, reason))
                    } else {
                        let reason = format!(
                            "{}, so it cannot be checked; the setting engine.place_unchecked lets such files in",
                            verify::unchecked_reason(why)
                        );
                        Err((RefusalCause::Unchecked, reason))
                    }
                }
                Err(error) => Err((
                    RefusalCause::Verify,
                    format!("unreadable: {}", error.message),
                )),
            };
            let file_name = path.file_name().unwrap_or_default().to_string_lossy();
            match checked {
                Ok(reason) => {
                    steps.push(NewStepResult::new(
                        Stage::Place,
                        "verify",
                        StepOutcome::Ok,
                        format!("{file_name}: {reason}"),
                    ));
                }
                Err((cause, reason)) => {
                    let reason = format!("{file_name}: {reason}");
                    steps.push(NewStepResult::new(
                        Stage::Place,
                        "verify",
                        StepOutcome::Rejected,
                        reason.clone(),
                    ));
                    return refused(Stage::Place, &wanted, (cause, reason), steps);
                }
            }
            verified.push((path, parts, parsed, unchecked_why));
        }
        let mut media_files = Vec::new();
        let mut events = Vec::new();
        for (path, parts, parsed, unchecked_why) in verified {
            let existing = {
                let (part, id) = (parts[0].clone(), root_id.clone());
                self.inner
                    .store
                    .call(move |c| media_file::existing_folder(c, &part, &id))
                    .await
                    .unwrap_or_else(|error| {
                        tracing::warn!(%error, "reading where a Title's files are");
                        None
                    })
            };
            let placed_path = match path.extension().and_then(|e| e.to_str()) {
                // A multi-episode file is named for its first episode.
                Some(extension) => naming::placed_path(
                    &library.naming,
                    title,
                    parts[0],
                    &parsed,
                    extension,
                    existing.as_ref(),
                )
                .map_err(|error| error.to_string()),
                None => Err(format!("{} has no extension", path.display())),
            };
            let placed_path = match placed_path {
                Ok(placed_path) => placed_path,
                Err(reason) => {
                    steps.push(NewStepResult::new(
                        Stage::Place,
                        "naming",
                        StepOutcome::Failed,
                        reason,
                    ));
                    continue;
                }
            };
            let retiring = match self
                .overwrite(&library, &root_id, &placed_path, title, &parts, &path)
                .await
            {
                Overwrite::Free => None,
                Overwrite::Retire(cleared) => Some(cleared),
                Overwrite::AlreadyPlaced { bytes } => {
                    steps.push(NewStepResult::new(
                        Stage::Place,
                        "placer",
                        StepOutcome::Ok,
                        format!("{placed_path} in {root_id}, placed before a restart"),
                    ));
                    media_files.extend(parts.iter().map(|part| NewMediaFile {
                        part_id: part.id.clone(),
                        root_id: root_id.clone(),
                        path: placed_path.clone(),
                        bytes,
                        quality: parsed.quality,
                        revision: parsed.revision,
                        unchecked: unchecked_why,
                    }));
                    events.extend(parts.iter().map(|part| Event::PartAvailable {
                        title: title.clone(),
                        part: Part {
                            state: PartState::Available,
                            ..(*part).clone()
                        },
                    }));
                    continue;
                }
                Overwrite::Refused(reason) => {
                    steps.push(NewStepResult::new(
                        Stage::Place,
                        job::GUARD_STEP,
                        StepOutcome::Failed,
                        reason,
                    ));
                    continue;
                }
            };
            let destination = DestinationPath::new(root.path.join(placed_path.as_str()));
            let placed = match self
                .place_at(
                    job_id,
                    &path,
                    destination,
                    &root_id,
                    &placed_path,
                    &parts,
                    retiring,
                    &methods,
                )
                .await
            {
                Ok(placed) => placed,
                Err(step) => {
                    steps.push(step);
                    continue;
                }
            };
            steps.push(NewStepResult::new(
                Stage::Place,
                "placer",
                StepOutcome::Ok,
                format!("{placed_path} in {root_id}, by {}", placed.method),
            ));
            for part in parts {
                media_files.push(NewMediaFile {
                    part_id: part.id.clone(),
                    root_id: root_id.clone(),
                    path: placed_path.clone(),
                    bytes: placed.bytes,
                    quality: parsed.quality,
                    revision: parsed.revision,
                    unchecked: unchecked_why,
                });
                events.push(Event::PartAvailable {
                    title: title.clone(),
                    part: Part {
                        state: PartState::Available,
                        ..part.clone()
                    },
                });
            }
        }
        let without: Vec<&Part> = wanted
            .iter()
            .filter(|part| !media_files.iter().any(|file| file.part_id == part.id))
            .collect();
        if !without.is_empty() {
            let labels: Vec<String> = without.iter().map(|part| decide::label(part)).collect();
            let mut reason = match wanted.as_slice() {
                [_] => format!("no file of {} matched the Part", files.len()),
                _ => format!("no file placed for {}", labels.join(", ")),
            };
            // Naming or the Placer failing is not the Release's fault.
            let unmatched = without
                .iter()
                .all(|part| !matches.iter().any(|m| m.part_id == part.id));
            if unmatched
                && files
                    .iter()
                    .any(|file| bowerbird_library::is_sample(&file.path))
            {
                reason.push_str(": only a sample");
            }
            steps.push(NewStepResult::new(
                Stage::Place,
                "matcher",
                StepOutcome::Failed,
                reason.clone(),
            ));
            let parts: Vec<PartId> = without.iter().map(|part| part.id.clone()).collect();
            if media_files.is_empty() {
                return if unmatched {
                    Placing::Refuse(Refusing {
                        stage: Stage::Place,
                        parts,
                        reason,
                        cause: RefusalCause::NoVideo,
                        steps,
                        placed: None,
                    })
                } else {
                    Placing::NeedsHelp(steps)
                };
            }
            // The placed Parts are recorded and go `available`.
            let part_state = if unmatched {
                PartState::Missing
            } else {
                PartState::NeedsHelp
            };
            let placed = Transition {
                media_files,
                events,
                ..ended(Stage::Place, JobState::Failed, part_state, steps)
            };
            if !unmatched {
                return Placing::Done(placed);
            }
            return Placing::Refuse(Refusing {
                stage: Stage::Place,
                parts,
                reason,
                cause: RefusalCause::NoVideo,
                steps: Vec::new(),
                placed: Some(placed),
            });
        }
        steps.push(NewStepResult::new(
            Stage::Announce,
            "event log",
            StepOutcome::Ok,
            "part_available",
        ));
        Placing::Done(Transition {
            events,
            media_files,
            ..ended(
                Stage::Announce,
                JobState::Succeeded,
                PartState::Available,
                steps,
            )
        })
    }

    /// A copy of the files that shares blocks where the filesystem can, by the Placer,
    /// keeping their layout below the deepest directory they share.
    async fn workspace(
        &self,
        job_id: &JobId,
        dir: &Path,
        files: Vec<DownloadFile>,
    ) -> Result<Vec<DownloadFile>, OperationError> {
        // A run a restart cut short left copies there, and placing never replaces a file.
        remove_workspace(self.inner.settings.workspace_dir.clone(), dir.to_path_buf()).await;
        tokio::fs::create_dir_all(dir).await.map_err(|error| {
            OperationError::new(
                ErrorKind::Unavailable,
                format!("creating {}: {error}", dir.display()),
            )
        })?;
        let root = common_dir(&files);
        let mut copies = Vec::with_capacity(files.len());
        for file in files {
            // `strip_prefix` is lexical: a `..` would put the copy outside the Workspace.
            if file
                .path
                .components()
                .any(|c| c == std::path::Component::ParentDir)
            {
                return Err(OperationError::new(
                    ErrorKind::InvalidInput,
                    format!("download file {} has a `..`", file.path.display()),
                ));
            }
            let relative = file.path.strip_prefix(&root).unwrap_or(&file.path);
            let target = dir.join(relative);
            if let Some(parent) = target.parent().map(Path::to_path_buf) {
                tokio::fs::create_dir_all(&parent).await.map_err(|error| {
                    OperationError::new(
                        ErrorKind::Unavailable,
                        format!("creating {}: {error}", parent.display()),
                    )
                })?;
            }
            self.inner
                .plugins
                .placer
                .place(
                    SourcePath::new(&file.path),
                    DestinationPath::new(&target),
                    job_id,
                    &self.inner.settings.workspace_methods(),
                    None,
                )
                .await?;
            copies.push(DownloadFile {
                path: target,
                bytes: file.bytes,
            });
        }
        Ok(copies)
    }
}

impl Engine {
    /// The Library and the Root the Title's files go to. A Placement script that fails or
    /// names no Root there is sends them to the default, says so in the log and appends
    /// `placement_defaulted`: a bad script must never stop a placement.
    async fn choose_root(&self, title: &Title) -> Option<(Library, RootChoice)> {
        let id = title.id.clone();
        let current = match self
            .inner
            .store
            .call(move |connection| media_file::root_of_title(connection, &id))
            .await
        {
            Ok(current) => current,
            Err(error) => {
                tracing::warn!(%error, title_id = %title.id, "reading where a Title's files are");
                None
            }
        };
        let placement = self.inner.placement.clone();
        let owned = title.clone();
        let chosen = tokio::task::spawn_blocking(move || {
            let library = placement.library()?;
            let choice = placement.choose(&owned, current.as_ref())?;
            Some((library, choice))
        })
        .await;
        let (library, choice) = match chosen {
            Ok(chosen) => chosen?,
            Err(error) => {
                tracing::error!(%error, title_id = %title.id, "the Placement script panicked");
                return None;
            }
        };
        if let Some(reason) = &choice.defaulted {
            tracing::warn!(title_id = %title.id, root_id = %choice.root_id, %reason,
                "placement script defaulted to the default Root");
            let event = Event::PlacementDefaulted {
                title: title.clone(),
                root_id: choice.root_id.clone(),
                reason: reason.clone(),
            };
            match self
                .inner
                .store
                .call(move |connection| bowerbird_store::event_log::append(connection, &event))
                .await
            {
                Ok(logged) => self.inner.bus.publish(logged),
                Err(error) => tracing::warn!(%error, "appending placement_defaulted"),
            }
        }
        Some((library, choice))
    }

    /// Takes the Title out of the Library and cancels its Want. Its files are deleted only
    /// when `delete_removed_files` permits, and then only its media files: subtitles,
    /// artwork and folders stay. Their rows stay, marked gone, as history. A file the Guard
    /// refuses stays on disk and is named in `kept`; the Title is removed all the same.
    /// A plan changes nothing and says what removing would do.
    pub async fn remove_title(
        &self,
        title_id: TitleId,
        commit: want::Commit,
    ) -> Result<TitleRemoval, OperationError> {
        let plan = commit == want::Commit::Plan;
        let delete = self.inner.settings.delete_removed_files;
        let library = self.inner.placement.library();
        let (title, files, cleared, kept, logged) = self
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                // Read before want::remove_title so plan and apply count the same files;
                // that holds only while cancelling a Want leaves media_file rows alone.
                let live = media_file::live_of_title(&transaction, &title_id)?;
                let mut files: Vec<MediaFile> = Vec::new();
                for file in &live {
                    if !files
                        .iter()
                        .any(|f| f.root_id == file.root_id && f.path == file.path)
                    {
                        files.push(file.clone());
                    }
                }
                let mut cleared = Vec::new();
                let mut kept = Vec::new();
                if delete {
                    let going: Vec<MediaFileId> = live.iter().map(|f| f.id.clone()).collect();
                    for file in &files {
                        let clearance = match &library {
                            Some(library) => guard::clear(
                                &transaction,
                                library,
                                &file.id,
                                &file.part_id,
                                &going,
                            )?,
                            None => {
                                Clearance::Refused(format!("{}: no Library in config", file.path))
                            }
                        };
                        match clearance {
                            Clearance::Delete(file) => cleared.push(file),
                            Clearance::Keep => {}
                            Clearance::Refused(reason) => kept.push(reason),
                        }
                    }
                }
                if plan {
                    let title = want::title(&transaction, &title_id)?;
                    return Ok((title, files, Vec::new(), kept, Vec::new()));
                }
                let (_, mut logged) = want::remove_title(&transaction, &title_id)?;
                if delete {
                    for file in &files {
                        media_file::mark_gone(
                            &transaction,
                            &file.root_id,
                            std::slice::from_ref(&file.path),
                        )?;
                    }
                    // Nothing is on disk: asked for again, every Part is fetched anew.
                    for part in want::parts(&transaction, &title_id)? {
                        want::set_part_state(&transaction, &part.id, PartState::Skipped)?;
                    }
                }
                let title = want::title(&transaction, &title_id)?;
                let event = Event::TitleRemoved {
                    title: title.clone(),
                    files_deleted: delete,
                    files: cleared.iter().map(|c| c.path().to_path_buf()).collect(),
                    kept: kept.clone(),
                };
                logged.push(bowerbird_store::event_log::append(&transaction, &event)?);
                transaction.commit()?;
                Ok((title, files, cleared, kept, logged))
            })
            .await?;
        for event in logged {
            self.inner.bus.publish(event);
        }
        for file in cleared {
            delete_cleared(file).await;
        }
        Ok(TitleRemoval {
            title,
            files: u32::try_from(files.len()).unwrap_or(u32::MAX),
            deletes_files: delete,
            kept,
        })
    }

    /// Where the files are on disk, once each, for an Event. A file whose Root is no
    /// longer in Config is left out.
    fn absolute<'a>(&self, files: impl Iterator<Item = (&'a RootId, &'a str)>) -> Vec<PathBuf> {
        let Some(library) = self.inner.placement.library() else {
            return Vec::new();
        };
        let mut absolute = Vec::new();
        for (root_id, path) in files {
            if let Some(root) = library.root(root_id) {
                let path = root.path.join(path);
                if !absolute.contains(&path) {
                    absolute.push(path);
                }
            }
        }
        absolute
    }

    /// Drops the record of a placing file once it is gone; one the Placer could not
    /// remove stays recorded for [`Self::remove_placing_leftovers`].
    async fn forget_placing(&self, temp: PathBuf) {
        let gone = tokio::task::spawn_blocking({
            let temp = temp.clone();
            move || {
                std::fs::symlink_metadata(&temp)
                    .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
            }
        })
        .await
        .unwrap_or(false);
        if gone
            && let Err(error) = self
                .inner
                .store
                .call(move |c| bowerbird_store::placing::forget(c, &temp))
                .await
        {
            tracing::warn!(%error, "forgetting a placement's placing file");
        }
    }

    /// Removes the placing files placements recorded and a crash left in the Library.
    /// Only at startup, before the worker places anything: none is in use.
    pub async fn remove_placing_leftovers(&self) {
        let recorded = match self
            .inner
            .store
            .call(|c| bowerbird_store::placing::all(c))
            .await
        {
            Ok(recorded) => recorded,
            Err(error) => {
                tracing::error!(%error, "reading placements' placing files");
                return;
            }
        };
        for (job_id, temp) in recorded {
            let removing = temp.clone();
            let removed = tokio::task::spawn_blocking(move || placing::remove(&job_id, &removing))
                .await
                .unwrap_or_else(|error| Err(std::io::Error::other(error)));
            match removed {
                Ok(()) => {
                    let forgetting = temp.clone();
                    if let Err(error) = self
                        .inner
                        .store
                        .call(move |c| bowerbird_store::placing::forget(c, &forgetting))
                        .await
                    {
                        tracing::warn!(%error, "forgetting a placement's placing file");
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, path = %temp.display(), "removing a placement's placing file a crash left");
                }
            }
        }
    }

    /// The Guard's word on what is at `placed_path`.
    async fn overwrite(
        &self,
        library: &Library,
        root_id: &RootId,
        placed_path: &LibraryPath,
        title: &Title,
        parts: &[&Part],
        source: &Path,
    ) -> Overwrite {
        let (library, id, at) = (library.clone(), root_id.clone(), placed_path.clone());
        let title_id = title.id.clone();
        let parts: Vec<PartId> = parts.iter().map(|part| part.id.clone()).collect();
        let source = source.to_owned();
        let checked = self
            .inner
            .store
            .call(move |c| guard::overwrite(c, &library, &id, &at, &title_id, &parts, &source))
            .await;
        checked
            .unwrap_or_else(|error| Overwrite::Refused(format!("checking {placed_path}: {error}")))
    }

    /// Records the placing file, then places `source`. Retiring the Parts' own file under
    /// the same name marks the Parts `processing` first, so none shows `available` while
    /// its file is gone; the Placer deletes it once the new file is written. If the new
    /// one is then not placed, the old rows are marked gone.
    #[allow(
        clippy::too_many_arguments,
        reason = "one placement's facts, each used once"
    )]
    async fn place_at(
        &self,
        job_id: &JobId,
        source: &Path,
        destination: DestinationPath,
        root_id: &RootId,
        placed_path: &LibraryPath,
        parts: &[&Part],
        retiring: Option<Cleared>,
        methods: &[PlacementMethod],
    ) -> Result<Placed, NewStepResult> {
        let failed_step = |reason: String| {
            NewStepResult::new(Stage::Place, "placer", StepOutcome::Failed, reason)
        };
        let temp = destination.placing_path(job_id);
        if let Some(temp) = temp.clone() {
            let job_id = job_id.clone();
            self.inner
                .store
                .call(move |c| bowerbird_store::placing::record(c, &job_id, &temp))
                .await
                .map_err(|error| {
                    failed_step(format!(
                        "recording {placed_path} before placing it: {error}"
                    ))
                })?;
        }
        let retired = Arc::new(AtomicBool::new(false));
        let retire = match retiring {
            Some(cleared) => {
                let ids: Vec<PartId> = parts.iter().map(|part| part.id.clone()).collect();
                self.inner
                    .store
                    .call(move |c| {
                        for id in &ids {
                            want::set_part_state(c, id, PartState::Processing)?;
                        }
                        Ok(())
                    })
                    .await
                    .map_err(|error| {
                        failed_step(format!("before retiring {placed_path}: {error}"))
                    })?;
                let retired = Arc::clone(&retired);
                let retire: Retire = Box::new(move || {
                    guard::delete(&cleared)?;
                    retired.store(true, Ordering::SeqCst);
                    Ok(())
                });
                Some(retire)
            }
            None => None,
        };
        let placed = self
            .inner
            .plugins
            .placer
            .place(
                SourcePath::new(source),
                destination,
                job_id,
                methods,
                retire,
            )
            .await;
        if let Some(temp) = temp {
            self.forget_placing(temp).await;
        }
        let error = match placed {
            Ok(placed) => return Ok(placed),
            Err(error) => error,
        };
        if retired.load(Ordering::SeqCst) {
            let (id, at) = (root_id.clone(), placed_path.clone());
            let marked = self
                .inner
                .store
                .call(move |c| media_file::mark_gone(c, &id, std::slice::from_ref(&at)))
                .await;
            if let Err(error) = marked {
                tracing::error!(%error, path = %placed_path, "marking a retired file gone");
            }
        }
        // A file came to the destination after the Guard's check: the Guard's to explain,
        // and a person's to settle.
        let step = if error.kind == ErrorKind::Conflict {
            job::GUARD_STEP
        } else {
            "placer"
        };
        Err(NewStepResult::failed(Stage::Place, step, error))
    }

    /// After a film is placed, a `videos_beside` Warning names the other videos in the new
    /// file's folder that may be other films: an upgrade deletes only the Part's own
    /// files, so a person decides on the rest. A length that cannot be read counts as a
    /// film's. Loose at the Root, everything is beside it, so nothing is named.
    async fn warn_beside(&self, title: &Title, file: &NewMediaFile) -> Result<(), StoreError> {
        let Some(root) = self
            .inner
            .placement
            .library()
            .and_then(|library| library.root(&file.root_id).cloned())
        else {
            return Ok(());
        };
        let Some((folder, placed)) = file.path.as_str().rsplit_once('/') else {
            return Ok(());
        };
        let dir = root.path.join(folder);
        let names = tokio::task::spawn_blocking(move || {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                return Vec::new();
            };
            entries
                .filter_map(|entry| entry.ok())
                .filter(|entry| entry.file_type().is_ok_and(|t| t.is_file()))
                .filter_map(|entry| entry.file_name().into_string().ok())
                .filter(|name| {
                    let path = Path::new(name);
                    bowerbird_library::is_video(path) && !bowerbird_library::is_sample(path)
                })
                .collect::<Vec<String>>()
        })
        .await
        .unwrap_or_default();
        let mut beside = Vec::new();
        for name in names {
            if name == placed {
                continue;
            }
            let path = LibraryPath::new(format!("{folder}/{name}"));
            // Another Title's file is where it belongs.
            let (root_id, at) = (file.root_id.clone(), path.clone());
            let holders = self
                .inner
                .store
                .call(move |c| media_file::live_at(c, &root_id, &at))
                .await?;
            if holders.iter().any(|part_id| *part_id != file.part_id) {
                continue;
            }
            let read = self
                .inner
                .plugins
                .container_reader
                .read(&root.path.join(path.as_str()))
                .await;
            let short =
                matches!(read, Ok(Some(Container { duration: Some(d), .. })) if d < FEATURE_LENGTH);
            if !short {
                beside.push(name);
            }
        }
        if beside.is_empty() {
            return Ok(());
        }
        beside.sort();
        let message = format!(
            "{}: its new file was placed beside {} that may be other films: {}. \
             Nothing deleted them.",
            title.name,
            if beside.len() == 1 {
                "a video"
            } else {
                "videos"
            },
            beside.join(", ")
        );
        let new = NewWarning {
            kind: WarningKind::VideosBeside,
            metadata_source: None,
            indexer_id: None,
            title_id: Some(title.id.clone()),
            root_id: None,
            want_id: None,
            part_ids: vec![file.part_id.clone()],
            paths: beside
                .iter()
                .map(|name| format!("{folder}/{name}"))
                .collect(),
            reason: None,
            message,
        };
        let title_id = title.id.clone();
        let logged = self
            .inner
            .store
            .call(move |c| {
                let open = warning::of_title(c, &title_id, WarningKind::VideosBeside)?;
                if let Some(same) = open.iter().find(|w| w.message == new.message) {
                    return warning::again(c, &same.id);
                }
                warning::raise(c, &new).map(Some)
            })
            .await?;
        if let Some(logged) = logged {
            self.inner.bus.publish(logged);
        }
        Ok(())
    }
}

/// What a failed Feed poll or search makes its Indexer failing for; none when the site is
/// merely down.
pub(crate) fn failing_cause(error: &OperationError) -> Option<FailingCause> {
    if error.kind == ErrorKind::Forbidden {
        return Some(FailingCause::Refused);
    }
    error.indexer_failing
}

/// A show's Part by its season and number, a daily show's by its air date, an anime's
/// by its absolute number too: what release names give for it. Several `held` Parts are
/// one season (`pacing::search_groups`), asked for whole. `parts` are all the Title's.
fn search_query(title: &Title, held: &[Part], parts: &[Part]) -> SearchQuery {
    let part = held.first();
    let single = part.filter(|_| held.len() == 1);
    let air = part.and_then(|part| part.release_dates.air.clone());
    let daily = title.kind == Kind::DailyShow && air.is_some();
    SearchQuery {
        kind: title.kind,
        name: title.name.clone(),
        year: title.year,
        ids: title.ids.clone(),
        season: part.and_then(|part| part.season).filter(|_| !daily),
        number: single.and_then(|part| part.number).filter(|_| !daily),
        air_date: air.filter(|_| daily),
        absolute: single
            .filter(|_| title.kind == Kind::Anime)
            .and_then(|part| decide::absolute_number(part, parts)),
    }
}

/// Due Parts as Jobs to start, in queue order: a Title's missing Parts grouped by
/// `pacing::search_groups`, the rest alone.
fn job_starts(
    due: &[WantedPart],
    titles: &HashMap<TitleId, (Kind, Vec<Part>)>,
) -> Vec<(TitleId, Vec<PartId>)> {
    type Key = (TitleId, PartState);
    let key = |wanted: &WantedPart| (wanted.part.title_id.clone(), wanted.part.state);
    let mut buckets: Vec<(Key, Vec<PartId>)> = Vec::new();
    for wanted in due {
        match buckets.iter_mut().find(|(k, _)| *k == key(wanted)) {
            Some((_, ids)) => ids.push(wanted.part.id.clone()),
            None => buckets.push((key(wanted), vec![wanted.part.id.clone()])),
        }
    }
    let grouped: Vec<(Key, Vec<Vec<PartId>>)> = buckets
        .into_iter()
        .map(|((title_id, state), ids)| {
            let groups = match titles.get(&title_id) {
                Some((kind, parts)) if state == PartState::Missing => {
                    pacing::search_groups(*kind, parts, &ids)
                }
                _ => ids.iter().map(|id| vec![id.clone()]).collect(),
            };
            ((title_id, state), groups)
        })
        .collect();
    let mut starts: Vec<(TitleId, Vec<PartId>)> = Vec::new();
    for wanted in due {
        let Some((_, groups)) = grouped.iter().find(|(k, _)| *k == key(wanted)) else {
            continue;
        };
        let group = groups.iter().find(|group| group.contains(&wanted.part.id));
        if let Some(group) = group
            && !starts.iter().any(|(_, started)| started == group)
        {
            starts.push((wanted.part.title_id.clone(), group.clone()));
        }
    }
    starts
}

/// What Decide reads besides the Releases: each `available` Part's file, the Parts a
/// multi-episode file shares, the Refusals of every Part, for a shadowed Job what earlier
/// shadowed Jobs chose, and each Part's running time.
pub(crate) struct DecideInputs {
    pub on_disk: HashMap<PartId, Held>,
    pub sharing: HashMap<PartId, Vec<PartId>>,
    pub refused: HashMap<PartId, Vec<Refused>>,
    pub would_take: HashMap<PartId, Held>,
    pub running: HashMap<PartId, u32>,
}

pub(crate) fn decide_inputs(
    connection: &rusqlite::Connection,
    parts: &[Part],
    shadowed: bool,
) -> Result<DecideInputs, StoreError> {
    let every_part: Vec<PartId> = parts.iter().map(|part| part.id.clone()).collect();
    let refused = refusal::refused(connection, &every_part)?;
    let Some(first) = parts.first() else {
        return Ok(DecideInputs {
            on_disk: HashMap::new(),
            sharing: HashMap::new(),
            refused,
            would_take: HashMap::new(),
            running: HashMap::new(),
        });
    };
    let kind = want::title(connection, &first.title_id)?.kind;
    let running = want::running_minutes(connection, &first.title_id)?;
    let mut files = HashMap::new();
    let mut sharing = HashMap::new();
    let available = parts
        .iter()
        .filter(|part| part.state == PartState::Available);
    for part in available {
        let Some(file) = media_file::on_disk(connection, &part.id)? else {
            continue;
        };
        let others = media_file::sharing(connection, &file)?;
        files.insert(
            part.id.clone(),
            held_file(&file, &part.id, &others, kind, &running),
        );
        if !others.is_empty() {
            sharing.insert(part.id.clone(), others);
        }
    }
    let would_take = if shadowed {
        let chosen = want::would_take_quality(connection, Some(&first.title_id), false)?;
        chosen
            .into_iter()
            .map(|(part_id, quality)| {
                let held = held_choice(quality, &part_id, kind, &running);
                (part_id, held)
            })
            .collect()
    } else {
        HashMap::new()
    };
    Ok(DecideInputs {
        on_disk: files,
        sharing,
        refused,
        would_take,
        running,
    })
}

/// A file measured as a Release is: its bytes over the running time of every Part it holds,
/// its Quality's size per Part.
fn held_file(
    file: &media_file::MediaFile,
    part_id: &PartId,
    others: &[PartId],
    kind: Kind,
    running: &HashMap<PartId, u32>,
) -> Held {
    let parts: Vec<PartId> = std::iter::once(part_id.clone())
        .chain(others.iter().cloned())
        .collect();
    let count = u64::try_from(parts.len()).unwrap_or(u64::MAX);
    Held {
        quality: file.quality.with_size(Some(file.bytes / count)),
        measured: Measured {
            bytes: Some(file.bytes),
            running: decide::running_of(kind, running, &parts),
        },
    }
}

/// What a shadowed Job chose, standing for the Part's file: its size per Part over the
/// Part's running time.
fn held_choice(
    quality: Quality,
    part_id: &PartId,
    kind: Kind,
    running: &HashMap<PartId, u32>,
) -> Held {
    Held {
        quality,
        measured: Measured {
            bytes: quality.size,
            running: decide::running_of(kind, running, std::slice::from_ref(part_id)),
        },
    }
}

/// Each Title's Kind and Parts, for grouping a season into one search.
fn kinds_and_parts(
    connection: &rusqlite::Connection,
    wanted: &[WantedPart],
) -> Result<HashMap<TitleId, (Kind, Vec<Part>)>, StoreError> {
    let mut titles = HashMap::new();
    for wanted in wanted {
        let title_id = &wanted.part.title_id;
        if let Entry::Vacant(entry) = titles.entry(title_id.clone()) {
            let kind = want::title(connection, title_id)?.kind;
            entry.insert((kind, want::parts(connection, title_id)?));
        }
    }
    Ok(titles)
}

/// Every missing Part, and every available Part whose Profile still wants better: what
/// the comb and the Feed work over. With `shadow` on, what a shadowed Job chose stands for
/// a shadowed Part's file, so the Part stays only while something better is wanted. Runs
/// `except`, so only on the store's thread, never the async runtime; each Profile compiles
/// once.
pub(crate) fn missing_or_wanting_better(
    connection: &rusqlite::Connection,
    profiles: &Profiles,
    shadow: bool,
) -> Result<Vec<WantedPart>, StoreError> {
    let would_take = if shadow {
        want::would_take_quality(connection, None, true)?
    } else {
        HashMap::new()
    };
    let mut compiled: HashMap<ProfileId, Option<CompiledProfile>> = HashMap::new();
    let mut wanted = Vec::new();
    for part in want::missing(connection)?
        .into_iter()
        .chain(want::available(connection)?)
    {
        let file = match would_take.get(&part.part.id) {
            Some(chosen) => {
                let title = &part.part.title_id;
                let kind = want::title(connection, title)?.kind;
                let running = want::running_minutes(connection, title)?;
                Some(held_choice(*chosen, &part.part.id, kind, &running))
            }
            None if part.part.state == PartState::Missing => {
                wanted.push(part);
                continue;
            }
            None => on_disk(connection, &part.part)?,
        };
        let profile = compiled
            .entry(part.profile_id.clone())
            .or_insert_with_key(|id| profiles.compiled(id).ok());
        // A missing Part whose Profile does not compile stays wanted: its shadowed choice
        // cannot be weighed, and dropping it would hide the Part until shadow mode ends.
        let below = match (profile.as_ref(), file) {
            (Some(profile), Some(file)) => profile.wants_better(&file.quality, file.measured),
            (None, _) => part.part.state == PartState::Missing,
            (Some(_), None) => false,
        };
        if below {
            wanted.push(part);
        }
    }
    Ok(wanted)
}

/// Whether each Part's Profile still wants better than its file. A Profile that is gone or
/// broken only stops replacing. Off the runtime: `except` is CPU-bound up to its wall-time
/// limit, and each Profile compiles once.
async fn wanting_better<T: Send + 'static>(
    profiles: &Profiles,
    parts: Vec<(ProfileId, Option<Held>, T)>,
) -> Result<Vec<(bool, T)>, tokio::task::JoinError> {
    let profiles = profiles.clone();
    tokio::task::spawn_blocking(move || {
        let mut compiled: HashMap<ProfileId, Option<CompiledProfile>> = HashMap::new();
        parts
            .into_iter()
            .map(|(profile_id, file, part)| {
                let profile = compiled
                    .entry(profile_id)
                    .or_insert_with_key(|id| profiles.compiled(id).ok());
                let below = profile.as_ref().zip(file).is_some_and(|(profile, file)| {
                    profile.wants_better(&file.quality, file.measured)
                });
                (below, part)
            })
            .collect()
    })
    .await
}

/// The Part's newest live media file, as a Release is measured against it.
fn on_disk(connection: &rusqlite::Connection, part: &Part) -> Result<Option<Held>, StoreError> {
    let Some(file) = media_file::on_disk(connection, &part.id)? else {
        return Ok(None);
    };
    let others = media_file::sharing(connection, &file)?;
    let kind = want::title(connection, &part.title_id)?.kind;
    let running = want::running_minutes(connection, &part.title_id)?;
    Ok(Some(held_file(&file, &part.id, &others, kind, &running)))
}

/// Why a running Job stops at this Step boundary, if it does: it goes on while any Part
/// it holds is still wanted. A cancelled Want leaves its Parts `skipped`.
fn stop_reason(held: &[Part]) -> Option<&'static str> {
    held.iter()
        .all(|part| part.state == PartState::Skipped)
        .then_some("no Part it holds is wanted any more")
}

/// What judging a collecting Job again did, for `want_changed`.
fn rejudged_words(transition: &Transition) -> String {
    if let Some(collect) = &transition.collect {
        return format!("choosing at {}", date::timestamp(collect.choose_at));
    }
    match (transition.state, &transition.release) {
        (JobState::Shadowed, Some(release)) => format!("would take {}", release.name),
        (JobState::Running, Some(release)) => format!("taking {}", release.name),
        _ => "nothing collected fits".into(),
    }
}

fn judged_step(judged: &Judged, profile: &CompiledProfile) -> NewStepResult {
    let mut step = NewStepResult::new(
        Stage::Decide,
        "rule chain",
        judged.outcome,
        judged.reason.clone(),
    );
    step.release_name = Some(judged.release.name.clone());
    step.detail = Some(Box::new(StepDetail::Judged {
        indexer_id: judged.release.indexer_id.clone(),
        level: judged.fit.map(|fit| fit.level + 1),
        level_name: judged.fit.map(|fit| profile.level_name(fit.level)),
        on_target: judged.fit.is_some_and(|fit| fit.on_target),
        per_hour: judged
            .measured
            .bytes_per_hour()
            .map(bowerbird_core::words::per_hour),
        running_assumed: judged.measured.running.assumed,
        parts: judged.held.len(),
        revision: judged.revision,
        seeders: judged.release.seeders,
        size: judged.quality.size,
        ruled_out: judged.ruled_out,
        rules: judged
            .decision
            .as_ref()
            .map(|decision| decision.rules.clone())
            .unwrap_or_default(),
    }));
    step
}

fn ended(
    stage: Stage,
    state: JobState,
    part_state: PartState,
    steps: Vec<NewStepResult>,
) -> Transition {
    Transition {
        stage,
        state,
        part_state,
        release: None,
        client_download_id: None,
        steps,
        events: Vec::new(),
        parts: None,
        media_files: Vec::new(),
        retire: false,
        refused: None,
        needs_help: Vec::new(),
        would_take: None,
        collect: None,
    }
}

/// The Release cannot give its Parts what it claimed: refused for every Part still wanted.
fn refused(
    stage: Stage,
    held: &[Part],
    (cause, reason): (RefusalCause, String),
    steps: Vec<NewStepResult>,
) -> Placing {
    Placing::Refuse(Refusing {
        stage,
        cause,
        parts: held
            .iter()
            .filter(|part| part.state != PartState::Skipped)
            .map(|part| part.id.clone())
            .collect(),
        reason,
        steps,
        placed: None,
    })
}

fn stopped(stop: Stop) -> Transition {
    ended(
        stop.step.stage,
        JobState::Failed,
        stop.part_state,
        vec![stop.step],
    )
}

fn common_dir(files: &[DownloadFile]) -> PathBuf {
    let mut parents = files.iter().filter_map(|file| file.path.parent());
    let Some(first) = parents.next() else {
        return PathBuf::new();
    };
    let mut common = first.to_path_buf();
    for parent in parents {
        while !parent.starts_with(&common) {
            if !common.pop() {
                return PathBuf::new();
            }
        }
    }
    common
}

/// Why a finished Download is not what its Release said: far smaller. Indexers round and
/// some count extras, so only a quarter or less counts.
fn short_of(release: Option<&Release>, files: &[DownloadFile]) -> Option<String> {
    let said = release?.bytes?;
    let got: u64 = files.iter().map(|file| file.bytes).sum();
    let (got_words, said_words) = bowerbird_core::words::sizes(got, said);
    (got.saturating_mul(4) < said).then(|| format!("{got_words} of {said_words}"))
}

/// The row already says replaced or gone; a file left behind is logged, not retried.
async fn delete_cleared(cleared: Cleared) {
    let deleted = tokio::task::spawn_blocking(move || {
        let deleted = guard::delete(&cleared);
        (cleared, deleted)
    })
    .await;
    match deleted {
        Ok((cleared, Ok(true))) => {
            tracing::info!(path = %cleared.path().display(), "removed a media file");
        }
        Ok((_, Ok(false))) => {}
        Ok((cleared, Err(error))) => {
            tracing::warn!(path = %cleared.path().display(), %error, "removing a media file");
        }
        Err(error) => tracing::error!(%error, "removing a media file"),
    }
}

async fn remove_workspace(workspaces: PathBuf, dir: PathBuf) {
    let removed =
        tokio::task::spawn_blocking(move || confined::remove_dir_all(&workspaces, &dir)).await;
    match removed {
        Ok(Ok(())) => {}
        Ok(Err(error)) if error.kind() == std::io::ErrorKind::NotFound => {}
        Ok(Err(error)) => tracing::warn!(%error, "removing a Workspace"),
        Err(error) => tracing::error!(%error, "removing a Workspace"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_keeps_layout_below_the_shared_dir() {
        let file = |path: &str| DownloadFile {
            path: PathBuf::from(path),
            bytes: 1,
        };
        let files = [file("/dl/Dune/a.mkv"), file("/dl/Dune/Subs/en.srt")];
        assert_eq!(common_dir(&files), PathBuf::from("/dl/Dune"));
        assert_eq!(common_dir(&files[..1]), PathBuf::from("/dl/Dune"));
        assert_eq!(common_dir(&[]), PathBuf::new());
    }
}
