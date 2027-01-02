//! The engine tests' World: a store, a bus, the fakes, and Engines over them.
#![allow(
    clippy::unwrap_used,
    dead_code,
    reason = "test helpers; each test file uses part of them"
)]

mod rig;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use bowerbird_config::{Live, SavedSettings, Settings};
use bowerbird_core::LibraryPath;
use bowerbird_core::fake::{
    FakeContainerReader, FakeDownloadClient, FakeMetadataSource, FakePlacer,
};
use bowerbird_core::id::{
    JobId, LibraryId, MediaFileId, MediaPathId, PartId, ProfileId, ReleaseId, TitleId, TrackerId,
    UserId, WantId,
};
use bowerbird_core::plugin::{
    DestinationPath, DownloadClient, MetadataSource, PartMetadata, Placed, PlacementMethod, Placer,
    ReleaseDates, ShowStatus, SourcePath, StorageProbe, TitleFacts, TitleMetadata, TitleQuery,
    TrackerProtocol,
};
use bowerbird_core::store::{Store, StoreError};
use bowerbird_core::{
    Caller, DownloadLink, EventBus, ExternalIds, Kind, Library, MediaPath, Mode, OperationError,
    PartState, Profile, Registry, Release, Scope, Span, Want, Warning, WarningKind,
};
use bowerbird_engine::{
    CleanupSettings, DownloadClientNow, DownloadSettings, Engine, EngineSettings, Job,
    MatchingSettings, Plugins, ScheduleSettings, ScoringSettings, StepResult, StorageSettings,
    Trackers,
};
use bowerbird_library::media_file::{self, NewMediaFile};
use bowerbird_library::placer::FilePlacer;
use bowerbird_library::{LiveLibrary, media_path_storage};
use bowerbird_profiles::{Profiles, TrackerOrder};
use bowerbird_titles::want::{self, NewWant, TrackerOrderOf};
use bowerbird_titles::warning;
use futures::FutureExt as _;
use futures::future::BoxFuture;
use tempfile::TempDir;
use tokio::sync::{Notify, watch};

#[allow(unused_imports, reason = "a program that only needs a World")]
pub use rig::*;

pub struct World {
    pub dir: TempDir,
    pub store: Store,
    pub bus: EventBus,
    pub client: Arc<FakeDownloadClient>,
    /// The client chosen now, when it is no longer `client`.
    pub switched_to: Arc<Mutex<Option<Arc<FakeDownloadClient>>>>,
    pub placer: Arc<FakePlacer>,
    pub live_library: LiveLibrary,
    pub schedule_settings: ScheduleSettings,
    pub cleanup: CleanupSettings,
    /// Unchecked videos placed.
    pub storage: StorageSettings,
    /// What every Engine and registry of this World runs in.
    pub mode: Mode,
}

/// `scoring` with no wait: a Feed's Release is chosen on the poll that brings it.
pub fn choosing_at_once() -> Live<ScoringSettings> {
    Live::fixed(ScoringSettings {
        wait_for_better: Span::from_seconds(0),
        ..ScoringSettings::default()
    })
}

impl World {
    /// One Media path, `films` at `<dir>/films`.
    pub fn new() -> Self {
        Self::with_media_paths(|dir| vec![("films", dir.join("films"))])
    }

    /// Stores an Automation as a save does.
    pub async fn automate(&self, id: &'static str, item: serde_json::Value) {
        let one: bowerbird_automations::Automation = serde_json::from_value(item).unwrap();
        self.store
            .call(move |c| {
                let id = bowerbird_core::id::AutomationId::new(id);
                bowerbird_titles::testing::save_automation(c, &id, &one)
            })
            .await
            .unwrap();
    }

