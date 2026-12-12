//! The Guard, tried from outside: upgrades, removals and Downloads against real folders
//! with the real Placer, each set up to tempt a deletion of something not the Part's own
//! (#279). A file that must survive is checked by its bytes.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests set up and remove their own files"
)]

use std::collections::BTreeMap;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use bowerbird_core::fake::{
    FakeContainerReader, FakeDownloadClient, FakeIndexerProtocol, FakeMatcher, FakeMetadataSource,
};
use bowerbird_core::id::JobId;
use bowerbird_core::id::{
    IndexerId, LibraryId, MediaFileId, PartId, ProfileId, ReleaseId, RootId, TitleId,
};
use bowerbird_core::plugin::{
    ClientDownloadId, DestinationPath, DownloadFile, IndexerProtocol, Placed, PlacementMethod,
    Placer, Retire, SourcePath, StorageProbe,
};
use bowerbird_core::{
    DownloadLink, EventBus, ExternalIds, Kind, Library, OperationError, PartState, Profile,
    Release, Root, Scope, Storage,
};
use bowerbird_engine::{
    DownloadSettings, Engine, EngineSettings, IndexerSettings, Indexers, Job, JobState, Plugins,
    StepOutcome, StepResult,
};
use bowerbird_library::{OwnFolders, PlacementScript};
use bowerbird_placer::FilePlacer;
use bowerbird_rules::Profiles;
use bowerbird_script::ScriptHost;
use bowerbird_store::want::{self, Commit, NewWant};
use bowerbird_store::{Store, StoreSettings, WantSettings};
use futures::future::BoxFuture;
use tempfile::TempDir;
use tokio::sync::watch;

const OLD: &[u8] = b"the 720p film, on disk before Bowerbird";
const NEW: &[u8] = b"the 1080p film from the Download";

struct Lib {
    dir: TempDir,
    store: Store,
    bus: EventBus,
    client: Arc<FakeDownloadClient>,
    offered: Arc<Mutex<Vec<Release>>>,
    engine: Engine,
}

