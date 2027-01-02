use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::{Arc, OnceLock};

use bowerbird_config::Live;
use bowerbird_config::config::Config;
use bowerbird_core::id::{MediaPathId, ProfileId};
use bowerbird_core::plugin::ContainerReader;
use bowerbird_core::store::{Store, event_log};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, Event, EventBus, Nudge, Operation, OperationError, Registry,
    RegistryError, ToolClass, date,
};
use bowerbird_engine::Trackers;
use bowerbird_http::{HttpClient, RateLimit, RateLimitKey};
use bowerbird_library::{
    FileRead, LiveLibrary, judge_again, media_file, media_path_storage, onboarding,
};
use bowerbird_lists::Readers;
use bowerbird_profiles::Profiles;
use bowerbird_secrets::Secrets;
use bowerbird_titles::want;
use bowerbird_trackers::{Site, prowlarr::read_here};
use futures::StreamExt;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::Mutex;
use tokio::sync::broadcast::error::RecvError;

use crate::CompareSettings;
use crate::compare_list::tracker_named;
use crate::import::arr::{ApiKey, Arr, ArrAccess, Listed};
use crate::import::import_item::{
    FoundFile, ImportCounts, MediaPaths, SkippedItem, add_title, find_files, import_item,
    want_scope,
};
use crate::import::import_source::ImportSource;
use crate::import::library_compared::{LibraryCompared, library_compared};
use crate::import::monitored::SourceItem;
use crate::import::offered::ImportOffers;
use crate::import::root_folder::{self, RootFolderFound, RootFolders};
use crate::import::source_automation::SourceAutomation;
use crate::import::source_list::{BringLists, Chosen, SourceList, barred};
use crate::import::source_name::SourceName;
use crate::import::source_profile::{self, Confirmed, ProfileMapped, SourceProfile};
use crate::import::unseen::{FolderLooked, Looked, Read, Tried, UnseenFolder};
use crate::import::waiting::{self, Kept, KeptSource, Waiting, items_of};
use crate::their_nothing::{self, TheirRead};

/// Radarr and Sonarr are the person's own, on their network: each call is a local database
/// read, so they are paced far above a Tracker.
pub(crate) const RATE_LIMIT: RateLimit = RateLimit::per_minute(1800, 30);

/// Files under no Media path an answer lists; the count covers them all.
const LISTED: usize = 20;

/// A Nudge after this many items, so a page shows progress without a call per item.
const NUDGE_EVERY: u32 = 10;

pub fn register(registry: &mut Registry, importer: &Importer) -> Result<(), RegistryError> {
    registry
        .register(ImportCheck(Arc::clone(&importer.0)))?
        .register(ImportRun(Arc::clone(&importer.0)))?
        .register(ImportGet(Arc::clone(&importer.0)))?
        .register(ImportFolderCheck(Arc::clone(&importer.0)))?
        .register(ImportRescan(Arc::clone(&importer.0)))?;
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
        live_library: &LiveLibrary,
        reader: Arc<dyn ContainerReader>,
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
            live_library: live_library.clone(),
            reader,
            state: Mutex::default(),
            waiting: Mutex::default(),
            lists: OnceLock::new(),
            trackers: OnceLock::new(),
        }))
    }

    /// Imports name a file's Tracker from here on. Called once Config's Trackers are read.
    pub fn name_trackers(&self, trackers: Arc<Trackers>) {
        if self.0.trackers.set(trackers).is_err() {
            tracing::error!("an Importer was given its trackers twice");
        }
    }

    /// Imports bring lists over from here on. Called once `config` has every kind.
    pub fn bring_lists(
        &self,
        config: &Config,
        secrets: &Secrets,
        readers: &Readers,
        saved: &Live<CompareSettings>,
    ) {
        let bring = BringLists {
            config: config.clone(),
            secrets: secrets.clone(),
            readers: readers.clone(),
            saved: saved.clone(),
        };
        if self.0.lists.set(bring).is_err() {
            tracing::error!("an Importer was given its lists twice");
        }
    }

    /// Goes on with the setup's run a restart stopped, once it had read its sources: it waits for
    /// its folders again, or brings in the rest. From here on, one that waits goes on by itself once
    /// setup has ended and there is a Media path. Called once, before anything else can start one.
    pub async fn resume(&self) -> Result<(), OperationError> {
        self.watch();
        let Some(waiting) = self.0.stopped().await? else {
            return Ok(());
        };
        Arc::clone(&self.0).take_up(waiting).await;
        Ok(())
    }

    /// Setup's Scan step goes on with a run that waits; after setup, a change of the Library or
    /// setup's end does.
    fn watch(&self) {
        let shared = Arc::downgrade(&self.0);
        let mut changes = self.0.live_library.config().clone();
        let mut events = self.0.bus.subscribe();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    changed = changes.changed() => if changed.is_err() {
                        return;
                    },
                    event = events.recv() => match event {
                        Ok(logged) if !matches!(logged.event, Event::OnboardingSkipped { .. }) => continue,
                        Ok(_) | Err(RecvError::Lagged(_)) => {}
                        Err(RecvError::Closed) => return,
                    },
                }
                let Some(shared) = shared.upgrade() else {
                    return;
                };
                if let Err(error) = shared.goes_on_after_setup().await {
                    tracing::error!(%error, "the import that waits cannot go on");
                }
            }
        });
    }

    /// Runs it to the end as Bowerbird, naming no one; refused while one runs, or in setup while
    /// one waits on `unseen` folders.
    pub async fn run(&self, input: ImportInput) -> Result<ImportState, OperationError> {
        let (sources, profile_id, _) = self.0.claim(input, Asked::Shadow).await?;
        Arc::clone(&self.0)
            .run(sources, profile_id, None, &Ticked::default())
            .await;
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
        self.0.start(Asked::Shadow).await?;
        self.0.count(&sources).await;
        let incoming = self.0.incoming(sources, &profile_id);
        Arc::clone(&self.0)
            .bring_in(Ok(incoming), profile_id, None, false)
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

/// A source's films or shows on their way in.
struct Incoming {
    source: ImportSource,
    root_folders: RootFolders,
    /// By the source's own id.
    profiles: BTreeMap<u64, ProfileMapped>,
    items: Items,
}

enum Items {
    /// Each show still to be read.
    Listed(Box<Arr>, Listed),
    Read(Vec<SourceItem>),
}

/// The lists a person ticked, by name: Radarr's, then Sonarr's.
type Ticked = [Vec<String>; 2];

/// Who started a run.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Asked {
    Person,
    Shadow,
}