    /// The Library's `media_paths` in the temp folder. Each folder is made unless something is
    /// there already (a symlink a test made): a Media path that is not there is a disk not
    /// mounted, where the Guard places nothing.
    pub fn with_media_paths(
        media_paths: impl FnOnce(&Path) -> Vec<(&'static str, PathBuf)>,
    ) -> Self {
        let dir = TempDir::new().unwrap();
        let store = bowerbird_titles::testing::store_with_automations(&dir);
        let media_paths = media_paths(dir.path());
        for (_, path) in &media_paths {
            if !path.exists() {
                std::fs::create_dir_all(path).unwrap();
            }
        }
        let live_library = live_library(&media_paths);
        Self {
            dir,
            store,
            bus: EventBus::default(),
            client: Arc::new(FakeDownloadClient::default()),
            switched_to: Arc::default(),
            placer: Arc::new(FakePlacer::default()),
            live_library,
            schedule_settings: ScheduleSettings::default(),
            cleanup: CleanupSettings::default(),
            storage: StorageSettings {
                allow_unchecked_files: true,
                ..StorageSettings::default()
            },
            mode: Mode::default(),
        }
    }

    pub fn path(&self, relative: impl AsRef<Path>) -> PathBuf {
        self.dir.path().join(relative)
    }

    /// A User named `name`, as `user_add` stores one.
    pub async fn person(&self, name: &'static str) -> Caller {
        let id = UserId::generate();
        let user = id.clone();
        self.store
            .call(move |c| {
                let body = serde_json::json!({
                    "id": user,
                    "email": "someone@example.test",
                    "display_name": name,
                    "password_hash": null,
                    "new_want_profile_id": null,
                    "added_at": "2026-12-01T00:00:00Z",
                });
                c.execute(
                    "INSERT INTO user (id, email, body) VALUES (?1, ?2, ?3)",
                    (&user, "someone@example.test", body.to_string()),
                )?;
                Ok(())
            })
            .await
            .unwrap();
        Caller::User(id)
    }

    /// The open Warnings of `kind`.
    pub async fn open_warnings(&self, kind: WarningKind) -> Vec<Warning> {
        let open = self.store.call(|c| warning::list(c)).await.unwrap();
        open.into_iter().filter(|open| open.kind == kind).collect()
    }

    /// Every due Want and Part in one `pace`.
    pub fn settings(&self) -> EngineSettings {
        EngineSettings {
            start_spacing_seconds: 1,
            ..EngineSettings::default()
        }
    }

    /// No Tracker, no Profile, a metadata source that knows nothing, and the World's
    /// download client and Placer.
    pub fn plugins(&self) -> Plugins {
        let (client, now) = (self.client.clone(), Arc::clone(&self.switched_to));
        let download_client = move || {
            let now = now.lock().unwrap().clone();
            Some(now.unwrap_or_else(|| client.clone()) as Arc<dyn DownloadClient>)
        };
        let client = self.client.clone();
        Plugins {
            metadata_source: Arc::new(FakeMetadataSource::default()),
            trackers: Arc::new(BTreeMap::new),
            tracker_order: points(&[]),
            profiles: profiles(serde_json::json!({})),
            download_client: Arc::new(download_client),
            // At any address: one client can have two.
            former_client: Arc::new(move |kind, _| {
                (client.kind() == kind).then(|| client.clone() as Arc<dyn DownloadClient>)
            }),
            processor: None,
            container_reader: Arc::new(FakeContainerReader),
            placer: self.placer.clone(),
            seeding_rules: Arc::new(|_| bowerbird_core::SeedingRule::UNMANAGED),
            cross_seeding: Arc::new(|_| None),
            hit_and_run_threshold: Arc::new(|_| None),
        }
    }

    /// A fresh Engine over the World's store: a restart, when one ran before.
    pub fn engine(&self, settings: EngineSettings, plugins: Plugins) -> Engine {
        self.engine_in(settings, plugins, self.live_library.clone())
    }

    /// [`World::engine`] over another Library.
    pub fn engine_in(
        &self,
        settings: EngineSettings,
        plugins: Plugins,
        live_library: LiveLibrary,
    ) -> Engine {
        self.engine_as(self.mode, settings, plugins, live_library)
    }

    /// [`World::engine_in`], started in `mode`.
    pub fn engine_as(
        &self,
        mode: Mode,
        settings: EngineSettings,
        plugins: Plugins,
        live_library: LiveLibrary,
    ) -> Engine {
        self.engine_scored(choosing_at_once(), mode, settings, plugins, live_library)
    }

    /// [`World::engine_as`] with `scoring.wait_for_better` set.
    pub fn engine_waiting(
        &self,
        wait_for_better: Span,
        mode: Mode,
        settings: EngineSettings,
        plugins: Plugins,
        live_library: LiveLibrary,
    ) -> Engine {
        let scoring = Live::fixed(ScoringSettings {
            wait_for_better,
            ..ScoringSettings::default()
        });
        self.engine_scored(scoring, mode, settings, plugins, live_library)
    }

    fn engine_scored(
        &self,
        scoring: Live<ScoringSettings>,
        mode: Mode,
        settings: EngineSettings,
        plugins: Plugins,
        live_library: LiveLibrary,
    ) -> Engine {
        Engine::new(
            Live::fixed(settings),
            scoring,
            Live::fixed(MatchingSettings::default()),
            Live::fixed(Default::default()),
            Live::fixed(self.storage.clone()),
            Live::fixed(DownloadSettings::default()),
            Live::fixed(self.schedule_settings.clone()),
            Live::fixed(self.cleanup.clone()),
            self.store.clone(),
            self.bus.clone(),
            plugins,
            live_library,
            Default::default(),
            mode,
        )
    }

    /// An Engine over the sections `serve` claims from `<dir>/state`, each at its default
    /// until [`Saving::save`] changes it.
    pub fn saving_engine(&self, plugins: Plugins) -> (Engine, Saving) {
        self.saving_engine_with(|_| plugins)
    }

    /// [`World::saving_engine`], its Plugins made with the `scoring` section it reads.
    pub fn saving_engine_with(
        &self,
        plugins: impl FnOnce(&Live<ScoringSettings>) -> Plugins,
    ) -> (Engine, Saving) {
        let state = self.path("state");
        let files = bowerbird_config::testing::config_files(&state, []);
        let mut settings = Settings::load(&files);
        let engine_settings: Live<EngineSettings> = settings.section();
        let scoring: Live<ScoringSettings> = settings.section();
        let plugins = plugins(&scoring);
        let engine = Engine::new(
            engine_settings,
            scoring,
            settings.section(),
            settings.section(),
            settings.section(),
            settings.section(),
            settings.section(),
            settings.section(),
            self.store.clone(),
            self.bus.clone(),
            plugins,
            self.live_library.clone(),
            Default::default(),
            self.mode,
        );
        let saved = SavedSettings::new(settings.finish());
        (engine, Saving(saved))
    }

    /// The store's operations over this World, under `profiles`.
    pub fn registry(&self, profiles: &Profiles) -> Registry {
        self.registry_changing(
            profiles,
            &bowerbird_titles::testing::no_ask_again(),
            &bowerbird_titles::testing::no_match_at(),
            &bowerbird_titles::testing::no_search_at(),
            &bowerbird_titles::testing::no_picks(),
            bowerbird_engine::judged_of(profiles.clone()),
        )
    }

    /// [`World::registry`] with `engine`'s operations and the Rules' (`release_explain`,
    /// `profile_check`), as the binary has them.
    pub fn registry_with(&self, profiles: &Profiles, engine: &Engine) -> Registry {
        self.registry_picking(profiles, engine, &engine.pick_of())
    }

    /// [`World::registry_with`], with title_create's picks going through `pick_of`.
    pub fn registry_picking(
        &self,
        profiles: &Profiles,
        engine: &Engine,
        pick_of: &want::PickOf,
    ) -> Registry {
        let mut registry = self.registry_changing(
            profiles,
            &engine.ask_again_of(),
            &engine.match_at_of(),
            &engine.search_at_of(),
            pick_of,
            engine.served().judged_of,
        );
        let config = bowerbird_config::testing::no_config(&self.store);
        bowerbird_engine::register(&mut registry, engine, &self.store, &config).unwrap();
        bowerbird_profiles::register(
            &mut registry,
            profiles,
            engine.chain_settings_of(),
            want::title_of(self.store.clone()),
            engine.decide_of(),
        )
        .unwrap();
        registry
    }

    fn registry_changing(
        &self,
        profiles: &Profiles,
        ask_again_of: &want::AskAgainOf,
        match_at_of: &want::MatchAtOf,
        search_at_of: &want::SearchAtOf,
        pick_of: &want::PickOf,
        judged_of: want::JudgedOf,
    ) -> Registry {
        let mut registry = Registry::default();
        bowerbird_titles::register(
            &mut registry,
            &self.store,
            &self.bus,
            profiles,
            self.live_library.config(),
            &bowerbird_titles::want::Served {
                unplaceable_of: media_path_storage::unplaceable_of(
                    self.live_library.clone(),
                    self.mode,
                ),
                has_tracker: Arc::new(|_| true),
                is_searched: Arc::new(|_| true),
                judged_of,
            },
            &(Arc::new(|_: &bowerbird_core::Title| bowerbird_profiles::TrackerOrder::default())
                as want::TrackerOrderOf),
            &bowerbird_titles::testing::default_languages(),
            ask_again_of,
            match_at_of,
            search_at_of,
            &bowerbird_library::media_file::adopt_kept_of(self.live_library.clone()),
            pick_of,
            &bowerbird_titles::testing::no_remove_refused(),
            &bowerbird_config::testing::no_files(),
        )
        .unwrap();
        registry
    }

    /// `job_get`'s answer for `job`, as a user reads it.
    pub async fn job_output(&self, engine: &Engine, job: &Job) -> serde_json::Value {
        let mut registry = Registry::default();
        let config = bowerbird_config::testing::no_config(&self.store);
        bowerbird_engine::register(&mut registry, engine, &self.store, &config).unwrap();
        let context = bowerbird_core::CallContext {
            caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
        };
        registry
            .call(context, "job_get", serde_json::json!({ "job_id": job.id }))
            .await
            .unwrap()
    }

    /// `job` and its steps, through `job_get`.
    pub async fn job(&self, engine: &Engine, job: &Job) -> (Job, Vec<StepResult>) {
        job_and_steps(&self.job_output(engine, job).await)
    }

    /// Live media file rows, `media_path:path`.
    pub async fn live(&self) -> Vec<String> {
        self.store
            .call(|c| {
                let mut statement = c.prepare(
                    "SELECT media_path_id || ':' || path FROM media_file
                     WHERE json_extract(body, '$.replaced_by') IS NULL
                         AND json_extract(body, '$.gone_at') IS NULL
                     ORDER BY 1",
                )?;
                let rows = statement.query_map([], |r| r.get::<_, String>(0))?;
                Ok(rows.collect::<Result<Vec<String>, _>>()?)
            })
            .await
            .unwrap()
    }

    /// A film held in `media_path` with no Want, so the Media path stays loaded when a test
    /// deletes its own files there.
    pub async fn another_film_stays(&self, media_path: &'static str) {
        self.store
            .call(move |c| {
                let ids = ExternalIds::default();
                let title = want::title_for(c, Kind::Film, "Still Water", Some(1998), &ids)?;
                let part = want::film_part(c, &title.unwrap().0)?;
                want::set_part_state(c, &part, PartState::Available)?;
                let path = "Still Water (1998)/Still Water (1998).mkv";
                hold(
                    c,
                    &part,
                    media_path,
                    path,
                    0,
                    r#"{"resolution":"1080p","three_d":false,"interlaced":false}"#,
                )
            })
            .await
            .unwrap();
    }

    /// Every look at a Media path was made `seconds` earlier.
    pub fn age_looks(&self, seconds: u64) {
        let by = std::time::Duration::from_secs(seconds);
        self.live_library.looks().age(by);
    }

    /// A Want for the film under `profile`, matched the way a metadata source leaves it:
    /// one Part in `state`, `running` minutes long when known.
    pub async fn matched_film(
        &self,
        name: &str,
        year: u16,
        profile: &str,
        state: PartState,
        running: Option<u32>,
    ) -> (Want, PartId) {
        let (bus, name, profile) = (self.bus.clone(), name.to_owned(), ProfileId::new(profile));
        self.store
            .call(move |c| {
                let new = NewWant {
                    kind: Kind::Film,
                    name,
                    year: Some(year),
                    ids: ExternalIds::default(),
                    scope: Scope::default(),
                    profile_id: profile,
                };
                let want = want::add(c, &bus, new, "local")?;
                c.execute(
                    "UPDATE want SET body = json_set(body, '$.matched_at', '2026-12-11T00:00:00Z')
                     WHERE id = ?1",
                    [&want.id],
                )?;
                c.execute(
                    "UPDATE title SET body = json_set(body, '$.ids.tmdb_id', json(?2)) WHERE id = ?1",
                    (&want.title.id, matched_id().to_string()),
                )?;
                let part_id = want::film_part(c, &want.title.id)?;
                want::set_part_state(c, &part_id, state)?;
                c.execute(
                    "UPDATE part SET body = json_set(body, '$.running_minutes', ?2) WHERE id = ?1",
                    (&part_id, running),
                )?;
                Ok((want, part_id))
            })
            .await
            .unwrap()
    }
}

impl World {
    /// A Want for the show and its new episodes under `profile`, matched to `episodes`
    /// `(season, number)`, each out, missing and `running` minutes long. The source gives no
    /// status, so the show counts as running and the Want stays open once all are held.
    pub async fn matched_show(
        &self,
        name: &str,
        year: u16,
        profile: &str,
        episodes: &[(u32, u32)],
        running: Option<u32>,
    ) -> Want {
        self.matched_show_with(
            name,
            year,
            profile,
            episodes,
            running,
            TitleFacts::default(),
        )
        .await
    }

