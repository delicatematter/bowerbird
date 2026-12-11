use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::id::{LibraryId, WantId};
use bowerbird_core::plugin::{
    ClientDownloadId, DestinationPath, DownloadFile, DownloadState, DownloadStatus, SearchQuery,
    SourcePath, Workspace,
};
use bowerbird_core::{
    ErrorKind, Event, EventBus, KindReceiver, Library, OperationError, Part, PartState, Release,
    Title, Want, WantState,
};
use bowerbird_store::{Store, StoreError, want};
use tokio::sync::Notify;

use crate::decide::{self, Judged};
use crate::engine_settings::EngineSettings;
use crate::job::{self, Job, JobRow, JobState, NewStepResult, Stage, StepOutcome, Transition};
use crate::plugins::Plugins;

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

    /// Starts a Job for each `missing` Part in the Want's scope.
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
        let missing: Vec<_> = parts
            .iter()
            .filter(|part| want.scope.covers(part) && part.state == PartState::Missing)
            .map(|part| part.id)
            .collect();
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
        let transition = match (job.stage, &running.release, &job.client_download_id) {
            _ if want.state == WantState::Paused => return Ok(Advanced::Waiting),
            (stage, _, _) if want.state == WantState::Cancelled => Some(stopped(Stop {
                part_state: PartState::Missing,
                step: NewStepResult::new(stage, "want", StepOutcome::Failed, "want cancelled"),
            })),
            (Stage::Search | Stage::Decide, _, _) => Some(self.search_and_decide(job, &want).await),
            (Stage::Fetch, Some(release), None) => self.fetch(release).await,
            (Stage::Fetch, _, Some(id)) => self.watch(id).await,
            (Stage::Process | Stage::Place | Stage::Announce, _, Some(id)) => {
                self.process_and_place(job, &want, part, id).await
            }
            (stage, _, _) => Some(stopped(Stop {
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
        let logged = self
            .inner
            .store
            .call(move |c| job::apply(c, &job, transition))
            .await?;
        if let Some(event) = logged {
            self.inner.bus.publish(event);
        }
        Ok(Advanced::Moved)
    }

    /// Run again from the top after a restart: searching twice is harmless, and the step
    /// results of a half-done run were never written.
    async fn search_and_decide(&self, job: &Job, want: &Want) -> Transition {
        let plugins = &self.inner.plugins;
        let title = &want.title;
        let query = SearchQuery {
            kind: title.kind,
            name: title.name.clone(),
            year: title.year,
            ids: title.ids.clone(),
        };
        let mut steps = Vec::new();
        let mut releases = Vec::new();
        for (id, indexer) in &plugins.indexers {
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
        if plugins.indexers.is_empty() {
            steps.push(NewStepResult::new(
                Stage::Search,
                "indexers",
                StepOutcome::Failed,
                "no Indexers configured",
            ));
        }
        let chain = match &plugins.rule_chains {
            Some(chains) => chains.rule_chain(&want.profile_id),
            None => Err(OperationError::new(
                ErrorKind::Unavailable,
                "no Rules are available to build a rule chain",
            )),
        };
        let chain = match chain {
            Ok(chain) => chain,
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
        let found = releases.len();
        let (judged, best) = decide::decide(plugins.parser.as_ref(), &chain, title, releases);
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
            format!("best of {found} Releases, score {}", chosen.score),
        );
        choose.release_name = Some(chosen.release.name.clone());
        if job.shadow {
            choose.reason.push_str("; shadow mode, not grabbed");
            steps.push(choose);
            return ended(Stage::Decide, JobState::Shadowed, PartState::Missing, steps);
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
        id: &ClientDownloadId,
    ) -> Option<Transition> {
        let status = match self.status(Stage::Process, id).await {
            Ok(status) => status?,
            Err(stop) => return Some(stopped(stop)),
        };
        let workspace_dir = self.inner.settings.workspace_dir.join(job.id.to_string());
        let result = self
            .place(
                &workspace_dir,
                &want.title,
                &want.library_id,
                part,
                status.files,
            )
            .await;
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
        let Some(matcher) = &plugins.matcher else {
            steps.push(NewStepResult::new(
                Stage::Place,
                "matcher",
                StepOutcome::Failed,
                "no Matcher configured",
            ));
            return Err(steps);
        };
        let matches = matcher.match_files(title, std::slice::from_ref(&part), &files);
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
        let destination = destination(&library, title, &file.path);
        let shown = destination.as_path().display().to_string();
        match plugins
            .placer
            .place(
                SourcePath::new(&file.path),
                destination,
                library.storage.methods(),
            )
            .await
        {
            Ok(placed) => steps.push(NewStepResult::new(
                Stage::Place,
                "placer",
                StepOutcome::Ok,
                format!("{shown} by {}, {} bytes", placed.method, placed.bytes),
            )),
            Err(error) => {
                steps.push(failed(Stage::Place, "placer", error));
                return Err(steps);
            }
        }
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
        })
    }

    /// A block-shared copy of the Download's files, by the Placer, keeping their layout
    /// below the deepest directory they share.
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
                    self.inner.settings.workspace_storage.methods(),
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

fn judged_step(judged: &Judged) -> NewStepResult {
    let mut step = NewStepResult::new(
        Stage::Decide,
        "rule chain",
        judged.outcome,
        judged.reason.clone(),
    );
    step.release_name = Some(judged.release.name.clone());
    step.detail = serde_json::to_value(&judged.decisions).ok();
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

/// `<library>/<Name> (<year>)/<Name> (<year>).<ext>`, Plex and Jellyfin's film layout.
/// Stands in until a Library carries its own naming scheme.
fn destination(library: &Library, title: &Title, file: &Path) -> DestinationPath {
    let name: String = title
        .name
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | '\0') {
                '-'
            } else {
                c
            }
        })
        .collect();
    let name = name.trim();
    // A name of "", "." or ".." would resolve outside its folder or the Library.
    let name = if name.chars().all(|c| c == '.') {
        format!("title-{}", title.id)
    } else {
        name.to_owned()
    };
    let folder = match title.year {
        Some(year) => format!("{name} ({year})"),
        None => name,
    };
    let file_name = match file.extension() {
        Some(extension) => format!("{folder}.{}", extension.to_string_lossy()),
        None => folder.clone(),
    };
    DestinationPath::new(library.path.join(&folder).join(file_name))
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
    use bowerbird_core::id::TitleId;
    use bowerbird_core::{ExternalIds, Kind, Storage};

    #[test]
    fn films_go_in_a_folder_named_like_the_file() {
        let library = Library {
            path: PathBuf::from("/films"),
            naming: Default::default(),
            storage: Storage::default(),
        };
        let title = Title {
            id: TitleId::new(1),
            kind: Kind::Film,
            name: "Face/Off".into(),
            year: Some(1997),
            ids: ExternalIds::default(),
        };
        let destination = destination(&library, &title, Path::new("/dl/x/face.off.mkv"));
        assert_eq!(
            destination.as_path(),
            Path::new("/films/Face-Off (1997)/Face-Off (1997).mkv")
        );
        for name in ["..", ".", "  "] {
            let title = Title {
                name: name.into(),
                year: None,
                ..title.clone()
            };
            let placed = super::destination(&library, &title, Path::new("/dl/x.mkv"));
            assert_eq!(
                placed.as_path(),
                Path::new("/films/title-1/title-1.mkv"),
                "{name:?}"
            );
        }
    }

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
