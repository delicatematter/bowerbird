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
use bowerbird_profiles::Profiles;
use futures::StreamExt;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::import::arr::{ApiKey, Arr, ArrAccess, Listed};
use crate::import::import_item::{
    ImportCounts, MediaPaths, SkippedItem, find_files, import_item, want_scope,
};
use crate::import::import_source::ImportSource;
use crate::import::library_compared::{LibraryCompared, library_compared};
use crate::import::monitored::{SourceFile, SourceItem};
use crate::import::root_folder::{self, RootFolderFound, RootFolders};
use crate::import::source_profile::{self, Confirmed, ProfileMapped};
use crate::their_nothing::{self, TheirRead};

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

    /// Runs it to the end as Bowerbird, naming no one; refused while one runs.
    pub async fn run(&self, input: ImportInput) -> Result<ImportState, OperationError> {
        let (sources, profile_id, _) = self.0.claim(input).await?;
        Arc::clone(&self.0).run(sources, profile_id, None).await;
        Ok(self.0.state.lock().await.clone())
    }

    /// [`Self::run`] over only the films and shows added there at or after `since`, Unix
    /// seconds. None when nothing was: then no run starts, and `import_get` keeps the last.
    /// A part read keeps no cutoffs: only a whole read's are what a source holds.
    pub async fn run_added(
        &self,
        input: ImportInput,
        since: i64,
    ) -> Result<Option<ImportState>, OperationError> {
        self.0.refuse_with_no_media_path()?;
        let (sources, profile_id) = self.0.sources(input)?;
        let mut listed = Vec::new();
        for source in self.0.with_kept(sources).await? {
            let added = source.arr.list().await?.added_since(since);
            if added.len() > 0 {
                listed.push((source, added));
            }
        }
        let sources = listed;
        if sources.is_empty() {
            return Ok(None);
        }
        self.0.start().await?;
        self.0.count(&sources).await;
        Arc::clone(&self.0)
            .bring_in(Ok(sources), profile_id, None, false)
            .await;
        Ok(Some(self.0.state.lock().await.clone()))
    }
}

/// One Radarr or Sonarr of the input, and where its folders and quality profiles go.
struct Source {
    arr: Arr,
    root_folders: RootFolders,
    confirmed: Confirmed,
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
    /// E.g. `http://radarr:7878`.
    #[serde(default)]
    pub radarr_url: Option<String>,
    /// Settings > General > API Key.
    #[serde(default)]
    #[schemars(extend("writeOnly" = true))]
    pub radarr_api_key: Option<ApiKey>,
    /// A root folder, as Radarr sees it, to the Media path that is the same folder here;
    /// import_run keeps it for later Imports. One not named takes what was kept, else the Media
    /// path at its own path.
    #[serde(default)]
    pub radarr_root_folders: BTreeMap<String, MediaPathId>,
    /// A Radarr quality profile, by name, to the Profile its films take; import_run keeps it
    /// for later Imports. One not named takes what was kept, else what its name says.
    #[serde(default)]
    pub radarr_profiles: BTreeMap<String, ProfileId>,
    /// E.g. `http://sonarr:8989`.
    #[serde(default)]
    pub sonarr_url: Option<String>,
    /// Settings > General > API Key.
    #[serde(default)]
    #[schemars(extend("writeOnly" = true))]
    pub sonarr_api_key: Option<ApiKey>,
    /// As `radarr_root_folders`, for Sonarr's shows.
    #[serde(default)]
    pub sonarr_root_folders: BTreeMap<String, MediaPathId>,
    /// As `radarr_profiles`, for Sonarr's shows.
    #[serde(default)]
    pub sonarr_profiles: BTreeMap<String, ProfileId>,
    /// The Profile of an item with no quality profile, or one whose own is not here. Default: 2160p-compressed, never the caller's New Want Profile.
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
    /// Holding a file and not monitored: comes in Locked.
    pub locked: u32,
    /// Files under no Media path of the Library; zero while it has none.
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
    /// `import_get` alone: what each Media path misses, beside what Radarr and Sonarr hold.
    /// Null while one runs.
    pub compared: Option<LibraryCompared>,
}

