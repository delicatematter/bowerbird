use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::id::{PartId, ProfileId, TitleId, WantId};
use bowerbird_core::plugin::{
    ClientDownloadId, DestinationPath, DownloadFile, DownloadProgress, DownloadState,
    DownloadStatus, Processed, RemoveFiles, SearchQuery, SourcePath, TitleQuery, Workspace,
};
use bowerbird_core::{
    ErrorKind, Event, EventBus, Kind, KindReceiver, Library, OperationError, Part, PartState,
    Profile, Release, Title, Want, WantState, date,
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
use crate::schedule::{self, LastRefresh, Pacer, PastJob, Pick};
use crate::verify;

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
    /// This process's last refresh of each show.
    refreshed: Mutex<HashMap<WantId, LastRefresh>>,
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
        let intervals = self.inner.settings.refresh_intervals();
        let shows = self.inner.store.call(|c| want::matched_shows(c)).await?;
        let mut refreshed = self.inner.refreshed.lock().await;
        refreshed.retain(|id, _| shows.iter().any(|want| want.id == *id));
        let due = schedule::due(
            now,
            shows.into_iter().map(|want| {
                let at = schedule::refresh_due_at(refreshed.get(&want.id).copied(), intervals);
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
    /// at every spacing, keeping the status it last learned.
    async fn refresh_show(&self, want: Want, now: i64) -> Result<(), StoreError> {
        let want_id = want.id;
        self.inner
            .refreshed
            .lock()
            .await
            .entry(want_id)
            .or_insert(LastRefresh {
                at: now,
                status: None,
            })
            .at = now;
        let metadata = match self
            .inner
            .plugins
            .metadata_source
            .lookup(want.title.kind, &want.title.ids)
            .await
        {
            Ok(metadata) => {
                if let Some(last) = self.inner.refreshed.lock().await.get_mut(&want_id) {
                    last.status = metadata.status;
                }
                metadata
            }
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
        let settings = &self.inner.settings;
        let backoff = settings.search_backoff();
        let (missing, available, history, titles) = self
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
                let mut titles = HashMap::new();
                for wanted in &missing {
                    let title_id = wanted.part.title_id;
                    if let Entry::Vacant(entry) = titles.entry(title_id) {
                        let kind = want::title(c, title_id)?.kind;
                        entry.insert((kind, want::parts(c, title_id)?));
                    }
                }
                Ok((missing, available, job::history(c, &parts)?, titles))
            })
            .await?;
        let jobs = |id: PartId| history.get(&id).map_or(&[][..], Vec::as_slice);
        let due = schedule::search_queue(
            now,
            missing.into_iter().map(|wanted| {
                let fresh = settings.fresh(wanted.part.release_dates.out_day());
                let at = schedule::search_due_at(jobs(wanted.part.id), backoff, fresh);
                (wanted, at)
            }),
            available.into_iter().map(|(on_disk, wanted)| {
                let at =
                    self.upgrade_due_at(&wanted.profile_id, on_disk.as_ref(), jobs(wanted.part.id));
                (wanted, at)
            }),
        );
        let starts = job_starts(&due, &titles);
        let taken = pacer.take(now, starts.len());
        drop(pacer);
        if taken == 0 {
            return Ok(());
        }
        let starts: Vec<(WantId, Vec<PartId>)> = starts.into_iter().take(taken).collect();
        let shadow = self.inner.settings.shadow;
        let started = self
            .inner
            .store
            .call(move |c| {
                let mut started = 0;
                for (want_id, parts) in starts {
                    started += job::start(c, want_id, &[parts], shadow)?.len();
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
            .then(|| schedule::search_due_at(jobs, backoff, None))
            .flatten()
    }

    /// Starts a Job for each `missing` Part, or each whole missing season, and for each
    /// `available` Part below its Profile's cutoff. Parts outside the Scope are `skipped`.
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
        let mut groups = schedule::search_groups(want.title.kind, &parts, &missing);
        // Asked for, so the upgrade interval doesn't apply.
        if let Ok(profile) = self.inner.plugins.profiles.get(&want.profile_id) {
            for (part_id, file) in on_disk {
                if file.is_some_and(|file| bowerbird_rules::below_cutoff(&profile, &file)) {
                    groups.push(vec![part_id]);
                }
            }
        }
        let jobs = self
            .inner
            .store
            .call(move |connection| job::start(connection, want_id, &groups, shadow))
            .await?;
        if !jobs.is_empty() {
            self.inner.wake.notify_one();
        }
        Ok(jobs)
    }

    async fn advance(&self, running: &JobRow) -> Result<Advanced, StoreError> {
        let job = &running.job;
        let want_id = job.want_id;
        let (want, parts) = self
            .inner
            .store
            .call(move |c| {
                let want = want::get(c, want_id)?;
                let parts = want::parts(c, want.title.id)?;
                Ok((want, parts))
            })
            .await?;
        let held: Vec<Part> = parts
            .iter()
            .filter(|part| job.part_ids.contains(&part.id))
            .cloned()
            .collect();
        let stop = stop_reason(want.state, &held);
        let transition = match (stop, job.stage, &running.release, &job.client_download_id) {
            (Some(reason), ..) => self.cancel(job, reason).await,
            _ if want.state == WantState::Paused => return Ok(Advanced::Waiting),
            (_, Stage::Search | Stage::Decide, _, _) => {
                Some(self.search_and_decide(job, &want, &held, parts).await)
            }
            (_, Stage::Fetch, Some(release), None) => self.fetch(job, &want, &held, release).await,
            (_, Stage::Fetch, _, Some(id)) => self.watch(job, id).await,
            (_, Stage::Process | Stage::Place | Stage::Announce, release, Some(id)) => {
                let release_name = release.as_ref().map(|r| r.name.as_str());
                self.process_and_place(job, &want, held, release_name, id)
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
        for event in applied.events {
            self.inner.bus.publish(event);
        }
        for file in applied.retired {
            self.remove(file).await;
        }
        Ok(Advanced::Moved)
    }

    /// Run again from the top after a restart: searching twice is harmless, and the step
    /// results of a half-done run were never written.
    async fn search_and_decide(
        &self,
        job: &Job,
        want: &Want,
        held: &[Part],
        parts: Vec<Part>,
    ) -> Transition {
        let plugins = &self.inner.plugins;
        let title = &want.title;
        let query = search_query(title, held, &parts);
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
        let available: Vec<PartId> = parts
            .iter()
            .filter(|part| part.state == PartState::Available)
            .map(|part| part.id)
            .collect();
        let read = self
            .inner
            .store
            .call(move |c| {
                let mut files = HashMap::new();
                let mut sharing = HashMap::new();
                for part_id in available {
                    let Some(file) = media_file::live(c, part_id)?.into_iter().next() else {
                        continue;
                    };
                    let others = media_file::sharing(c, &file)?;
                    if !others.is_empty() {
                        sharing.insert(part_id, others);
                    }
                    files.insert(
                        part_id,
                        OnDisk {
                            quality: file.quality,
                            revision: file.revision,
                        },
                    );
                }
                Ok((files, sharing))
            })
            .await;
        let (on_disk, sharing) = match read {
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
        let (decide_title, job_parts) = (title.clone(), job.part_ids.clone());
        let all_parts = parts.clone();
        // Script Rules are CPU-bound up to their wall-time limit.
        let decided = tokio::task::spawn_blocking(move || {
            let wanted = Wanted {
                title: &decide_title,
                job_parts: &job_parts,
                parts: &parts,
                on_disk: &on_disk,
                sharing: &sharing,
            };
            decide::decide(parser, &profile, &chain, &wanted, releases)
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
                parts: Some(chosen.held.clone()),
                ..ended(Stage::Decide, JobState::Shadowed, PartState::Missing, steps)
            };
        }
        steps.push(choose);
        let event = Event::ReleaseChosen {
            job_id: job.id,
            want: want.clone(),
            parts: all_parts
                .into_iter()
                .filter(|part| chosen.held.contains(&part.id))
                .collect(),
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
        }
    }

    /// A crash between `add` and the write below adds the Release again on restart; a
    /// torrent client sees the same info hash and keeps one.
    async fn fetch(
        &self,
        job: &Job,
        want: &Want,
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
        match client.add(release).await {
            Ok(id) => {
                let mut step = NewStepResult::new(
                    Stage::Fetch,
                    "download client",
                    StepOutcome::Ok,
                    format!("added as {id}"),
                );
                step.release_name = Some(release.name.clone());
                let event = Event::ReleaseGrabbed {
                    job_id: job.id,
                    want: want.clone(),
                    parts: held
                        .iter()
                        .map(|part| Part {
                            state: PartState::Downloading,
                            ..part.clone()
                        })
                        .collect(),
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

    /// Keeps the Download's progress on its Parts while it runs: a store write per poll.
    async fn watch(&self, job: &Job, id: &ClientDownloadId) -> Option<Transition> {
        let status = match self.status(Stage::Fetch, id).await {
            Ok(status) => status?,
            Err(stop) => return Some(stopped(stop)),
        };
        if matches!(
            status.state,
            DownloadState::Queued | DownloadState::Downloading | DownloadState::Paused
        ) {
            let progress = DownloadProgress::new(id.clone(), job.part_ids.clone(), &status);
            let written = self
                .inner
                .store
                .call(move |c| want::set_download(c, &progress))
                .await;
            if let Err(error) = written {
                tracing::warn!(job_id = %job.id, %error, "keeping Download progress");
            }
        }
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
                events: Vec::new(),
                parts: None,
                media_files: Vec::new(),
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
    /// it. Safe: placing ends a Job, so a running one has placed nothing,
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
        held: Vec<Part>,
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
        let profile = self.inner.plugins.profiles.get(&want.profile_id).ok();
        let retire = !job.shadow && profile.as_ref().is_some_and(|p| p.upgrade.allowed);
        let result = self
            .place(
                &workspace_dir,
                want,
                profile.as_ref(),
                held.clone(),
                release_name,
                status.files,
            )
            .await
            .map(|mut transition| {
                let placed: Vec<Part> = held
                    .into_iter()
                    .filter(|part| {
                        transition
                            .media_files
                            .iter()
                            .any(|file| file.part_id == part.id)
                    })
                    .map(|part| Part {
                        state: PartState::Available,
                        ..part
                    })
                    .collect();
                if !placed.is_empty() {
                    transition.events.insert(
                        0,
                        Event::ReleasePlaced {
                            job_id: job.id,
                            want: want.clone(),
                            parts: placed,
                            release_name: release_name.map(str::to_owned),
                        },
                    );
                }
                Transition {
                    retire,
                    ..transition
                }
            });
        remove_dir(workspace_dir).await;
        Some(match result {
            Ok(transition) => transition,
            Err(steps) => ended(Stage::Place, JobState::Failed, PartState::NeedsHelp, steps),
        })
    }

    /// Places each matched video once and records it for every Part it holds. Ends well
    /// only when every held Part still wanted has a file. `Err` holds the step results up
    /// to a Step that gave up on all of them.
    async fn place(
        &self,
        workspace_dir: &Path,
        want: &Want,
        profile: Option<&Profile>,
        held: Vec<Part>,
        release_name: Option<&str>,
        files: Vec<DownloadFile>,
    ) -> Result<Transition, Vec<NewStepResult>> {
        let (title, library_id) = (&want.title, &want.library_id);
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
            let mut workspace = match self.workspace(workspace_dir, copied).await {
                Ok(files) => Workspace {
                    dir: workspace_dir.to_path_buf(),
                    files,
                    download,
                },
                Err(error) => {
                    steps.push(failed(Stage::Process, "workspace", error));
                    return Err(steps);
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
                            reason,
                        ));
                        return Ok(refused(Stage::Process, steps));
                    }
                    Err(error) => {
                        steps.push(failed(Stage::Process, step, error));
                        return Err(steps);
                    }
                }
            }
            workspace.files
        };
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
            let checked = match plugins.container_reader.read(&path).await {
                Ok(None) => None,
                Ok(Some(container)) => Some(
                    verify::verify(title.kind, &container, parsed.quality, profile)
                        .map(|v| (v.quality, v.reason)),
                ),
                Err(error) => Some(Err(format!("unreadable: {}", error.message))),
            };
            let file_name = path.file_name().unwrap_or_default().to_string_lossy();
            match checked {
                None => {}
                Some(Ok((quality, reason))) => {
                    parsed.quality = quality;
                    steps.push(NewStepResult::new(
                        Stage::Place,
                        "verify",
                        StepOutcome::Ok,
                        format!("{file_name}: {reason}"),
                    ));
                }
                Some(Err(reason)) => {
                    steps.push(NewStepResult::new(
                        Stage::Place,
                        "verify",
                        StepOutcome::Rejected,
                        format!("{file_name}: {reason}"),
                    ));
                    return Ok(refused(Stage::Place, steps));
                }
            }
            verified.push((path, parts, parsed));
        }
        let mut media_files = Vec::new();
        let mut events = Vec::new();
        for (path, parts, parsed) in verified {
            let placed_path = match path.extension().and_then(|e| e.to_str()) {
                // A multi-episode file is named for its first episode.
                Some(extension) => {
                    naming::placed_path(&library.naming, title, parts[0], &parsed, extension)
                        .map_err(|error| error.to_string())
                }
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
            let destination = DestinationPath::new(library.path.join(placed_path.as_str()));
            let placed = match plugins
                .placer
                .place(
                    SourcePath::new(&path),
                    destination,
                    library.storage.methods(),
                )
                .await
            {
                Ok(placed) => placed,
                Err(error) => {
                    steps.push(failed(Stage::Place, "placer", error));
                    continue;
                }
            };
            steps.push(NewStepResult::new(
                Stage::Place,
                "placer",
                StepOutcome::Ok,
                format!("{placed_path} by {}, {} bytes", placed.method, placed.bytes),
            ));
            for part in parts {
                media_files.push(NewMediaFile {
                    part_id: part.id,
                    library_id: library_id.clone(),
                    path: placed_path.clone(),
                    bytes: placed.bytes,
                    quality: parsed.quality,
                    revision: parsed.revision,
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
        let without: Vec<String> = wanted
            .iter()
            .filter(|part| !media_files.iter().any(|file| file.part_id == part.id))
            .map(decide::label)
            .collect();
        if !without.is_empty() {
            let reason = match wanted.as_slice() {
                [_] => format!("no file of {} matched the Part", files.len()),
                _ => format!("no file placed for {}", without.join(", ")),
            };
            steps.push(NewStepResult::new(
                Stage::Place,
                "matcher",
                StepOutcome::Failed,
                reason,
            ));
            if media_files.is_empty() {
                return Err(steps);
            }
            // The placed Parts are recorded and go `available`; the rest need help.
            return Ok(Transition {
                media_files,
                events,
                ..ended(Stage::Place, JobState::Failed, PartState::NeedsHelp, steps)
            });
        }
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
            events,
            parts: None,
            media_files,
            retire: false,
        })
    }

    /// A copy of the files that shares blocks where the filesystem can, by the Placer,
    /// keeping their layout below the deepest directory they share.
    async fn workspace(
        &self,
        dir: &Path,
        files: Vec<DownloadFile>,
    ) -> Result<Vec<DownloadFile>, OperationError> {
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
                    &self.inner.settings.workspace_methods(),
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

/// A show's Part by its season and number, a daily show's by its air date, an anime's
/// by its absolute number too: what release names give for it. Several `held` Parts are
/// one season (`schedule::search_groups`), asked for whole. `parts` are all the Title's.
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

/// Due Parts as Jobs to start, in queue order: a Want's missing Parts grouped by
/// `schedule::search_groups`, the rest alone.
fn job_starts(
    due: &[WantedPart],
    titles: &HashMap<TitleId, (Kind, Vec<Part>)>,
) -> Vec<(WantId, Vec<PartId>)> {
    type Key = (WantId, TitleId, PartState);
    let key = |wanted: &WantedPart| (wanted.want_id, wanted.part.title_id, wanted.part.state);
    let mut buckets: Vec<(Key, Vec<PartId>)> = Vec::new();
    for wanted in due {
        match buckets.iter_mut().find(|(k, _)| *k == key(wanted)) {
            Some((_, ids)) => ids.push(wanted.part.id),
            None => buckets.push((key(wanted), vec![wanted.part.id])),
        }
    }
    let grouped: Vec<(Key, Vec<Vec<PartId>>)> = buckets
        .into_iter()
        .map(|((want_id, title_id, state), ids)| {
            let groups = match titles.get(&title_id) {
                Some((kind, parts)) if state == PartState::Missing => {
                    schedule::search_groups(*kind, parts, &ids)
                }
                _ => ids.iter().map(|id| vec![*id]).collect(),
            };
            ((want_id, title_id, state), groups)
        })
        .collect();
    let mut starts: Vec<(WantId, Vec<PartId>)> = Vec::new();
    for wanted in due {
        let Some((_, groups)) = grouped.iter().find(|(k, _)| *k == key(wanted)) else {
            continue;
        };
        let group = groups.iter().find(|group| group.contains(&wanted.part.id));
        if let Some(group) = group
            && !starts.iter().any(|(_, started)| started == group)
        {
            starts.push((wanted.want_id, group.clone()));
        }
    }
    starts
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

/// Why a running Job stops at this Step boundary, if it does. A paused Want only waits,
/// and a Job goes on while any Part it holds is still in the Scope.
fn stop_reason(want: WantState, held: &[Part]) -> Option<&'static str> {
    if want == WantState::Cancelled {
        Some("want cancelled")
    } else if held.iter().all(|part| part.state == PartState::Skipped) {
        Some("every Part it holds left the Want's Scope")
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
        events: Vec::new(),
        parts: None,
        media_files: Vec::new(),
        retire: false,
    }
}

/// The Release cannot give its Parts what it claimed, so they are searched again. Nothing
/// keeps the next search from choosing it again until #145 lands.
fn refused(stage: Stage, steps: Vec<NewStepResult>) -> Transition {
    ended(stage, JobState::Failed, PartState::Missing, steps)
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
