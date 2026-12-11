use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::id::{LibraryId, PartId, ProfileId, WantId};
use bowerbird_core::plugin::{
    ClientDownloadId, DestinationPath, DownloadFile, DownloadState, DownloadStatus, RemoveFiles,
    SearchQuery, SourcePath, TitleQuery, Workspace,
};
use bowerbird_core::{
    ErrorKind, Event, EventBus, Kind, KindReceiver, Library, OperationError, Part, PartState,
    Release, Title, Want, WantState, date,
};
use bowerbird_library::{MediaFile, NewMediaFile, media_file, naming};
use bowerbird_rules::OnDisk;
use bowerbird_store::want::{self, WantedPart};
use bowerbird_store::{Store, StoreError};
use tokio::sync::{Mutex, Notify};

use crate::decide::{self, Judged, Wanted};
use crate::engine_settings::EngineSettings;
use crate::job::{self, Job, JobRow, JobState, NewStepResult, Stage, StepOutcome, Transition};
use crate::match_attempt;
use crate::plugins::Plugins;
use crate::schedule::{self, Pacer, PastJob, Pick};

/// Walks Jobs through the Stages. Cheap to clone.
#[derive(Clone)]
pub struct Engine {
    inner: Arc<Inner>,
}

struct Inner {
    settings: EngineSettings,
    store: Store,
    bus: EventBus,
    plugins: Plugins,
    libraries: KindReceiver<Library>,
    wake: Notify,
    search_pacer: Mutex<Pacer>,
    /// Matches and refreshes both ask the metadata source, so they share its spacing.
    match_pacer: Mutex<Pacer>,
    /// When this process last refreshed each show, Unix seconds.
    refreshed: Mutex<HashMap<WantId, i64>>,
}

/// What one advance did: the worker keeps going while a Job moves.
enum Advanced {
    Moved,
    /// Waiting on something outside: a Download, a paused Want, a client that is down.
    Waiting,
}

/// A Step that ended the Job. The Part goes to `part_state`.
struct Stop {
    part_state: PartState,
    step: NewStepResult,
}

