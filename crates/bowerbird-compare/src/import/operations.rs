use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::pin::pin;
use std::sync::Arc;

use bowerbird_core::id::{MediaPathId, ProfileId};
use bowerbird_core::store::{Store, event_log};
use bowerbird_core::{
    CallContext, ErrorKind, Event, EventBus, NoInput, Nudge, Operation, OperationError, Registry,
    RegistryError, date,
};
use bowerbird_http::{HttpClient, RateLimit, RateLimitKey};
use bowerbird_library::{LibraryConfig, media_file, media_path_storage};
use bowerbird_rules::Profiles;
use futures::StreamExt;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::import::arr::{ApiKey, Arr, ArrAccess, Listed};
use crate::import::import_item::{
    ImportCounts, Mapped, MediaPaths, SkippedItem, Upgrades, find_files, import_item, want_scope,
};
use crate::import::import_source::ImportSource;
use crate::import::monitored::{FileCutoff, SourceFile, SourceItem};
use crate::import::root_folder::{RootFolderFound, RootFolders};
use crate::import::source_profile::ProfileMapped;

/// Radarr and Sonarr are the person's own, on their network: each call is a local database
/// read, so they are paced far above an Indexer.
pub(crate) const RATE_LIMIT: RateLimit = RateLimit::per_minute(1800, 30);

/// Files under no Media path an answer lists; the count covers them all.
const LISTED: usize = 20;

/// A Nudge after this many items, so a page shows progress without a call per item.
const NUDGE_EVERY: u32 = 10;

pub fn register(registry: &mut Registry, importer: &Importer) -> Result<(), RegistryError> {
    registry
        .register(ImportCheck(Arc::clone(&importer.0)))?
        .register(ImportRun(Arc::clone(&importer.0)))?
        .register(ImportGet(Arc::clone(&importer.0)))?;
    Ok(())
}

/// The Import, shared by its operations and Shadow's Compare poller.
#[derive(Clone)]
pub struct Importer(Arc<Shared>);

impl Importer {
    pub fn new(
        http: &HttpClient,
        store: &Store,
        bus: &EventBus,
        profiles: &Profiles,
        library_config: &LibraryConfig,
    ) -> Self {
        for source in [ImportSource::Radarr, ImportSource::Sonarr] {
            http.set_rate_limit(
                &RateLimitKey::Import(source.display_name()),
                Some(RATE_LIMIT),
            );
        }
        Self(Arc::new(Shared {
            http: http.clone(),
            store: store.clone(),
            bus: bus.clone(),
            profiles: profiles.clone(),
            library_config: library_config.clone(),
            state: Mutex::default(),
        }))
    }

    /// Runs it to the end as Bowerbird, naming no one; refused while one runs. With the
    /// cutoff of each file read, for Compare.
    pub async fn run(
        &self,
        input: ImportInput,
    ) -> Result<(ImportState, Vec<FileCutoff>), OperationError> {
        let (arrs, profile_id, _) = self.0.claim(input).await?;
        let cutoffs = Arc::clone(&self.0).run(arrs, profile_id, None).await;
        Ok((self.0.state.lock().await.clone(), cutoffs))
    }

    /// [`Self::run`] over only the films and shows added there at or after `since`, Unix
    /// seconds. None when nothing was: then no run starts, and `import_get` keeps the last.
    /// A part read gives no cutoffs: Compare keeps only a whole read's.
    pub async fn run_added(
        &self,
        input: ImportInput,
        since: i64,
    ) -> Result<Option<ImportState>, OperationError> {
        self.0.refuse_with_no_media_path()?;
        let (arrs, profile_id) = self.0.arrs(input)?;
        let mut sources = Vec::new();
        for (arr, root_folders) in arrs {
            let listed = arr.list().await?.added_since(since);
            if listed.len() > 0 {
                sources.push((arr, root_folders, listed));
            }
        }
        if sources.is_empty() {
            return Ok(None);
        }
        self.0.start().await?;
        self.0.count(&sources).await;
        Arc::clone(&self.0)
            .bring_in(Ok(sources), profile_id, None)
            .await;
        Ok(Some(self.0.state.lock().await.clone()))
    }
}

