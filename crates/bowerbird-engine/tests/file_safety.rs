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

mod common;

use std::collections::BTreeMap;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use bowerbird_core::fake::{FakeContainerReader, FakeFeed};
use bowerbird_core::id::{IndexerId, JobId, MediaFileId, MediaPathId, PartId, TitleId};
use bowerbird_core::plugin::{
    ClientDownloadId, Container, ContainerReader, DestinationPath, DownloadFile, IndexerProtocol,
    Placed, PlacementMethod, Placer, ReadFailure, Retire, SourcePath, StorageProbe,
};
use bowerbird_core::{Mode, OperationError, PartState, Release, WarningKind};
use bowerbird_engine::{Engine, Indexers, Job, JobState, Plugins, StepOutcome, StepResult};
use bowerbird_files::placer::{FilePlacer, PlacementError};
use bowerbird_files::process::Unpack;
use bowerbird_library::{LibraryScanOutput, OwnFolders};
use bowerbird_wants::want::{self, Commit};
use common::{World, read, release_from};
use futures::future::BoxFuture;

const OLD: &[u8] = b"the 720p film, on disk before Bowerbird";
const NEW: &[u8] = b"the 1080p film from the Download";

struct Lib {
    world: World,
    offered: Arc<Mutex<Vec<Release>>>,
    engine: Engine,
}

impl std::ops::Deref for Lib {
    type Target = World;

    fn deref(&self) -> &World {
        &self.world
    }
}