struct Shared {
    http: HttpClient,
    store: Store,
    bus: EventBus,
    profiles: Profiles,
    live_library: LiveLibrary,
    reader: Arc<dyn ContainerReader>,
    state: Mutex<ImportState>,
    /// Locked before `state` where both are.
    waiting: Mutex<Option<Waiting>>,
    /// Unset where nothing brings a list over.
    lists: OnceLock<BringLists>,
    /// Set once Config has them; without, no Tracker is named.
    trackers: OnceLock<Arc<Trackers>>,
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
    /// Radarr's root folder to the media path that is the same folder here. Kept: one not named
    /// takes the last given, else the media path at its own path.
    #[serde(default)]
    pub radarr_root_folders: BTreeMap<String, MediaPathId>,
    /// Radarr's quality profile, by name, to the profile its films take. Kept: one not named
    /// takes the last given, else what its name says.
    #[serde(default)]
    pub radarr_profiles: BTreeMap<String, ProfileId>,
    /// The lists import_run brings in, by name; with no address, the saved Radarr's.
    #[serde(default)]
    pub radarr_lists: Vec<String>,
    /// E.g. `http://sonarr:8989`.
    #[serde(default)]
    pub sonarr_url: Option<String>,
    /// Settings > General > API Key.
    #[serde(default)]
    #[schemars(extend("writeOnly" = true))]
    pub sonarr_api_key: Option<ApiKey>,
    /// As `radarr_root_folders`.
    #[serde(default)]
    pub sonarr_root_folders: BTreeMap<String, MediaPathId>,
    /// As `radarr_profiles`.
    #[serde(default)]
    pub sonarr_profiles: BTreeMap<String, ProfileId>,
    /// The same list in both becomes one.
    #[serde(default)]
    pub sonarr_lists: Vec<String>,
    /// The profile of an item whose own is none or not here. Default: 2160p-compressed.
    #[serde(default)]
    pub profile_id: Option<ProfileId>,
    /// Only keep the folders and profiles named and bring in the lists named.
    #[serde(default)]
    pub keep_only: bool,
}

impl ImportInput {
    fn names_none(&self) -> bool {
        self.radarr_url.is_none()
            && self.radarr_api_key.is_none()
            && self.sonarr_url.is_none()
            && self.sonarr_api_key.is_none()
    }
}

/// What one source holds.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct SourceFound {
    /// Films or shows.
    pub titles: u32,
    pub files: u32,
    /// Monitored: gets its one want.
    pub wanted: u32,
    /// Holding a file and not monitored: comes in locked.
    pub locked: u32,
    /// Its root folders by path.
    pub root_folders: Vec<RootFolderFound>,
    /// Its quality profiles in use, each with the profile its items take.
    pub profiles: Vec<ProfileMapped>,
    /// The rules it gives its tags by, as `automation` items to save: none is brought in by
    /// itself.
    pub automations: Vec<SourceAutomation>,
    /// Its names for folders and files, as formats to save under `naming`: none is brought in by
    /// itself.
    pub names: Vec<SourceName>,
    /// The lists it adds titles from: import_run brings in those it is told to.
    pub lists: Vec<SourceList>,
}

impl SourceFound {
    /// Of `items`, each with how many files its source has of it.
    pub(crate) fn of<'a>(
        items: impl Iterator<Item = (&'a SourceItem, usize)>,
        root_folders: &RootFolders,
        profiles: BTreeMap<u64, ProfileMapped>,
    ) -> Self {
        let mut found = Self {
            profiles: profiles.into_values().filter(|p| p.titles > 0).collect(),
            ..Self::default()
        };
        let mut folders = Vec::new();
        for (item, files) in items {
            folders.extend(item.root_folder.as_deref());
            found.titles += 1;
            found.files += count(files);
            found.wanted += u32::from(want_scope(item, &[], files > 0).is_some());
            found.locked += u32::from(files > 0 && !item.monitors_any());
        }
        found.root_folders = root_folders.found(folders.into_iter());
        found
    }
}

#[derive(Debug, Clone, Default, Serialize, JsonSchema)]
pub struct ImportFound {
    pub radarr: Option<SourceFound>,
    pub sonarr: Option<SourceFound>,
}

impl ImportFound {
    pub(crate) fn set(&mut self, source: ImportSource, found: SourceFound) {
        match source {
            ImportSource::Radarr => self.radarr = Some(found),
            ImportSource::Sonarr => self.sonarr = Some(found),
        }
    }

    fn each(&mut self) -> impl Iterator<Item = (ImportSource, &mut SourceFound)> {
        let radarr = self.radarr.iter_mut().map(|of| (ImportSource::Radarr, of));
        radarr.chain(self.sonarr.iter_mut().map(|of| (ImportSource::Sonarr, of)))
    }
}

/// The last run, or the one running.
#[derive(Debug, Clone, Default, Serialize, JsonSchema)]
pub struct ImportState {
    pub running: bool,
    /// So far while running; zero before the first run.
    pub counts: ImportCounts,
    /// The first files under no media path, as their source gave them.
    pub outside: Vec<String>,
    /// The first films and shows left out, and why; `counts.skipped_by` has the totals.
    pub skipped: Vec<SkippedItem>,
    /// In setup alone: the folders none of whose files are found. The run waits, and nothing is
    /// brought in, until import_rescan has an answer for each.
    pub unseen: Vec<UnseenFolder>,
    /// In setup alone: what a run read while the library had no media path. Its titles are in;
    /// import_run with no address brings in their files and wants once there is one.
    pub waits_for_path: bool,
    /// `import_get` alone: what setup's last run read of each, with the profiles kept since.
    pub found: Option<ImportFound>,
    /// `import_get` in setup alone: the download client and trackers Radarr and Sonarr use, to
    /// offer to the person.
    pub offers: Option<ImportOffers>,
    #[schemars(with = "Option<bowerbird_core::Timestamp>")]
    pub started_at: Option<String>,
    #[schemars(with = "Option<bowerbird_core::Timestamp>")]
    pub finished_at: Option<String>,
    /// Why the run stopped short, its message led by the input field to fix.
    pub error: Option<OperationError>,
    /// `import_get` alone: what each media path misses, and what is found of Radarr's and Sonarr's.
    /// Null while one runs.
    pub compared: Option<LibraryCompared>,
}