struct Shared {
    http: HttpClient,
    store: Store,
    bus: EventBus,
    profiles: Profiles,
    library_config: LibraryConfig,
    state: Mutex<ImportState>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportInput {
    /// Radarr's web address, e.g. `http://radarr:7878`: read for films.
    #[serde(default)]
    pub radarr_url: Option<String>,
    /// Radarr's Settings > General > API Key.
    #[serde(default)]
    #[schemars(extend("writeOnly" = true))]
    pub radarr_api_key: Option<ApiKey>,
    /// A Radarr root folder, as Radarr sees it, and the Media path its films go to; one not
    /// named takes the Media path at its own path.
    #[serde(default)]
    pub radarr_root_folders: BTreeMap<String, MediaPathId>,
    /// Sonarr's web address, e.g. `http://sonarr:8989`: read for shows.
    #[serde(default)]
    pub sonarr_url: Option<String>,
    /// Sonarr's Settings > General > API Key.
    #[serde(default)]
    #[schemars(extend("writeOnly" = true))]
    pub sonarr_api_key: Option<ApiKey>,
    /// As `radarr_root_folders`, for Sonarr's shows.
    #[serde(default)]
    pub sonarr_root_folders: BTreeMap<String, MediaPathId>,
    /// The Profile of what they monitor with no quality profile, or one allowing no
    /// resolution. Default: 4k-web, never the caller's New Want Profile.
    #[serde(default)]
    pub profile_id: Option<ProfileId>,
}

/// What one source holds.
#[derive(Debug, Clone, Default, Serialize, JsonSchema)]
pub struct SourceFound {
    /// Films or shows.
    pub titles: u32,
    pub files: u32,
    /// Monitored: gets its one Want.
    pub wanted: u32,
    /// Files under no Media path of the Library.
    pub outside: u32,
    /// Files under a Media path that may not be mounted: held, so not wanted.
    pub absent: u32,
    /// Its root folders by path.
    pub root_folders: Vec<RootFolderFound>,
    /// Its quality profiles in use, each with the Profile its items take.
    pub profiles: Vec<ProfileMapped>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ImportFound {
    pub radarr: Option<SourceFound>,
    pub sonarr: Option<SourceFound>,
}

/// The last run, or the one running.
#[derive(Debug, Clone, Default, Serialize, JsonSchema)]
pub struct ImportState {
    pub running: bool,
    /// So far while running; zero before the first run.
    pub counts: ImportCounts,
    /// The first files under no Media path, as their source gave them.
    pub outside: Vec<String>,
    /// The first films and shows left out, and why; `counts.skipped_by` has the totals.
    pub skipped: Vec<SkippedItem>,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    /// Why the run stopped short, its message led by the input field to fix.
    pub error: Option<OperationError>,
}

impl Shared {
    /// The sources given, each checked as far as it can be without a call.
    fn arrs(
        &self,
        input: ImportInput,
    ) -> Result<(Vec<(Arr, RootFolders)>, ProfileId), OperationError> {
        let profile_id = input
            .profile_id
            .unwrap_or_else(bowerbird_rules::default_profile);
        self.profiles
            .get(&profile_id)
            .map_err(|error| OperationError {
                kind: ErrorKind::InvalidInput,
                message: format!("profile_id: {}", error.message),
                ..error
            })?;
        let given = [
            (
                ImportSource::Radarr,
                input.radarr_url,
                input.radarr_api_key,
                input.radarr_root_folders,
            ),
            (
                ImportSource::Sonarr,
                input.sonarr_url,
                input.sonarr_api_key,
                input.sonarr_root_folders,
            ),
        ];
        let library = self.library_config.library();
        let mut arrs = Vec::new();
        for (source, url, api_key, root_folders) in given {
            if url.is_none() && api_key.is_none() {
                continue;
            }
            let access = ArrAccess {
                url: url.unwrap_or_default(),
                api_key: api_key.unwrap_or_default(),
            };
            let field = format!("{}_root_folders", source.as_str());
            let root_folders = RootFolders::of(library.as_ref(), root_folders, &field)?;
            arrs.push((Arr::new(source, access, self.http.clone())?, root_folders));
        }
        if arrs.is_empty() {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "give an address and API key for Radarr, Sonarr or both",
            ));
        }
        Ok((arrs, profile_id))
    }