/// `films` at `<dir>/films` unless `media_paths` says otherwise.
fn lib(
    media_paths: impl FnOnce(&Path) -> Vec<(&'static str, PathBuf)>,
    delete_removed: bool,
) -> Lib {
    lib_with(media_paths, delete_removed, |_| Arc::new(FilePlacer))
}

/// [`lib`] with the Placer `placer` makes from the temp folder.
fn lib_with(
    media_paths: impl FnOnce(&Path) -> Vec<(&'static str, PathBuf)>,
    delete_removed: bool,
    placer: impl FnOnce(&Path) -> Arc<dyn Placer>,
) -> Lib {
    lib_reading(
        media_paths,
        delete_removed,
        placer,
        Arc::new(FakeContainerReader),
    )
}

/// [`lib_with`], reading what a video's headers say with `reader`.
fn lib_reading(
    media_paths: impl FnOnce(&Path) -> Vec<(&'static str, PathBuf)>,
    delete_removed: bool,
    placer: impl FnOnce(&Path) -> Arc<dyn Placer>,
    reader: Arc<dyn ContainerReader>,
) -> Lib {
    let mut world = World::with_media_paths(|dir| {
        let media_paths = media_paths(dir);
        if media_paths.is_empty() {
            vec![("films", dir.join("films"))]
        } else {
            media_paths
        }
    });
    let own_folders =
        OwnFolders::state(world.dir.path()).with("the cache folder", world.path("cache"));
    world.library_config = world.library_config.clone().with_own_folders(own_folders);
    let offered = Arc::new(Mutex::new(Vec::<Release>::new()));
    let shared = Arc::clone(&offered);
    let indexers: Arc<Indexers> = Arc::new(move || {
        let releases = shared.lock().unwrap().clone();
        let indexer: Arc<dyn IndexerProtocol> = FakeFeed::finding(releases);
        BTreeMap::from([(IndexerId::new("fake"), indexer)])
    });
    let plugins = Plugins {
        indexers,
        profiles: common::profiles(serde_json::json!({"up": {
            "levels": [{ "resolution": "1080p" }, { "resolution": "720p" }],
        }})),
        placer: placer(world.dir.path()),
        processor: Some(Arc::new(Unpack)),
        container_reader: reader,
        ..world.plugins()
    };
    world.storage.delete_files_of_removed_titles = delete_removed;
    let settings = world.settings();
    let engine = world.engine(settings, plugins);
    Lib {
        world,
        offered,
        engine,
    }
}

impl Lib {
    /// A matched film with Profile `up` and its one Part `available`.
    async fn film(&self, name: &str, year: u16) -> (TitleId, PartId) {
        let available = PartState::Available;
        let (want, part_id) = self.matched_film(name, year, "up", available, None).await;
        (want.title.id, part_id)
    }

    /// A live 720p media file row of `part` at `path` in `media_path`; the file is the test's.
    async fn row(&self, media_path: &str, path: &str, part: &PartId) -> MediaFileId {
        let (media_path, path, part) = (media_path.to_owned(), path.to_owned(), part.clone());
        self.store
            .call(move |c| {
                common::hold(
                    c,
                    &part,
                    &media_path,
                    &path,
                    4,
                    r#"{"source":"web_dl","resolution":"720p","modifier":null}"#,
                )
            })
            .await
            .unwrap()
    }

    /// The `job_list` operation's answer, called as a user.
    async fn job_list(&self, args: serde_json::Value) -> serde_json::Value {
        let mut registry = bowerbird_core::Registry::default();
        bowerbird_engine::register(&mut registry, &self.engine, &self.store).unwrap();
        let context = bowerbird_core::CallContext {
            caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
        };
        registry.call(context, "job_list", args).await.unwrap()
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
        *self.offered.lock().unwrap() =
            vec![release_from("fake", &format!("{name}.1080p.WEB-DL-GROUP"))];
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
        self.world.job(&self.engine, job).await
    }

    async fn state(&self, part: &PartId) -> PartState {
        let part = part.clone();
        self.store
            .call(move |c| Ok(want::part(c, &part)?.state))
            .await
            .unwrap()
    }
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
    assert_eq!(read(&lib.path(format!("films/{NEW_PATH}"))), NEW);
    assert!(
        !lib.path(format!("films/{OLD_PATH}")).exists(),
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

/// #995, BEHAVIORS.md 8.9: one Part held by two live rows is upgraded by one file. Every piece goes
/// and the trailer beside them stays.
#[tokio::test]
async fn an_upgrade_of_a_film_in_pieces_replaces_every_piece() {
    let lib = lib(|_| Vec::new(), false);
    let (title, part) = lib.film("Dune", 2021).await;
    let pieces = ["cd1", "cd2"].map(|piece| format!("Dune (2021)/Dune (2021) - {piece}.mkv"));
    for piece in &pieces {
        lib.write(&format!("films/{piece}"), OLD);
        lib.row("films", piece, &part).await;
    }
    let trailer = "films/Dune (2021)/Dune (2021)-trailer.mkv";
    lib.write(trailer, trailer.as_bytes());
    lib.write("downloads/dune.mkv", NEW);

    let (job, steps) = lib
        .upgrade(&title, "Dune.2021", &["downloads/dune.mkv"])
        .await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    for piece in &pieces {
        assert!(
            !lib.path(format!("films/{piece}")).exists(),
            "{piece} stayed"
        );
    }
    assert_eq!(read(&lib.path(trailer)), trailer.as_bytes());
    assert_eq!(read(&lib.path(format!("films/{NEW_PATH}"))), NEW);
    assert_eq!(lib.live().await, [format!("films:{NEW_PATH}")]);
    assert_eq!(lib.state(&part).await, PartState::Available);
}

/// #1328: an upgrade deletes the old file, and its row keeps the path. A file put back
/// there is new: a scan adopts it under a new id, and it ends a Shadow choice waiting for
/// the Part.
#[tokio::test]
async fn a_file_put_back_where_an_upgrade_deleted_one_is_new() {
    for choice_waits in [false, true] {
        let lib = lib(|_| Vec::new(), false);
        let (title, part) = lib.film("Dune", 2021).await;
        lib.write(&format!("films/{OLD_PATH}"), OLD);
        let old = lib.row("films", OLD_PATH, &part).await;
        lib.write("downloads/dune.mkv", NEW);
        let (job, steps) = lib
            .upgrade(&title, "Dune.2021", &["downloads/dune.mkv"])
            .await;
        assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
        assert!(!lib.path(format!("films/{OLD_PATH}")).exists());

        // Shadow, under a Profile that wants more than the 1080p file placed: the Feed's
        // 2160p Release is the Shadow choice.
        let shadow = if choice_waits {
            let feed = FakeFeed::new(true);
            feed.publish([release_from("fake", "Dune.2021.2160p.WEB-DL-GROUP")]);
            let plugins = Plugins {
                indexers: common::indexers(vec![("fake", feed)]),
                profiles: common::profiles(serde_json::json!({"up": {
                    "levels": [{ "resolution": "2160p" }, { "resolution": "1080p" }],
                }})),
                ..lib.plugins()
            };
            let library = lib.library_config.clone();
            let engine = lib.engine_as(Mode::Shadow, lib.settings(), plugins, library);
            let now = common::now();
            engine.follow(now).await;
            engine.tick_at(now).await.unwrap();
            engine.tick_at(now + 60).await.unwrap();
            let (choices, state) = newest_job(&lib).await;
            assert_eq!((choices, state.as_str()), (1, "running"));
            Some(engine)
        } else {
            None
        };
        let engine = shadow.as_ref().unwrap_or(&lib.engine);

        lib.write(&format!("films/{OLD_PATH}"), OLD);
        engine.scan_library().await.unwrap().unwrap();
        assert_eq!(
            lib.live().await,
            [format!("films:{NEW_PATH}"), format!("films:{OLD_PATH}")],
            "choice_waits {choice_waits}"
        );
        let at_old: Vec<MediaFileId> = lib
            .store
            .call(|c| {
                let mut statement = c.prepare("SELECT id FROM media_file WHERE path = ?1")?;
                let rows = statement.query_map([OLD_PATH], |r| r.get(0))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap();
        assert_eq!(at_old.len(), 1);
        assert_ne!(at_old[0], old, "a new id, not the replaced row's");
        assert_eq!(lib.state(&part).await, PartState::Available);

        if let Some(engine) = &shadow {
            engine.tick_at(common::now() + 120).await.unwrap();
            assert_eq!(newest_job(&lib).await, (1, "canceled".into()));
        }
    }
}

/// #1403: a file put back at the path an upgrade deleted takes the replaced row's place.
/// The Job that placed the deleted file still reads Replaced.
#[tokio::test]
async fn an_earlier_jobs_file_reads_replaced_after_a_file_is_put_back_at_its_path() {
    let lib = lib(|_| Vec::new(), false);
    let (want, _) = lib
        .matched_film("Dune", 2021, "up", PartState::Missing, None)
        .await;
    let title = want.title.id;
    *lib.offered.lock().unwrap() = vec![release_from("fake", "Dune.2021.720p.WEB-DL-GROUP")];
    let first = lib.engine.search_title(title.clone()).await.unwrap();
    lib.engine.tick().await.unwrap();
    lib.write("downloads/dune-720p.mkv", OLD);
    let (first, steps) = lib.complete(&first[0], &["downloads/dune-720p.mkv"]).await;
    assert_eq!(first.state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(lib.live().await, [format!("films:{OLD_PATH}")]);
    // A held film's Want is done and takes no upgrade; this stands in for a Want that
    // `want::fulfill` reopened.
    lib.store
        .call(|c| Ok(c.execute("UPDATE want SET body = json_remove(body, '$.done_at')", [])?))
        .await
        .unwrap();

    lib.write("downloads/dune-1080p.mkv", NEW);
    let (second, steps) = lib
        .upgrade(&title, "Dune.2021", &["downloads/dune-1080p.mkv"])
        .await;
    assert_eq!(second.state, JobState::Succeeded, "{steps:#?}");

    lib.write(&format!("films/{OLD_PATH}"), OLD);
    lib.engine.scan_library().await.unwrap().unwrap();
    assert_eq!(
        lib.live().await,
        [format!("films:{NEW_PATH}"), format!("films:{OLD_PATH}")]
    );

    let listed = lib.job_list(serde_json::json!({"title_id": title})).await;
    let placed: Vec<_> = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|job| (job["id"].clone(), job["placed"].clone()))
        .collect();
    assert_eq!(
        placed,
        [
            (serde_json::json!(second.id), serde_json::json!("held")),
            (serde_json::json!(first.id), serde_json::json!("replaced")),
        ],
        "{listed}"
    );
}

/// #1480: a video put beside a film that holds a file is not that film's second copy. A
/// scan lists it as an extra video, and the film's upgrade deletes only the film's own file.
#[tokio::test]
async fn a_video_dropped_beside_a_held_film_survives_its_upgrade() {
    let lib = lib(|_| Vec::new(), false);
    let (title, part) = lib.film("Harbor Lights", 2019).await;
    let own = "Harbor Lights (2019)/Harbor Lights (2019) [WEBDL-720p].mkv";
    lib.write(&format!("films/{own}"), OLD);
    lib.engine.scan_library().await.unwrap().unwrap();
    assert_eq!(lib.live().await, [format!("films:{own}")]);
    let dropped = "Harbor Lights (2019)/Harbor Lights Returns.mkv";
    let theirs = b"another film a person put in this folder, larger than the held one";
    lib.write(&format!("films/{dropped}"), theirs);

    let scanned = lib.engine.scan_library().await.unwrap().unwrap();
    let films = &scanned.media_paths[&MediaPathId::new("films")];
    assert_eq!(films.adopted, 0, "{scanned:#?}");
    assert_eq!(lib.live().await, [format!("films:{own}")]);
    let listed: Vec<(&str, &str)> = (films.unmatched_list.iter())
        .map(|u| (u.path.as_str(), u.reason.as_str()))
        .collect();
    assert_eq!(listed, [(dropped, "extra_video")]);
    assert_eq!(lib.state(&part).await, PartState::Available);

    lib.write("downloads/harbor.mkv", NEW);
    let (job, steps) = lib
        .upgrade(&title, "Harbor.Lights.2019", &["downloads/harbor.mkv"])
        .await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    assert!(
        !lib.path(format!("films/{own}")).exists(),
        "the old file stayed"
    );
    assert_eq!(read(&lib.path(format!("films/{dropped}"))), theirs);
    assert_eq!(
        lib.live().await,
        ["films:Harbor Lights (2019)/Harbor Lights (2019) [WEBDL-1080p].mkv"]
    );
}

/// #1480: the same for an episode.
#[tokio::test]
async fn a_video_dropped_beside_a_held_episode_survives_its_upgrade() {
    let lib = lib(|_| Vec::new(), false);
    let want = lib
        .matched_show("Quiet Harbor", 2019, "up", &[(1, 1)], None)
        .await;
    let own = "Quiet Harbor (2019)/Season 01/Quiet Harbor S01E01 720p WEB-DL.mkv";
    lib.write(&format!("films/{own}"), OLD);
    lib.engine.scan_library().await.unwrap().unwrap();
    assert_eq!(lib.live().await, [format!("films:{own}")]);
    let dropped = "Quiet Harbor (2019)/Season 01/Quiet Harbor S01E01 Commentary.mkv";
    let theirs = b"a commentary a person put beside the episode, larger than the episode";
    lib.write(&format!("films/{dropped}"), theirs);

    let scanned = lib.engine.scan_library().await.unwrap().unwrap();
    let films = &scanned.media_paths[&MediaPathId::new("films")];
    assert_eq!(films.adopted, 0, "{scanned:#?}");
    assert_eq!(lib.live().await, [format!("films:{own}")]);
    let listed: Vec<(&str, &str)> = (films.unmatched_list.iter())
        .map(|u| (u.path.as_str(), u.reason.as_str()))
        .collect();
    assert_eq!(listed, [(dropped, "extra_video")]);

    lib.write("downloads/quiet.harbor.s01e01.mkv", NEW);
    let (job, steps) = lib
        .upgrade(
            &want.title.id,
            "Quiet.Harbor.S01E01",
            &["downloads/quiet.harbor.s01e01.mkv"],
        )
        .await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    assert!(
        !lib.path(format!("films/{own}")).exists(),
        "the old file stayed"
    );
    assert_eq!(read(&lib.path(format!("films/{dropped}"))), theirs);
    assert_eq!(lib.live().await.len(), 1, "{:?}", lib.live().await);
}

/// #1480's neighbors: a double episode beside a held episode is recorded for the episode
/// that has no file only. A second new copy of a film in another folder is listed.
#[tokio::test]
async fn a_new_file_is_recorded_only_for_what_holds_nothing() {
    let lib = lib(|_| Vec::new(), false);
    lib.matched_show("Quiet Harbor", 2019, "up", &[(1, 1), (1, 2)], None)
        .await;
    let (_, part) = lib.film("Harbor Lights", 2019).await;
    let own = "Quiet Harbor (2019)/Season 01/Quiet Harbor S01E01 720p WEB-DL.mkv";
    lib.write(&format!("films/{own}"), OLD);
    lib.engine.scan_library().await.unwrap().unwrap();
    let double = "Quiet Harbor (2019)/Season 01/Quiet Harbor S01E01E02.mkv";
    lib.write(
        &format!("films/{double}"),
        b"both episodes, larger than the first",
    );
    let first = "Harbor Lights (2019)/Harbor Lights (2019).mkv";
    let second = "Harbor Lights 2019 Extended/Harbor Lights 2019 Extended.mkv";
    lib.write(&format!("films/{first}"), OLD);
    lib.write(&format!("films/{second}"), OLD);

    let scanned = lib.engine.scan_library().await.unwrap().unwrap();
    let films = &scanned.media_paths[&MediaPathId::new("films")];
    assert_eq!(films.adopted, 2, "{scanned:#?}");
    assert_eq!(
        lib.live().await,
        [first, own, double].map(|path| format!("films:{path}"))
    );
    let listed: Vec<(&str, &str)> = (films.unmatched_list.iter())
        .map(|u| (u.path.as_str(), u.reason.as_str()))
        .collect();
    assert_eq!(listed, [(second, "extra_video")]);
    assert_eq!(lib.state(&part).await, PartState::Available);
}

/// #1569: a double episode recorded only for E02, because E01 held its own file then, is
/// recorded for E01 too by the scan that finds E01's own file gone.
#[tokio::test]
async fn a_double_episode_takes_the_episode_whose_own_file_went() {
    let lib = lib(|_| Vec::new(), false);
    let parts = double_beside_own(&lib).await;
    assert_eq!(
        lib.holding().await,
        [held(1, OWN_E01), held(2, DOUBLE_E01_E02)]
    );
    lib.engine.scan_library().await.unwrap().unwrap();
    assert_eq!(
        lib.holding().await,
        [held(1, OWN_E01), held(2, DOUBLE_E01_E02)],
        "a rescan leaves E01 with its own file"
    );

    std::fs::remove_file(lib.path(format!("films/{OWN_E01}"))).unwrap();
    let scanned = lib.engine.scan_library().await.unwrap().unwrap();
    let films = &scanned.media_paths[&MediaPathId::new("films")];
    assert_eq!((films.adopted, films.gone), (1, 1), "{scanned:#?}");
    assert_eq!(
        lib.holding().await,
        [held(1, DOUBLE_E01_E02), held(2, DOUBLE_E01_E02)]
    );
    assert_eq!(lib.state(&parts[0]).await, PartState::Available);
    assert!(lib.open_warnings(WarningKind::FileGone).await.is_empty());
}

/// #1569's neighbor: E01's own file put back after the double took E01 is listed, as a new
/// second copy is (#1480), so E01 holds one file.
#[tokio::test]
async fn an_episodes_own_file_put_back_after_its_double_took_it_is_listed() {
    let lib = lib(|_| Vec::new(), false);
    double_beside_own(&lib).await;
    std::fs::remove_file(lib.path(format!("films/{OWN_E01}"))).unwrap();
    lib.engine.scan_library().await.unwrap().unwrap();

    lib.write(&format!("films/{OWN_E01}"), OLD);
    let scanned = lib.engine.scan_library().await.unwrap().unwrap();
    let films = &scanned.media_paths[&MediaPathId::new("films")];
    assert_eq!(
        lib.holding().await,
        [held(1, DOUBLE_E01_E02), held(2, DOUBLE_E01_E02)]
    );
    let listed: Vec<(&str, &str)> = (films.unmatched_list.iter())
        .map(|u| (u.path.as_str(), u.reason.as_str()))
        .collect();
    assert_eq!(listed, [(OWN_E01, "extra_video")], "{scanned:#?}");
}

const OWN_E01: &str = "Quiet Harbor (2019)/Season 01/Quiet Harbor S01E01 720p WEB-DL.mkv";
const DOUBLE_E01_E02: &str = "Quiet Harbor (2019)/Season 01/Quiet Harbor S01E01E02.mkv";

/// A show with E01 holding its own file, then a double E01E02 file scanned beside it: the
/// episodes' Parts.
async fn double_beside_own(lib: &Lib) -> Vec<PartId> {
    let want = lib
        .matched_show("Quiet Harbor", 2019, "up", &[(1, 1), (1, 2)], None)
        .await;
    lib.write(&format!("films/{OWN_E01}"), OLD);
    lib.engine.scan_library().await.unwrap().unwrap();
    lib.write(
        &format!("films/{DOUBLE_E01_E02}"),
        b"both episodes, larger than the first",
    );
    lib.engine.scan_library().await.unwrap().unwrap();
    let title = want.title.id;
    lib.store
        .call(move |c| Ok(want::parts(c, &title)?.into_iter().map(|p| p.id).collect()))
        .await
        .unwrap()
}

impl Lib {
    /// Each episode's live files: its number and path.
    async fn holding(&self) -> Vec<(u32, String)> {
        self.store
            .call(|c| {
                let mut statement = c.prepare(
                    "SELECT json_extract(part.body, '$.number'), media_file.path
                     FROM media_file JOIN part ON part.id = media_file.part_id
                     WHERE json_extract(media_file.body, '$.replaced_by') IS NULL
                         AND json_extract(media_file.body, '$.gone_at') IS NULL
                     ORDER BY 1, 2",
                )?;
                let rows = statement.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap()
    }
}

fn held(number: u32, path: &str) -> (u32, String) {
    (number, path.to_string())
}

/// How many Shadow choices were recorded, and the newest Job's state.
async fn newest_job(lib: &Lib) -> (i64, String) {
    lib.store
        .call(|c| {
            let choices = c.query_row(
                "SELECT count(*) FROM event WHERE name = 'release_shadowed'",
                [],
                |r| r.get(0),
            )?;
            let state = c.query_row(
                "SELECT json_extract(body, '$.state') FROM job ORDER BY id DESC",
                [],
                |r| r.get(0),
            )?;
            Ok((choices, state))
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn a_media_path_reached_through_a_symlink_is_upgraded_in_place() {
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
    assert_eq!(read(&lib.path(format!("pool/films/{NEW_PATH}"))), NEW);
    assert!(!lib.path(format!("pool/films/{OLD_PATH}")).exists());
}

/// A folder in the Media path that is a symlink to elsewhere, and a row whose path climbs out
/// with `..`: nothing is written or deleted outside the Media path.
#[tokio::test]
async fn nothing_outside_the_media_path_is_written_or_deleted() {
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
        guard_step(&steps).is_some_and(|r| r.contains("leads out of Media path films")),
        "{steps:#?}"
    );
    assert_eq!(lib.state(&part).await, PartState::NeedsHelp);
    let outside: Vec<_> = std::fs::read_dir(lib.path("elsewhere")).unwrap().collect();
    assert_eq!(
        outside.len(),
        1,
        "written outside the Media path: {outside:?}"
    );
    assert_eq!(
        read(&lib.path("elsewhere/Dune (2021) [WEBDL-720p].mkv")),
        OLD
    );

    let lib = self::lib(|_| Vec::new(), false);
    let (title, part) = lib.film("Dune", 2021).await;
    lib.write("outside.mkv", OLD);
    // Not empty, so not taken for a drive not mounted.
    lib.write("films/Arrival (2016)/Arrival (2016).mkv", NEW);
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
async fn a_file_symlinked_into_the_media_path_is_left_and_the_part_needs_help() {
    let lib = lib(|_| Vec::new(), false);
    let (title, part) = lib.film("Dune", 2021).await;
    lib.write("other disk/Dune.mkv", OLD);
    std::fs::create_dir_all(lib.path("films/Dune (2021)")).unwrap();
    symlink(
        lib.path("other disk/Dune.mkv"),
        lib.path(format!("films/{OLD_PATH}")),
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
        read(&lib.path(format!("films/{OLD_PATH}"))),
        OLD,
        "the link"
    );
    assert_eq!(read(&lib.path("other disk/Dune.mkv")), OLD);
    assert_eq!(
        lib.live().await,
        [format!("films:{NEW_PATH}"), format!("films:{OLD_PATH}")]
    );
}

/// One file recorded for two Titles, once by the same path and once through a Media path inside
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

        // Decide already declines a file it knows another Part holds. Nested Media paths are
        // refused before anything is placed in them.
        let (_, steps) = lib
            .upgrade(&dune, "Dune.2021", &["downloads/dune.mkv"])
            .await;
        let declined = steps.iter().any(|s| s.reason.starts_with("file_shared"));
        assert!(
            declined != nested
                && (declined
                    || guard_step(&steps).is_some_and(|r| r.contains("is inside Media path all"))),
            "nested {nested}: {steps:#?}"
        );
        assert_eq!(
            read(&lib.path(format!("{films}/{OLD_PATH}"))),
            OLD,
            "nested {nested}"
        );

        let removed = lib
            .engine
            .remove_title(other_title, Commit::Apply, "local".into(), None)
            .await
            .unwrap();
        // Nested Media paths delete nothing either (#992).
        let why = if nested {
            "is inside Media path all"
        } else {
            "a file of another Title"
        };
        assert!(
            removed.kept.len() == 1 && removed.kept[0].contains(why),
            "nested {nested}: {:?}",
            removed.kept
        );
        assert_eq!(
            read(&lib.path(format!("{films}/{OLD_PATH}"))),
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
    assert_eq!(read(&lib.path(format!("films/{NEW_PATH}"))), NEW);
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
    let insensitive = lib.path(format!("films/{NEW_PATH}")).exists();
    lib.write("downloads/dune.mkv", NEW);

    let (job, steps) = lib
        .upgrade(&title, "Dune.2021", &["downloads/dune.mkv"])
        .await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(
        read(&lib.path(format!("films/{NEW_PATH}"))),
        NEW,
        "insensitive {insensitive}"
    );
    assert_eq!(
        lib.path(format!("films/{lower}")).exists(),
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
            assert!(!lib.path(format!("films/{OLD_PATH}")).exists());
        } else {
            assert!(
                guard_step(&steps).is_some_and(|r| r.contains("is not this Title's file")),
                "{steps:#?}"
            );
            assert_eq!(read(&lib.path(format!("films/{OLD_PATH}"))), OLD);
        }
        assert_eq!(read(&lib.path(format!("films/{NEW_PATH}"))), leftover);
    }
}

/// `delete_files_of_removed_titles` deletes the Title's media files only: its subtitles, artwork, an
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
        .remove_title(title.clone(), Commit::Plan, "local".into(), None)
        .await
        .unwrap();
    assert_eq!((plan.files, plan.deletes_files), (1, true));
    assert!(
        lib.path(format!("films/{OLD_PATH}")).exists(),
        "a plan deleted"
    );
    lib.engine
        .remove_title(title, Commit::Apply, "local".into(), None)
        .await
        .unwrap();
    assert!(!lib.path(format!("films/{OLD_PATH}")).exists());
    for path in beside {
        assert_eq!(read(&lib.path(path)), path.as_bytes(), "{path}");
    }
}

/// #1384: a plan said the files stay; `delete_files_of_removed_titles` was then saved on. The apply
/// carrying that plan deletes nothing and removes nothing; planned again, it deletes.
#[tokio::test]
async fn an_apply_refuses_when_deleting_changed_since_its_plan() {
    const FILM: &str = "Copper Harbor (2019)/Copper Harbor (2019).mkv";
    let lib = lib(|_| Vec::new(), false);
    let (engine, saving) = lib.world.saving_engine(Plugins {
        placer: Arc::new(FilePlacer),
        ..lib.world.plugins()
    });
    saving.save(
        "storage.delete_files_of_removed_titles",
        serde_json::json!(false),
    );
    let (title, part) = lib.film("Copper Harbor", 2019).await;
    lib.write(&format!("films/{FILM}"), OLD);
    lib.row("films", FILM, &part).await;
    let remove = |commit, shown| engine.remove_title(title.clone(), commit, "local".into(), shown);
    let plan = remove(Commit::Plan, None).await.unwrap();
    assert_eq!((plan.files, plan.deletes_files), (1, false));

    saving.save(
        "storage.delete_files_of_removed_titles",
        serde_json::json!(true),
    );
    let refused = remove(Commit::Apply, Some(plan.deletes_files))
        .await
        .err()
        .unwrap();
    assert!(refused.message.contains("nothing removed"), "{refused:?}");
    assert_eq!(read(&lib.path(format!("films/{FILM}"))), OLD);
    let id = title.clone();
    let kept = lib.store.call(move |c| want::title(c, &id)).await.unwrap();
    assert!(!kept.removed, "the Title was removed");

    let plan = remove(Commit::Plan, None).await.unwrap();
    assert!(plan.deletes_files);
    remove(Commit::Apply, Some(plan.deletes_files))
        .await
        .unwrap();
    assert!(!lib.path(format!("films/{FILM}")).exists());
}

/// BEHAVIORS.md 1.7, 8.5: with the setting off, removing a Title hides it and deletes nothing.
#[tokio::test]
async fn with_the_setting_off_removing_a_title_keeps_its_files() {
    let lib = lib(|_| Vec::new(), false);
    let (title, part) = lib.film("Dune", 2021).await;
    lib.write(&format!("films/{OLD_PATH}"), OLD);
    lib.row("films", OLD_PATH, &part).await;

    let removed = lib
        .engine
        .remove_title(title, Commit::Apply, "local".into(), None)
        .await
        .unwrap();
    assert!(!removed.deletes_files);
    assert_eq!(read(&lib.path(format!("films/{OLD_PATH}"))), OLD);
}

/// #865: removing a removed Title changes nothing, says so, and logs nothing.
#[tokio::test]
async fn removing_a_title_again_changes_nothing() {
    let lib = lib(|_| Vec::new(), false);
    let (title, part) = lib.film("Dune", 2021).await;
    lib.write(&format!("films/{OLD_PATH}"), OLD);
    lib.row("films", OLD_PATH, &part).await;
    let events = || {
        lib.store.call(|c| {
            Ok(c.query_row("SELECT COUNT(*) FROM event", [], |row| row.get::<_, i64>(0))?)
        })
    };

    let removed = lib
        .engine
        .remove_title(title.clone(), Commit::Apply, "local".into(), None)
        .await
        .unwrap();
    assert!(removed.change.as_deref() == Some("removed") && removed.title.removed);
    let logged = events().await.unwrap();
    let again = lib
        .engine
        .remove_title(title, Commit::Apply, "local".into(), None)
        .await
        .unwrap();
    assert!(again.change.is_none() && again.title.removed);
    assert_eq!(events().await.unwrap(), logged, "no Event");
}

/// #2492: a plan answers the `change` its apply logs, deleting or not; on a Title removed
/// already, null.
#[tokio::test]
async fn a_remove_plan_answers_the_change_saving_would_log() {
    for delete in [false, true] {
        let lib = lib(|_| Vec::new(), delete);
        let (title, part) = lib.film("Dune", 2021).await;
        lib.write(&format!("films/{OLD_PATH}"), OLD);
        lib.row("films", OLD_PATH, &part).await;
        let remove = |commit| {
            lib.engine
                .remove_title(title.clone(), commit, "local".into(), None)
        };

        let plan = remove(Commit::Plan).await.unwrap();
        assert!(!plan.title.removed, "a plan removed it");
        assert!(
            lib.path(format!("films/{OLD_PATH}")).exists(),
            "a plan deleted"
        );
        let applied = remove(Commit::Apply).await.unwrap();
        let logged = if delete {
            "removed · 1 file deleted"
        } else {
            "removed"
        };
        assert_eq!(applied.change.as_deref(), Some(logged));
        assert_eq!(plan.change, applied.change, "{delete}");
        assert!(remove(Commit::Plan).await.unwrap().change.is_none());
    }
}

/// #1084: removing that deletes nothing goes ahead whatever the Media path looks like.
#[tokio::test]
async fn removing_a_title_without_deleting_goes_ahead_on_an_empty_media_path() {
    let lib = lib(|_| Vec::new(), false);
    let (title, part) = lib.film("Dune", 2021).await;
    lib.row("films", OLD_PATH, &part).await;
    std::fs::create_dir_all(lib.path("films")).unwrap();

    let removal = lib
        .engine
        .remove_title(title, Commit::Apply, "local".into(), None)
        .await
        .unwrap();
    assert_eq!(removal.change.as_deref(), Some("removed"));
}

/// The download client saving into a Media path: nothing is placed from it, and when its Job
/// is canceled the client is told to keep the files.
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
        steps.iter().any(|s| s
            .reason
            .contains("set its save path outside every Media path")),
        "{steps:#?}"
    );
    assert_eq!(read(&lib.path(format!("films/{OLD_PATH}"))), OLD);
    assert!(!lib.path(format!("films/{NEW_PATH}")).exists());

    // A second Download in the Library, canceled while it runs.
    let (arrival, other) = lib.film("Arrival", 2016).await;
    lib.store
        .call(move |c| want::set_part_state(c, &other, PartState::Missing))
        .await
        .unwrap();
    *lib.offered.lock().unwrap() = vec![release_from("fake", "Arrival.2016.1080p.WEB-DL-GROUP")];
    let jobs = lib.engine.search_title(arrival.clone()).await.unwrap();
    lib.engine.tick().await.unwrap();
    let id = ClientDownloadId::new(format!("fake-{}", lib.client.added().len()));
    let partial = lib.write("films/incoming/Arrival/arrival.mkv", b"half");
    lib.client.set_status(
        &id,
        bowerbird_core::plugin::DownloadState::Downloading,
        0.5,
        Default::default(),
    );
    lib.client.set_files(
        &id,
        vec![DownloadFile {
            path: partial.clone(),
            bytes: 4,
        }],
    );
    lib.engine
        .remove_title(arrival, Commit::Apply, "local".into(), None)
        .await
        .unwrap();
    lib.engine.tick().await.unwrap();
    let (job, steps) = lib.world.job(&lib.engine, &jobs[0]).await;
    assert_eq!(job.state, JobState::Canceled, "{steps:#?}");
    assert_eq!(lib.client.kept_files(), [id], "{steps:#?}");
    assert_eq!(read(&partial), b"half");
}

/// #852: the client names files Bowerbird cannot see, as with its save path unmapped. A
/// cancel removes the Download and keeps them; one Bowerbird sees outside the Library goes
/// with its files.
#[tokio::test]
async fn a_download_whose_files_bowerbird_cannot_see_keeps_them() {
    let lib = lib(|_| Vec::new(), false);
    let mut canceled = Vec::new();
    for (name, file) in [
        ("Arrival", lib.path("client-only/Arrival/arrival.mkv")),
        (
            "Sicario",
            lib.write("downloads/Sicario/sicario.mkv", b"film"),
        ),
    ] {
        let (title, part) = lib.film(name, 2016).await;
        lib.store
            .call(move |c| want::set_part_state(c, &part, PartState::Missing))
            .await
            .unwrap();
        *lib.offered.lock().unwrap() = vec![release_from(
            "fake",
            &format!("{name}.2016.1080p.WEB-DL-GROUP"),
        )];
        let jobs = lib.engine.search_title(title.clone()).await.unwrap();
        lib.engine.tick().await.unwrap();
        let id = ClientDownloadId::new(format!("fake-{}", lib.client.added().len()));
        lib.client.set_status(
            &id,
            bowerbird_core::plugin::DownloadState::Downloading,
            0.5,
            Default::default(),
        );
        lib.client.set_files(
            &id,
            vec![DownloadFile {
                path: file,
                bytes: 4,
            }],
        );
        lib.engine
            .remove_title(title, Commit::Apply, "local".into(), None)
            .await
            .unwrap();
        lib.engine.tick().await.unwrap();
        canceled.push((id, lib.world.job(&lib.engine, &jobs[0]).await));
    }

    let [(unseen, (job, steps)), (seen, (other, _))] = &canceled[..] else {
        panic!("{canceled:#?}");
    };
    assert_eq!(job.state, JobState::Canceled, "{steps:#?}");
    assert_eq!(other.state, JobState::Canceled);
    assert_eq!(lib.client.removed(), [unseen.clone(), seen.clone()]);
    assert_eq!(
        lib.client.kept_files(),
        std::slice::from_ref(unseen),
        "{steps:#?}"
    );
    assert!(
        steps
            .iter()
            .any(|s| s.reason.contains("its files kept") && s.reason.contains("not found here")),
        "{steps:#?}"
    );
}

/// `job`'s placing file for `relative` in `films`.
fn placing(lib: &Lib, job: &Job, relative: &str) -> PathBuf {
    DestinationPath::new(lib.path(format!("films/{relative}")))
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
    assert_eq!(read(&lib.path(format!("films/{NEW_PATH}"))), NEW);
    assert!(!partial.exists(), "its own placing file stays");
    assert_eq!(recorded(&lib).await, left);
}

/// A Media path a symlink, changed after Config accepted it, now leads into the cache
/// folder: nothing is placed there and the Part needs help.
#[tokio::test]
async fn nothing_is_placed_in_a_media_path_that_now_overlaps_an_own_folder() {
    let lib = lib(
        |dir| {
            std::fs::create_dir_all(dir.join("cache")).unwrap();
            symlink(dir.join("cache"), dir.join("films")).unwrap();
            vec![("films", dir.join("films"))]
        },
        false,
    );
    let (title, part) = lib.film("Dune", 2021).await;
    lib.write(&format!("cache/{OLD_PATH}"), OLD);
    lib.row("films", OLD_PATH, &part).await;
    lib.write("downloads/dune.mkv", NEW);
    let (job, steps) = lib
        .upgrade(&title, "Dune.2021", &["downloads/dune.mkv"])
        .await;
    assert_eq!(job.state, JobState::Failed, "{steps:#?}");
    assert!(
        guard_step(&steps).is_some_and(|r| r.contains("the cache folder")),
        "{steps:#?}"
    );
    assert_eq!(lib.state(&part).await, PartState::NeedsHelp);
    assert!(!lib.path(format!("cache/{NEW_PATH}")).exists());
    assert_eq!(read(&lib.path(format!("cache/{OLD_PATH}"))), OLD);
}

/// #992: the same Media path, now a symlink into the cache folder, with deleting allowed:
/// removing the Title deletes nothing, says why, and removes the Title.
#[tokio::test]
async fn removing_a_title_deletes_nothing_in_a_media_path_that_now_overlaps_an_own_folder() {
    let lib = lib(
        |dir| {
            std::fs::create_dir_all(dir.join("cache")).unwrap();
            symlink(dir.join("cache"), dir.join("films")).unwrap();
            vec![("films", dir.join("films"))]
        },
        true,
    );
    let (title, part) = lib.film("Dune", 2021).await;
    lib.write(&format!("cache/{OLD_PATH}"), OLD);
    lib.row("films", OLD_PATH, &part).await;

    let removed = lib
        .engine
        .remove_title(title, Commit::Apply, "local".into(), None)
        .await
        .unwrap();
    assert!(removed.title.removed);
    assert_eq!(removed.kept.len(), 1, "{:?}", removed.kept);
    assert!(
        removed.kept[0].contains("the cache folder"),
        "{:?}",
        removed.kept
    );
    assert_eq!(read(&lib.path(format!("cache/{OLD_PATH}"))), OLD);
}

/// #992: a folder of the Title's that is a symlink out of the Media path, and a file that is a
/// symlink to another disk: removing the Title follows neither, and names both as kept.
#[tokio::test]
async fn removing_a_title_follows_no_symlink_out_of_the_media_path() {
    let lib = lib(|_| Vec::new(), true);
    let (dune, dune_part) = lib.film("Dune", 2021).await;
    lib.write("elsewhere/Dune (2021) [WEBDL-720p].mkv", OLD);
    symlink(lib.path("elsewhere"), lib.path("films/Dune (2021)")).unwrap();
    lib.row("films", OLD_PATH, &dune_part).await;
    let (arrival, arrival_part) = lib.film("Arrival", 2016).await;
    let arrival_path = "Arrival (2016)/Arrival (2016).mkv";
    lib.write("other disk/Arrival.mkv", OLD);
    std::fs::create_dir_all(lib.path("films/Arrival (2016)")).unwrap();
    symlink(
        lib.path("other disk/Arrival.mkv"),
        lib.path(format!("films/{arrival_path}")),
    )
    .unwrap();
    lib.row("films", arrival_path, &arrival_part).await;

    for (title, why) in [
        (dune, "leads out of Media path films"),
        (arrival, "is a symlink"),
    ] {
        let removed = lib
            .engine
            .remove_title(title, Commit::Apply, "local".into(), None)
            .await
            .unwrap();
        assert!(removed.title.removed);
        assert!(
            removed.kept.len() == 1 && removed.kept[0].contains(why),
            "{:?}",
            removed.kept
        );
    }
    assert_eq!(
        read(&lib.path("elsewhere/Dune (2021) [WEBDL-720p].mkv")),
        OLD
    );
    assert_eq!(read(&lib.path("other disk/Arrival.mkv")), OLD);
    assert_eq!(
        read(&lib.path(format!("films/{arrival_path}"))),
        OLD,
        "the link"
    );
}

/// A case's name, what makes `films` absent, and the end of the reason.
type AbsentCase = (&'static str, fn(&Lib), &'static str);

/// The ways a Media path with a file recorded may be a drive not mounted, as the scan reads
/// them (#992, #1084, #1112): its folder gone, empty, or a bare mount point holding only
/// hidden names and a symlink into what is not mounted.
fn absent_media_paths() -> [AbsentCase; 3] {
    fn missing(lib: &Lib) {
        std::fs::remove_dir_all(lib.path("films")).unwrap();
    }
    fn empty(lib: &Lib) {
        std::fs::create_dir_all(lib.path("films")).unwrap();
    }
    fn bare(lib: &Lib) {
        lib.write("films/.zfs", b"hidden entries do not count");
        symlink(lib.path("unmounted/Dune"), lib.path("films/Dune (2021)")).unwrap();
    }
    let recorded = "is empty but 1 media file is recorded there";
    [
        ("missing", missing, "does not exist"),
        ("empty", empty, recorded),
        ("bare", bare, recorded),
    ]
}

/// #1112: placing into an absent Media path writes nothing, says the scan's reason, and the
/// Part needs help.
#[tokio::test]
async fn nothing_is_placed_in_an_absent_media_path() {
    for (case, make_absent, why) in absent_media_paths() {
        let lib = lib(|_| Vec::new(), false);
        let (title, part) = lib.film("Dune", 2021).await;
        lib.row("films", OLD_PATH, &part).await;
        make_absent(&lib);
        lib.write("downloads/dune.mkv", NEW);

        let (job, steps) = lib
            .upgrade(&title, "Dune.2021", &["downloads/dune.mkv"])
            .await;
        assert_eq!(job.state, JobState::Failed, "{case}: {steps:#?}");
        let reason = guard_step(&steps).unwrap_or_default();
        let films = lib.path("films");
        assert_eq!(
            reason,
            format!("Media path films: {} {why}", films.display()),
            "{case}"
        );
        assert_eq!(lib.state(&part).await, PartState::NeedsHelp, "{case}");
        assert!(!lib.path(format!("films/{NEW_PATH}")).exists(), "{case}");
        assert!(!lib.path("unmounted").exists(), "{case}");
    }
}

/// #1112: an empty Media path with nothing recorded is present.
#[tokio::test]
async fn the_first_film_is_placed_in_an_empty_media_path() {
    let lib = lib(|_| Vec::new(), false);
    let (title, part) = lib.film("Dune", 2021).await;
    let missing = part.clone();
    lib.store
        .call(move |c| want::set_part_state(c, &missing, PartState::Missing))
        .await
        .unwrap();
    lib.write("films/.zfs", b"hidden entries do not count");
    lib.write("downloads/dune.mkv", NEW);

    let (job, steps) = lib
        .upgrade(&title, "Dune.2021", &["downloads/dune.mkv"])
        .await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(read(&lib.path(format!("films/{NEW_PATH}"))), NEW);
}

/// #1112: removing with deleting from an absent Media path is refused whole, plan too, with
/// the scan's reason; nothing is deleted and no row changes.
#[tokio::test]
async fn removing_a_title_from_an_absent_media_path_is_refused() {
    for (case, make_absent, why) in absent_media_paths() {
        let lib = lib(|_| Vec::new(), true);
        let (title, part) = lib.film("Dune", 2021).await;
        lib.row("films", OLD_PATH, &part).await;
        make_absent(&lib);

        for commit in [Commit::Plan, Commit::Apply] {
            let Err(refused) = lib
                .engine
                .remove_title(title.clone(), commit, "local".into(), None)
                .await
            else {
                panic!("{case}: removed from an absent Media path");
            };
            assert_eq!(refused.kind, bowerbird_core::ErrorKind::Conflict, "{case}");
            assert_eq!(
                refused.message,
                format!(
                    "Media path films: {} {why}; nothing removed",
                    lib.path("films").display()
                ),
                "{case}"
            );
        }
        let id = title.clone();
        let (removed, live) = lib
            .store
            .call(move |c| {
                let removed = want::title(c, &id)?.removed;
                let live = bowerbird_library::media_file::live_of_title(c, &id)?.len();
                Ok((removed, live))
            })
            .await
            .unwrap();
        assert_eq!((removed, live), (false, 1), "{case}");
    }
}

/// #1112: one lost mount stops no other: a Title in `films` is removed while `shows` is
/// missing and `anime` is empty with nothing recorded.
#[tokio::test]
async fn removing_a_title_goes_ahead_beside_an_absent_or_empty_media_path() {
    let lib = lib(
        |dir| {
            vec![
                ("films", dir.join("films")),
                ("shows", dir.join("shows")),
                ("anime", dir.join("anime")),
            ]
        },
        true,
    );
    std::fs::remove_dir_all(lib.path("shows")).unwrap();
    let (title, part) = lib.film("Dune", 2021).await;
    lib.write(&format!("films/{OLD_PATH}"), OLD);
    lib.row("films", OLD_PATH, &part).await;

    let removal = lib
        .engine
        .remove_title(title, Commit::Apply, "local".into(), None)
        .await
        .unwrap();
    assert_eq!(removal.change.as_deref(), Some("removed · 1 file deleted"));
    assert!(!lib.path(format!("films/{OLD_PATH}")).exists());
}

/// The real Placer, with a person's file put at the destination after the Guard checked
/// it: before placing, or, when a file is retired, just before the rename over it. With
/// `rename_fails`, the rename over the retired file fails instead. Notes the Parts' states
/// whenever it is asked to retire.
struct Intruding {
    db: PathBuf,
    stranger: bool,
    rename_fails: bool,
    states_when_retiring: Mutex<Vec<String>>,
}

const STRANGER: &[u8] = b"a person's file, put there a moment ago";

impl Intruding {
    fn new(dir: &Path, stranger: bool, rename_fails: bool) -> Arc<Self> {
        Arc::new(Self {
            db: dir.join("bowerbird.db"),
            stranger,
            rename_fails,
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
            let mut statement = connection
                .prepare("SELECT json_extract(body, '$.state') FROM part")
                .unwrap();
            let states = statement.query_map([], |r| r.get::<_, String>(0)).unwrap();
            self.states_when_retiring
                .lock()
                .unwrap()
                .extend(states.map(Result::unwrap));
        }
        let at = destination.as_path().to_path_buf();
        let retire = match retire {
            // A new file in place of the old one, as a person's editor saves.
            Some(retire) if self.stranger => {
                let retire: Retire = Box::new(move |placing: &Path| {
                    let saved = at.with_extension("saving");
                    std::fs::write(&saved, STRANGER)?;
                    std::fs::rename(&saved, &at)?;
                    retire(placing)
                });
                Some(retire)
            }
            // The Guard's own rename fails: there is nothing at the name it renames from.
            Some(retire) if self.rename_fails => {
                let retire: Retire =
                    Box::new(move |placing: &Path| retire(&placing.with_extension("missing")));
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

/// An upgrade whose new file takes the old one's name: the old file is replaced by one
/// rename, so the Part stays `available` throughout.
#[tokio::test]
async fn an_upgrade_under_the_same_name_replaces_the_old_file() {
    let placer = Mutex::new(None);
    let lib = lib_with(
        |_| Vec::new(),
        false,
        |dir| {
            let intruding = Intruding::new(dir, false, false);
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
    assert_eq!(read(&lib.path(format!("films/{NEW_PATH}"))), NEW);
    assert_eq!(lib.live().await, [format!("films:{NEW_PATH}")]);
    assert_eq!(lib.state(&part).await, PartState::Available);
    let placer = placer.lock().unwrap().clone().unwrap();
    assert_eq!(*placer.states_when_retiring.lock().unwrap(), ["available"]);
    assert!(recorded(&lib).await.is_empty());
}

/// #991: the rename over the old file fails. The Job fails; the old file is kept as it
/// was, under its row, so the Part stays `available`; no placing file is left.
#[tokio::test]
async fn an_upgrade_under_the_same_name_whose_rename_fails_keeps_the_old_file() {
    let lib = lib_with(
        |_| Vec::new(),
        false,
        |dir| Intruding::new(dir, false, true),
    );
    let (title, part) = lib.film("Dune", 2021).await;
    lib.write(&format!("films/{NEW_PATH}"), OLD);
    lib.row("films", NEW_PATH, &part).await;
    lib.write("downloads/dune.mkv", NEW);

    let (job, steps) = lib
        .upgrade(&title, "Dune.2021", &["downloads/dune.mkv"])
        .await;
    assert_eq!(job.state, JobState::Failed, "{steps:#?}");
    assert!(
        steps
            .iter()
            .any(|s| s.step == "placer" && s.outcome == StepOutcome::Failed),
        "{steps:#?}"
    );
    assert_eq!(read(&lib.path(format!("films/{NEW_PATH}"))), OLD);
    assert_eq!(lib.live().await, [format!("films:{NEW_PATH}")]);
    assert_eq!(lib.state(&part).await, PartState::Available);
    assert!(recorded(&lib).await.is_empty());
    let left: Vec<_> = std::fs::read_dir(lib.path("films/Dune (2021)"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left.len(), 1, "no placing file left: {left:?}");
}

/// A Placer that answers every placement with a full disk.
struct Full;

impl Placer for Full {
    fn place(
        &self,
        _: SourcePath,
        _: DestinationPath,
        _: &JobId,
        _: &[PlacementMethod],
        _: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        let error = PlacementError::Method {
            method: PlacementMethod::Copy,
            source: std::io::ErrorKind::StorageFull.into(),
        };
        Box::pin(std::future::ready(Err(error.into())))
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        FilePlacer.probe(dir)
    }
}

/// #1016: a matched, verified file the Placer could not place reads as the Placer's error,
/// never as nothing matched: in the steps and in `last_step`, which Activity and History show.
#[tokio::test]
async fn a_placer_failure_reads_as_the_placers_error() {
    let lib = lib_with(|_| Vec::new(), false, |_| Arc::new(Full));
    let (want, part) = lib
        .matched_film("Dune", 2021, "up", PartState::Missing, None)
        .await;
    lib.write("downloads/dune.mkv", NEW);

    let (job, steps) = lib
        .upgrade(&want.title.id, "Dune.2021", &["downloads/dune.mkv"])
        .await;
    assert_eq!(job.state, JobState::Failed, "{steps:#?}");
    assert!(
        steps
            .iter()
            .all(|s| s.step != "matcher" || s.outcome == StepOutcome::Ok),
        "{steps:#?}"
    );
    assert_eq!(lib.state(&part).await, PartState::NeedsHelp);

    let listed = lib.job_list(serde_json::json!({})).await;
    let last = &listed["items"][0]["last_step"];
    assert_eq!(last["step"], "placer", "{listed}");
    assert!(
        last["reason"]
            .as_str()
            .is_some_and(|r| r.contains("no storage space")),
        "{listed}"
    );
}

/// A crash at each point of an upgrade under the same name, then a restart: mid-copy,
/// with the copy whole, and after the rename over the old file. The old file or the new
/// one is always there, and each restart finishes the upgrade.
#[tokio::test]
async fn an_upgrade_under_the_same_name_finishes_after_a_crash_at_each_point() {
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Crash {
        MidCopy,
        CopyWhole,
        Renamed,
    }
    for crash in [Crash::MidCopy, Crash::CopyWhole, Crash::Renamed] {
        let lib = lib(|_| Vec::new(), false);
        let (title, part) = lib.film("Dune", 2021).await;
        lib.write(&format!("films/{NEW_PATH}"), OLD);
        lib.row("films", NEW_PATH, &part).await;
        lib.write("downloads/dune.mkv", NEW);
        let job = lib.start_upgrade(&title, "Dune.2021").await;

        let temp = placing(&lib, &job, NEW_PATH);
        record(&lib, &job, &temp).await;
        let destination = lib.path(format!("films/{NEW_PATH}"));
        match crash {
            Crash::MidCopy => std::fs::write(&temp, &NEW[..4]).unwrap(),
            Crash::CopyWhole => std::fs::write(&temp, NEW).unwrap(),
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
        // Already renamed: finished without copying again. This crash is made by hand, so no
        // stored mark says the Job named the destination; restarts.rs crashes a real run.
        let again = steps
            .iter()
            .any(|s| s.step == "placer" && s.reason.ends_with("already in place"));
        assert_eq!(again, crash == Crash::Renamed, "{crash:?}: {steps:#?}");
    }
}

/// A person's file put at the destination after the Guard checked it, under a new name
/// and in place of the old file: kept, and the Part needs help.
#[tokio::test]
async fn a_file_put_at_the_destination_after_the_check_is_kept() {
    for same_name in [false, true] {
        let lib = lib_with(
            |_| Vec::new(),
            false,
            |dir| Intruding::new(dir, true, false),
        );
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
        assert_eq!(read(&lib.path(format!("films/{NEW_PATH}"))), STRANGER);
        assert_eq!(lib.state(&part).await, PartState::NeedsHelp);
        if !same_name {
            assert_eq!(read(&lib.path(format!("films/{OLD_PATH}"))), OLD);
        }
        assert_eq!(lib.live().await, [format!("films:{old}")]);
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

/// The real Placer, then a whole Library scan while the file it placed is not yet recorded.
#[derive(Default)]
struct ScanningAfter {
    engine: OnceLock<Engine>,
    scans: Mutex<Vec<LibraryScanOutput>>,
}

impl Placer for ScanningAfter {
    fn place(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
        retire: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        let placing = FilePlacer.place(source, destination, job, methods, retire);
        Box::pin(async move {
            let placed = placing.await;
            let engine = self.engine.get().unwrap();
            let scanned = engine.scan_library().await.unwrap().unwrap();
            self.scans.lock().unwrap().push(scanned);
            placed
        })
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        FilePlacer.probe(dir)
    }
}

/// #1275: a scan between a placement's rename and its record leaves the file to the
/// placement, which records it once, as its own.
#[tokio::test]
async fn a_scan_while_a_file_is_placed_leaves_it_to_the_placement() {
    let scanning = Arc::new(ScanningAfter::default());
    let placer = Arc::clone(&scanning);
    let lib = lib_with(|_| Vec::new(), false, move |_| placer);
    scanning.engine.set(lib.engine.clone()).ok().unwrap();
    let (title, part) = lib.film("Dune", 2021).await;
    let missing = part.clone();
    lib.store
        .call(move |c| want::set_part_state(c, &missing, PartState::Missing))
        .await
        .unwrap();
    lib.write("downloads/dune.mkv", NEW);

    let (job, steps) = lib
        .upgrade(&title, "Dune.2021", &["downloads/dune.mkv"])
        .await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    let scans = std::mem::take(&mut *scanning.scans.lock().unwrap());
    let [during] = &scans[..] else {
        panic!("one placement, one scan: {scans:#?}");
    };
    let films = &during.media_paths[&MediaPathId::new("films")];
    assert_eq!(
        (films.adopted, films.unmatched),
        (0, 0),
        "the placed file is the placement's: {during:#?}"
    );
    assert_eq!(lib.live().await, [format!("films:{NEW_PATH}")]);
    let after = lib.engine.scan_library().await.unwrap().unwrap();
    assert_eq!(after.media_paths[&MediaPathId::new("films")].known, 1);
}

/// The video every RAR fixture holds, split across three volumes.
const VIDEO: &[u8] = &[0; 2048];
const VOLUMES: [&[u8]; 3] = [
    include_bytes!("../../bowerbird-files/tests/fixtures/process/rar/volumes/1.rar"),
    include_bytes!("../../bowerbird-files/tests/fixtures/process/rar/volumes/2.rar"),
    include_bytes!("../../bowerbird-files/tests/fixtures/process/rar/volumes/3.rar"),
];
const NFO: &[u8] = b"Dune.2021.1080p.WEB-DL-GROUP nfo";
const UNPACKED_PATH: &str = "Dune (2021)/Dune (2021) [WEBDL-1080p].mkv";

/// A scene Download: three RAR volumes and a loose nfo, as the client wrote them.
fn rar_download(lib: &Lib, volumes: [&[u8]; 3]) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<(String, Vec<u8>)> = volumes
        .iter()
        .enumerate()
        .map(|(i, bytes)| {
            (
                format!("downloads/Dune/dune.part{}.rar", i + 1),
                bytes.to_vec(),
            )
        })
        .collect();
    files.push(("downloads/Dune/dune.nfo".to_owned(), NFO.to_vec()));
    for (path, bytes) in &files {
        lib.write(path, bytes);
    }
    files.sort();
    files
}

/// Every file below `relative`, hidden ones too, with its bytes.
fn tree(lib: &Lib, relative: &str) -> Vec<(String, Vec<u8>)> {
    fn walk(root: &Path, dir: &Path, found: &mut Vec<(String, Vec<u8>)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, found);
            } else {
                let name = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                found.push((name, read(&path)));
            }
        }
    }
    let mut found = Vec::new();
    walk(lib.dir.path(), &lib.path(relative), &mut found);
    found.sort();
    found
}

/// The real Placer, noting the inode of each file it places from an Unpack folder.
#[derive(Default)]
struct Noting {
    unpacked: Mutex<Vec<u64>>,
}

impl Placer for Noting {
    fn place(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
        retire: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        use std::os::unix::fs::MetadataExt;
        if source
            .as_path()
            .to_string_lossy()
            .contains("/.bowerbird-unpack-")
        {
            let inode = std::fs::metadata(source.as_path()).unwrap().ino();
            self.unpacked.lock().unwrap().push(inode);
        }
        FilePlacer.place(source, destination, job, methods, retire)
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        FilePlacer.probe(dir)
    }
}

/// A RAR set and a loose file: the volumes stay byte for byte where they seed, the video is
/// unpacked once and renamed into the Library, and the loose file is copied nowhere.
#[tokio::test]
async fn an_unpacked_video_is_moved_into_the_library_and_the_download_is_untouched() {
    use std::os::unix::fs::MetadataExt;
    let noting = Arc::new(Noting::default());
    let shared = Arc::clone(&noting);
    let lib = lib_with(|_| Vec::new(), false, move |_| shared);
    let (title, part) = lib.film("Dune", 2021).await;
    lib.write(&format!("films/{OLD_PATH}"), OLD);
    lib.row("films", OLD_PATH, &part).await;
    let download = rar_download(&lib, VOLUMES);
    let paths: Vec<&str> = download.iter().map(|(path, _)| path.as_str()).collect();

    let (job, steps) = lib.upgrade(&title, "Dune.2021", &paths).await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(tree(&lib, "downloads"), download, "the Download changed");
    let placed = lib.path(format!("films/{UNPACKED_PATH}"));
    assert_eq!(read(&placed), VIDEO);
    assert_eq!(
        *noting.unpacked.lock().unwrap(),
        [std::fs::metadata(&placed).unwrap().ino()],
        "not the unpacked file itself"
    );
    assert!(
        steps
            .iter()
            .any(|s| s.step == "placer" && s.reason.ends_with("by move")),
        "{steps:#?}"
    );
    // The old file was retired; nothing else, and no Unpack folder, is left.
    assert_eq!(
        tree(&lib, "films"),
        [(format!("films/{UNPACKED_PATH}"), VIDEO.to_vec())]
    );
    let nfo_copies = tree(&lib, "")
        .into_iter()
        .filter(|(_, bytes)| bytes == NFO)
        .count();
    assert_eq!(nfo_copies, 1, "the loose file was copied");
}

/// A damaged last volume: the Release is refused, and neither the Library nor the
/// Download's folder holds anything it did not before.
#[tokio::test]
async fn a_failed_unpack_leaves_nothing_behind() {
    let lib = lib(|_| Vec::new(), false);
    let (title, part) = lib.film("Dune", 2021).await;
    lib.write(&format!("films/{OLD_PATH}"), OLD);
    lib.row("films", OLD_PATH, &part).await;
    let mut damaged = VOLUMES[2].to_vec();
    damaged[40] ^= 0xff;
    let download = rar_download(&lib, [VOLUMES[0], VOLUMES[1], &damaged]);
    let paths: Vec<&str> = download.iter().map(|(path, _)| path.as_str()).collect();

    let (job, steps) = lib.upgrade(&title, "Dune.2021", &paths).await;
    assert_ne!(job.state, JobState::Succeeded, "{steps:#?}");
    assert!(
        steps
            .iter()
            .any(|s| s.step == "processor" && s.outcome == StepOutcome::Rejected),
        "{steps:#?}"
    );
    assert_eq!(tree(&lib, "downloads"), download);
    assert_eq!(
        tree(&lib, "films"),
        [(format!("films/{OLD_PATH}"), OLD.to_vec())]
    );
}

/// A subtitle zip, as a scene Download ships it beside the video set.
fn subs_zip() -> Vec<u8> {
    use std::io::Write as _;
    let mut out = std::io::Cursor::new(Vec::new());
    let mut writer = zip::ZipWriter::new(&mut out);
    writer
        .start_file("dune-subs.srt", zip::write::SimpleFileOptions::default())
        .unwrap();
    writer
        .write_all(b"1\n00:00:01,000 --> 00:00:02,000\nHi\n")
        .unwrap();
    writer.finish().unwrap();
    out.into_inner()
}

/// #1463: a damaged subtitle archive holds no wanted video, so the good video set is
/// placed and the Job says in one line what it left alone.
#[tokio::test]
async fn a_damaged_subtitle_archive_beside_the_video_set_is_left_alone() {
    let lib = lib(|_| Vec::new(), false);
    let (title, part) = lib.film("Dune", 2021).await;
    lib.write(&format!("films/{OLD_PATH}"), OLD);
    lib.row("films", OLD_PATH, &part).await;
    let mut download = rar_download(&lib, VOLUMES);
    let subs = subs_zip();
    let damaged = (
        "downloads/Dune/Subs/dune-subs.zip".to_owned(),
        subs[..subs.len() / 2].to_vec(),
    );
    lib.write(&damaged.0, &damaged.1);
    download.push(damaged);
    download.sort();
    let paths: Vec<&str> = download.iter().map(|(path, _)| path.as_str()).collect();

    let (job, steps) = lib.upgrade(&title, "Dune.2021", &paths).await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    let left: Vec<&str> = steps
        .iter()
        .filter(|s| s.step == "processor")
        .map(|s| s.reason.as_str())
        .collect();
    assert_eq!(
        left,
        ["done; unread, not needed: dune-subs.zip: invalid Zip archive: Could not find EOCD"]
    );
    assert_eq!(tree(&lib, "downloads"), download, "the Download changed");
    assert_eq!(
        tree(&lib, "films"),
        [(format!("films/{UNPACKED_PATH}"), VIDEO.to_vec())]
    );
}

/// #1463: a loose video beside a subtitle archive is placed as if the archive were not
/// there; nothing is unpacked, so no room is asked and no Unpack folder is made.
#[tokio::test]
async fn a_loose_video_beside_a_subtitle_archive_is_placed_as_without_it() {
    let lib = lib(|_| Vec::new(), false);
    let (title, part) = lib.film("Dune", 2021).await;
    lib.write(&format!("films/{OLD_PATH}"), OLD);
    lib.row("films", OLD_PATH, &part).await;
    lib.write("downloads/Dune/dune.mkv", NEW);
    lib.write("downloads/Dune/Subs/dune-subs.zip", &subs_zip());

    let (job, steps) = lib
        .upgrade(
            &title,
            "Dune.2021",
            &[
                "downloads/Dune/dune.mkv",
                "downloads/Dune/Subs/dune-subs.zip",
            ],
        )
        .await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(
        tree(&lib, "films"),
        [(format!("films/{NEW_PATH}"), NEW.to_vec())]
    );
}

/// #1463's neighbor: a damaged archive big enough to hold the film may hold a better one
/// than the loose video beside it, so the Release is still refused and nothing is placed.
#[tokio::test]
async fn a_damaged_archive_big_enough_for_the_film_still_refuses() {
    let lib = lib(|_| Vec::new(), false);
    let (title, part) = lib.film("Dune", 2021).await;
    lib.write(&format!("films/{OLD_PATH}"), OLD);
    lib.row("films", OLD_PATH, &part).await;
    let mut damaged = VOLUMES[2].to_vec();
    damaged[40] ^= 0xff;
    let mut download = rar_download(&lib, [VOLUMES[0], VOLUMES[1], &damaged]);
    let loose = ("downloads/Dune/dune.mkv".to_owned(), NEW.to_vec());
    lib.write(&loose.0, &loose.1);
    download.push(loose);
    let paths: Vec<&str> = download.iter().map(|(path, _)| path.as_str()).collect();

    let (job, steps) = lib.upgrade(&title, "Dune.2021", &paths).await;
    assert_ne!(job.state, JobState::Succeeded, "{steps:#?}");
    assert!(
        steps.iter().any(|s| s.step == "processor"
            && s.outcome == StepOutcome::Rejected
            && s.reason.starts_with("dune.part1.rar: ")),
        "{steps:#?}"
    );
    assert_eq!(
        tree(&lib, "films"),
        [(format!("films/{OLD_PATH}"), OLD.to_vec())]
    );
}

/// A crash mid-unpack leaves a partial file in the Job's Unpack folder. Startup removes
/// every Unpack folder and nothing that only looks like one; a run that finds its own
/// folder again starts it afresh, and places the whole video.
#[tokio::test]
async fn an_unpack_cut_short_is_cleared_and_the_next_run_places() {
    let lib = lib(|_| Vec::new(), false);
    let (title, part) = lib.film("Dune", 2021).await;
    lib.write(&format!("films/{OLD_PATH}"), OLD);
    lib.row("films", OLD_PATH, &part).await;
    let download = rar_download(&lib, VOLUMES);
    let paths: Vec<&str> = download.iter().map(|(path, _)| path.as_str()).collect();
    let job = lib.start_upgrade(&title, "Dune.2021").await;
    let own = format!("films/.bowerbird-unpack-{}/Film.2021.mkv", job.id);
    lib.write(&own, &VIDEO[..10]);
    lib.write(
        "films/.bowerbird-unpack-job_0000000000000000x/Film.2021.mkv",
        &VIDEO[..10],
    );
    let a_persons = "films/.bowerbird-unpack-film/kept.mkv";
    lib.write(a_persons, b"a person's");

    lib.engine.remove_unpack_folders(None).await;
    assert_eq!(
        tree(&lib, "films"),
        [
            (a_persons.to_owned(), b"a person's".to_vec()),
            (format!("films/{OLD_PATH}"), OLD.to_vec()),
        ]
    );

    // Cut short again, and this time the run comes back without a restart's sweep.
    lib.write(&own, &VIDEO[..10]);
    let (job, steps) = lib.complete(&job, &paths).await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(
        tree(&lib, "films"),
        [
            (a_persons.to_owned(), b"a person's".to_vec()),
            (format!("films/{UNPACKED_PATH}"), VIDEO.to_vec()),
        ]
    );
    assert_eq!(tree(&lib, "downloads"), download);
}

/// Reads a video's length from its file name, never the temp folder (#1940): each
/// `(marker, minutes)` whose marker the name holds. Other videos say nothing.
struct Lengths(Vec<(&'static str, u64)>);

impl ContainerReader for Lengths {
    fn read<'a>(&'a self, path: &'a Path) -> BoxFuture<'a, Result<Option<Container>, ReadFailure>> {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let minutes = self.0.iter().find(|(marker, _)| name.contains(marker));
        let container = minutes.map(|(_, minutes)| Container {
            duration: Some(std::time::Duration::from_secs(minutes * 60)),
            ..Container::default()
        });
        Box::pin(std::future::ready(Ok(container)))
    }
}

/// Puts a link to another file in the video's place as Verify reads it.
struct Swapping;

impl ContainerReader for Swapping {
    fn read<'a>(&'a self, path: &'a Path) -> BoxFuture<'a, Result<Option<Container>, ReadFailure>> {
        if path.ends_with("downloads/dune.mkv") {
            std::fs::remove_file(path).unwrap();
            symlink("../private", path).unwrap();
        }
        Box::pin(std::future::ready(Ok(None)))
    }
}

/// BEHAVIORS.md 8.49: the Download's file was checked when Process began; the placer checks it
/// again.
#[tokio::test]
async fn a_download_swapped_for_a_link_after_it_was_listed_is_not_placed() {
    let reader = Arc::new(Swapping);
    let lib = lib_reading(|_| Vec::new(), false, |_| Arc::new(FilePlacer), reader);
    let (title, part) = lib.film("Dune", 2021).await;
    lib.write(&format!("films/{OLD_PATH}"), OLD);
    lib.row("films", OLD_PATH, &part).await;
    lib.write("downloads/dune.mkv", NEW);
    lib.write("private", b"private");
    let (job, steps) = lib
        .upgrade(&title, "Dune.2021", &["downloads/dune.mkv"])
        .await;
    assert_eq!(job.state, JobState::Failed, "{steps:#?}");
    assert!(format!("{steps:?}").contains("leads outside"), "{steps:#?}");
    assert!(!lib.path(format!("films/{NEW_PATH}")).exists());
    assert_eq!(read(&lib.path(format!("films/{OLD_PATH}"))), OLD, "kept");
}

/// BEHAVIORS.md 8.9: a scan joins `cd1` and `cd2` of 50 minutes each into one copy, and an
/// upgrade replaces both. The trailer beside them stays, and a scan after finds nothing gone.
#[tokio::test]
async fn a_scanned_film_in_pieces_is_upgraded_whole() {
    let reader = Arc::new(Lengths(vec![("- cd", 50)]));
    let lib = lib_reading(|_| Vec::new(), false, |_| Arc::new(FilePlacer), reader);
    let (title, part) = lib.film("Dune", 2021).await;
    let pieces = ["cd1", "cd2"].map(|piece| format!("Dune (2021)/Dune (2021) - {piece}.mkv"));
    for piece in &pieces {
        lib.write(&format!("films/{piece}"), OLD);
    }
    let trailer = "films/Dune (2021)/Dune (2021)-trailer.mkv";
    lib.write(trailer, trailer.as_bytes());

    let scanned = lib.engine.scan_library().await.unwrap().unwrap();
    let films = &scanned.media_paths[&MediaPathId::new("films")];
    assert_eq!(
        (films.adopted, films.unmatched),
        (2, 0),
        "a file each: {films:?}"
    );
    assert_eq!(
        lib.live().await,
        pieces.clone().map(|p| format!("films:{p}"))
    );

    lib.write("downloads/dune.mkv", NEW);
    let (job, steps) = lib
        .upgrade(&title, "Dune.2021", &["downloads/dune.mkv"])
        .await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    for piece in &pieces {
        assert!(
            !lib.path(format!("films/{piece}")).exists(),
            "{piece} stayed"
        );
    }
    assert_eq!(read(&lib.path(trailer)), trailer.as_bytes());
    assert_eq!(read(&lib.path(format!("films/{NEW_PATH}"))), NEW);
    assert_eq!(lib.state(&part).await, PartState::Available);
    assert!(
        lib.open_warnings(WarningKind::VideosBeside)
            .await
            .is_empty()
    );

    let again = lib.engine.scan_library().await.unwrap().unwrap();
    let films = &again.media_paths[&MediaPathId::new("films")];
    assert_eq!(
        (films.adopted, films.known, films.gone),
        (0, 1, 0),
        "{films:?}"
    );
    assert_eq!(lib.live().await, [format!("films:{NEW_PATH}")]);
    assert!(lib.open_warnings(WarningKind::FileGone).await.is_empty());
}

/// BEHAVIORS.md 8.9: numbered files not clearly one film (two pieces of feature length, or
/// `Part` pieces of unknown length) are not joined. The largest is the film. An upgrade
/// replaces only it; the other stays, named in a Warning. A scan after does not make the
/// other the film's copy, so no later upgrade deletes it.
#[tokio::test]
async fn a_scanned_set_not_clearly_one_film_keeps_its_other_film_at_an_upgrade() {
    for (piece, reader) in [
        ("cd", Lengths(vec![("- cd", 100)])),
        ("Part ", Lengths(Vec::new())),
    ] {
        let reader = Arc::new(reader);
        let lib = lib_reading(|_| Vec::new(), false, |_| Arc::new(FilePlacer), reader);
        let (title, part) = lib.film("Dune", 2021).await;
        let one = format!("Dune (2021)/Dune (2021) - {piece}1.mkv");
        let two_name = format!("Dune (2021) - {piece}2.mkv");
        let two = format!("Dune (2021)/{two_name}");
        let second: &[u8] = b"the second film, a little smaller";
        lib.write(
            &format!("films/{one}"),
            b"the first film, the largest of the two",
        );
        lib.write(&format!("films/{two}"), second);

        let scanned = lib.engine.scan_library().await.unwrap().unwrap();
        let films = &scanned.media_paths[&MediaPathId::new("films")];
        assert_eq!(
            (films.adopted, films.unmatched),
            (1, 1),
            "{piece}: {films:?}"
        );
        assert_eq!(
            films.unmatched_list[0].reason,
            bowerbird_library::Unmatchable::ExtraVideo,
            "{piece}"
        );
        assert_eq!(lib.live().await, [format!("films:{one}")], "{piece}");

        lib.write("downloads/dune.mkv", NEW);
        let (job, steps) = lib
            .upgrade(&title, "Dune.2021", &["downloads/dune.mkv"])
            .await;
        assert_eq!(job.state, JobState::Succeeded, "{piece}: {steps:#?}");
        assert!(!lib.path(format!("films/{one}")).exists(), "{piece}");
        assert_eq!(read(&lib.path(format!("films/{two}"))), second, "{piece}");
        let beside = lib.open_warnings(WarningKind::VideosBeside).await;
        assert_eq!(beside.len(), 1, "{piece}: {beside:#?}");
        assert!(
            beside[0].message.contains(&two_name),
            "{piece}: {}",
            beside[0].message
        );
        assert_eq!(lib.state(&part).await, PartState::Available);

        lib.engine.scan_library().await.unwrap().unwrap();
        assert_eq!(lib.live().await, [format!("films:{NEW_PATH}")], "{piece}");
        assert_eq!(read(&lib.path(format!("films/{two}"))), second, "{piece}");
    }
}

/// Once the film's own file is gone, the scan that finds it gone takes in the video it had
/// listed `extra_video` beside it (library.md).
#[tokio::test]
async fn an_extra_is_taken_in_once_the_films_file_is_gone() {
    let reader = Arc::new(Lengths(vec![("- cd", 100)]));
    let lib = lib_reading(
        |_| Vec::new(),
        false,
        |_| Arc::new(FilePlacer),
        reader.clone(),
    );
    lib.film("Dune", 2021).await;
    let one = "Dune (2021)/Dune (2021) - cd1.mkv";
    let two = "Dune (2021)/Dune (2021) - cd2.mkv";
    lib.write(
        &format!("films/{one}"),
        b"the first film, the largest of the two",
    );
    lib.write(
        &format!("films/{two}"),
        b"the second film, a little smaller",
    );
    lib.engine.scan_library().await.unwrap().unwrap();
    assert_eq!(lib.live().await, [format!("films:{one}")]);

    std::fs::remove_file(lib.path(format!("films/{one}"))).unwrap();
    let scan = bowerbird_library::LibraryScan::new(
        lib.store.clone(),
        lib.bus.clone(),
        lib.library_config.clone(),
        reader,
    );
    // The one file of the Media path is gone: more than `ask_when_missing_more_than` allows unconfirmed.
    let input = bowerbird_library::LibraryScanInput {
        confirm_gone: true,
        ..Default::default()
    };
    scan.scan(input).await.unwrap();
    assert_eq!(lib.live().await, [format!("films:{two}")]);
}

/// #1675, BEHAVIORS.md 8.5: a film's old pieces put back after it took new pieces are
/// listed `extra_video`, and no upgrade deletes them.
#[tokio::test]
async fn old_pieces_put_back_beside_new_pieces_survive_an_upgrade() {
    let reader = Arc::new(Lengths(vec![("cd", 50)]));
    let lib = lib_reading(
        |_| Vec::new(),
        false,
        |_| Arc::new(FilePlacer),
        reader.clone(),
    );
    let (title, _) = lib.film("Glass Orchard", 2021).await;
    lib.write("films/Paper Kite (2016)/Paper Kite (2016).mkv", OLD);
    let old =
        ["cd1", "cd2"].map(|p| format!("Glass Orchard (2021)/Glass Orchard (2021) - {p}.mkv"));
    for piece in &old {
        lib.write(&format!("films/{piece}"), OLD);
    }
    let scan = bowerbird_library::LibraryScan::new(
        lib.store.clone(),
        lib.bus.clone(),
        lib.library_config.clone(),
        reader,
    );
    let confirmed = || bowerbird_library::LibraryScanInput {
        confirm_gone: true,
        ..Default::default()
    };
    scan.scan(confirmed()).await.unwrap();
    let aside = lib.path("aside");
    std::fs::rename(lib.path("films/Glass Orchard (2021)"), &aside).unwrap();
    scan.scan(confirmed()).await.unwrap();
    let new = ["cd1", "cd2"]
        .map(|p| format!("Glass.Orchard.2021.720p.WEB-DL/Glass.Orchard.2021.720p.WEB-DL.{p}.mkv"));
    for piece in &new {
        lib.write(&format!("films/{piece}"), NEW);
    }
    scan.scan(confirmed()).await.unwrap();
    std::fs::rename(&aside, lib.path("films/Glass Orchard (2021)")).unwrap();
    let back = scan.scan(confirmed()).await.unwrap();
    let mut extras: Vec<String> = back.media_paths[&MediaPathId::new("films")]
        .unmatched_list
        .iter()
        .filter(|u| u.reason == bowerbird_library::Unmatchable::ExtraVideo)
        .map(|u| u.path.to_string())
        .collect();
    extras.sort();
    assert_eq!(extras, old);
    let live = lib.live().await;
    assert_eq!(
        live,
        [
            format!("films:{}", new[0]),
            format!("films:{}", new[1]),
            "films:Paper Kite (2016)/Paper Kite (2016).mkv".to_owned(),
        ]
    );

    lib.write("downloads/orchard.mkv", NEW);
    let (job, steps) = lib
        .upgrade(&title, "Glass.Orchard.2021", &["downloads/orchard.mkv"])
        .await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    for piece in &old {
        assert!(
            lib.path(format!("films/{piece}")).exists(),
            "{piece} put back was deleted by the upgrade; live before it: {live:#?}"
        );
    }
    for piece in &new {
        assert!(!lib.path(format!("films/{piece}")).exists(), "{piece}");
    }
}

/// A download named as Paper Harbor that
/// holds a program and no video is refused, and the held film stays.
#[tokio::test]
async fn a_paper_harbor_download_holding_only_a_program_keeps_the_held_film() {
    let lib = lib(|_| Vec::new(), false);
    let (title, part) = lib.film("Nora Quill: Paper Harbor", 2018).await;
    let held = "Nora Quill Paper Harbor (2018)/Nora Quill Paper Harbor (2018) [WEBRip-720p].mkv";
    lib.write(&format!("films/{held}"), OLD);
    lib.row("films", held, &part).await;
    let download = [
        "downloads/Nora.Quill.Paper.Harbor.2018/Nora.Quill.Paper.Harbor.2018.1080p.exe",
        "downloads/Nora.Quill.Paper.Harbor.2018/Nora.Quill.Paper.Harbor.2018.1080p.mkv.lnk",
    ];
    for path in download {
        lib.write(path, NEW);
    }

    let (job, steps) = lib
        .upgrade(&title, "Nora.Quill.Paper.Harbor.2018", &download)
        .await;
    assert_ne!(job.state, JobState::Succeeded, "{steps:#?}");
    assert!(
        steps
            .iter()
            .any(|s| s.step == "matcher" && s.outcome == StepOutcome::Failed),
        "{steps:#?}"
    );
    assert_eq!(
        tree(&lib, "films"),
        [(format!("films/{held}"), OLD.to_vec())]
    );
}