    /// [`World::matched_show`] with the metadata's `facts`, which give its Tags.
    pub async fn matched_show_with(
        &self,
        name: &str,
        year: u16,
        profile: &str,
        episodes: &[(u32, u32)],
        running: Option<u32>,
        facts: TitleFacts,
    ) -> Want {
        let metadata = TitleMetadata {
            ids: ExternalIds {
                tmdb_id: Some(matched_id()),
                ..ExternalIds::default()
            },
            parts: episodes
                .iter()
                .map(|&(season, number)| PartMetadata {
                    season: Some(season),
                    number: Some(number),
                    release_dates: ReleaseDates {
                        air: Some(format!("{year}-01-01")),
                        ..ReleaseDates::default()
                    },
                    running_minutes: running,
                    ..PartMetadata::default()
                })
                .collect(),
            facts,
            ..TitleMetadata::new(Kind::Show, name, Some(year))
        };
        self.matched_metadata(metadata, profile).await
    }

    /// Matches the show's Want to `metadata`, leaving every episode but `kept` skipped, as one
    /// left missing by a person's answer is.
    pub async fn match_keeping(
        &self,
        want_id: &WantId,
        metadata: TitleMetadata,
        kept: &[(u32, u32)],
    ) {
        let (bus, want_id, kept) = (self.bus.clone(), want_id.clone(), kept.to_vec());
        self.store
            .call(move |c| {
                let today = bowerbird_core::date::today();
                let (now, adopts) = (bowerbird_core::date::now_seconds(), want::adopts_nothing());
                let want = want::match_title(
                    c, &bus, &want_id, &metadata, None, &today, now, &adopts, None,
                )?;
                for part in want::parts(c, &want.title.id)? {
                    let at = part.part_number().map(|at| (at.season, at.number));
                    if !at.is_some_and(|at| kept.contains(&at)) {
                        want::set_part_state(c, &part.id, PartState::Skipped)?;
                    }
                }
                Ok(())
            })
            .await
            .unwrap();
    }