    /// Marks a run started, refused while one runs.
    async fn claim(
        &self,
        input: ImportInput,
    ) -> Result<(Vec<(Arr, RootFolders)>, ProfileId, ImportState), OperationError> {
        self.refuse_with_no_media_path()?;
        let (arrs, profile_id) = self.arrs(input)?;
        let started = self.start().await?;
        Ok((arrs, profile_id, started))
    }

    /// An import makes Wants, so it is refused while the Library has no Media path (#2496).
    fn refuse_with_no_media_path(&self) -> Result<(), OperationError> {
        if media_path_storage::no_media_path_at_all(self.library_config.library().as_ref()) {
            return Err(OperationError::new(
                ErrorKind::Conflict,
                bowerbird_wants::want::NO_MEDIA_PATH_AT_ALL,
            ));
        }
        Ok(())
    }

    async fn start(&self) -> Result<ImportState, OperationError> {
        let mut state = self.state.lock().await;
        if state.running {
            return Err(
                OperationError::new(ErrorKind::Conflict, "an import is running")
                    .with_hint("import_get shows how far it is"),
            );
        }
        *state = ImportState {
            running: true,
            started_at: Some(date::timestamp(date::now_seconds())),
            ..ImportState::default()
        };
        let started = state.clone();
        drop(state);
        self.bus.nudge(Nudge::Import { running: true });
        Ok(started)
    }

    fn media_paths(&self) -> MediaPaths {
        MediaPaths::of(self.library_config.library().as_ref())
    }

    /// Each item in turn, in its own transaction: a run stopped part way keeps what it
    /// did, and running it again finishes the rest. The cutoff of each file read.
    async fn run(
        self: Arc<Self>,
        arrs: Vec<(Arr, RootFolders)>,
        profile_id: ProfileId,
        by: Option<String>,
    ) -> Vec<FileCutoff> {
        let listed = self.list(arrs).await;
        self.bring_in(listed, profile_id, by).await
    }

    /// The rest of a run once its sources are listed and counted.
    async fn bring_in(
        self: Arc<Self>,
        listed: Result<Vec<(Arr, RootFolders, Listed)>, OperationError>,
        profile_id: ProfileId,
        by: Option<String>,
    ) -> Vec<FileCutoff> {
        let media_paths = self.media_paths();
        let mut held_absent = BTreeMap::new();
        let mut cutoffs = Vec::new();
        let error = match listed {
            Ok(sources) => {
                let brought = self.bring_all(
                    sources,
                    &media_paths,
                    &profile_id,
                    by.as_deref(),
                    (&mut held_absent, &mut cutoffs),
                );
                brought.await
            }
            Err(failed) => Some(failed),
        };
        self.refuse_absent_paths(held_absent).await;
        let counts = {
            let mut state = self.state.lock().await;
            state.running = false;
            state.finished_at = Some(date::timestamp(date::now_seconds()));
            state.error = error;
            state.counts.clone()
        };
        let changed = counts.titles_added
            + counts.wants_added
            + counts.locked
            + counts.files_adopted
            + counts.files_moved
            + counts.tags_added;
        if changed > 0 {
            let event = Event::ImportFinished {
                by,
                films: counts.films,
                shows: counts.shows,
                titles_added: counts.titles_added,
                wants_added: counts.wants_added,
                titles_set: counts.locked,
                files_adopted: counts.files_adopted,
                files_outside: counts.files_outside,
                tags_added: counts.tags_added,
            };
            let logged = self
                .store
                .call(move |connection| event_log::append(connection, &event))
                .await;
            match logged {
                Ok(logged) => self.bus.publish(logged),
                Err(failed) => tracing::warn!(error = %failed, "logging import_finished failed"),
            }
        }
        self.bus.nudge(Nudge::Import { running: false });
        cutoffs
    }