impl Engine {
    pub fn new(
        settings: EngineSettings,
        store: Store,
        bus: EventBus,
        plugins: Plugins,
        libraries: KindReceiver<Library>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                search_pacer: Mutex::new(settings.pacer()),
                match_pacer: Mutex::new(settings.pacer()),
                refreshed: Mutex::default(),
                settings,
                store,
                bus,
                plugins,
                libraries,
                wake: Notify::new(),
            }),
        }
    }

    /// The worker, for the life of the process. Only `serve` starts it; a Job started by a
    /// CLI process waits for the next poll.
    pub fn start(&self) {
        let engine = self.clone();
        let poll = Duration::from_secs(self.inner.settings.poll_interval_seconds.max(1));
        tokio::spawn(async move {
            loop {
                engine.schedule().await;
                if let Err(error) = engine.tick().await {
                    tracing::error!(%error, "reading Jobs");
                }
                tokio::select! {
                    () = engine.inner.wake.notified() => {}
                    () = tokio::time::sleep(poll) => {}
                }
            }
        });
    }

    /// Advances every running Job as far as it goes now. A failing Job is logged and
    /// left for the next tick; it never holds back the others.
    pub async fn tick(&self) -> Result<(), StoreError> {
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
        for mut job in running {
            loop {
                let id = job.job.id;
                match self.advance(&job).await {
                    Ok(Advanced::Waiting) => break,
                    Ok(Advanced::Moved) => {}
                    Err(error) => {
                        tracing::error!(job_id = %id, %error, "advancing a Job");
                        break;
                    }
                }
                job = self.inner.store.call(move |c| job::get(c, id)).await?;
                if job.job.state != JobState::Running {
                    break;
                }
            }
        }
        Ok(())
    }

    /// What the worker does unasked: match pending Wants and start Jobs for missing Parts
    /// and upgrades that are due, as far as the pacers allow. Errors are logged; the next
    /// run retries.
    pub async fn schedule(&self) {
        let now = bowerbird_core::date::now_seconds();
        if let Err(error) = self.match_pending(now).await {
            tracing::error!(%error, "matching pending Wants");
        }
        if let Err(error) = self.refresh_shows(now).await {
            tracing::error!(%error, "refreshing shows");
        }
        if let Err(error) = self.search_due(now).await {
            tracing::error!(%error, "searching due Parts");
        }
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
            .call(|c| Ok((want::pending(c)?, match_attempt::tried(c)?)))
            .await?;
        let due = schedule::due(
            now,
            pending.into_iter().map(|want| {
                let at = tried.get(&want.id).map_or(0, |tried| {
                    schedule::match_due_at(tried.attempted_at, tried.attempts, backoff)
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

    /// The Want's own ids are looked up as they are; otherwise only an unambiguous search
    /// result is taken, and the rest is left for `want_match` with the candidates recorded.
    async fn match_want(&self, want: Want) -> Result<(), StoreError> {
        let source = &self.inner.plugins.metadata_source;
        let ids = &want.title.ids;
        let looked_up = if ids.tmdb_id.is_some() || ids.imdb_id.is_some() || ids.tvdb_id.is_some() {
            source
                .lookup(want.title.kind, ids)
                .await
                .map_err(|e| (e.to_string(), Vec::new()))
        } else {
            let query = TitleQuery {
                kind: want.title.kind,
                name: want.title.name.clone(),
                year: want.title.year,
            };
            match source.search(&query).await {
                Ok(found) => match schedule::pick(&want.title, &found) {
                    Pick::One(ids) => source
                        .lookup(want.title.kind, &ids)
                        .await
                        .map_err(|e| (e.to_string(), found)),
                    Pick::Ask(reason) => Err((reason, found)),
                },
                Err(error) => Err((error.to_string(), Vec::new())),
            }
        };
        let want_id = want.id;
        let (reason, candidates) = match looked_up {
            Ok(metadata) => {
                let bus = self.inner.bus.clone();
                let today = date::today();
                let matched = self
                    .inner
                    .store
                    .call(move |c| {
                        let want = want::match_title(c, &bus, want_id, &metadata, &today)?;
                        match_attempt::clear(c, want_id)?;
                        Ok(want)
                    })
                    .await;
                match matched {
                    Ok(want) => {
                        tracing::info!(want_id = %want.id, title = %want.title.name, "matched");
                        return Ok(());
                    }
                    // Matched by an agent meanwhile, or a Kind that disagrees.
                    Err(StoreError::Conflict(reason)) => (reason, Vec::new()),
                    Err(error) => return Err(error),
                }
            }
            Err(unmatched) => unmatched,
        };
        tracing::info!(%want_id, %reason, "left pending for an agent");
        self.inner
            .store
            .call(move |c| match_attempt::record(c, want_id, &reason, &candidates))
            .await
    }

    async fn refresh_shows(&self, now: i64) -> Result<(), StoreError> {
        let mut pacer = self.inner.match_pacer.lock().await;
        if !pacer.ready(now) {
            return Ok(());
        }
        let interval = self.inner.settings.refresh_interval();
        let shows = self.inner.store.call(|c| want::matched_shows(c)).await?;
        let mut refreshed = self.inner.refreshed.lock().await;
        refreshed.retain(|id, _| shows.iter().any(|want| want.id == *id));
        let due = schedule::due(
            now,
            shows.into_iter().map(|want| {
                let at = schedule::refresh_due_at(refreshed.get(&want.id).copied(), interval);
                (want, Some(at))
            }),
        );
        drop(refreshed);
        let taken = pacer.take(now, due.len());
        drop(pacer);
        for want in due.into_iter().take(taken) {
            self.refresh_show(want, now).await?;
        }
        Ok(())
    }

    /// A failed lookup waits a whole interval too, so a source that is down is not asked
    /// at every spacing.
    async fn refresh_show(&self, want: Want, now: i64) -> Result<(), StoreError> {
        let want_id = want.id;
        self.inner.refreshed.lock().await.insert(want_id, now);
        let metadata = match self
            .inner
            .plugins
            .metadata_source
            .lookup(want.title.kind, &want.title.ids)
            .await
        {
            Ok(metadata) => metadata,
            Err(error) => {
                tracing::warn!(%want_id, %error, "refreshing a show");
                return Ok(());
            }
        };
        let today = date::today();
        let refreshed = self
            .inner
            .store
            .call(move |c| want::refresh_title(c, want_id, &metadata, &today))
            .await;
        match refreshed {
            Ok(refreshed) if refreshed.added.is_empty() && refreshed.redated.is_empty() => Ok(()),
            Ok(refreshed) => {
                tracing::info!(%want_id, added = refreshed.added.len(),
                    redated = refreshed.redated.len(), "refreshed a show");
                Ok(())
            }
            // Cancelled or reset to pending meanwhile.
            Err(StoreError::Conflict(reason)) => {
                tracing::info!(%want_id, %reason, "show not refreshed");
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    async fn search_due(&self, now: i64) -> Result<(), StoreError> {
        let mut pacer = self.inner.search_pacer.lock().await;
        if !pacer.ready(now) {
            return Ok(());
        }
        let backoff = self.inner.settings.search_backoff();
        let (missing, available, history) = self
            .inner
            .store
            .call(|c| {
                let missing = want::missing(c)?;
                let mut available = Vec::new();
                for wanted in want::available(c)? {
                    available.push((on_disk(c, wanted.part.id)?, wanted));
                }
                let parts: Vec<PartId> = missing
                    .iter()
                    .chain(available.iter().map(|(_, wanted)| wanted))
                    .map(|w| w.part.id)
                    .collect();
                Ok((missing, available, job::history(c, &parts)?))
            })
            .await?;
        let jobs = |id: PartId| history.get(&id).map_or(&[][..], Vec::as_slice);
        let due = schedule::search_queue(
            now,
            missing.into_iter().map(|wanted| {
                let at = schedule::search_due_at(jobs(wanted.part.id), backoff);
                (wanted, at)
            }),
            available.into_iter().map(|(on_disk, wanted)| {
                let at =
                    self.upgrade_due_at(&wanted.profile_id, on_disk.as_ref(), jobs(wanted.part.id));
                (wanted, at)
            }),
        );
        let taken = pacer.take(now, due.len());
        drop(pacer);
        if taken == 0 {
            return Ok(());
        }
        let starts: Vec<WantedPart> = due.into_iter().take(taken).collect();
        let shadow = self.inner.settings.shadow;
        let started = self
            .inner
            .store
            .call(move |c| {
                let mut started = 0;
                for wanted in &starts {
                    started += job::start(c, wanted.want_id, &[wanted.part.id], shadow)?.len();
                }
                Ok(started)
            })
            .await?;
        if started > 0 {
            tracing::info!(jobs = started, "searching due Parts");
        }
        Ok(())
    }

    /// When an available Part is due for an upgrade search; `None` unless its Profile
    /// upgrades and its file is below the cutoff. A Profile that is gone only stops
    /// upgrades.
    fn upgrade_due_at(
        &self,
        profile_id: &ProfileId,
        on_disk: Option<&OnDisk>,
        jobs: &[PastJob],
    ) -> Option<i64> {
        let profile = self.inner.plugins.profiles.get(profile_id).ok()?;
        let below = on_disk.is_some_and(|file| bowerbird_rules::below_cutoff(&profile, file));
        let backoff = self.inner.settings.upgrade_backoff();
        below
            .then(|| schedule::search_due_at(jobs, backoff))
            .flatten()
    }

    /// Starts a Job for each `missing` Part, and for each `available` one below its
    /// Profile's cutoff. Parts outside the Scope are `skipped`.
    pub async fn search(&self, want_id: WantId) -> Result<Vec<Job>, OperationError> {
        let shadow = self.inner.settings.shadow;
        let (want, parts) = self
            .inner
            .store
            .call(move |connection| {
                let want = want::get(connection, want_id)?;
                let parts = want::parts(connection, want.title.id)?;
                Ok((want, parts))
            })
            .await?;
        match want.state {
            WantState::Pending => {
                return Err(OperationError::new(
                    ErrorKind::Conflict,
                    format!("want {want_id} is not matched to a Title yet"),
                ));
            }
            WantState::Paused | WantState::Cancelled => {
                return Err(OperationError::new(
                    ErrorKind::Conflict,
                    format!("want {want_id} is {}", want.state),
                ));
            }
            _ => {}
        }
        let mut missing = Vec::new();
        let mut available = Vec::new();
        for part in &parts {
            match part.state {
                PartState::Missing => missing.push(part.id),
                PartState::Available => available.push(part.id),
                _ => {}
            }
        }
        let on_disk = self
            .inner
            .store
            .call(move |connection| {
                let mut on_disk_by_part = Vec::new();
                for part_id in available {
                    on_disk_by_part.push((part_id, on_disk(connection, part_id)?));
                }
                Ok(on_disk_by_part)
            })
            .await?;
        // Asked for, so the upgrade interval doesn't apply.
        if let Ok(profile) = self.inner.plugins.profiles.get(&want.profile_id) {
            for (part_id, file) in on_disk {
                if file.is_some_and(|file| bowerbird_rules::below_cutoff(&profile, &file)) {
                    missing.push(part_id);
                }
            }
        }
        let jobs = self
            .inner
            .store
            .call(move |connection| job::start(connection, want_id, &missing, shadow))
            .await?;
        if !jobs.is_empty() {
            self.inner.wake.notify_one();
        }
        Ok(jobs)
    }

    async fn advance(&self, running: &JobRow) -> Result<Advanced, StoreError> {
        let job = &running.job;
        let (want_id, part_id) = (job.want_id, job.part_id);
        let (want, part) = self
            .inner
            .store
            .call(move |c| Ok((want::get(c, want_id)?, want::part(c, part_id)?)))
            .await?;
        let stop = stop_reason(want.state, part.state);
        let transition = match (stop, job.stage, &running.release, &job.client_download_id) {
            (Some(reason), ..) => self.cancel(job, reason).await,
            _ if want.state == WantState::Paused => return Ok(Advanced::Waiting),
            (_, Stage::Search | Stage::Decide, _, _) => {
                Some(self.search_and_decide(job, &want, &part).await)
            }
            (_, Stage::Fetch, Some(release), None) => self.fetch(release).await,
            (_, Stage::Fetch, _, Some(id)) => self.watch(id).await,
            (_, Stage::Process | Stage::Place | Stage::Announce, release, Some(id)) => {
                let release_name = release.as_ref().map(|r| r.name.as_str());
                self.process_and_place(job, &want, part, release_name, id)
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
        let applied = self
            .inner
            .store
            .call(move |c| job::apply(c, &job, transition))
            .await?;
        if let Some(event) = applied.event {
            self.inner.bus.publish(event);
        }
        for file in applied.retired {
            self.remove(file).await;
        }
        Ok(Advanced::Moved)
    }

    /// Run again from the top after a restart: searching twice is harmless, and the step
    /// results of a half-done run were never written.
    async fn search_and_decide(&self, job: &Job, want: &Want, part: &Part) -> Transition {
        let plugins = &self.inner.plugins;
        let title = &want.title;
        let query = search_query(title, part);
        let mut steps = Vec::new();
        let mut releases = Vec::new();
        let indexers = plugins.indexers.indexers();
        for (id, indexer) in &indexers {
            let step = format!("indexer {id}");
            match indexer.search(&query).await {
                Ok(found) => {
                    let reason = format!("{} Releases", found.len());
                    steps.push(NewStepResult::new(
                        Stage::Search,
                        step,
                        StepOutcome::Ok,
                        reason,
                    ));
                    releases.extend(found);
                }
                Err(error) => steps.push(NewStepResult::new(
                    Stage::Search,
                    step,
                    StepOutcome::Failed,
                    error.to_string(),
                )),
            }
        }
        if indexers.is_empty() {
            steps.push(NewStepResult::new(
                Stage::Search,
                "indexers",
                StepOutcome::Failed,
                "no Indexers configured",
            ));
        }
        let (profile, chain) = match plugins.profiles.rule_chain(&want.profile_id) {
            Ok(built) => built,
            Err(error) => {
                steps.push(NewStepResult::new(
                    Stage::Decide,
                    format!("rule chain {}", want.profile_id),
                    StepOutcome::Failed,
                    error.to_string(),
                ));
                return ended(Stage::Decide, JobState::Failed, PartState::Missing, steps);
            }
        };
        let (part_id, title_id) = (job.part_id, title.id);
        let read = self
            .inner
            .store
            .call(move |c| Ok((on_disk(c, part_id)?, want::parts(c, title_id)?)))
            .await;
        let (on_disk, parts) = match read {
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
        let found = releases.len();
        let parser = bowerbird_parser::for_kind(title.kind);
        let (decide_title, decide_part) = (title.clone(), part.clone());
        // Script Rules are CPU-bound up to their wall-time limit.
        let decided = tokio::task::spawn_blocking(move || {
            let wanted = Wanted {
                title: &decide_title,
                part: &decide_part,
                parts: &parts,
            };
            decide::decide(
                parser,
                &profile,
                &chain,
                &wanted,
                on_disk.as_ref(),
                releases,
            )
        })
        .await;
        let (judged, best) = match decided {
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
        steps.extend(judged.iter().map(judged_step));
        let Some(best) = best else {
            steps.push(NewStepResult::new(
                Stage::Decide,
                "choose",
                StepOutcome::Failed,
                format!("nothing acceptable among {found} Releases"),
            ));
            return ended(Stage::Decide, JobState::Failed, PartState::Missing, steps);
        };
        let chosen = &judged[best];
        let mut choose = NewStepResult::new(
            Stage::Decide,
            "choose",
            StepOutcome::Ok,
            format!("best of {found} Releases, score {}", chosen.score()),
        );
        choose.release_name = Some(chosen.release.name.clone());
        if job.shadow {
            choose.reason.push_str("; shadow mode, not grabbed");
            steps.push(choose);
            // Kept so `job_list` shows what a shadow run would have grabbed.
            return Transition {
                release: Some(chosen.release.clone()),
                ..ended(Stage::Decide, JobState::Shadowed, PartState::Missing, steps)
            };
        }
        steps.push(choose);
        Transition {
            stage: Stage::Fetch,
            state: JobState::Running,
            part_state: PartState::Searching,
            release: Some(chosen.release.clone()),
            client_download_id: None,
            steps,
            event: None,
            media_file: None,
            retire: false,
        }
    }

    /// A crash between `add` and the write below adds the Release again on restart; a
    /// torrent client sees the same info hash and keeps one.
    async fn fetch(&self, release: &Release) -> Option<Transition> {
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
        match client.add(release).await {
            Ok(id) => {
                let mut step = NewStepResult::new(
                    Stage::Fetch,
                    "download client",
                    StepOutcome::Ok,
                    format!("added as {id}"),
                );
                step.release_name = Some(release.name.clone());
                Some(Transition {
                    stage: Stage::Fetch,
                    state: JobState::Running,
                    part_state: PartState::Downloading,
                    release: None,
                    client_download_id: Some(id),
                    steps: vec![step],
                    event: None,
                    media_file: None,
                    retire: false,
                })
            }
            Err(error) if error.kind == ErrorKind::Unavailable => {
                tracing::warn!(%error, "download client unavailable; retrying");
                None
            }
            Err(error) => Some(stopped(Stop {
                part_state: PartState::Missing,
                step: NewStepResult::new(
                    Stage::Fetch,
                    "download client",
                    StepOutcome::Failed,
                    error.to_string(),
                ),
            })),
        }
    }

    async fn watch(&self, id: &ClientDownloadId) -> Option<Transition> {
        let status = match self.status(Stage::Fetch, id).await {
            Ok(status) => status?,
            Err(stop) => return Some(stopped(stop)),
        };
        match status.state {
            DownloadState::Completed => Some(Transition {
                stage: Stage::Process,
                state: JobState::Running,
                part_state: PartState::Processing,
                release: None,
                client_download_id: None,
                steps: vec![NewStepResult::new(
                    Stage::Fetch,
                    "download client",
                    StepOutcome::Ok,
                    format!("completed, {} files", status.files.len()),
                )],
                event: None,
                media_file: None,
                retire: false,
            }),
            DownloadState::Failed => Some(stopped(Stop {
                part_state: PartState::Missing,
                step: NewStepResult::new(
                    Stage::Fetch,
                    "download client",
                    StepOutcome::Failed,
                    status
                        .message
                        .unwrap_or_else(|| "the download client reports it failed".into()),
                ),
            })),
            DownloadState::Queued | DownloadState::Downloading | DownloadState::Paused => None,
        }
    }

    /// Ends the Job `cancelled` and deletes its Download, unless another running Job holds
    /// it (a season pack). Safe: placing ends a Job, so a running one has placed nothing,
    /// and Fetch refuses a Download outside Bowerbird's category. `None` while the client
    /// is unreachable.
    async fn cancel(&self, job: &Job, reason: &str) -> Option<Transition> {
        let mut steps = Vec::new();
        if let Some(id) = &job.client_download_id {
            let (job_id, shared_id) = (job.id, id.clone());
            let shared = self
                .inner
                .store
                .call(move |c| job::download_shared(c, job_id, &shared_id))
                .await;
            let step = match (shared, &self.inner.plugins.download_client) {
                (Ok(true), _) => Some((StepOutcome::Ok, "kept: another Job holds it".into())),
                (Ok(false), Some(client)) => match client.remove(id, RemoveFiles::Delete).await {
                    Ok(()) => Some((StepOutcome::Ok, format!("removed {id}"))),
                    Err(error) if error.kind == ErrorKind::NotFound => None,
                    Err(error) if error.kind == ErrorKind::Unavailable => {
                        tracing::warn!(%error, "download client unavailable; retrying");
                        return None;
                    }
                    Err(error) => Some((StepOutcome::Failed, error.to_string())),
                },
                (Ok(false), None) => None,
                (Err(error), _) => Some((StepOutcome::Failed, error.to_string())),
            };
            if let Some((outcome, step_reason)) = step {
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

    /// `Ok(None)` while the client is unreachable: try again next tick.
    async fn status(
        &self,
        stage: Stage,
        id: &ClientDownloadId,
    ) -> Result<Option<DownloadStatus>, Stop> {
        let Some(client) = &self.inner.plugins.download_client else {
            return Err(Stop {
                part_state: PartState::NeedsHelp,
                step: NewStepResult::new(
                    stage,
                    "download client",
                    StepOutcome::Failed,
                    "no download client configured",
                ),
            });
        };
        match client.status(id).await {
            Ok(status) => Ok(Some(status)),
            Err(error) if error.kind == ErrorKind::Unavailable => {
                tracing::warn!(%error, "download client unavailable; retrying");
                Ok(None)
            }
            Err(error) => Err(Stop {
                part_state: PartState::Missing,
                step: NewStepResult::new(
                    stage,
                    "download client",
                    StepOutcome::Failed,
                    error.to_string(),
                ),
            }),
        }
    }

    /// Process, Place and Announce, run again from the top after a restart: the
    /// Workspace is rebuilt from the Download, which the client still holds.
    async fn process_and_place(
        &self,
        job: &Job,
        want: &Want,
        part: Part,
        release_name: Option<&str>,
        id: &ClientDownloadId,
    ) -> Option<Transition> {
        let status = match self.status(Stage::Process, id).await {
            Ok(status) => status?,
            Err(stop) => return Some(stopped(stop)),
        };
        let workspace_dir = self.inner.settings.workspace_dir.join(job.id.to_string());
        // Never remove anything in shadow mode, and never without a Profile that upgrades:
        // the old file may be one the scan adopted.
        let retire = !job.shadow
            && self
                .inner
                .plugins
                .profiles
                .get(&want.profile_id)
                .is_ok_and(|profile| profile.upgrade.allowed);
        let result = self
            .place(
                &workspace_dir,
                &want.title,
                &want.library_id,
                part,
                release_name,
                status.files,
            )
            .await
            .map(|transition| Transition {
                retire,
                ..transition
            });
        if !self.inner.plugins.processors.is_empty() {
            remove_dir(workspace_dir).await;
        }
        Some(match result {
            Ok(transition) => transition,
            Err(steps) => ended(Stage::Place, JobState::Failed, PartState::NeedsHelp, steps),
        })
    }

    /// `Err` holds the step results up to the one that gave up.
    async fn place(
        &self,
        workspace_dir: &Path,
        title: &Title,
        library_id: &LibraryId,
        part: Part,
        release_name: Option<&str>,
        files: Vec<DownloadFile>,
    ) -> Result<Transition, Vec<NewStepResult>> {
        let plugins = &self.inner.plugins;
        let mut steps = Vec::new();
        let files = if plugins.processors.is_empty() {
            files
        } else {
            let mut workspace = match self.workspace(workspace_dir, files).await {
                Ok(workspace) => workspace,
                Err(error) => {
                    steps.push(failed(Stage::Process, "workspace", error));
                    return Err(steps);
                }
            };
            for processor in &plugins.processors {
                let step = format!("processor {}", processor.name);
                match processor.plugin.process(&mut workspace).await {
                    Ok(()) => steps.push(NewStepResult::new(
                        Stage::Process,
                        step,
                        StepOutcome::Ok,
                        "done",
                    )),
                    Err(error) => {
                        steps.push(failed(Stage::Process, step, error));
                        return Err(steps);
                    }
                }
            }
            workspace.files
        };
        let matches = plugins
            .matcher
            .match_files(title, std::slice::from_ref(&part), &files);
        let Some(file) = matches.into_iter().find(|m| m.part_id == part.id) else {
            steps.push(NewStepResult::new(
                Stage::Place,
                "matcher",
                StepOutcome::Failed,
                format!("no file of {} matched the Part", files.len()),
            ));
            return Err(steps);
        };
        steps.push(NewStepResult::new(
            Stage::Place,
            "matcher",
            StepOutcome::Ok,
            file.path.display().to_string(),
        ));
        let library = self.inner.libraries.borrow().get(library_id).cloned();
        let Some(library) = library else {
            steps.push(NewStepResult::new(
                Stage::Place,
                "library",
                StepOutcome::Failed,
                format!("no Library {library_id} in config"),
            ));
            return Err(steps);
        };
        // The Release names quality and edition better than a file inside it.
        let parser = bowerbird_parser::for_kind(title.kind);
        let parsed = match release_name {
            Some(name) => parser.parse(name),
            None => parser.parse(&file.path.file_name().unwrap_or_default().to_string_lossy()),
        };
        let extension = file.path.extension().and_then(|e| e.to_str());
        let placed_path = match extension {
            Some(extension) => {
                naming::placed_path(&library.naming, title, &part, &parsed, extension)
                    .map_err(|error| error.to_string())
            }
            None => Err(format!("{} has no extension", file.path.display())),
        };
        let placed_path = match placed_path {
            Ok(path) => path,
            Err(reason) => {
                steps.push(NewStepResult::new(
                    Stage::Place,
                    "naming",
                    StepOutcome::Failed,
                    reason,
                ));
                return Err(steps);
            }
        };
        let destination = DestinationPath::new(library.path.join(placed_path.as_str()));
        let placed = match plugins
            .placer
            .place(
                SourcePath::new(&file.path),
                destination,
                library.storage.methods(),
            )
            .await
        {
            Ok(placed) => placed,
            Err(error) => {
                steps.push(failed(Stage::Place, "placer", error));
                return Err(steps);
            }
        };
        steps.push(NewStepResult::new(
            Stage::Place,
            "placer",
            StepOutcome::Ok,
            format!("{placed_path} by {}, {} bytes", placed.method, placed.bytes),
        ));
        let media_file = NewMediaFile {
            part_id: part.id,
            library_id: library_id.clone(),
            path: placed_path,
            bytes: placed.bytes,
            quality: parsed.quality,
            revision: parsed.revision,
        };
        let part = Part {
            state: PartState::Available,
            ..part
        };
        steps.push(NewStepResult::new(
            Stage::Announce,
            "event log",
            StepOutcome::Ok,
            "part_available",
        ));
        Ok(Transition {
            stage: Stage::Announce,
            state: JobState::Succeeded,
            part_state: PartState::Available,
            release: None,
            client_download_id: None,
            steps,
            event: Some(Event::PartAvailable {
                title: title.clone(),
                part,
            }),
            media_file: Some(media_file),
            retire: false,
        })
    }

    /// A copy of the Download's files that shares blocks where the filesystem can, by the
    /// Placer, keeping their layout below the deepest directory they share.
    async fn workspace(
        &self,
        dir: &Path,
        files: Vec<DownloadFile>,
    ) -> Result<Workspace, OperationError> {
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
                    &self.inner.settings.workspace_methods(),
                )
                .await?;
            copies.push(DownloadFile {
                path: target,
                bytes: file.bytes,
            });
        }
        Ok(Workspace {
            dir: dir.to_path_buf(),
            files: copies,
        })
    }
}

impl Engine {
    /// The row already says replaced; a file left behind is logged, not retried.
    async fn remove(&self, file: MediaFile) {
        let library = self.inner.libraries.borrow().get(&file.library_id).cloned();
        let Some(library) = library else {
            tracing::warn!(library_id = %file.library_id, path = %file.path,
                "a replaced media file's Library is not in config; file left in place");
            return;
        };
        let path = library.path.join(file.path.as_str());
        match tokio::fs::remove_file(&path).await {
            Ok(()) => tracing::info!(path = %path.display(), "removed a replaced media file"),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "removing a replaced media file");
            }
        }
    }
}

/// A show's Part by its season and number, or a daily show's by its air date: what
/// release names give for it.
fn search_query(title: &Title, part: &Part) -> SearchQuery {
    let daily = title.kind == Kind::DailyShow && part.release_dates.air.is_some();
    SearchQuery {
        kind: title.kind,
        name: title.name.clone(),
        year: title.year,
        ids: title.ids.clone(),
        season: part.season.filter(|_| !daily),
        number: part.number.filter(|_| !daily),
        air_date: part.release_dates.air.clone().filter(|_| daily),
    }
}

/// The Part's newest live media file, as an upgrade is measured against it.
fn on_disk(
    connection: &rusqlite::Connection,
    part_id: bowerbird_core::id::PartId,
) -> Result<Option<OnDisk>, StoreError> {
    let newest = media_file::live(connection, part_id)?.into_iter().next();
    Ok(newest.map(|file| OnDisk {
        quality: file.quality,
        revision: file.revision,
    }))
}

/// Why a running Job stops at this Step boundary, if it does. A paused Want only waits.
fn stop_reason(want: WantState, part: PartState) -> Option<&'static str> {
    if want == WantState::Cancelled {
        Some("want cancelled")
    } else if part == PartState::Skipped {
        Some("the Part left the Want's Scope")
    } else {
        None
    }
}

fn judged_step(judged: &Judged) -> NewStepResult {
    let mut step = NewStepResult::new(
        Stage::Decide,
        "rule chain",
        judged.outcome,
        judged.reason.clone(),
    );
    step.release_name = Some(judged.release.name.clone());
    step.detail = judged
        .decision
        .as_ref()
        .and_then(|d| serde_json::to_value(&d.rules).ok());
    step
}

fn failed(stage: Stage, step: impl Into<String>, error: OperationError) -> NewStepResult {
    NewStepResult::new(stage, step, StepOutcome::Failed, error.to_string())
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
        event: None,
        media_file: None,
        retire: false,
    }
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

async fn remove_dir(dir: PathBuf) {
    if let Err(error) = tokio::fs::remove_dir_all(&dir).await
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(dir = %dir.display(), %error, "removing a Workspace");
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