impl Shared {
    /// The sources given, each checked as far as it can be without a call.
    fn sources(&self, input: ImportInput) -> Result<(Vec<Source>, ProfileId), OperationError> {
        let profile_id = input
            .profile_id
            .unwrap_or_else(|| self.profiles.default_profile());
        self.known_profile("profile_id", &profile_id)?;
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
        let library = self.live_library.library();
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
            self.known_profiles(source, &confirmed)?;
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

    fn known_profile(&self, field: &str, id: &ProfileId) -> Result<(), OperationError> {
        (self.profiles.get(id).map(|_| ())).map_err(|error| OperationError {
            kind: ErrorKind::InvalidInput,
            message: format!("{field}: {}", error.message),
            ..error
        })
    }

    fn known_profiles(
        &self,
        source: ImportSource,
        confirmed: &Confirmed,
    ) -> Result<(), OperationError> {
        let field = format!("{}_profiles", source.as_str());
        (confirmed.values()).try_for_each(|id| self.known_profile(&field, id))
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

    async fn keep_confirmed(
        &self,
        confirmed: Vec<(ImportSource, Confirmed, RootFolders)>,
    ) -> Result<(), OperationError> {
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
        asked: Asked,
    ) -> Result<(Vec<Source>, ProfileId, ImportState), OperationError> {
        if asked == Asked::Shadow || !self.in_setup().await? {
            self.refuse_with_no_media_path()?;
        }
        let (sources, profile_id) = self.sources(input)?;
        // Before a run already going refuses this one: the next still reads them.
        self.keep_confirmed(confirmed_of(&sources)).await?;
        let started = self.start(asked).await?;
        Ok((sources, profile_id, started))
    }

    /// An import makes Wants, so outside setup it is refused while the Library has no Media path.
    fn refuse_with_no_media_path(&self) -> Result<(), OperationError> {
        if self.pathless() {
            return Err(OperationError::new(
                ErrorKind::Conflict,
                want::NO_MEDIA_PATH_AT_ALL,
            ));
        }
        Ok(())
    }

    fn pathless(&self) -> bool {
        media_path_storage::no_media_path_at_all(self.live_library.library().as_ref())
    }

    /// The folders and Profiles `input` confirms, whether or not it names a source.
    fn confirmed(
        &self,
        input: &ImportInput,
    ) -> Result<Vec<(ImportSource, Confirmed, RootFolders)>, OperationError> {
        let library = self.live_library.library();
        let mut confirmed = Vec::new();
        for (source, folders, profiles) in [
            (
                ImportSource::Radarr,
                &input.radarr_root_folders,
                &input.radarr_profiles,
            ),
            (
                ImportSource::Sonarr,
                &input.sonarr_root_folders,
                &input.sonarr_profiles,
            ),
        ] {
            let field = format!("{}_root_folders", source.as_str());
            let folders = RootFolders::of(library.as_ref(), folders.clone(), &field)?;
            self.known_profiles(source, profiles)?;
            confirmed.push((source, profiles.clone(), folders));
        }
        Ok(confirmed)
    }

    /// Goes on with the run that waits for a Media path, if one does, at the folders and
    /// Profiles `input` confirms.
    async fn goes_on(
        self: Arc<Self>,
        input: &ImportInput,
    ) -> Result<Option<ImportState>, OperationError> {
        let mut held = self.waiting.lock().await;
        if !self.state.lock().await.waits_for_path {
            return Ok(None);
        }
        self.refuse_with_no_media_path()?;
        let confirmed = self.confirmed(input)?;
        self.keep_confirmed(confirmed).await?;
        let Some(waiting) = self.stopped().await? else {
            return Ok(None);
        };
        *held = None;
        drop(held);
        Ok(Some(self.take_up(waiting).await))
    }

    /// Goes on with the run that waits, if one does, once setup asks no more and there is a Media
    /// path.
    async fn goes_on_after_setup(self: Arc<Self>) -> Result<(), OperationError> {
        let mut held = self.waiting.lock().await;
        if held.is_none() || self.pathless() || self.in_setup().await? {
            return Ok(());
        }
        let Some(waiting) = self.stopped().await? else {
            return Ok(());
        };
        *held = None;
        drop(held);
        self.take_up(waiting).await;
        Ok(())
    }

    /// Goes on with a run whose sources are read already.
    async fn take_up(self: Arc<Self>, waiting: Waiting) -> ImportState {
        let started = {
            let mut state = self.state.lock().await;
            *state = ImportState {
                running: true,
                started_at: Some(date::timestamp(date::now_seconds())),
                ..ImportState::default()
            };
            for read in waiting.reads.iter() {
                state.counts.list(read.source, read.items.len());
            }
            state.clone()
        };
        tokio::spawn(async move {
            let (profile_id, by) = (waiting.kept.profile_id.clone(), waiting.kept.by.clone());
            let incoming = self.once_seen(waiting).await;
            self.go_on(incoming, profile_id, by).await;
        });
        started
    }

    /// A person's run takes the place of one that waits.
    async fn start(&self, asked: Asked) -> Result<ImportState, OperationError> {
        let mut waiting = self.waiting.lock().await;
        if waiting.is_some() && asked == Asked::Shadow && self.in_setup().await? {
            return Err(OperationError::new(
                ErrorKind::Conflict,
                "an import waits for its folders",
            )
            .with_hint("import_get lists them as `unseen`; answer with import_rescan"));
        }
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
        *waiting = None;
        let started = state.clone();
        drop(state);
        self.bus.nudge(Nudge::Import { running: true });
        Ok(started)
    }

    fn media_paths(&self) -> MediaPaths {
        MediaPaths::of(self.live_library.library().as_ref())
    }

    /// Each item in turn, in its own transaction: a run stopped part way keeps what it
    /// did, and running it again finishes the rest.
    async fn run(
        self: Arc<Self>,
        sources: Vec<Source>,
        profile_id: ProfileId,
        by: Option<String>,
        ticked: &Ticked,
    ) {
        // Shadow's own runs leave the lists alone.
        let brought = match &by {
            Some(by) => self.bring_lists(&sources, &profile_id, ticked, by).await,
            None => Ok(()),
        };
        if let Err(failed) = brought {
            return self.go_on(Err(failed), profile_id, by).await;
        }
        let left = self.left(&sources).await;
        if let Err(error) = self.store.call(|c| waiting::forget(c)).await {
            tracing::warn!(%error, "forgetting the import that waited failed");
        }
        let incoming = match (left, self.list(sources).await) {
            (Ok(left), Ok(listed)) => self.incoming_seen(listed, left, &profile_id, &by).await,
            (Err(failed), _) | (_, Err(failed)) => Err(failed),
        };
        self.go_on(incoming, profile_id, by).await;
    }

    /// Brings in what is seen; none waits for its folders.
    async fn go_on(
        self: Arc<Self>,
        incoming: Result<Option<Vec<Incoming>>, OperationError>,
        profile_id: ProfileId,
        by: Option<String>,
    ) {
        match incoming {
            Ok(None) => self.bus.nudge(Nudge::Import { running: false }),
            Ok(Some(incoming)) => self.bring_in(Ok(incoming), profile_id, by, true).await,
            Err(failed) => self.bring_in(Err(failed), profile_id, by, true).await,
        }
    }

    fn incoming(&self, listed: Vec<(Source, Listed)>, profile_id: &ProfileId) -> Vec<Incoming> {
        let each = listed.into_iter().map(|(source, listed)| Incoming {
            source: source.arr.source(),
            profiles: self.mapped(&source, &listed, profile_id),
            root_folders: source.root_folders,
            items: Items::Listed(Box::new(source.arr), listed),
        });
        each.collect()
    }

    /// A person's import asks again about the folders they set aside.
    async fn ask_again(&self, sources: &[Source]) {
        let sources: Vec<_> = sources.iter().map(|source| source.arr.source()).collect();
        let forget = move |connection: &mut _| {
            let mut each = sources.into_iter();
            each.try_for_each(|source| root_folder::ask_again(connection, source))
        };
        if let Err(error) = self.store.call(forget).await {
            tracing::warn!(%error, "forgetting the folders set aside failed");
        }
    }

    /// What the import that waits in setup read of a source not in `sources`.
    async fn left(&self, sources: &[Source]) -> Result<Vec<(KeptSource, Read)>, OperationError> {
        if !self.in_setup().await? {
            return Ok(Vec::new());
        }
        let Some(waiting) = self.stopped().await? else {
            return Ok(Vec::new());
        };
        let reads = Arc::into_inner(waiting.reads).unwrap_or_default();
        Ok((waiting.kept.sources.into_iter().zip(reads))
            .filter(|(_, read)| (sources.iter()).all(|one| one.arr.source() != read.source))
            .collect())
    }

    /// Whether what a run newly asks for from `source` is searched at once: in a run of Shadow's
    /// own, after setup and after the import that read all the source holds (BEHAVIORS.md 8.15).
    async fn searches_new(
        &self,
        source: ImportSource,
        by: Option<&str>,
    ) -> Result<bool, OperationError> {
        if by.is_some() || self.in_setup().await? {
            return Ok(false);
        }
        Ok(self
            .store
            .call(move |connection| their_nothing::read_whole(connection, source))
            .await?)
    }

    async fn in_setup(&self) -> Result<bool, OperationError> {
        Ok(self
            .store
            .call(|connection| onboarding::asking(connection))
            .await?)
    }

    /// What was listed. In setup it is read whole first, and none of it comes in while a folder is
    /// not seen: the run waits, and this is none. With no Media path yet, its Titles alone come in.
    /// `left` was read before.
    async fn incoming_seen(
        &self,
        listed: Vec<(Source, Listed)>,
        left: Vec<(KeptSource, Read)>,
        profile_id: &ProfileId,
        by: &Option<String>,
    ) -> Result<Option<Vec<Incoming>>, OperationError> {
        let incoming = self.incoming(listed, profile_id);
        if !self.in_setup().await? {
            return Ok(Some(incoming));
        }
        let pathless = self.pathless();
        let (mut sources, mut reads): (Vec<_>, Vec<_>) = left.into_iter().unzip();
        let mut offered = BTreeMap::new();
        for (source, of) in self.found().await?.unwrap_or_default().each() {
            let of = std::mem::take(of);
            offered.insert(source, (of.automations, of.names, of.lists));
        }
        {
            let mut state = self.state.lock().await;
            for read in &reads {
                state.counts.list(read.source, read.items.len());
                state.counts.done += u32::try_from(read.items.len()).unwrap_or(u32::MAX);
            }
        }
        for one in incoming {
            let items = match one.items {
                Items::Listed(arr, listed) => {
                    let lists = self.their_lists(&arr).await?;
                    let of = (
                        listed.automations(one.source),
                        listed.names(one.source),
                        lists,
                    );
                    offered.insert(one.source, of);
                    let mut items = Vec::new();
                    let mut each = pin!(arr.items(listed).await);
                    while let Some(item) = each.next().await {
                        let item = item?;
                        self.read_one(&item, pathless).await?;
                        items.push(item);
                    }
                    items
                }
                Items::Read(items) => items,
            };
            sources.push(KeptSource {
                source: one.source,
                profiles: one.profiles,
            });
            reads.push(Read {
                source: one.source,
                root_folders: one.root_folders,
                items,
            });
        }
        let kept = Kept {
            sources,
            profile_id: profile_id.clone(),
            by: by.clone(),
        };
        let reads = Arc::new(reads);
        let (keeps, of) = (kept.clone(), Arc::clone(&reads));
        let keep = move |connection: &mut _| waiting::keep(connection, &keeps, &of);
        self.store.call(keep).await?;
        let waiting = Waiting {
            kept,
            reads,
            looked: Arc::default(),
        };
        let mut found = waiting.found();
        for (source, of) in found.each() {
            (of.automations, of.names, of.lists) = offered.remove(&source).unwrap_or_default();
        }
        let keep = move |connection: &mut _| waiting::keep_found(connection, &found);
        self.store.call(keep).await?;
        if !pathless {
            // Each counts again as it comes in.
            self.state.lock().await.counts.done = 0;
        }
        self.once_seen(waiting).await
    }

    /// What setup last read of each source, each quality profile with the Profile it takes now.
    async fn found(&self) -> Result<Option<ImportFound>, OperationError> {
        let read = |connection: &mut _| {
            let mut each = Vec::new();
            for source in [ImportSource::Radarr, ImportSource::Sonarr] {
                if let Some(found) = waiting::found(connection, source)? {
                    each.push((source, found, source_profile::kept(connection, source)?));
                }
            }
            Ok(each)
        };
        let mut all = None;
        for (source, mut found, confirmed) in self.store.call(read).await? {
            for one in &mut found.profiles {
                // Its id only names it at the source.
                let theirs = SourceProfile {
                    id: 0,
                    name: one.name.clone(),
                };
                one.profile_id = theirs.mapped(&confirmed, &one.profile_id, &self.profiles);
            }
            all.get_or_insert_with(ImportFound::default)
                .set(source, found);
        }
        Ok(all)
    }

    /// Counts one more read, its Title added first when `titled`.
    async fn read_one(&self, item: &SourceItem, titled: bool) -> Result<(), OperationError> {
        let mut counts = ImportCounts::default();
        if titled {
            let item = item.clone();
            let add = move |connection: &mut rusqlite::Connection| {
                let transaction = connection.transaction()?;
                let counts = add_title(&transaction, &item)?;
                transaction.commit()?;
                Ok(counts)
            };
            counts = self.store.call(add).await?;
        }
        let done = {
            let mut state = self.state.lock().await;
            state.counts.add(&counts);
            state.counts.done += 1;
            state.counts.done
        };
        if done % NUDGE_EVERY == 0 {
            self.bus.nudge(Nudge::Import { running: true });
        }
        Ok(())
    }

    /// The run a restart stopped, not looked for on disk yet.
    async fn stopped(&self) -> Result<Option<Waiting>, OperationError> {
        let read = |connection: &mut _| {
            let Some((kept, items)) = waiting::kept(connection)? else {
                return Ok(None);
            };
            let mut found = Vec::new();
            for (one, items) in kept.sources.iter().zip(items) {
                let folders = root_folder::kept(connection, one.source)?;
                let confirmed = source_profile::kept(connection, one.source)?;
                found.push((one.source, items, folders, confirmed));
            }
            Ok(Some((kept, found)))
        };
        let Some((mut kept, found)) = self.store.call(read).await? else {
            return Ok(None);
        };
        let library = self.live_library.library();
        let mut reads = Vec::new();
        for (one, (source, items, folders, confirmed)) in kept.sources.iter_mut().zip(found) {
            let mut root_folders = RootFolders::of(library.as_ref(), BTreeMap::new(), "")?;
            root_folders.with_kept(folders);
            // A Profile may be renamed or removed since.
            for (id, mapped) in &mut one.profiles {
                let theirs = SourceProfile {
                    id: *id,
                    name: mapped.name.clone(),
                };
                mapped.profile_id = theirs.mapped(&confirmed, &kept.profile_id, &self.profiles);
            }
            reads.push(Read {
                source,
                root_folders,
                items,
            });
        }
        Ok(Some(Waiting {
            kept,
            reads: Arc::new(reads),
            looked: Arc::default(),
        }))
    }

    /// Looks for the run's files, and gives what comes in when no folder is unseen. Else it waits,
    /// as it does with no Media path to look in.
    async fn once_seen(
        &self,
        mut waiting: Waiting,
    ) -> Result<Option<Vec<Incoming>>, OperationError> {
        let pathless = self.pathless();
        if !pathless {
            waiting.looked = Arc::new(self.look(&waiting.reads).await?);
            // Only setup asks for a folder.
            if waiting.looked.groups.is_empty() || !self.in_setup().await? {
                return Ok(Some(incoming_of(waiting)));
            }
        }
        let mut held = self.waiting.lock().await;
        let mut state = self.state.lock().await;
        state.unseen = waiting.shown();
        state.waits_for_path = pathless;
        state.running = false;
        *held = Some(waiting);
        Ok(None)
    }

    /// Looks for every file of `reads` on disk, and for where the folders not seen may be.
    async fn look(&self, reads: &Arc<Vec<Read>>) -> Result<Looked, OperationError> {
        let sources: Vec<ImportSource> = reads.iter().map(|read| read.source).collect();
        let aside = move |connection: &mut _| {
            let mut aside = BTreeSet::new();
            for source in sources {
                let folders = root_folder::set_aside(connection, source)?.into_iter();
                aside.extend(folders.map(|folder| (source, folder)));
            }
            Ok(aside)
        };
        let aside = self.store.call(aside).await?;
        let media_paths = self.media_paths();
        let read = Arc::clone(reads);
        let mut looked =
            bowerbird_core::blocking(move || Looked::of(&read, &aside, &media_paths)).await?;
        let read = Arc::clone(reads);
        let settle = move |connection: &mut _| {
            for group in &mut looked.groups {
                group.settle(connection, items_of(&read, group.source))?;
            }
            Ok(looked)
        };
        Ok(self.store.call(settle).await?)
    }

    /// Answers folders of the run that waits, then looks again; with none left unseen it goes on.
    async fn rescan(
        self: Arc<Self>,
        folders: Vec<FolderAnswer>,
    ) -> Result<ImportState, OperationError> {
        let mut held = self.waiting.lock().await;
        let waiting = held.as_mut().ok_or_else(nothing_waits)?;
        let library = self.live_library.library();
        // One refused leaves what waits as it was.
        let mut looked = Arc::clone(&waiting.looked);
        let mut answers = Vec::new();
        for (at, answer) in folders.into_iter().enumerate() {
            let FolderAnswer {
                source,
                folder,
                path,
            } = answer;
            let folder = PathBuf::from(folder);
            let Some(path) = path else {
                looked.known(source, &folder)?;
                answers.push((source, folder, None));
                continue;
            };
            let tried = self
                .try_folder(&waiting.reads, &looked, source, &folder, &path)
                .await?;
            let place = match (&tried.looked.refused, &tried.place) {
                (None, Some(place)) => place.clone(),
                (why, _) => {
                    let why = why.as_deref().unwrap_or_default();
                    return Err(OperationError::new(
                        ErrorKind::InvalidInput,
                        format!("folders.{at}.path: {why}"),
                    ));
                }
            };
            Arc::make_mut(&mut looked).take(&tried);
            answers.push((source, folder, Some(place)));
        }
        let kept = answers.clone();
        let keep = move |connection: &mut rusqlite::Connection| {
            let transaction = connection.transaction()?;
            for (source, folder, place) in &kept {
                root_folder::answer(&transaction, *source, folder, place.as_ref())?;
            }
            Ok(transaction.commit()?)
        };
        self.store.call(keep).await?;
        for read in Arc::make_mut(&mut waiting.reads) {
            read.root_folders.see(library.as_ref());
            for (source, folder, place) in &answers {
                if let Some(place) = place.as_ref().filter(|_| *source == read.source) {
                    read.root_folders.place(folder.clone(), place.clone());
                }
            }
        }
        waiting.looked = Arc::new(self.look(&waiting.reads).await?);
        let unseen = waiting.shown();
        let mut state = self.state.lock().await;
        state.running = unseen.is_empty();
        state.unseen = unseen;
        let answered = state.clone();
        drop(state);
        self.bus.nudge(Nudge::Import {
            running: answered.running,
        });
        if answered.running
            && let Some(waiting) = held.take()
        {
            let (profile_id, by) = (waiting.kept.profile_id.clone(), waiting.kept.by.clone());
            let run = Arc::clone(&self);
            tokio::spawn(run.bring_in(Ok(incoming_of(waiting)), profile_id, by, true));
        }
        Ok(answered)
    }

    /// What the folder at `path` here holds of an unseen one's files.
    async fn try_folder(
        &self,
        reads: &Arc<Vec<Read>>,
        looked: &Arc<Looked>,
        source: ImportSource,
        folder: &Path,
        path: &str,
    ) -> Result<Tried, OperationError> {
        let group = looked.known(source, folder)?.clone();
        let (read, seen) = (Arc::clone(reads), Arc::clone(looked));
        let (path, library) = (PathBuf::from(path.trim()), self.live_library.library());
        let mut tried = bowerbird_core::blocking(move || {
            // Without a trailing `/`.
            let path: PathBuf = path.components().collect();
            seen.try_at(items_of(&read, source), &group, &path, library.as_ref())
        })
        .await?;
        let read = Arc::clone(reads);
        let settle = move |connection: &mut _| {
            tried.settle(connection, items_of(&read, source))?;
            Ok(tried)
        };
        Ok(self.store.call(settle).await?)
    }

    /// The rest of a run once its sources are listed and counted; `all` when it lists all they
    /// hold.
    async fn bring_in(
        self: Arc<Self>,
        incoming: Result<Vec<Incoming>, OperationError>,
        profile_id: ProfileId,
        by: Option<String>,
        all: bool,
    ) {
        let media_paths = self.media_paths();
        let mut held_absent = BTreeMap::new();
        let mut read = TheirRead::default();
        let error = match incoming {
            Ok(sources) => {
                let names: Vec<_> = sources.iter().map(|one| one.source).collect();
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
                    if error.is_none()
                        && let Err(error) = self.store.call(|c| waiting::forget(c)).await
                    {
                        tracing::warn!(%error, "forgetting the import that is done failed");
                    }
                }
                error
            }
            Err(failed) => Some(failed),
        };
        self.refuse_absent_paths(held_absent).await;
        // Before the run ends: what a scan listed before its Title was made is that Title's now.
        if let Err(error) = judge_again(&self.store, &self.bus, &self.live_library).await {
            tracing::error!(%error, "judging the listed files again after an import failed");
        }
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
                Err(failed) => tracing::warn!(error = %failed, "logging import.finished failed"),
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
        let in_setup = self.in_setup().await?;
        let mut listed = Vec::new();
        for source in self.with_kept(sources).await? {
            let holds = source.arr.list().await?;
            if in_setup {
                self.keep_offered(&source.arr).await;
            }
            listed.push((source, holds));
        }
        self.count(&listed).await;
        Ok(listed)
    }

    /// The lists it adds Titles from; none where nothing brings them over.
    async fn their_lists(&self, arr: &Arr) -> Result<Vec<SourceList>, OperationError> {
        match self.lists.get() {
            Some(bring) => bring.shown(arr.source(), &arr.lists().await?).await,
            None => Ok(Vec::new()),
        }
    }

    /// Saves the ticked lists of each source, and keeps every List from what their own were kept
    /// from.
    async fn bring_lists(
        &self,
        sources: &[Source],
        profile_id: &ProfileId,
        ticked: &Ticked,
        by: &str,
    ) -> Result<(), OperationError> {
        let Some(bring) = self.lists.get() else {
            return Ok(());
        };
        let (mut chosen, mut kept_from) = (Vec::new(), Vec::new());
        for source in sources {
            let of = source.arr.source();
            let theirs = source.arr.lists().await?;
            let kept = move |connection: &mut _| source_profile::kept(connection, of);
            let confirmed = self.store.call(kept).await?;
            kept_from.push(barred(of, &theirs.excluded));
            let profiles = theirs.profiles.iter();
            chosen.push(Chosen {
                source: of,
                profiles: profiles
                    .map(|one| {
                        let to = one.mapped(&confirmed, profile_id, &self.profiles);
                        (one.id, to)
                    })
                    .collect(),
                default: profile_id.clone(),
                ticked: match of {
                    ImportSource::Radarr => ticked[0].clone(),
                    ImportSource::Sonarr => ticked[1].clone(),
                },
                theirs,
            });
        }
        bring.bring(chosen, by).await?;
        let bar = move |connection: &mut _| {
            let mut each = kept_from.iter();
            each.try_for_each(|(kind, ids)| bowerbird_lists::bar(connection, *kind, ids))
        };
        Ok(self.store.call(bar).await?)
    }

    /// Names the saved connection of each source with a ticked list and no address: its key is
    /// never read back to a page.
    fn with_saved(
        &self,
        input: &mut ImportInput,
        [radarr, sonarr]: &Ticked,
    ) -> Result<(), OperationError> {
        let Some(bring) = self.lists.get() else {
            return Ok(());
        };
        for (source, ticked, url, api_key) in [
            (
                ImportSource::Radarr,
                radarr,
                &mut input.radarr_url,
                &mut input.radarr_api_key,
            ),
            (
                ImportSource::Sonarr,
                sonarr,
                &mut input.sonarr_url,
                &mut input.sonarr_api_key,
            ),
        ] {
            if ticked.is_empty() || url.is_some() || api_key.is_some() {
                continue;
            }
            let saved = bring.saved.get().access(source, &bring.secrets);
            let access = saved.ok_or_else(|| {
                let (field, name) = (source.as_str(), source.display_name());
                OperationError::new(
                    ErrorKind::InvalidInput,
                    format!("{field}_url: no {name} is saved"),
                )
            })?;
            (*url, *api_key) = (Some(access.url), Some(access.api_key));
        }
        Ok(())
    }

    /// What setup last read of each source, with the lists just brought in named as here.
    async fn keep_brought(&self, sources: &[Source]) -> Result<(), OperationError> {
        let Some(mut found) = self.found().await? else {
            return Ok(());
        };
        for (source, of) in found.each() {
            if let Some(one) = sources.iter().find(|one| one.arr.source() == source) {
                of.lists = self.their_lists(&one.arr).await?;
            }
        }
        let keep = move |connection: &mut _| waiting::keep_found(connection, &found);
        Ok(self.store.call(keep).await?)
    }

    /// Keeps the download client and Trackers the source uses. The import goes on without them.
    async fn keep_offered(&self, arr: &Arr) {
        let source = arr.source();
        let kept = match arr.offered().await {
            Ok(offered) => {
                let keep = move |connection: &mut _| offered.keep(connection, source);
                self.store.call(keep).await.map_err(OperationError::from)
            }
            Err(failed) => Err(failed),
        };
        if let Err(error) = kept {
            tracing::warn!(%error, "reading the download client and indexers failed");
        }
    }

    /// Counts the films and shows listed, before the slow part.
    async fn count(&self, sources: &[(Source, Listed)]) {
        {
            let mut state = self.state.lock().await;
            for (source, listed) in sources {
                state.counts.list(source.arr.source(), listed.len());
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
        sources: Vec<Incoming>,
        media_paths: &MediaPaths,
        profile_id: &ProfileId,
        by: Option<&str>,
        (held_absent, read): (&mut BTreeMap<MediaPathId, usize>, &mut TheirRead),
    ) -> Option<OperationError> {
        let in_paths = media_paths.clone();
        let absent = match bowerbird_core::blocking(move || in_paths.absent()).await {
            Ok(absent) => absent,
            Err(failed) => return Some(failed),
        };
        for Incoming {
            source,
            root_folders,
            profiles,
            items,
        } in sources
        {
            let search = match self.searches_new(source, by).await {
                Ok(search) => search,
                Err(failed) => return Some(failed),
            };
            let arr;
            let mut items = match items {
                Items::Listed(of, listed) => {
                    arr = of;
                    arr.items(listed).await.boxed()
                }
                Items::Read(items) => futures::stream::iter(items.into_iter().map(Ok)).boxed(),
            };
            while let Some(item) = items.next().await {
                let brought = match item {
                    Ok(mut item) => {
                        read.add(&item);
                        root_folders.pick_for(&mut item);
                        let theirs = item.quality_profile.and_then(|id| profiles.get(&id));
                        let profile_id = theirs.map_or(profile_id, |theirs| &theirs.profile_id);
                        let folders = &root_folders;
                        let brought = self.bring(
                            item,
                            folders,
                            (media_paths, &absent),
                            profile_id,
                            by,
                            search,
                        );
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

    /// Reads the headers of the files the Library has no row for.
    async fn read_new(&self, mut found: Vec<FoundFile>) -> Result<Vec<FoundFile>, OperationError> {
        let Some(library) = self.live_library.library() else {
            return Ok(found);
        };
        let at: Vec<_> = (found.iter())
            .map(|file| (file.media_path_id.clone(), file.path.clone()))
            .collect();
        let known = (self.store)
            .call(move |connection| {
                (at.iter())
                    .map(|(id, path)| media_file::is_known(connection, id, path))
                    .collect::<Result<Vec<_>, _>>()
            })
            .await?;
        for (file, _) in found.iter_mut().zip(known).filter(|(_, known)| !known) {
            if let Some(media_path) = library.media_path(&file.media_path_id) {
                let read = FileRead::of(self.reader.as_ref(), &media_path.path, &file.path);
                file.read = Some(read.await);
            }
        }
        Ok(found)
    }

    fn find_trackers(&self, found: &mut [FoundFile]) {
        let Some(trackers) = self.trackers.get() else {
            return;
        };
        let mut ours = None;
        for file in found {
            let grabbed = file.told.grabbed.as_ref();
            if let Some(theirs) = grabbed.and_then(|grabbed| grabbed.indexer.as_deref()) {
                let ours = ours.get_or_insert_with(|| trackers());
                file.tracker = tracker_named(ours.keys(), theirs).cloned();
            }
        }
    }

    /// The Media path of each of the item's files held under one that may not be mounted.
    async fn bring(
        &self,
        mut item: SourceItem,
        root_folders: &RootFolders,
        (media_paths, absent): (&MediaPaths, &BTreeSet<MediaPathId>),
        profile_id: &ProfileId,
        by: Option<&str>,
        search: bool,
    ) -> Result<Vec<MediaPathId>, OperationError> {
        let (media_paths, root_folders) = (media_paths.clone(), root_folders.clone());
        let absent = absent.clone();
        let (item, mut located) = bowerbird_core::blocking(move || {
            item.files = root_folders.here(&item);
            let located = find_files(&media_paths, &absent, &item.files);
            (item, located)
        })
        .await?;
        located.found = self.read_new(located.found).await?;
        self.find_trackers(&mut located.found);
        let left_out = located.left_out();
        let (found, outside) = (located.found, located.outside);
        let held_absent: Vec<MediaPathId> = located.absent.into_iter().map(|(id, _)| id).collect();
        let profile_id = profile_id.clone();
        let by = by.map(str::to_owned);
        let (kind, name, year) = (item.kind, item.name.clone(), item.year);
        let paths = outside.iter().take(LISTED);
        let paths: Vec<String> = paths.map(|f| f.path.display().to_string()).collect();
        let files_outside = count(outside.len());
        let profiles = self.profiles.clone();
        let brought = self
            .store
            .call(move |connection| {
                let transaction = connection.transaction()?;
                // Renamed or deleted since the run read it.
                let profile_id = match profiles.get(&profile_id) {
                    Ok(_) => profile_id,
                    Err(_) => match by.as_deref().and_then(|by| by.parse().ok()) {
                        Some(user) => {
                            want::new_want_profile(&transaction, &profiles, &Caller::User(user))?
                        }
                        None => profiles.default_profile(),
                    },
                };
                let brought = import_item(
                    &transaction,
                    &item,
                    &found,
                    &left_out,
                    &profile_id,
                    by.as_deref(),
                )?;
                if search && let Some(want_id) = &brought.want_added {
                    want::ask_imported(&transaction, want_id)?;
                }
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
        let Some(library) = self.live_library.library() else {
            return;
        };
        for (media_path_id, held) in held_absent {
            let Some(path) = library.media_path(&media_path_id).map(|m| m.path.clone()) else {
                continue;
            };
            let id = media_path_id.clone();
            let refused = self
                .store
                .call(move |connection| {
                    let recorded = media_file::live_paths(connection, &id)?;
                    match bowerbird_library::absent(&path, &recorded, held) {
                        Some(absent) => {
                            bowerbird_library::refuse_absent(connection, &id, &path, &absent)
                        }
                        None => Ok(Vec::new()),
                    }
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

fn confirmed_of(sources: &[Source]) -> Vec<(ImportSource, Confirmed, RootFolders)> {
    let each = sources.iter().map(|source| {
        let folders = source.root_folders.clone();
        (source.arr.source(), source.confirmed.clone(), folders)
    });
    each.collect()
}

fn incoming_of(waiting: Waiting) -> Vec<Incoming> {
    let reads = Arc::try_unwrap(waiting.reads).unwrap_or_else(|reads| (*reads).clone());
    let each = reads.into_iter().zip(waiting.kept.sources);
    each.map(|(read, of)| Incoming {
        source: read.source,
        root_folders: read.root_folders,
        profiles: of.profiles,
        items: Items::Read(read.items),
    })
    .collect()
}

fn nothing_waits() -> OperationError {
    OperationError::new(ErrorKind::Conflict, "no import waits for a folder")
        .with_hint("run import_run; in setup import_get lists the folders it waits for as `unseen`")
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

pub struct ImportCheck(Arc<Shared>);

impl Operation for ImportCheck {
    const NAME: &'static str = "import_check";
    const DESCRIPTION: &'static str = "Count what import_run would find in a Radarr, a Sonarr or \
        both, with each root folder's media path, each quality profile's profile and the lists \
        they add from. Reads no episode and no disk. Changes nothing; the API key is not kept.";
    const READ_ONLY: bool = true;
    const CLASS: ToolClass = ToolClass::LiveRead;
    type Input = ImportInput;
    type Output = ImportFound;

    async fn call(
        &self,
        _: CallContext,
        input: ImportInput,
    ) -> Result<ImportFound, OperationError> {
        let (sources, profile_id) = self.0.sources(input)?;
        let sources = self.0.with_kept(sources).await?;
        let mut found = ImportFound::default();
        for source in sources {
            let listed = source.arr.list().await?;
            let profiles = self.0.mapped(&source, &listed, &profile_id);
            let automations = listed.automations(source.arr.source());
            let names = listed.names(source.arr.source());
            let lists = self.0.their_lists(&source.arr).await?;
            let counted = listed.counted();
            let items = counted.iter().map(|(item, files)| (item, *files));
            let counts = SourceFound {
                automations,
                names,
                lists,
                ..SourceFound::of(items, &source.root_folders, profiles)
            };
            found.set(source.arr.source(), counts);
        }
        Ok(found)
    }
}

pub struct ImportRun(Arc<Shared>);

impl Operation for ImportRun {
    const NAME: &'static str = "import_run";
    const DESCRIPTION: &'static str = "Bring what a Radarr, a Sonarr or both hold into the \
        library, writing nothing to them: each film and show becomes a title with its ids and \
        tags, its files under a media path are adopted where they lie (others are listed, never \
        moved), and each monitored one gets its want, scoped to what the source monitors, under \
        the profile its quality profile maps to. A held title the source monitors nothing of \
        takes that profile too, set Locked. A title with a want widens it; a canceled one stays \
        canceled. Under a media path that may not be mounted, files count as held, nothing is \
        wanted, and a scan_refused warning opens. Answers at once; import_get follows it. \
        Running it again adds only what is new. In setup it brings nothing in while import_get \
        lists `unseen` folders: import_rescan answers them. In setup with no media path only the \
        titles come in; import_get's `found` then lists the root folders and `waits_for_path` is \
        set: save a media path, then import_run with no address goes on.";
    const CLASS: ToolClass = ToolClass::Download;
    type Input = ImportInput;
    type Output = ImportState;

    async fn call(
        &self,
        context: CallContext,
        mut input: ImportInput,
    ) -> Result<ImportState, OperationError> {
        let by = context.caller.to_string();
        let ticked = [
            std::mem::take(&mut input.radarr_lists),
            std::mem::take(&mut input.sonarr_lists),
        ];
        if input.keep_only {
            self.0.keep_confirmed(self.0.confirmed(&input)?).await?;
            self.0.with_saved(&mut input, &ticked)?;
            if !input.names_none() {
                let (sources, profile_id) = self.0.sources(input)?;
                if ticked.iter().any(|names| !names.is_empty()) {
                    (self.0)
                        .bring_lists(&sources, &profile_id, &ticked, &by)
                        .await?;
                    self.0.keep_brought(&sources).await?;
                }
            }
            return Ok(self.0.state.lock().await.clone());
        }
        if input.names_none()
            && let Some(state) = Arc::clone(&self.0).goes_on(&input).await?
        {
            return Ok(state);
        }
        let (sources, profile_id, state) = self.0.claim(input, Asked::Person).await?;
        // Nothing is awaited between `claim` and the spawn: a dropped call would otherwise
        // leave `running` set with no run behind it.
        let by = Some(by);
        let run = Arc::clone(&self.0);
        tokio::spawn(async move {
            run.ask_again(&sources).await;
            run.run(sources, profile_id, by, &ticked).await;
        });
        Ok(state)
    }
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportGetInput {
    /// Unsaved, counted as saved.
    #[serde(default)]
    pub trackers: Vec<Value>,
}

pub struct ImportGet(Arc<Shared>);

impl Operation for ImportGet {
    const NAME: &'static str = "import_get";
    const DESCRIPTION: &'static str = "The import running, or the last one since Bowerbird \
        started: its counts, what it did and why it stopped, if it did. `compared`: what \
        is missing here; look at it before the first tracker, which starts a search for all of \
        it. `offers`, in setup: the download client, Prowlarr and Torznab indexers they use, to save \
        with settings_save once the person agrees and gives the password or key; its `left_out`: \
        the indexers that cannot come in, and why.";
    const READ_ONLY: bool = true;
    type Input = ImportGetInput;
    type Output = ImportState;

    async fn call(
        &self,
        _: CallContext,
        input: ImportGetInput,
    ) -> Result<ImportState, OperationError> {
        let mut state = self.0.state.lock().await.clone();
        state.found = self.0.found().await?;
        if self.0.in_setup().await? {
            let read = |connection: &mut _| ImportOffers::kept(connection);
            let mut offers = self.0.store.call(read).await?;
            let mut trackers = match self.0.lists.get() {
                Some(BringLists { config, .. }) => read_here(&self.0.store, config).await?,
                None => Vec::new(),
            };
            let unsaved = input.trackers.iter();
            trackers.extend(unsaved.map(|item| Site::of_tracker(item, |_| None)));
            offers.mark(&trackers);
            state.offers = Some(offers);
        }
        if let Some(library) = self.0.live_library.library()
            && !state.running
        {
            let read = move |connection: &mut _| library_compared(connection, &library);
            state.compared = Some(self.0.store.call(read).await?);
        }
        Ok(state)
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportFolderCheckInput {
    pub source: ImportSource,
    /// One of import_get's `unseen`.
    pub folder: String,
    /// The folder here that may be the same.
    pub path: String,
}

pub struct ImportFolderCheck(Arc<Shared>);

impl Operation for ImportFolderCheck {
    const NAME: &'static str = "import_folder_check";
    const DESCRIPTION: &'static str = "How many files of a folder in import_get's `unseen` a \
        folder here holds, and why it is not the same folder, if it is not. Changes nothing.";
    const READ_ONLY: bool = true;
    type Input = ImportFolderCheckInput;
    type Output = FolderLooked;

    async fn call(
        &self,
        _: CallContext,
        input: ImportFolderCheckInput,
    ) -> Result<FolderLooked, OperationError> {
        let (reads, looked) = {
            let waiting = self.0.waiting.lock().await;
            let waiting = waiting.as_ref().ok_or_else(nothing_waits)?;
            (Arc::clone(&waiting.reads), Arc::clone(&waiting.looked))
        };
        let folder = PathBuf::from(input.folder);
        let tried = (self.0)
            .try_folder(&reads, &looked, input.source, &folder, &input.path)
            .await?;
        Ok(tried.looked)
    }
}

/// Where a folder of import_get's `unseen` is here.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FolderAnswer {
    pub source: ImportSource,
    pub folder: String,
    /// The same folder here: a media path, or a folder in one. Always given: null imports without its files.
    // Required, so one forgotten leaves no files out.
    #[serde(deserialize_with = "Option::deserialize")]
    pub path: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportRescanInput {
    /// Those to answer; one not named is looked for again as it is.
    #[serde(default)]
    pub folders: Vec<FolderAnswer>,
}

pub struct ImportRescan(Arc<Shared>);

impl Operation for ImportRescan {
    const NAME: &'static str = "import_rescan";
    const DESCRIPTION: &'static str = "In setup: say where the folders in import_get's `unseen` \
        are here, and look again. Take a `suggested` path, or one import_folder_check finds the \
        files in. Later imports keep it. Once none is left the import goes on by itself.";
    const CLASS: ToolClass = ToolClass::Download;
    type Input = ImportRescanInput;
    type Output = ImportState;

    async fn call(
        &self,
        _: CallContext,
        input: ImportRescanInput,
    ) -> Result<ImportState, OperationError> {
        // In a task of its own: a dropped call would else keep an answer and not go on.
        let shared = Arc::clone(&self.0);
        let done = tokio::spawn(shared.rescan(input.folders)).await;
        done.map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))?
    }
}