    /// Every source's films or shows, counted before the slow part.
    async fn list(
        &self,
        arrs: Vec<(Arr, RootFolders)>,
    ) -> Result<Vec<(Arr, RootFolders, Listed)>, OperationError> {
        let mut sources = Vec::new();
        for (arr, root_folders) in arrs {
            let listed = arr.list().await?;
            sources.push((arr, root_folders, listed));
        }
        self.count(&sources).await;
        Ok(sources)
    }

    /// Counts the films and shows listed, before the slow part.
    async fn count(&self, sources: &[(Arr, RootFolders, Listed)]) {
        {
            let mut state = self.state.lock().await;
            for (arr, _, listed) in sources {
                match arr.source() {
                    ImportSource::Radarr => state.counts.films += count(listed.len()),
                    ImportSource::Sonarr => state.counts.shows += count(listed.len()),
                }
            }
        }
        self.bus.nudge(Nudge::Import { running: true });
    }

    /// Why it stopped short, if it did. `held_absent` counts, by Media path, the files
    /// held under one that may not be mounted; `cutoffs` gains each file's.
    async fn bring_all(
        &self,
        sources: Vec<(Arr, RootFolders, Listed)>,
        media_paths: &MediaPaths,
        profile_id: &ProfileId,
        by: Option<&str>,
        (held_absent, cutoffs): (&mut BTreeMap<MediaPathId, usize>, &mut Vec<FileCutoff>),
    ) -> Option<OperationError> {
        let in_paths = media_paths.clone();
        let absent = match tokio::task::spawn_blocking(move || in_paths.absent()).await {
            Ok(absent) => absent,
            Err(failed) => {
                return Some(OperationError::new(ErrorKind::Internal, failed.to_string()));
            }
        };
        for (arr, root_folders, listed) in sources {
            let profiles = listed.profiles();
            let mut items = pin!(arr.items(listed));
            while let Some(item) = items.next().await {
                let brought = match item {
                    Ok(mut item) => {
                        cutoffs.extend(FileCutoff::of(&item));
                        root_folders.pick_for(&mut item);
                        let source = item.quality_profile.and_then(|id| profiles.get(&id));
                        let upgrades = match source {
                            Some(source) if !source.upgrades => Upgrades::Off,
                            _ => Upgrades::On,
                        };
                        let mapped = Mapped {
                            profile_id: source
                                .and_then(|source| source.profile_id.as_ref())
                                .unwrap_or(profile_id),
                            upgrades,
                        };
                        let brought = self.bring(item, media_paths, &absent, mapped, by);
                        brought.await.map(|held| {
                            for media_path_id in held {
                                *held_absent.entry(media_path_id).or_default() += 1;
                            }
                        })
                    }
                    Err(failed) => Err(failed),
                };
                if let Err(stopped) = brought {
                    return Some(stopped);
                }
            }
        }
        None
    }