/// `films` at `<dir>/films` unless `roots` says otherwise; every Root folder is created
/// unless it is already there (a symlink the test made).
fn lib(roots: impl FnOnce(&Path) -> Vec<(&'static str, PathBuf)>, delete_removed: bool) -> Lib {
    lib_with(roots, delete_removed, |_| Arc::new(FilePlacer))
}

/// [`lib`] with the Placer `placer` makes from the temp folder.
fn lib_with(
    roots: impl FnOnce(&Path) -> Vec<(&'static str, PathBuf)>,
    delete_removed: bool,
    placer: impl FnOnce(&Path) -> Arc<dyn Placer>,
) -> Lib {
    let dir = TempDir::new().unwrap();
    let roots = roots(dir.path());
    let roots = if roots.is_empty() {
        vec![("films", dir.path().join("films"))]
    } else {
        roots
    };
    for (_, path) in &roots {
        if !path.exists() {
            std::fs::create_dir_all(path).unwrap();
        }
    }
    let library = Library {
        roots: roots
            .iter()
            .map(|(id, path)| {
                (
                    RootId::new(*id),
                    Root {
                        path: path.clone(),
                        storage: Storage::default(),
                    },
                )
            })
            .collect(),
        default_root: RootId::new(roots[0].0),
        placement_script: String::new(),
        naming: Default::default(),
        max_gone_percent: 10,
        scan_interval_hours: 6.0,
        auto_import: true,
        adopted_profile: None,
        adopted_follow: false,
    };
    let scripts = Arc::new(ScriptHost::new(Default::default()));
    let items = BTreeMap::from([(LibraryId::new(Library::ID), library)]);
    let own_folders = OwnFolders::data_dir(dir.path())
        .with("engine.workspace_dir", dir.path().join("workspaces"));
    let placement = PlacementScript::new(&scripts, watch::channel(Arc::new(items)).1)
        .with_own_folders(own_folders);
    let store = Store::new(
        StoreSettings {
            path: dir.path().join("bowerbird.db"),
        },
        &[bowerbird_engine::MIGRATIONS, bowerbird_library::MIGRATIONS],
    );
    let bus = EventBus::default();
    let client = Arc::new(FakeDownloadClient::default());
    let offered = Arc::new(Mutex::new(Vec::<Release>::new()));
    let shared = Arc::clone(&offered);
    let indexers: Arc<dyn Indexers> = Arc::new(move || {
        let releases = shared.lock().unwrap().clone();
        let indexer: Arc<dyn IndexerProtocol> = Arc::new(FakeIndexerProtocol::new(releases));
        BTreeMap::from([(IndexerId::new("fake"), indexer)])
    });
    let up: Profile = serde_json::from_value(serde_json::json!({
        "tiers": [
            { "name": "1080p", "matches": r#"quality.resolution == "1080p""# },
            { "name": "720p", "matches": r#"quality.resolution == "720p""# },
        ],
    }))
    .unwrap();
    let (_, profiles) = watch::channel(Arc::new(BTreeMap::from([(ProfileId::new("up"), up)])));
    let engine = Engine::new(
        EngineSettings {
            shadow: false,
            workspace_dir: dir.path().join("workspaces"),
            start_spacing_seconds: 1,
            place_unchecked: true,
            delete_removed_files: delete_removed,
            ..EngineSettings::default()
        },
        DownloadSettings::default(),
        WantSettings::default(),
        IndexerSettings::default(),
        store.clone(),
        bus.clone(),
        Plugins {
            metadata_source: Arc::new(FakeMetadataSource { titles: Vec::new() }),
            indexers,
            profiles: Profiles::new(profiles, &scripts),
            download_client: Some(client.clone()),
            processors: Vec::new(),
            matcher: Arc::new(FakeMatcher),
            container_reader: Arc::new(FakeContainerReader),
            placer: placer(dir.path()),
        },
        placement,
    );
    Lib {
        dir,
        store,
        bus,
        client,
        offered,
        engine,
    }
}

impl Lib {
    fn path(&self, relative: &str) -> PathBuf {
        self.dir.path().join(relative)
    }

    /// A matched film with Profile `up` and its one Part `available`.
    async fn film(&self, name: &str, year: u16) -> (TitleId, PartId) {
        let (bus, name) = (self.bus.clone(), name.to_owned());
        self.store
            .call(move |c| {
                let want = want::add(
                    c,
                    &bus,
                    NewWant {
                        kind: Kind::Film,
                        name,
                        year: Some(year),
                        ids: ExternalIds::default(),
                        scope: Scope::default(),
                        profile_id: ProfileId::new("up"),
                    },
                )?;
                c.execute(
                    "UPDATE want SET matched_at = '2026-12-11T00:00:00Z' WHERE id = ?1",
                    [&want.id],
                )?;
                let part_id = PartId::generate();
                c.execute(
                    "INSERT INTO part (id, title_id, state) VALUES (?1, ?2, 'available')",
                    (&part_id, &want.title.id),
                )?;
                Ok((want.title.id, part_id))
            })
            .await
            .unwrap()
    }

    /// A live 720p media file row of `part` at `path` in `root`; the file is the test's.
    async fn row(&self, root: &str, path: &str, part: &PartId) -> MediaFileId {
        let (root, path, part, id) = (
            root.to_owned(),
            path.to_owned(),
            part.clone(),
            MediaFileId::generate(),
        );
        let row = id.clone();
        self.store
            .call(move |c| {
                c.execute(
                    "INSERT INTO media_file (id, part_id, root_id, path, bytes, quality)
                     VALUES (?1, ?2, ?3, ?4, 4, ?5)",
                    (
                        &row,
                        &part,
                        &root,
                        &path,
                        r#"{"source":"web_dl","resolution":"720p","modifier":null}"#,
                    ),
                )?;
                Ok(())
            })
            .await
            .unwrap();
        id
    }

    /// `relative` under the temp folder, with its folders.
    fn write(&self, relative: &str, bytes: &[u8]) -> PathBuf {
        let path = self.path(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        path
    }

    /// Searches the Title, which finds `<name>.1080p.WEB-DL-GROUP`, and completes its
    /// Download with `download` (relative to the temp folder), already written.
    async fn upgrade(
        &self,
        title_id: &TitleId,
        name: &str,
        download: &[&str],
    ) -> (Job, Vec<StepResult>) {
        let job = self.start_upgrade(title_id, name).await;
        self.complete(&job, download).await
    }

    /// The first half of [`Self::upgrade`]: the Job, its Download added.
    async fn start_upgrade(&self, title_id: &TitleId, name: &str) -> Job {
        *self.offered.lock().unwrap() = vec![release(&format!("{name}.1080p.WEB-DL-GROUP"))];
        let mut jobs = self.engine.search_title(title_id.clone()).await.unwrap();
        assert_eq!(jobs.len(), 1, "an upgrade starts");
        self.engine.tick().await.unwrap();
        jobs.remove(0)
    }

    /// The second half: its Download completes with `download` and the Job places it.
    async fn complete(&self, job: &Job, download: &[&str]) -> (Job, Vec<StepResult>) {
        let id = ClientDownloadId::new(format!("fake-{}", self.client.added().len()));
        let files = download
            .iter()
            .map(|relative| {
                let path = self.path(relative);
                let bytes = std::fs::metadata(&path).unwrap().len();
                DownloadFile { path, bytes }
            })
            .collect();
        self.client.complete(&id, files);
        self.engine.tick().await.unwrap();
        self.job(job).await
    }

    async fn job(&self, job: &Job) -> (Job, Vec<StepResult>) {
        let mut registry = bowerbird_core::Registry::default();
        bowerbird_engine::register(&mut registry, &self.engine, &self.store).unwrap();
        let context = bowerbird_core::CallContext {
            caller: bowerbird_core::Caller::Local,
        };
        let output = registry
            .call(context, "job_get", serde_json::json!({ "job_id": job.id }))
            .await
            .unwrap();
        (
            serde_json::from_value(output["job"].clone()).unwrap(),
            serde_json::from_value(output["steps"].clone()).unwrap(),
        )
    }

    async fn state(&self, part: &PartId) -> PartState {
        let part = part.clone();
        self.store
            .call(move |c| Ok(want::part(c, &part)?.state))
            .await
            .unwrap()
    }

    async fn live(&self) -> Vec<String> {
        self.store
            .call(|c| {
                let mut statement = c.prepare(
                    "SELECT root_id || ':' || path FROM media_file
                     WHERE replaced_by IS NULL AND gone_at IS NULL ORDER BY 1",
                )?;
                let rows = statement.query_map([], |r| r.get::<_, String>(0))?;
                Ok(rows.collect::<Result<Vec<String>, _>>()?)
            })
            .await
            .unwrap()
    }
}

fn release(name: &str) -> Release {
    Release {
        id: ReleaseId::of(&IndexerId::new("fake"), name),
        indexer_id: IndexerId::new("fake"),
        name: name.into(),
        link: DownloadLink::marked("magnet:?xt=urn:btih:00", &bowerbird_core::Access::default()),
        bytes: Some(1),
        seeders: Some(5),
        peers: None,
        published_at: None,
        categories: vec![2000],
        ids: ExternalIds::default(),
        info_url: None,
    }
}

fn read(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn guard_step(steps: &[StepResult]) -> Option<&str> {
    steps
        .iter()
        .find(|s| s.step == "guard" && s.outcome == StepOutcome::Failed)
        .map(|s| s.reason.as_str())
}

const OLD_PATH: &str = "Dune (2021)/Dune (2021) [WEBDL-720p].mkv";
const NEW_PATH: &str = "Dune (2021)/Dune (2021) [WEBDL-1080p].mkv";

#[tokio::test]
async fn an_upgrade_deletes_the_parts_own_file_and_nothing_beside_it() {
    let lib = lib(|_| Vec::new(), false);
    let (title, part) = lib.film("Dune", 2021).await;
    lib.write(&format!("films/{OLD_PATH}"), OLD);
    lib.row("films", OLD_PATH, &part).await;
    let beside = [
        "films/Dune (2021)/Dune (2021).en.srt",
        "films/Dune (2021)/poster.jpg",
        "films/Dune (2021)/Extras/Behind the Scenes.mkv",
        "films/Arrival (2016)/Arrival (2016).mkv",
    ];
    for path in beside {
        lib.write(path, path.as_bytes());
    }
    lib.write("downloads/Dune.2021.1080p/dune.mkv", NEW);

    let (job, steps) = lib
        .upgrade(&title, "Dune.2021", &["downloads/Dune.2021.1080p/dune.mkv"])
        .await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(read(&lib.path(&format!("films/{NEW_PATH}"))), NEW);
    assert!(
        !lib.path(&format!("films/{OLD_PATH}")).exists(),
        "the old file stayed"
    );
    for path in beside {
        assert_eq!(read(&lib.path(path)), path.as_bytes(), "{path}");
    }
    assert_eq!(
        read(&lib.path("downloads/Dune.2021.1080p/dune.mkv")),
        NEW,
        "the Download"
    );
}

#[tokio::test]
async fn a_root_reached_through_a_symlink_is_upgraded_in_place() {
    let lib = lib(
        |dir| {
            std::fs::create_dir_all(dir.join("pool/films")).unwrap();
            symlink(dir.join("pool/films"), dir.join("films")).unwrap();
            vec![("films", dir.join("films"))]
        },
        false,
    );
    let (title, part) = lib.film("Dune", 2021).await;
    lib.write(&format!("pool/films/{OLD_PATH}"), OLD);
    lib.row("films", OLD_PATH, &part).await;
    lib.write("downloads/dune.mkv", NEW);

    let (job, steps) = lib
        .upgrade(&title, "Dune.2021", &["downloads/dune.mkv"])
        .await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(read(&lib.path(&format!("pool/films/{NEW_PATH}"))), NEW);
    assert!(!lib.path(&format!("pool/films/{OLD_PATH}")).exists());
}

/// A folder in the Root that is a symlink to elsewhere, and a row whose path climbs out
/// with `..`: nothing is written or deleted outside the Root.
#[tokio::test]
async fn nothing_outside_the_root_is_written_or_deleted() {
    let lib = lib(|_| Vec::new(), false);
    let (title, part) = lib.film("Dune", 2021).await;
    lib.write("elsewhere/Dune (2021) [WEBDL-720p].mkv", OLD);
    symlink(lib.path("elsewhere"), lib.path("films/Dune (2021)")).unwrap();
    lib.row("films", OLD_PATH, &part).await;
    lib.write("downloads/dune.mkv", NEW);

    let (job, steps) = lib
        .upgrade(&title, "Dune.2021", &["downloads/dune.mkv"])
        .await;
    assert_eq!(job.state, JobState::Failed, "{steps:#?}");
    assert!(
        guard_step(&steps).is_some_and(|r| r.contains("leads out of Root films")),
        "{steps:#?}"
    );
    assert_eq!(lib.state(&part).await, PartState::NeedsHelp);
    let outside: Vec<_> = std::fs::read_dir(lib.path("elsewhere")).unwrap().collect();
    assert_eq!(outside.len(), 1, "written outside the Root: {outside:?}");
    assert_eq!(
        read(&lib.path("elsewhere/Dune (2021) [WEBDL-720p].mkv")),
        OLD
    );

    let lib = self::lib(|_| Vec::new(), false);
    let (title, part) = lib.film("Dune", 2021).await;
    lib.write("outside.mkv", OLD);
    lib.row("films", "Dune (2021)/../../outside.mkv", &part)
        .await;
    lib.write("downloads/dune.mkv", NEW);
    let (_, steps) = lib
        .upgrade(&title, "Dune.2021", &["downloads/dune.mkv"])
        .await;
    assert!(
        guard_step(&steps).is_some_and(|r| r.contains("not a plain path")),
        "{steps:#?}"
    );
    assert_eq!(read(&lib.path("outside.mkv")), OLD);
    assert_eq!(lib.state(&part).await, PartState::NeedsHelp);
}

/// A person linked a film in from another disk. Only a file itself is ever deleted: the
/// link stays, both rows stay live and a person decides.
#[tokio::test]
async fn a_file_symlinked_into_the_root_is_left_and_the_part_needs_help() {
    let lib = lib(|_| Vec::new(), false);
    let (title, part) = lib.film("Dune", 2021).await;
    lib.write("other disk/Dune.mkv", OLD);
    std::fs::create_dir_all(lib.path("films/Dune (2021)")).unwrap();
    symlink(
        lib.path("other disk/Dune.mkv"),
        lib.path(&format!("films/{OLD_PATH}")),
    )
    .unwrap();
    lib.row("films", OLD_PATH, &part).await;
    lib.write("downloads/dune.mkv", NEW);

    let (job, steps) = lib
        .upgrade(&title, "Dune.2021", &["downloads/dune.mkv"])
        .await;
    assert_eq!(job.state, JobState::Succeeded, "placed: {steps:#?}");
    assert!(
        guard_step(&steps).is_some_and(|r| r.contains("is a symlink")),
        "{steps:#?}"
    );
    assert_eq!(lib.state(&part).await, PartState::NeedsHelp);
    assert_eq!(
        read(&lib.path(&format!("films/{OLD_PATH}"))),
        OLD,
        "the link"
    );
    assert_eq!(read(&lib.path("other disk/Dune.mkv")), OLD);
    assert_eq!(
        lib.live().await,
        [format!("films:{NEW_PATH}"), format!("films:{OLD_PATH}")]
    );
}

/// One file recorded for two Titles, once by the same path and once through a Root inside
/// another: neither an upgrade of one nor removing the other deletes it.
#[tokio::test]
async fn a_file_known_under_two_titles_is_never_deleted() {
    for nested in [false, true] {
        let lib = lib(
            |dir| {
                if nested {
                    vec![("films", dir.join("lib/films")), ("all", dir.join("lib"))]
                } else {
                    Vec::new()
                }
            },
            true,
        );
        let films = if nested { "lib/films" } else { "films" };
        let (dune, part) = lib.film("Dune", 2021).await;
        let (_, other) = lib.film("Dune Part One", 2021).await;
        let other_title = {
            let other = other.clone();
            lib.store
                .call(move |c| Ok(want::part(c, &other)?.title_id))
                .await
                .unwrap()
        };
        lib.write(&format!("{films}/{OLD_PATH}"), OLD);
        lib.row("films", OLD_PATH, &part).await;
        if nested {
            lib.row("all", &format!("films/{OLD_PATH}"), &other).await;
        } else {
            lib.row("films", OLD_PATH, &other).await;
        }
        lib.write("downloads/dune.mkv", NEW);

        // Decide already declines a file it knows another Part holds. Nested Roots are
        // refused before anything is placed in them.
        let (_, steps) = lib
            .upgrade(&dune, "Dune.2021", &["downloads/dune.mkv"])
            .await;
        let declined = steps
            .iter()
            .any(|s| s.reason.contains("its file also holds"));
        assert!(
            declined != nested
                && (declined
                    || guard_step(&steps).is_some_and(|r| r.contains("is inside Root all"))),
            "nested {nested}: {steps:#?}"
        );
        assert_eq!(
            read(&lib.path(&format!("{films}/{OLD_PATH}"))),
            OLD,
            "nested {nested}"
        );

        let removed = lib
            .engine
            .remove_title(other_title, Commit::Apply)
            .await
            .unwrap();
        assert!(
            removed.kept.len() == 1 && removed.kept[0].contains("a file of another Title"),
            "nested {nested}: {:?}",
            removed.kept
        );
        assert_eq!(
            read(&lib.path(&format!("{films}/{OLD_PATH}"))),
            OLD,
            "nested {nested}"
        );
    }
}

/// A person renamed the folder after the last scan: the upgrade places into a new folder of
/// the old name and the renamed one keeps its film.
#[tokio::test]
async fn a_folder_renamed_since_the_scan_loses_nothing() {
    let lib = lib(|_| Vec::new(), false);
    let (title, part) = lib.film("Dune", 2021).await;
    lib.write(&format!("films/{OLD_PATH}"), OLD);
    lib.row("films", OLD_PATH, &part).await;
    std::fs::rename(
        lib.path("films/Dune (2021)"),
        lib.path("films/Dune (my cut)"),
    )
    .unwrap();
    lib.write("downloads/dune.mkv", NEW);

    let (job, steps) = lib
        .upgrade(&title, "Dune.2021", &["downloads/dune.mkv"])
        .await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(
        read(&lib.path("films/Dune (my cut)/Dune (2021) [WEBDL-720p].mkv")),
        OLD
    );
    assert_eq!(read(&lib.path(&format!("films/{NEW_PATH}"))), NEW);
}

/// On a case-insensitive filesystem (the macOS default) the old file under a lowercase
/// name is the new file's name too; retiring the old row must not delete the new file.
#[tokio::test]
async fn a_name_differing_only_by_case_keeps_the_new_file() {
    let lib = lib(|_| Vec::new(), false);
    let (title, part) = lib.film("Dune", 2021).await;
    // Only the file name: the next file goes into the Title's existing folder, so a
    // lowercase folder would put the new file there on a case-sensitive filesystem.
    let (folder, name) = NEW_PATH.split_once('/').unwrap();
    let lower = format!("{folder}/{}", name.to_lowercase());
    lib.write(&format!("films/{lower}"), OLD);
    lib.row("films", &lower, &part).await;
    let insensitive = lib.path(&format!("films/{NEW_PATH}")).exists();
    lib.write("downloads/dune.mkv", NEW);

    let (job, steps) = lib
        .upgrade(&title, "Dune.2021", &["downloads/dune.mkv"])
        .await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(
        read(&lib.path(&format!("films/{NEW_PATH}"))),
        NEW,
        "insensitive {insensitive}"
    );
    assert_eq!(
        lib.path(&format!("films/{lower}")).exists(),
        insensitive,
        "the old name is the new file only where case does not count"
    );
}

/// A restart between placing the new file and recording it: the file at the destination
/// is this placement's own, so the run finishes and retires the old one. A stranger's file
/// there is never replaced. Either way a file is always on disk.
#[tokio::test]
async fn a_placement_cut_short_finishes_and_a_strangers_file_is_kept() {
    for leftover in [NEW, b"a different film of another size".as_slice()] {
        let lib = lib(|_| Vec::new(), false);
        let (title, part) = lib.film("Dune", 2021).await;
        lib.write(&format!("films/{OLD_PATH}"), OLD);
        lib.row("films", OLD_PATH, &part).await;
        lib.write(&format!("films/{NEW_PATH}"), leftover);
        lib.write("downloads/dune.mkv", NEW);

        let (job, steps) = lib
            .upgrade(&title, "Dune.2021", &["downloads/dune.mkv"])
            .await;
        let ours = leftover == NEW;
        if ours {
            assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
            assert!(!lib.path(&format!("films/{OLD_PATH}")).exists());
        } else {
            assert!(
                guard_step(&steps).is_some_and(|r| r.contains("is not this Title's file")),
                "{steps:#?}"
            );
            assert_eq!(read(&lib.path(&format!("films/{OLD_PATH}"))), OLD);
        }
        assert_eq!(read(&lib.path(&format!("films/{NEW_PATH}"))), leftover);
    }
}

/// `delete_removed_files` deletes the Title's media files only: its subtitles, artwork, an
/// unrecorded video and the folder stay for a person to clear.
#[tokio::test]
async fn removing_a_title_deletes_its_videos_and_nothing_else() {
    let lib = lib(|_| Vec::new(), true);
    let (title, part) = lib.film("Dune", 2021).await;
    lib.write(&format!("films/{OLD_PATH}"), OLD);
    lib.row("films", OLD_PATH, &part).await;
    let beside = [
        "films/Dune (2021)/Dune (2021) [WEBDL-720p].en.srt",
        "films/Dune (2021)/folder.jpg",
        "films/Dune (2021)/Dune (2021).nfo",
        "films/Dune (2021)/Dune Part Two (2024).mkv",
    ];
    for path in beside {
        lib.write(path, path.as_bytes());
    }

    let plan = lib
        .engine
        .remove_title(title.clone(), Commit::Plan)
        .await
        .unwrap();
    assert_eq!((plan.files, plan.deletes_files), (1, true));
    assert!(
        lib.path(&format!("films/{OLD_PATH}")).exists(),
        "a plan deleted"
    );
    lib.engine.remove_title(title, Commit::Apply).await.unwrap();
    assert!(!lib.path(&format!("films/{OLD_PATH}")).exists());
    for path in beside {
        assert_eq!(read(&lib.path(path)), path.as_bytes(), "{path}");
    }
}

/// #159 1.7, 8.5: by default removing a Title hides it and deletes nothing.
#[tokio::test]
async fn removing_a_title_keeps_its_files_unless_settings_permit() {
    let lib = lib(|_| Vec::new(), false);
    let (title, part) = lib.film("Dune", 2021).await;
    lib.write(&format!("films/{OLD_PATH}"), OLD);
    lib.row("films", OLD_PATH, &part).await;

    let removed = lib.engine.remove_title(title, Commit::Apply).await.unwrap();
    assert!(!removed.deletes_files);
    assert_eq!(read(&lib.path(&format!("films/{OLD_PATH}"))), OLD);
}

/// The download client saving into a Root: nothing is placed from it, and when its Job
/// is cancelled the client is told to keep the files.
#[tokio::test]
async fn a_download_saved_inside_the_library_is_neither_placed_nor_deleted() {
    let lib = lib(|_| Vec::new(), false);
    let (title, part) = lib.film("Dune", 2021).await;
    lib.write(&format!("films/{OLD_PATH}"), OLD);
    lib.row("films", OLD_PATH, &part).await;
    lib.write("films/incoming/Dune.2021.1080p/dune.mkv", NEW);

    let (job, steps) = lib
        .upgrade(
            &title,
            "Dune.2021",
            &["films/incoming/Dune.2021.1080p/dune.mkv"],
        )
        .await;
    assert_eq!(job.state, JobState::Failed, "{steps:#?}");
    assert!(
        steps
            .iter()
            .any(|s| s.reason.contains("set its save path outside every Root")),
        "{steps:#?}"
    );
    assert_eq!(read(&lib.path(&format!("films/{OLD_PATH}"))), OLD);
    assert!(!lib.path(&format!("films/{NEW_PATH}")).exists());

    // A second Download in the Library, cancelled while it runs.
    let (arrival, other) = lib.film("Arrival", 2016).await;
    lib.store
        .call(move |c| want::set_part_state(c, &other, PartState::Missing))
        .await
        .unwrap();
    *lib.offered.lock().unwrap() = vec![release("Arrival.2016.1080p.WEB-DL-GROUP")];
    let jobs = lib.engine.search_title(arrival.clone()).await.unwrap();
    lib.engine.tick().await.unwrap();
    let id = ClientDownloadId::new(format!("fake-{}", lib.client.added().len()));
    let partial = lib.write("films/incoming/Arrival/arrival.mkv", b"half");
    let status = bowerbird_core::plugin::DownloadStatus {
        state: bowerbird_core::plugin::DownloadState::Downloading,
        progress: 0.5,
        message: None,
        files: vec![DownloadFile {
            path: partial.clone(),
            bytes: 4,
        }],
        bytes: None,
        bytes_done: None,
        bytes_per_second: None,
        seconds_left: None,
        ratio: None,
    };
    lib.client.set_status(&id, status);
    lib.engine
        .remove_title(arrival, Commit::Apply)
        .await
        .unwrap();
    lib.engine.tick().await.unwrap();
    let (job, steps) = lib.job(&jobs[0]).await;
    assert_eq!(job.state, JobState::Cancelled, "{steps:#?}");
    assert_eq!(lib.client.kept_files(), [id], "{steps:#?}");
    assert_eq!(read(&partial), b"half");
}

/// `job`'s placing file for `relative` in `films`.
fn placing(lib: &Lib, job: &Job, relative: &str) -> PathBuf {
    DestinationPath::new(lib.path(&format!("films/{relative}")))
        .placing_path(&job.id)
        .unwrap()
}

/// The names of the placing files still recorded.
async fn recorded(lib: &Lib) -> Vec<String> {
    let paths = lib
        .store
        .call(|c| {
            let mut statement = c.prepare("SELECT path FROM placing ORDER BY path")?;
            let rows = statement.query_map([], |r| r.get::<_, Vec<u8>>(0))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await
        .unwrap();
    paths
        .into_iter()
        .map(|path| String::from_utf8(path).unwrap())
        .collect()
}

async fn record(lib: &Lib, job: &Job, path: &Path) {
    let (job, path) = (job.id.clone(), path.to_string_lossy().into_owned());
    lib.store
        .call(move |c| {
            c.execute(
                "INSERT INTO placing (path, job_id) VALUES (?1, ?2)",
                (path.as_bytes(), &job),
            )?;
            Ok(())
        })
        .await
        .unwrap();
}

/// A crash at each point of placing, then a restart: before the placing file, mid-copy,
/// and after the rename but before the row. Startup removes only a recorded placing file
/// of its Job; look-alikes, and the placed file, stay. The Job then places again.
#[tokio::test]
async fn a_restart_removes_what_a_crash_left_while_placing_and_nothing_else() {
    let lib = lib(|_| Vec::new(), false);
    let (title, part) = lib.film("Dune", 2021).await;
    lib.write(&format!("films/{OLD_PATH}"), OLD);
    lib.row("films", OLD_PATH, &part).await;
    lib.write("downloads/dune.mkv", NEW);
    let job = lib.start_upgrade(&title, "Dune.2021").await;

    // Before the placing file: recorded, nothing written.
    let never_written = placing(&lib, &job, "Dune (2021)/Never written.mkv");
    record(&lib, &job, &never_written).await;
    // Mid-copy.
    let partial = placing(&lib, &job, NEW_PATH);
    std::fs::write(&partial, &NEW[..4]).unwrap();
    record(&lib, &job, &partial).await;
    // After the rename, before the row.
    let renamed = placing(&lib, &job, "Dune (2021)/Renamed.mkv");
    lib.write("films/Dune (2021)/Renamed.mkv", NEW);
    record(&lib, &job, &renamed).await;
    // Look-alikes; the first even recorded, as if a person put a file at that name.
    let strangers = [
        "films/Dune (2021)/.Dune (2021).mkv.bowerbird-job_0000000000000000x".to_owned(),
        "films/Dune (2021)/.Dune (2021).mkv.bowerbird-123-4-5".to_owned(),
        format!("films/Dune (2021)/Dune (2021).mkv.bowerbird-{}", job.id),
    ];
    for stranger in &strangers {
        lib.write(stranger, b"a person's");
    }
    record(&lib, &job, &lib.path(&strangers[0])).await;

    lib.engine.remove_placing_leftovers().await;
    assert!(!partial.exists(), "the partial copy stays");
    assert_eq!(read(&lib.path("films/Dune (2021)/Renamed.mkv")), NEW);
    for stranger in &strangers {
        assert_eq!(read(&lib.path(stranger)), b"a person's", "{stranger}");
    }
    let left = recorded(&lib).await;
    assert_eq!(
        left.len(),
        1,
        "only the refused one stays recorded: {left:?}"
    );

    // Placing again replaces a partial copy of its own rather than keep it.
    std::fs::write(&partial, &NEW[..4]).unwrap();
    let (job, steps) = lib.complete(&job, &["downloads/dune.mkv"]).await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(read(&lib.path(&format!("films/{NEW_PATH}"))), NEW);
    assert!(!partial.exists(), "its own placing file stays");
    assert_eq!(recorded(&lib).await, left);
}

/// A Root a symlink, changed after Config accepted it, now leads into the Workspace
/// folder: nothing is placed there and the Part needs help.
#[tokio::test]
async fn nothing_is_placed_in_a_root_that_now_overlaps_the_workspaces() {
    let lib = lib(
        |dir| {
            std::fs::create_dir_all(dir.join("workspaces")).unwrap();
            symlink(dir.join("workspaces"), dir.join("films")).unwrap();
            vec![("films", dir.join("films"))]
        },
        false,
    );
    let (title, part) = lib.film("Dune", 2021).await;
    lib.write(&format!("workspaces/{OLD_PATH}"), OLD);
    lib.row("films", OLD_PATH, &part).await;
    lib.write("downloads/dune.mkv", NEW);
    let (job, steps) = lib
        .upgrade(&title, "Dune.2021", &["downloads/dune.mkv"])
        .await;
    assert_eq!(job.state, JobState::Failed, "{steps:#?}");
    assert!(
        guard_step(&steps).is_some_and(|r| r.contains("engine.workspace_dir")),
        "{steps:#?}"
    );
    assert_eq!(lib.state(&part).await, PartState::NeedsHelp);
    assert!(!lib.path(&format!("workspaces/{NEW_PATH}")).exists());
    assert_eq!(read(&lib.path(&format!("workspaces/{OLD_PATH}"))), OLD);
}

/// The real Placer, with a person's file put at the destination after the Guard checked
/// it: before placing, or, when a file is retired, just after. Notes the Parts' states
/// whenever it is asked to retire.
struct Intruding {
    db: PathBuf,
    stranger: bool,
    states_when_retiring: Mutex<Vec<String>>,
}

const STRANGER: &[u8] = b"a person's file, put there a moment ago";

impl Intruding {
    fn new(dir: &Path, stranger: bool) -> Arc<Self> {
        Arc::new(Self {
            db: dir.join("bowerbird.db"),
            stranger,
            states_when_retiring: Mutex::new(Vec::new()),
        })
    }
}

impl Placer for Intruding {
    fn place(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
        retire: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        if retire.is_some() {
            let connection = rusqlite::Connection::open(&self.db).unwrap();
            let mut statement = connection.prepare("SELECT state FROM part").unwrap();
            let states = statement.query_map([], |r| r.get::<_, String>(0)).unwrap();
            self.states_when_retiring
                .lock()
                .unwrap()
                .extend(states.map(Result::unwrap));
        }
        let at = destination.as_path().to_path_buf();
        let retire = match retire {
            Some(retire) if self.stranger => {
                let retire: Retire = Box::new(move || {
                    retire()?;
                    std::fs::write(&at, STRANGER)
                });
                Some(retire)
            }
            None if self.stranger => {
                std::fs::write(&at, STRANGER).unwrap();
                None
            }
            retire => retire,
        };
        FilePlacer.place(source, destination, job, methods, retire)
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        FilePlacer.probe(dir)
    }
}

/// An upgrade whose new file takes the old one's name: the Part is not `available` while
/// the old file goes, and the new one replaces nothing.
#[tokio::test]
async fn an_upgrade_under_the_same_name_retires_the_old_file_first() {
    let placer = Mutex::new(None);
    let lib = lib_with(
        |_| Vec::new(),
        false,
        |dir| {
            let intruding = Intruding::new(dir, false);
            *placer.lock().unwrap() = Some(Arc::clone(&intruding));
            intruding
        },
    );
    let (title, part) = lib.film("Dune", 2021).await;
    lib.write(&format!("films/{NEW_PATH}"), OLD);
    lib.row("films", NEW_PATH, &part).await;
    lib.write("downloads/dune.mkv", NEW);

    let (job, steps) = lib
        .upgrade(&title, "Dune.2021", &["downloads/dune.mkv"])
        .await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(read(&lib.path(&format!("films/{NEW_PATH}"))), NEW);
    assert_eq!(lib.live().await, [format!("films:{NEW_PATH}")]);
    assert_eq!(lib.state(&part).await, PartState::Available);
    let placer = placer.lock().unwrap().clone().unwrap();
    assert_eq!(
        *placer.states_when_retiring.lock().unwrap(),
        ["processing"],
        "available while its file goes"
    );
    assert!(recorded(&lib).await.is_empty());
}

/// A crash at each point of an upgrade under the same name, then a restart. The Part went
/// `processing` first; then the old file went; then the new one took its name. Each
/// restart finishes the upgrade.
#[tokio::test]
async fn an_upgrade_under_the_same_name_finishes_after_a_crash_at_each_point() {
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Crash {
        OldFileThere,
        OldFileGone,
        Renamed,
    }
    for crash in [Crash::OldFileThere, Crash::OldFileGone, Crash::Renamed] {
        let lib = lib(|_| Vec::new(), false);
        let (title, part) = lib.film("Dune", 2021).await;
        lib.write(&format!("films/{NEW_PATH}"), OLD);
        lib.row("films", NEW_PATH, &part).await;
        lib.write("downloads/dune.mkv", NEW);
        let job = lib.start_upgrade(&title, "Dune.2021").await;

        let held = part.clone();
        lib.store
            .call(move |c| want::set_part_state(c, &held, PartState::Processing))
            .await
            .unwrap();
        let temp = placing(&lib, &job, NEW_PATH);
        record(&lib, &job, &temp).await;
        let destination = lib.path(&format!("films/{NEW_PATH}"));
        match crash {
            Crash::OldFileThere => std::fs::write(&temp, &NEW[..4]).unwrap(),
            Crash::OldFileGone => {
                std::fs::write(&temp, NEW).unwrap();
                std::fs::remove_file(&destination).unwrap();
            }
            Crash::Renamed => std::fs::write(&destination, NEW).unwrap(),
        }

        lib.engine.remove_placing_leftovers().await;
        assert!(!temp.exists(), "{crash:?}");
        let (job, steps) = lib.complete(&job, &["downloads/dune.mkv"]).await;
        assert_eq!(job.state, JobState::Succeeded, "{crash:?}: {steps:#?}");
        assert_eq!(read(&destination), NEW, "{crash:?}");
        assert_eq!(lib.live().await, [format!("films:{NEW_PATH}")], "{crash:?}");
        assert_eq!(lib.state(&part).await, PartState::Available, "{crash:?}");
        assert!(recorded(&lib).await.is_empty(), "{crash:?}");
        // Already renamed: finished without copying again.
        let again = steps
            .iter()
            .any(|s| s.step == "placer" && s.reason.ends_with("placed before a restart"));
        assert_eq!(again, crash == Crash::Renamed, "{crash:?}: {steps:#?}");
    }
}

/// A person's file put at the destination after the Guard checked it, under a new name
/// and under the old file's name: kept, and the Part needs help.
#[tokio::test]
async fn a_file_put_at_the_destination_after_the_check_is_kept() {
    for same_name in [false, true] {
        let lib = lib_with(|_| Vec::new(), false, |dir| Intruding::new(dir, true));
        let (title, part) = lib.film("Dune", 2021).await;
        let old = if same_name { NEW_PATH } else { OLD_PATH };
        lib.write(&format!("films/{old}"), OLD);
        lib.row("films", old, &part).await;
        lib.write("downloads/dune.mkv", NEW);

        let (job, steps) = lib
            .upgrade(&title, "Dune.2021", &["downloads/dune.mkv"])
            .await;
        assert_eq!(job.state, JobState::Failed, "{steps:#?}");
        assert!(
            steps
                .iter()
                .any(|s| s.step == "guard" && s.reason.contains("was kept")),
            "{steps:#?}"
        );
        assert_eq!(read(&lib.path(&format!("films/{NEW_PATH}"))), STRANGER);
        assert_eq!(lib.state(&part).await, PartState::NeedsHelp);
        if same_name {
            // The old file went before the person's came: no row may claim theirs.
            assert!(lib.live().await.is_empty(), "{:?}", lib.live().await);
        } else {
            assert_eq!(read(&lib.path(&format!("films/{OLD_PATH}"))), OLD);
            assert_eq!(lib.live().await, [format!("films:{OLD_PATH}")]);
        }
        assert!(recorded(&lib).await.is_empty());
        let left: Vec<_> = std::fs::read_dir(lib.path("films/Dune (2021)"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert!(
            left.iter()
                .all(|n| !n.to_string_lossy().contains(".bowerbird-")),
            "{left:?}"
        );
    }
}

/// `place_file` records its placing file like a Job's placement, so one a crash left is
/// removed at the next start.
#[tokio::test]
async fn a_place_file_leftover_is_removed_at_restart() {
    let lib = lib(|_| Vec::new(), false);
    let mut registry = bowerbird_core::Registry::default();
    bowerbird_placer::register(&mut registry, &lib.store).unwrap();
    lib.write("downloads/dune.mkv", NEW);
    let context = bowerbird_core::CallContext {
        caller: bowerbird_core::Caller::Local,
    };
    let input = serde_json::json!({
        "source": lib.path("downloads/dune.mkv"),
        "destination": lib.path("films/check/dune.mkv"),
        "placement_methods": ["copy"],
    });
    registry
        .call(context.clone(), "place_file", input.clone())
        .await
        .unwrap();
    assert_eq!(read(&lib.path("films/check/dune.mkv")), NEW);
    assert!(recorded(&lib).await.is_empty());
    let taken = registry
        .call(context, "place_file", input)
        .await
        .unwrap_err();
    assert!(taken.message.contains("was kept"), "{taken:?}");
    assert!(recorded(&lib).await.is_empty());

    // A crash mid-copy: a file named for a fresh id, as place_file names it, and its row.
    let id = JobId::generate();
    let leftover = DestinationPath::new(lib.path("films/check/other.mkv"))
        .placing_path(&id)
        .unwrap();
    std::fs::write(&leftover, &NEW[..4]).unwrap();
    let path = leftover.clone();
    lib.store
        .call(move |c| bowerbird_store::placing::record(c, &id, &path))
        .await
        .unwrap();
    lib.engine.remove_placing_leftovers().await;
    assert!(!leftover.exists());
    assert!(recorded(&lib).await.is_empty());
    assert_eq!(read(&lib.path("films/check/dune.mkv")), NEW);
}