    /// A Want for the show `metadata` gives, under `profile`, matched to it.
    pub async fn matched_metadata(&self, metadata: TitleMetadata, profile: &str) -> Want {
        let (bus, profile) = (self.bus.clone(), ProfileId::new(profile));
        let (name, year) = (metadata.name.clone(), metadata.year);
        self.store
            .call(move |c| {
                let new = NewWant {
                    kind: Kind::Show,
                    name,
                    year,
                    ids: ExternalIds::default(),
                    scope: Scope::default(),
                    profile_id: profile,
                };
                let want = want::add(c, &bus, new, "local")?;
                let today = bowerbird_core::date::today();
                want::match_title(
                    c,
                    &bus,
                    &want.id,
                    &metadata,
                    None,
                    &today,
                    bowerbird_core::date::now_seconds(),
                    &want::adopts_nothing(),
                    None,
                )
            })
            .await
            .unwrap()
    }
}

/// A TMDB id no other matched Title of the test has: a Title with none is not matched.
pub fn matched_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(970_000_000);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// A Library of `media_paths`, the first taking every film and show, the rest none.
pub fn live_library(media_paths: &[(&str, PathBuf)]) -> LiveLibrary {
    LiveLibrary::new(watch::channel(library(media_paths)).1)
}

/// The Config items of [`live_library`]'s Library. Downloads go to `downloads` beside each.
pub fn library(media_paths: &[(&str, PathBuf)]) -> Arc<BTreeMap<LibraryId, Library>> {
    let library = Library {
        media_paths: media_paths
            .iter()
            .enumerate()
            .map(|(at, (id, path))| MediaPath {
                id: MediaPathId::new(*id),
                path: path.clone(),
                download_folder: Some(path.with_file_name("downloads")),
                films: at == 0,
                shows: at == 0,
                tags: Vec::new(),
            })
            .collect(),
    };
    Arc::new(BTreeMap::from([(LibraryId::new(Library::ID), library)]))
}

/// The upgrade threshold of docs/architecture/choosing.md's examples, which these tests are.
pub fn examples_scoring() -> bowerbird_core::Scoring {
    bowerbird_core::Scoring {
        films_upgrade_threshold: 100,
        shows_upgrade_threshold: 100,
        ..bowerbird_core::Scoring::default()
    }
}

/// Profiles by id, as Config holds them.
pub fn profiles(by_id: serde_json::Value) -> Profiles {
    let profiles: BTreeMap<ProfileId, Profile> = serde_json::from_value(by_id).unwrap();
    Profiles::new(watch::channel(Arc::new(profiles)).1).with_scoring(Arc::new(examples_scoring))
}

/// The Trackers, by id.
pub fn trackers(all: Vec<(&str, Arc<dyn TrackerProtocol>)>) -> Arc<Trackers> {
    let all: BTreeMap<TrackerId, Arc<dyn TrackerProtocol>> = all
        .into_iter()
        .map(|(id, tracker)| (TrackerId::new(id), tracker))
        .collect();
    Arc::new(move || all.clone())
}

/// The points of the Trackers in `all`, those with none left out.
pub fn points(all: &[(&str, i64)]) -> TrackerOrderOf {
    let points = (all.iter())
        .map(|(id, points)| (TrackerId::new(*id), *points))
        .collect();
    let order = TrackerOrder { points };
    Arc::new(move |_| order.clone())
}

/// The quality of a file whose name and headers say nothing.
pub const NOT_READ: &str = r#"{"three_d": false, "interlaced": false}"#;

/// A live media file of `part_id`, as a placement records one, on disk; `quality` is its JSON.
pub fn hold(
    connection: &rusqlite::Connection,
    part_id: &PartId,
    media_path: &str,
    path: &str,
    bytes: u64,
    quality: &str,
) -> Result<MediaFileId, StoreError> {
    on_disk(connection, media_path, path, bytes);
    recorded(connection, part_id, media_path, path, bytes, quality)
}

/// [`hold`] with no file on disk.
pub fn recorded(
    connection: &rusqlite::Connection,
    part_id: &PartId,
    media_path: &str,
    path: &str,
    bytes: u64,
    quality: &str,
) -> Result<MediaFileId, StoreError> {
    media_file::record(
        connection,
        &NewMediaFile {
            quality: serde_json::from_str(quality)?,
            ..NewMediaFile::new(
                part_id.clone(),
                MediaPathId::new(media_path),
                LibraryPath::new(path),
                bytes,
            )
        },
    )
}

/// Writes `bytes` zeros at `path` in the World's folder `media_path`, unless a file is there: a
/// Media path with none of its recorded files on disk is not loaded.
pub fn on_disk(connection: &rusqlite::Connection, media_path: &str, path: &str, bytes: u64) {
    let store = Path::new(connection.path().unwrap());
    let file = store.parent().unwrap().join(media_path).join(path);
    if !file.exists() {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let file = std::fs::File::create(file).unwrap();
        file.set_len(bytes).unwrap();
    }
}

/// The Job and steps of a `job_get` answer.
pub fn job_and_steps(output: &serde_json::Value) -> (Job, Vec<StepResult>) {
    (
        serde_json::from_value(output["job"].clone()).unwrap(),
        serde_json::from_value(output["steps"].clone()).unwrap(),
    )
}

/// A byte with five seeders, which only a Level with no size range takes; its link reads
/// `secret`, so a test can check no answer leaks it.
pub fn release_from(tracker: &str, name: &str) -> Release {
    let tracker = TrackerId::new(tracker);
    Release {
        id: ReleaseId::of(&tracker, name),
        tracker_id: tracker,
        name: name.into(),
        link: DownloadLink::marked(
            "magnet:?xt=urn:btih:secret",
            &bowerbird_core::Access::default(),
        ),
        bytes: Some(1),
        seeders: Some(5),
        peers: None,
        published_at: None,
        ids: ExternalIds::default(),
        info_url: None,
        info_hash: None,
        category_language: None,
        added_dub: None,
        category: None,
        site_id: None,
    }
}

/// The file's bytes, or a panic naming it.
pub fn read(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// `task_list`'s Tasks in the order queued; the list puts running ones first and ended ones last
/// queued first.
pub fn queue_order(listed: &serde_json::Value) -> Vec<serde_json::Value> {
    let mut items = listed["items"].as_array().cloned().unwrap_or_default();
    items.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    items
}

/// Real now: the store stamps Jobs with its own clock, so a test clock starts here.
pub fn now() -> i64 {
    bowerbird_core::date::now_seconds()
}

/// A day in seconds.
pub const DAY: i64 = 86_400;

/// The step of a walk over hours or days that asks whether something happens, not how fast. The
/// worker looks far more often, but what is due stays due until its next look, so an hourly look
/// sees the same at a fraction of the cost. A test of a pace steps by that pace.
pub const LOOK: usize = 3600;

/// Seven days in seconds.
pub const WEEK: i64 = 7 * DAY;

/// A Managed Tracker rule with `days` of seed time.
pub fn managed(
    ratio: Option<f64>,
    days: Option<u32>,
    when: bowerbird_core::RemoveWhen,
) -> bowerbird_core::SeedingRule {
    bowerbird_core::SeedingRule {
        enabled: true,
        ratio,
        seed_time: days.map(bowerbird_core::Span::days),
        remove_when: when,
    }
}

/// Every Tracker's rule is `rule`.
pub fn fixed(rule: bowerbird_core::SeedingRule) -> Arc<bowerbird_engine::SeedingRules> {
    Arc::new(move |_| rule.clone())
}

/// The one Tracker's rule as Config holds it now: `None` once the Tracker is removed.
#[derive(Clone)]
pub struct Saved(Arc<std::sync::Mutex<Option<bowerbird_core::SeedingRule>>>);

impl Saved {
    pub fn new(rule: bowerbird_core::SeedingRule) -> Self {
        Self(Arc::new(std::sync::Mutex::new(Some(rule))))
    }

    pub fn set(&self, rule: Option<bowerbird_core::SeedingRule>) {
        *self.0.lock().unwrap() = rule;
    }

    pub fn rules(&self) -> Arc<bowerbird_engine::SeedingRules> {
        let saved = self.clone();
        Arc::new(move |_| {
            (saved.0.lock().unwrap().clone()).unwrap_or(bowerbird_core::SeedingRule::UNMANAGED)
        })
    }
}

/// `client` as the download client at every use.
pub fn always(client: Arc<dyn DownloadClient>) -> Arc<DownloadClientNow> {
    Arc::new(move || Some(Arc::clone(&client)))
}

/// Saves to the settings of [`World::saving_engine`].
pub struct Saving(SavedSettings);

impl Saving {
    /// Saves `key` as `settings_save` does, and asserts that `serve` would not restart.
    pub fn save(&self, key: &str, value: serde_json::Value) {
        bowerbird_config::testing::save(&self.0, serde_json::json!({ key: value }));
    }
}

/// A source with no File cache: every answer is a request.
pub struct Uncached {
    source: Arc<dyn MetadataSource>,
    sent: AtomicU64,
}

impl Uncached {
    pub fn new(source: Arc<dyn MetadataSource>) -> Self {
        Self {
            source,
            sent: AtomicU64::new(0),
        }
    }
}

impl MetadataSource for Uncached {
    fn search<'a>(
        &'a self,
        query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        self.sent.fetch_add(1, Ordering::Relaxed);
        self.source.search(query)
    }

    fn lookup<'a>(
        &'a self,
        kind: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        self.sent.fetch_add(1, Ordering::Relaxed);
        self.source.lookup(kind, ids)
    }