    /// The Media path of each of the item's files held under one that may not be mounted.
    async fn bring(
        &self,
        item: SourceItem,
        media_paths: &MediaPaths,
        absent: &BTreeSet<MediaPathId>,
        mapped: Mapped<'_>,
        by: Option<&str>,
    ) -> Result<Vec<MediaPathId>, OperationError> {
        let (media_paths, files) = (media_paths.clone(), item.files.clone());
        let absent = absent.clone();
        let located =
            tokio::task::spawn_blocking(move || find_files(&media_paths, &absent, &files))
                .await
                .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))?;
        let left_out = located.left_out();
        let (found, outside) = (located.found, located.outside);
        let held_absent: Vec<MediaPathId> = located.absent.into_iter().map(|(id, _)| id).collect();
        let (profile_id, upgrades) = (mapped.profile_id.clone(), mapped.upgrades);
        let by = by.map(str::to_owned);
        let (kind, name, year) = (item.kind, item.name.clone(), item.year);
        let paths = outside.iter().take(LISTED);
        let paths: Vec<String> = paths.map(|f| f.path.display().to_string()).collect();
        let files_outside = count(outside.len());
        let brought = self
            .store
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let brought = import_item(
                    &transaction,
                    &item,
                    &found,
                    &left_out,
                    Mapped {
                        profile_id: &profile_id,
                        upgrades,
                    },
                    by.as_deref(),
                )?;
                transaction.commit()?;
                Ok(brought)
            })
            .await?;
        for logged in brought.logged {
            self.bus.publish(logged);
        }
        let mut counts = brought.counts;
        counts.files_outside = files_outside;
        counts.files_not_found = located.not_found;
        counts.files_absent = count(held_absent.len());
        let done = {
            let mut state = self.state.lock().await;
            state.counts.add(&counts);
            state.counts.done += 1;
            let room = LISTED.saturating_sub(state.outside.len());
            state.outside.extend(paths.into_iter().take(room));
            if let Some(reason) = brought.skipped
                && state.skipped.len() < LISTED
            {
                state.skipped.push(SkippedItem {
                    kind,
                    name,
                    year,
                    reason,
                });
            }
            state.counts.done
        };
        if done % NUDGE_EVERY == 0 {
            self.bus.nudge(Nudge::Import { running: true });
        }
        Ok(held_absent)
    }

    /// Raises the scan's `scan_refused` Warning for each Media path the run held files under
    /// as not mounted, unless it reads mounted again by now.
    async fn refuse_absent_paths(&self, held_absent: BTreeMap<MediaPathId, usize>) {
        let Some(library) = self.library_config.library() else {
            return;
        };
        let ask_before_dropping_more_than = library.ask_before_dropping_more_than;
        for (media_path_id, held) in held_absent {
            let Some(path) = library.media_path(&media_path_id).map(|m| m.path.clone()) else {
                continue;
            };
            let id = media_path_id.clone();
            let refused = self
                .store
                .call(move |connection| {
                    let recorded = || media_file::live_paths(connection, &id).map(|p| p.len());
                    let recorded = || recorded().map(|recorded| recorded.max(held));
                    let Some(absent) = bowerbird_library::absent(&path, recorded)? else {
                        return Ok(Vec::new());
                    };
                    bowerbird_library::refuse_absent(
                        connection,
                        &id,
                        &path,
                        &absent,
                        ask_before_dropping_more_than,
                    )
                })
                .await;
            match refused {
                Ok(logged) => {
                    for event in logged {
                        self.bus.publish(event);
                    }
                }
                Err(failed) => {
                    tracing::warn!(media_path = %media_path_id, error = %failed, "raising scan_refused failed");
                }
            }
        }
    }
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

pub struct ImportCheck(Arc<Shared>);

impl Operation for ImportCheck {
    const NAME: &'static str = "import_check";
    const DESCRIPTION: &'static str = "Read a Radarr, a Sonarr or both and count what an \
        import would find: films or shows, files, those monitored that get a Want, \
        files under no Media path of the Library, each root folder with the Media path it matches, \
        and each quality profile in use with the Profile its items take, how they differ, and \
        whether the source upgrades them. \
        Changes nothing anywhere; the API key is used for this call only and never kept.";
    const READ_ONLY: bool = true;
    type Input = ImportInput;
    type Output = ImportFound;

