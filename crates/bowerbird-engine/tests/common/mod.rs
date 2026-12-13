//! The engine tests' World: a store, a bus, the fakes, and Engines over them.
#![allow(
    clippy::unwrap_used,
    dead_code,
    reason = "test helpers; each test file uses part of them"
)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bowerbird_core::fake::{
    FakeContainerReader, FakeDownloadClient, FakeMetadataSource, FakePlacer,
};
use bowerbird_core::id::{IndexerId, LibraryId, MediaFileId, MediaPathId, PartId, ProfileId};
use bowerbird_core::plugin::IndexerProtocol;
use bowerbird_core::{
    EventBus, ExternalIds, Kind, Library, MediaPath, PartState, PlacementRule, Profile, Registry,
    Revision, Scope, Storage, Want,
};
use bowerbird_engine::{
    DownloadSettings, Engine, EngineSettings, IndexerSettings, Indexers, Plugins,
};
use bowerbird_library::media_file::{self, LibraryPath, NewMediaFile};
use bowerbird_library::{MediaPathChooser, media_path_storage};
use bowerbird_rules::Profiles;
use bowerbird_store::want::{self, NewWant};
use bowerbird_store::{Store, StoreError, WantSettings};
use tempfile::TempDir;
use tokio::sync::watch;

pub struct World {
    pub dir: TempDir,
    pub store: Store,
    pub bus: EventBus,
    pub client: Arc<FakeDownloadClient>,
    pub placer: Arc<FakePlacer>,
    pub placement: MediaPathChooser,
    pub indexer_settings: IndexerSettings,
}

impl World {
    /// One Media path, `films` at `<dir>/films`.
    pub fn new() -> Self {
        Self::with_media_paths(|dir| vec![("films", dir.join("films"))])
    }