    fn requests_sent(&self) -> u64 {
        self.sent.load(Ordering::Relaxed)
    }
}

/// Answers each show as last set, and counts the lookups of each by TMDB id.
#[derive(Default)]
pub struct ChangingSource {
    pub titles: std::sync::Mutex<BTreeMap<u64, TitleMetadata>>,
    pub lookups: std::sync::Mutex<BTreeMap<u64, u32>>,
    /// Lookups made inside `past_the_cache`.
    pub past_the_cache: AtomicU64,
}

impl ChangingSource {
    pub fn set(&self, metadata: TitleMetadata) {
        let id = metadata.ids.tmdb_id.unwrap();
        self.titles.lock().unwrap().insert(id, metadata);
    }

    pub fn lookups(&self, show: &TitleMetadata) -> u32 {
        let id = show.ids.tmdb_id.unwrap();
        self.lookups.lock().unwrap().get(&id).copied().unwrap_or(0)
    }
}

impl MetadataSource for ChangingSource {
    fn search<'a>(
        &'a self,
        query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        let titles = self.titles.lock().unwrap().values().cloned().collect();
        Box::pin(async move { FakeMetadataSource { titles }.search(query).await })
    }

    fn lookup<'a>(
        &'a self,
        _kind: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        let id = ids.tmdb_id.unwrap();
        *self.lookups.lock().unwrap().entry(id).or_default() += 1;
        if bowerbird_core::plugin::is_past_the_cache() {
            self.past_the_cache.fetch_add(1, Ordering::Relaxed);
        }
        let found = self.titles.lock().unwrap().get(&id).cloned().unwrap();
        futures::future::ready(Ok(found)).boxed()
    }

    fn requests_sent(&self) -> u64 {
        0
    }
}