impl Shared {
    /// The sources given, each checked as far as it can be without a call.
    fn sources(&self, input: ImportInput) -> Result<(Vec<Source>, ProfileId), OperationError> {
        let profile_id = input
            .profile_id
            .unwrap_or_else(|| self.profiles.default_profile());
        let exists = |field: &str, id: &ProfileId| {
            (self.profiles.get(id).map(|_| ())).map_err(|error| OperationError {
                kind: ErrorKind::InvalidInput,
                message: format!("{field}: {}", error.message),
                ..error
            })
        };
        exists("profile_id", &profile_id)?;
        let given = [
            (
                ImportSource::Radarr,
                input.radarr_url,
                input.radarr_api_key,
                input.radarr_root_folders,
                input.radarr_profiles,
            ),
            (
                ImportSource::Sonarr,
                input.sonarr_url,
                input.sonarr_api_key,
                input.sonarr_root_folders,
                input.sonarr_profiles,
            ),
        ];
        let library = self.library_config.library();
        let mut sources = Vec::new();
        for (source, url, api_key, root_folders, confirmed) in given {
            if url.is_none() && api_key.is_none() {
                continue;
            }
            let access = ArrAccess {
                url: url.unwrap_or_default(),
                api_key: api_key.unwrap_or_default(),
            };
            let field = format!("{}_root_folders", source.as_str());
            let root_folders = RootFolders::of(library.as_ref(), root_folders, &field)?;
            let field = format!("{}_profiles", source.as_str());
            for profile_id in confirmed.values() {
                exists(&field, profile_id)?;
            }
            sources.push(Source {
                arr: Arr::new(source, access, self.http.clone())?,
                root_folders,
                confirmed,
            });
        }
        if sources.is_empty() {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "give an address and API key for Radarr, Sonarr or both",
            ));
        }
        Ok((sources, profile_id))
    }

    /// Each source with what an earlier run kept for the quality profiles and root folders it
    /// does not name.
    async fn with_kept(&self, mut sources: Vec<Source>) -> Result<Vec<Source>, OperationError> {
        for source in &mut sources {
            let of = source.arr.source();
            let (mut kept, folders) = self
                .store
                .call(move |connection| {
                    let folders = root_folder::kept(connection, of)?;
                    Ok((source_profile::kept(connection, of)?, folders))
                })
                .await?;
            source.root_folders.with_kept(folders);
            kept.append(&mut source.confirmed);
            source.confirmed = kept;
        }
        Ok(sources)
    }

    async fn keep_confirmed(&self, sources: &[Source]) -> Result<(), OperationError> {
        let confirmed: Vec<_> = (sources.iter())
            .map(|source| {
                let folders = source.root_folders.clone();
                (source.arr.source(), source.confirmed.clone(), folders)
            })
            .collect();
        let keep = move |connection: &mut _| {
            for (source, confirmed, folders) in &confirmed {
                source_profile::keep(connection, *source, confirmed)?;
                folders.keep(connection, *source)?;
            }
            Ok(())
        };
        Ok(self.store.call(keep).await?)
    }

    /// Marks a run started, refused while one runs.
    async fn claim(
        &self,
        input: ImportInput,
    ) -> Result<(Vec<Source>, ProfileId, ImportState), OperationError> {
        self.refuse_with_no_media_path()?;
        let (sources, profile_id) = self.sources(input)?;
        let started = self.start().await?;
        Ok((sources, profile_id, started))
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
    /// did, and running it again finishes the rest.
    async fn run(self: Arc<Self>, sources: Vec<Source>, profile_id: ProfileId, by: Option<String>) {
        let listed = self.list(sources).await;
        self.bring_in(listed, profile_id, by, true).await;
    }

    /// The rest of a run once its sources are listed and counted; `all` when it lists all they
    /// hold.
    async fn bring_in(
        self: Arc<Self>,
        listed: Result<Vec<(Source, Listed)>, OperationError>,
        profile_id: ProfileId,
        by: Option<String>,
        all: bool,
    ) {
        let media_paths = self.media_paths();
        let mut held_absent = BTreeMap::new();
        let mut read = TheirRead::default();
        let error = match listed {
            Ok(sources) => {
                let names: Vec<_> = sources.iter().map(|(s, _)| s.arr.source()).collect();
                let brought = self.bring_all(
                    sources,
                    &media_paths,
                    &profile_id,
                    by.as_deref(),
                    (&mut held_absent, &mut read),
                );
                let error = brought.await;
                if all {
                    self.keep_read(names, read, error.is_none()).await;
                }
                error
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
    }

    /// Keeps what was read of each source, for Compare and [`library_compared`]; `whole` when
    /// it read every item.
    async fn keep_read(&self, sources: Vec<ImportSource>, read: TheirRead, whole: bool) {
        let read_at = date::now_seconds();
        let kept = self
            .store
            .call(move |connection| {
                for source in sources {
                    their_nothing::keep(connection, source, &read, whole, read_at)?;
                }
                Ok(())
            })
            .await;
        if let Err(error) = kept {
            tracing::error!(%error, "keeping what was read of theirs");
        }
    }

    /// Every source's films or shows, counted before the slow part.
    async fn list(&self, sources: Vec<Source>) -> Result<Vec<(Source, Listed)>, OperationError> {
        self.keep_confirmed(&sources).await?;
        let mut listed = Vec::new();
        for source in self.with_kept(sources).await? {
            let holds = source.arr.list().await?;
            listed.push((source, holds));
        }
        self.count(&listed).await;
        Ok(listed)
    }

    /// Counts the films and shows listed, before the slow part.
    async fn count(&self, sources: &[(Source, Listed)]) {
        {
            let mut state = self.state.lock().await;
            for (source, listed) in sources {
                match source.arr.source() {
                    ImportSource::Radarr => state.counts.films += count(listed.len()),
                    ImportSource::Sonarr => state.counts.shows += count(listed.len()),
                }
            }
        }
        self.bus.nudge(Nudge::Import { running: true });
    }

    /// Each quality profile the source lists, by its id there.
    fn mapped(
        &self,
        source: &Source,
        listed: &Listed,
        profile_id: &ProfileId,
    ) -> BTreeMap<u64, ProfileMapped> {
        listed.profiles(|theirs| theirs.mapped(&source.confirmed, profile_id, &self.profiles))
    }

    /// Why it stopped short, if it did. `held_absent` counts, by Media path, the files
    /// held under one that may not be mounted; `read` gains each item.
    async fn bring_all(
        &self,
        sources: Vec<(Source, Listed)>,
        media_paths: &MediaPaths,
        profile_id: &ProfileId,
        by: Option<&str>,
        (held_absent, read): (&mut BTreeMap<MediaPathId, usize>, &mut TheirRead),
    ) -> Option<OperationError> {
        let in_paths = media_paths.clone();
        let absent = match tokio::task::spawn_blocking(move || in_paths.absent()).await {
            Ok(absent) => absent,
            Err(failed) => {
                return Some(OperationError::new(ErrorKind::Internal, failed.to_string()));
            }
        };
        for (source, listed) in sources {
            let profiles = self.mapped(&source, &listed, profile_id);
            let mut items = pin!(source.arr.items(listed));
            while let Some(item) = items.next().await {
                let brought = match item {
                    Ok(mut item) => {
                        read.add(&item);
                        source.root_folders.pick_for(&mut item);
                        let theirs = item.quality_profile.and_then(|id| profiles.get(&id));
                        let profile_id = theirs.map_or(profile_id, |theirs| &theirs.profile_id);
                        let folders = &source.root_folders;
                        let brought =
                            self.bring(item, folders, media_paths, &absent, profile_id, by);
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
        mut item: SourceItem,
        root_folders: &RootFolders,
        media_paths: &MediaPaths,
        absent: &BTreeSet<MediaPathId>,
        profile_id: &ProfileId,
        by: Option<&str>,
    ) -> Result<Vec<MediaPathId>, OperationError> {
        let (media_paths, root_folders) = (media_paths.clone(), root_folders.clone());
        let absent = absent.clone();
        let (item, located) = tokio::task::spawn_blocking(move || {
            item.files = root_folders.here(&item);
            let located = find_files(&media_paths, &absent, &item.files);
            (item, located)
        })
        .await
        .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))?;
        let left_out = located.left_out();
        let (found, outside) = (located.found, located.outside);
        let held_absent: Vec<MediaPathId> = located.absent.into_iter().map(|(id, _)| id).collect();
        let profile_id = profile_id.clone();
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
                    &profile_id,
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
        let ask_when_missing_more_than = library.ask_when_missing_more_than;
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
                        ask_when_missing_more_than,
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
    const DESCRIPTION: &'static str = "Read a Radarr, a Sonarr or both and count what import_run \
        would find: films or shows, files, the monitored ones that get a Want, files under no \
        Media path, each root folder with its Media path, and each quality profile with the \
        Profile its items take. Changes nothing; the API key is not kept.";
    const READ_ONLY: bool = true;
    type Input = ImportInput;
    type Output = ImportFound;

    async fn call(
        &self,
        _: CallContext,
        input: ImportInput,
    ) -> Result<ImportFound, OperationError> {
        let (sources, profile_id) = self.0.sources(input)?;
        let sources = self.0.with_kept(sources).await?;
        let media_paths = self.0.media_paths();
        let in_paths = media_paths.clone();
        let absent = tokio::task::spawn_blocking(move || in_paths.absent())
            .await
            .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))?;
        // Setup reads them before it asks for the Media paths: nothing is outside yet.
        let pathless =
            media_path_storage::no_media_path_at_all(self.0.library_config.library().as_ref());
        let mut found = ImportFound {
            radarr: None,
            sonarr: None,
        };
        for source in sources {
            let arr = &source.arr;
            let listed = arr.list().await?;
            let profiles = (self.0.mapped(&source, &listed, &profile_id))
                .into_values()
                .filter(|p| p.titles > 0);
            let mut counts = SourceFound {
                titles: count(listed.len()),
                profiles: profiles.collect(),
                ..SourceFound::default()
            };
            let mut folders = Vec::new();
            let mut items = pin!(arr.items(listed));
            while let Some(item) = items.next().await {
                let mut item = item?;
                folders.extend(item.root_folder.clone());
                let root_folders = source.root_folders.clone();
                item = tokio::task::spawn_blocking(move || {
                    item.files = root_folders.here(&item);
                    item
                })
                .await
                .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))?;
                counts.locked += u32::from(!item.files.is_empty() && !item.monitors_any());
                counts.files += count(item.files.len());
                let (mut outside, mut held_absent) = (0, 0);
                let left_out: Vec<SourceFile> = (item.files.iter())
                    .filter(|f| match media_paths.locate(&f.path) {
                        None if pathless => false,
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
            counts.root_folders = source
                .root_folders
                .found(folders.iter().map(PathBuf::as_path));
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
        Library, writing nothing to them: each film and show becomes a Title with its ids and \
        tags, its files under a Media path are adopted where they lie (others are listed, never \
        moved), and each monitored one gets its Want, scoped to what the source monitors, under \
        the Profile its quality profile maps to. A held Title the source monitors nothing of \
        takes that Profile too, set Locked. A Title with a \
        Want widens it; a canceled one stays canceled. Under a Media path that may not be \
        mounted, files count as held, nothing is wanted, and a scan_refused Warning is raised. A \
        Title or file a scan already took in is matched to the imported ids, not doubled. \
        Answers at once; import_get shows its counts and each skipped item with its reason. \
        Running it again adds only what is new and finishes a run a restart stopped; refused \
        while one runs. The API key is not kept.";
    type Input = ImportInput;
    type Output = ImportState;

    async fn call(
        &self,
        context: CallContext,
        input: ImportInput,
    ) -> Result<ImportState, OperationError> {
        let (sources, profile_id, state) = self.0.claim(input).await?;
        // Nothing is awaited between `claim` and the spawn: a dropped call would otherwise
        // leave `running` set with no run behind it.
        let by = Some(context.caller.to_string());
        tokio::spawn(Arc::clone(&self.0).run(sources, profile_id, by));
        Ok(state)
    }
}

pub struct ImportGet(Arc<Shared>);

impl Operation for ImportGet {
    const NAME: &'static str = "import_get";
    const DESCRIPTION: &'static str = "The import running, or the last one since Bowerbird \
        started: its counts, what it did and why it stopped, if it did. `compared`: what is \
        missing here, and how much of it Radarr and Sonarr have files for; look at it before the first \
        Tracker, which starts a search for all of it.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = ImportState;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<ImportState, OperationError> {
        let mut state = self.0.state.lock().await.clone();
        if let Some(library) = self.0.library_config.library()
            && !state.running
        {
            let read = move |connection: &mut _| library_compared(connection, &library);
            state.compared = Some(self.0.store.call(read).await?);
        }
        Ok(state)
    }
}