    /// The Library's `media_paths` in the temp folder. Each folder is made unless something is
    /// there already (a symlink a test made): a Media path that is not there is a disk not
    /// mounted, where the Guard places nothing.
    pub fn with_media_paths(
        media_paths: impl FnOnce(&Path) -> Vec<(&'static str, PathBuf)>,
    ) -> Self {
        let dir = TempDir::new().unwrap();
        let store = bowerbird_store::testing::store(&dir);
        let media_paths = media_paths(dir.path());
        for (_, path) in &media_paths {
            if !path.exists() {
                std::fs::create_dir_all(path).unwrap();
            }
        }
        let placement = placement(&media_paths);
        Self {
            dir,
            store,
            bus: EventBus::default(),
            client: Arc::new(FakeDownloadClient::default()),
            placer: Arc::new(FakePlacer::default()),
            placement,
            indexer_settings: IndexerSettings::default(),
        }
    }

    pub fn path(&self, relative: impl AsRef<Path>) -> PathBuf {
        self.dir.path().join(relative)
    }

    /// Every due Want and Part in one `pace`, unchecked videos placed.
    pub fn settings(&self) -> EngineSettings {
        EngineSettings {
            start_spacing_seconds: 1,
            place_unchecked: true,
            ..EngineSettings::default()
        }
    }

    /// No Indexer, no Profile, a metadata source that knows nothing, and the World's
    /// download client and Placer.
    pub fn plugins(&self) -> Plugins {
        Plugins {
            metadata_source: Arc::new(FakeMetadataSource::default()),
            indexers: Arc::new(BTreeMap::new),
            profiles: profiles(serde_json::json!({})),
            download_client: Some(self.client.clone()),
            processor: None,
            container_reader: Arc::new(FakeContainerReader),
            placer: self.placer.clone(),
        }
    }

    /// A fresh Engine over the World's store: a restart, when one ran before.
    pub fn engine(&self, settings: EngineSettings, plugins: Plugins) -> Engine {
        self.engine_in(settings, plugins, self.placement.clone())
    }

    /// [`World::engine`] over another Library.
    pub fn engine_in(
        &self,
        settings: EngineSettings,
        plugins: Plugins,
        placement: MediaPathChooser,
    ) -> Engine {
        Engine::new(
            settings,
            DownloadSettings::default(),
            WantSettings::default(),
            self.indexer_settings.clone(),
            self.store.clone(),
            self.bus.clone(),
            plugins,
            placement,
            Default::default(),
        )
    }

    /// The store's operations over this World, under `profiles`.
    pub fn registry(&self, profiles: &Profiles) -> Registry {
        self.registry_changing(
            profiles,
            &bowerbird_store::testing::no_profile_change(),
            &bowerbird_store::testing::no_match_at(),
        )
    }

    /// [`World::registry`] with `engine`'s operations, as the binary has them.
    pub fn registry_with(&self, profiles: &Profiles, engine: &Engine) -> Registry {
        let mut registry =
            self.registry_changing(profiles, &engine.set_profile_of(), &engine.match_at_of());
        bowerbird_engine::register(&mut registry, engine, &self.store).unwrap();
        registry
    }

    fn registry_changing(
        &self,
        profiles: &Profiles,
        set_profile_of: &want::SetProfileOf,
        match_at_of: &want::MatchAtOf,
    ) -> Registry {
        let mut registry = Registry::default();
        bowerbird_store::register(
            &mut registry,
            &self.store,
            &self.bus,
            profiles,
            self.placement.config(),
            &media_path_storage::read_only_media_path_of(self.placement.clone()),
            &(Arc::new(Default::default) as want::IndexerPrioritiesOf),
            &(Arc::new(|| true) as want::HasIndexer),
            bowerbird_auth::NEW_WANT_PROFILES,
            set_profile_of,
            match_at_of,
        )
        .unwrap();
        registry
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

/// A Library of `media_paths`, the first taking every film and show, the rest none.
pub fn placement(media_paths: &[(&str, PathBuf)]) -> MediaPathChooser {
    MediaPathChooser::new(watch::channel(library(media_paths)).1)
}

/// The Config items of [`placement`]'s Library.
pub fn library(media_paths: &[(&str, PathBuf)]) -> Arc<BTreeMap<LibraryId, Library>> {
    let every = |kind| PlacementRule {
        kind,
        tags: Vec::new(),
    };
    let library = Library {
        media_paths: media_paths
            .iter()
            .enumerate()
            .map(|(at, (id, path))| MediaPath {
                id: MediaPathId::new(*id),
                path: path.clone(),
                storage: Storage::default(),
                placement: if at == 0 {
                    vec![every(Kind::Film), every(Kind::Show)]
                } else {
                    Vec::new()
                },
            })
            .collect(),
        naming: Default::default(),
        max_gone_percent: 10,
        auto_adopt: true,
        adopted_profile: None,
        adopted_follow: false,
    };
    Arc::new(BTreeMap::from([(LibraryId::new(Library::ID), library)]))
}

/// Profiles by id, as Config holds them.
pub fn profiles(by_id: serde_json::Value) -> Profiles {
    let profiles: BTreeMap<ProfileId, Profile> = serde_json::from_value(by_id).unwrap();
    Profiles::new(watch::channel(Arc::new(profiles)).1)
}

/// The Indexers, by id.
pub fn indexers(all: Vec<(&str, Arc<dyn IndexerProtocol>)>) -> Arc<Indexers> {
    let all: BTreeMap<IndexerId, Arc<dyn IndexerProtocol>> = all
        .into_iter()
        .map(|(id, indexer)| (IndexerId::new(id), indexer))
        .collect();
    Arc::new(move || all.clone())
}

/// A live media file of `part_id`, as a placement records one; `quality` is its JSON.
pub fn hold(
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
            part_id: part_id.clone(),
            media_path_id: MediaPathId::new(media_path),
            path: LibraryPath::new(path),
            bytes,
            quality: serde_json::from_str(quality)?,
            revision: Revision::default(),
            unchecked: None,
            judged_bytes: None,
            header: Default::default(),
        },
    )
}

/// Real now: the store stamps Jobs with its own clock, so a test clock starts here.
pub fn now() -> i64 {
    bowerbird_core::date::now_seconds()
}