/// A show of `episodes` `(season, number, air date)`.
pub fn show(
    name: &str,
    tmdb: u64,
    status: ShowStatus,
    episodes: &[(u32, u32, &str)],
) -> TitleMetadata {
    TitleMetadata {
        status: Some(status),
        ids: ExternalIds {
            tmdb_id: Some(tmdb),
            ..ExternalIds::default()
        },
        parts: episodes
            .iter()
            .map(|&(season, number, air)| PartMetadata {
                season: Some(season),
                number: Some(number),
                release_dates: ReleaseDates {
                    air: Some(air.into()),
                    ..ReleaseDates::default()
                },
                ..PartMetadata::default()
            })
            .collect(),
        ..TitleMetadata::new(Kind::Show, name, Some(2024))
    }
}

impl World {
    /// A Want for `metadata`'s show and its new episodes under `profile`, matched to it.
    pub async fn wanted_show(&self, metadata: &TitleMetadata, profile: &str) -> TitleId {
        self.wanted_show_scoped(metadata, profile, Scope::default())
            .await
    }

    /// [`Self::wanted_show`] with `scope`.
    pub async fn wanted_show_scoped(
        &self,
        metadata: &TitleMetadata,
        profile: &str,
        scope: Scope,
    ) -> TitleId {
        let (bus, metadata) = (self.bus.clone(), metadata.clone());
        let profile_id = ProfileId::new(profile);
        self.store
            .call(move |c| {
                let new = NewWant {
                    kind: Kind::Show,
                    name: metadata.name.clone(),
                    year: metadata.year,
                    ids: metadata.ids.clone(),
                    scope,
                    profile_id,
                };
                let want = want::add(c, &bus, new, "local")?;
                let today = bowerbird_core::date::today();
                let matched = want::match_title(
                    c,
                    &bus,
                    &want.id,
                    &metadata,
                    None,
                    &today,
                    bowerbird_core::date::now_seconds(),
                    &want::adopts_nothing(),
                    None,
                )?;
                Ok(matched.title.id)
            })
            .await
            .unwrap()
    }
}