    async fn call(
        &self,
        _: CallContext,
        input: ImportInput,
    ) -> Result<ImportFound, OperationError> {
        let (arrs, _) = self.0.arrs(input)?;
        let media_paths = self.0.media_paths();
        let in_paths = media_paths.clone();
        let absent = tokio::task::spawn_blocking(move || in_paths.absent())
            .await
            .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))?;
        let mut found = ImportFound {
            radarr: None,
            sonarr: None,
        };
        for (arr, root_folders) in arrs {
            let listed = arr.list().await?;
            let profiles = listed.profiles().into_values().filter(|p| p.titles > 0);
            let mut counts = SourceFound {
                titles: count(listed.len()),
                profiles: profiles.collect(),
                ..SourceFound::default()
            };
            let mut folders = Vec::new();
            let mut items = pin!(arr.items(listed));
            while let Some(item) = items.next().await {
                let item = item?;
                folders.extend(item.root_folder.clone());
                counts.files += count(item.files.len());
                let (mut outside, mut held_absent) = (0, 0);
                let left_out: Vec<SourceFile> = (item.files.iter())
                    .filter(|f| match media_paths.locate(&f.path) {
                        None => {
                            outside += 1;
                            true
                        }
                        Some((id, _)) if absent.contains(&id) => {
                            held_absent += 1;
                            true
                        }
                        Some(_) => false,
                    })
                    .cloned()
                    .collect();
                counts.outside += outside;
                counts.absent += held_absent;
                let held_inside = item.files.len() > left_out.len();
                counts.wanted += u32::from(want_scope(&item, &left_out, held_inside).is_some());
            }
            counts.root_folders = root_folders.found(folders.iter().map(PathBuf::as_path));
            match arr.source() {
                ImportSource::Radarr => found.radarr = Some(counts),
                ImportSource::Sonarr => found.sonarr = Some(counts),
            }
        }
        Ok(found)
    }
}

pub struct ImportRun(Arc<Shared>);

impl Operation for ImportRun {
    const NAME: &'static str = "import_run";
    const DESCRIPTION: &'static str = "Bring what a Radarr, a Sonarr or both hold into the \
        Library, once, writing nothing to them: each film and show becomes a Title with its \
        ids and tags, its root folder's Media path its pick, its files under a Media path are \
        adopted where they lie (a file under no Media path is listed, never moved), and each \
        monitored one gets its Want, its Scope what the source monitors, under the Profile its \
        quality profile maps to (profile_id when none fits); a quality profile with upgrades \
        off sets Locked, and back on clears it; an unmonitored held one is set Locked. A Title with a Want widens it; a canceled one stays canceled. A file under a \
        Media path that may not be mounted counts as held, nothing is wanted for it, and it \
        raises the scan's scan_refused Warning. A \
        Title a scan made for the same files takes the ids rather than a second being made, \
        and a file a scan put on a Title of other ids moves to the right one. Answers at once; \
        import_get shows its counts and each skipped item with its reason. Running it again \
        adds only what is new and finishes a run a restart stopped; refused while one runs. \
        The API key lives in memory for the run only.";
    type Input = ImportInput;
    type Output = ImportState;

    async fn call(
        &self,
        context: CallContext,
        input: ImportInput,
    ) -> Result<ImportState, OperationError> {
        let (arrs, profile_id, state) = self.0.claim(input).await?;
        // Nothing is awaited between `claim` and the spawn: a dropped call would otherwise
        // leave `running` set with no run behind it.
        let by = Some(context.caller.to_string());
        tokio::spawn(Arc::clone(&self.0).run(arrs, profile_id, by));
        Ok(state)
    }
}

pub struct ImportGet(Arc<Shared>);

impl Operation for ImportGet {
    const NAME: &'static str = "import_get";
    const DESCRIPTION: &'static str = "The import running, with its counts so far, or the \
        last one since Bowerbird started: what it did and why it stopped, if it did.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = ImportState;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<ImportState, OperationError> {
        Ok(self.0.state.lock().await.clone())
    }
}