/// Gives the file `job` wrote for `destination` its name, as `Files` does once it is written: for
/// a Placer whose process dies right after.
#[allow(clippy::disallowed_methods, reason = "the test's own file")]
pub fn name_written(destination: &DestinationPath, job: &JobId) {
    let placing = destination.placing_path(job).unwrap();
    std::fs::rename(placing, destination.as_path()).unwrap();
}

/// The FilePlacer, answering that every two folders are on two filesystems. With `full`,
/// each copy finds the disk full; with `stall`, the copy of that file (counting from 1) never
/// ends, as in a process cut short; with `cut_after`, that file gets its name and nobody learns
/// of it. `sources` are the files it was asked to copy, in order.
/// `reads_as_one` plans a rename between them, as of one filesystem.
#[derive(Default)]
pub struct Across {
    pub full: bool,
    pub stall: Option<usize>,
    /// The disk goes in the middle of the first copy: `archive` is renamed to `away`.
    pub pulled: bool,
    pub cut_after: Option<usize>,
    pub placed: AtomicUsize,
    pub stalled: Notify,
    pub sources: std::sync::Mutex<Vec<PathBuf>>,
    pub reads_as_one: bool,
}

impl Placer for Across {
    fn write_placing(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        let job = job.clone();
        let methods = methods.to_vec();
        async move {
            let n = self.placed.fetch_add(1, Ordering::SeqCst) + 1;
            self.sources
                .lock()
                .unwrap()
                .push(source.as_path().to_path_buf());
            if self.pulled && n == 1 {
                std::fs::write(destination.placing_path(&job).unwrap(), b"half").unwrap();
                let archive = destination.as_path().ancestors().nth(2).unwrap();
                #[allow(clippy::disallowed_methods, reason = "the folder the test made")]
                std::fs::rename(archive, archive.with_file_name("away")).unwrap();
                let gone = std::io::Error::from(std::io::ErrorKind::NotFound);
                return Err(OperationError::new(
                    bowerbird_core::ErrorKind::Internal,
                    gone.to_string(),
                ));
            }
            if self.stall == Some(n) {
                let cut_short = destination.placing_path(&job).unwrap();
                std::fs::write(cut_short, b"half").unwrap();
                self.stalled.notify_one();
                return futures::future::pending().await;
            }
            if self.full {
                let id = bowerbird_core::id::MediaPathId::new("archive");
                let (fault, at) = (
                    bowerbird_core::FileFault::Full,
                    LibraryPath::new("film.mkv"),
                );
                return Err(OperationError::file(fault, &at, &id, None));
            }
            let placed = FilePlacer
                .write_placing(source, destination.clone(), &job, &methods)
                .await;
            if self.cut_after == Some(n) {
                name_written(&destination, &job);
                self.stalled.notify_one();
                return futures::future::pending().await;
            }
            placed
        }
        .boxed()
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        FilePlacer.probe(dir)
    }

    fn renames_between(&self, _: &Path, _: &Path) -> std::io::Result<bool> {
        Ok(self.reads_as_one)
    }

    fn free_bytes(&self, dir: &Path) -> Option<u64> {
        FilePlacer.free_bytes(dir)
    }
}
