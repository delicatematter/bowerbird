//! The Guard, tried from outside: upgrades, removals and Downloads against real folders
//! with the real Placer, each set up to tempt a deletion of something not the Part's own.
//! A file that must survive is checked by its bytes.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests set up and remove their own files"
)]

use crate::common;

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use bowerbird_core::fake::{FakeContainerReader, FakeFeed};
use bowerbird_core::id::{JobId, MediaFileId, MediaPathId, PartId, TitleId};
use bowerbird_core::plugin::{
    ClientDownloadId, Container, ContainerReader, DestinationPath, DownloadFigures, DownloadFile,
    DownloadState, PartMetadata, Picture, Placed, PlacementMethod, Placer, ReadFailure, SourcePath,
    StorageProbe, TitleMetadata,
};
use bowerbird_core::{
    ErrorKind, ExternalIds, FileFault, Kind, LibraryPath, Mode, OperationError, PartState,
    WarningKind,
};
use bowerbird_engine::{Engine, Job, JobState, Plugins, StepOutcome, StepResult};
use bowerbird_library::Unpack;
use bowerbird_library::placer::{FilePlacer, PlacementError};
use bowerbird_library::{
    FileAt, LibraryScanOutput, MediaPathScan, OwnFolders, Unmatchable, in_flight,
};
use bowerbird_titles::want::{self, Commit};
use common::{Across, ChangingSource, Rig, World, levels, read, release_from};
use futures::future::BoxFuture;
use serde_json::json;

const OLD: &[u8] = b"the 720p film, on disk before Bowerbird";
const NEW: &[u8] = b"the 1080p film from the download";

struct Lib {
    rig: Rig,
    feed: Arc<FakeFeed>,
}

impl std::ops::Deref for Lib {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

/// `films` at `<dir>/films`, with the real Placer.
fn films() -> Lib {
    lib(|_| Vec::new(), false)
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
        OwnFolders::config(world.dir.path()).with("the cache folder", world.path("cache"));
    world.live_library = world.live_library.clone().with_own_folders(own_folders);
    world.storage.delete_files_of_removed_titles = delete_removed;
    let feed = FakeFeed::finding(Vec::new());
    let placer = placer(world.dir.path());
    let up = json!({ "up": levels(&["1080p", "720p"]) });
    let rig = Rig::with(world, up, |plugins| {
        plugins.trackers = common::trackers(vec![("fake", feed.clone())]);
        plugins.placer = placer;
        plugins.processor = Some(Arc::new(Unpack));
        plugins.container_reader = reader;
    });
    Lib { rig, feed }
}

impl Lib {
    /// A matched film with Profile `up` and its one Part `available`.
    async fn film(&self, name: &str, year: u16) -> (TitleId, PartId) {
        let available = PartState::Available;
        let (want, part_id) = self.matched_film(name, year, "up", available, None).await;
        (want.title.id, part_id)
    }

    /// Dune (2021) holding `path` in `films`, its bytes [`OLD`]; its 1080p Download is written
    /// for [`Self::upgrade_dune`].
    async fn dune_at(&self, path: &str) -> (TitleId, PartId) {
        self.write(&format!("films/{path}"), OLD);
        self.dune_recorded_at(path).await
    }

    /// [`Self::dune_at`] with no Download written.
    async fn dune_held(&self, path: &str) -> (TitleId, PartId) {
        self.write(&format!("films/{path}"), OLD);
        let (title, part) = self.film("Dune", 2021).await;
        self.row("films", path, &part).await;
        (title, part)
    }

    /// [`Self::dune_at`] with its file only recorded: the test puts there what it wants.
    async fn dune_recorded_at(&self, path: &str) -> (TitleId, PartId) {
        let (title, part) = self.film("Dune", 2021).await;
        self.row("films", path, &part).await;
        self.write("downloads/dune.mkv", NEW);
        (title, part)
    }

    /// Dune (2021) whose first Job placed a 720p file at [`OLD_PATH`], open to an upgrade.
    async fn dune_placed(&self) -> (TitleId, PartId, Job) {
        let (want, part) = self
            .matched_film("Dune", 2021, "up", PartState::Missing, None)
            .await;
        let title = want.title.id;
        (self.feed).find(vec![release_from("fake", FIRST_RELEASE)]);
        let first = self.engine.search_title(title.clone()).await.unwrap();
        self.engine.tick().await.unwrap();
        self.write("downloads/dune-720p.mkv", OLD);
        let (first, steps) = self.complete(&first[0], &["downloads/dune-720p.mkv"]).await;
        assert_eq!(first.state, JobState::Succeeded, "placed: {steps:#?}");
        assert_eq!(self.live().await, [format!("films:{OLD_PATH}")], "placed");
        // A held film's Want is done and takes no upgrade; this stands in for a Want that
        // `want::fulfill` reopened.
        self.store
            .call(|c| Ok(c.execute("UPDATE want SET body = json_remove(body, '$.done_at')", [])?))
            .await
            .unwrap();
        self.write("downloads/dune.mkv", NEW);
        (title, part, first)
    }

    /// What `job_list` says became of each of the Title's Jobs, newest first.
    async fn history(&self, title: &TitleId) -> Vec<serde_json::Value> {
        let listed = self.call("job_list", json!({"title_id": title})).await;
        (listed["items"].as_array().unwrap().iter())
            .map(|job| json!([job["id"], job["placed"]]))
            .collect()
    }

    async fn upgrade_dune(&self, title_id: &TitleId) -> (Job, Vec<StepResult>) {
        self.upgrade(title_id, "Dune.2021", &["downloads/dune.mkv"])
            .await
    }

    fn exists(&self, relative: &str) -> bool {
        self.path(format!("films/{relative}")).exists()
    }

    /// The bytes of `relative` in `films`.
    fn film_bytes(&self, relative: &str) -> Vec<u8> {
        read(&self.path(format!("films/{relative}")))
    }

    async fn set_missing(&self, part: &PartId) {
        let part = part.clone();
        self.store
            .call(move |c| want::set_part_state(c, &part, PartState::Missing))
            .await
            .unwrap();
    }

    /// A Library scan's answer for `films`.
    async fn scan(&self) -> MediaPathScan {
        let mut scanned = self.engine.scan_library().await.unwrap().unwrap();
        (scanned.media_paths)
            .remove(&MediaPathId::new("films"))
            .unwrap()
    }

    /// A live 720p media file row of `part` at `path` in `media_path`, with the size of the file
    /// there; the file is the test's.
    async fn row(&self, media_path: &str, path: &str, part: &PartId) -> MediaFileId {
        let bytes = std::fs::metadata(self.path(media_path).join(path)).map_or(4, |m| m.len());
        let (media_path, path, part) = (media_path.to_owned(), path.to_owned(), part.clone());
        self.store
            .call(move |c| {
                common::recorded(
                    c,
                    &part,
                    &media_path,
                    &path,
                    bytes,
                    r#"{"source":"web_dl","resolution":"720p","modifier":null,"three_d":false,"interlaced":false}"#,
                )
            })
            .await
            .unwrap()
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
        (self.feed).find(vec![release_from(
            "fake",
            &format!("{name}.1080p.WEB-DL-GROUP"),
        )]);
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

    /// The source and modifier of Dune's live file.
    async fn source_of_dune(&self) -> [Option<String>; 2] {
        let read = |c: &mut rusqlite::Connection| {
            let sql = "SELECT json_extract(body, '$.quality.source'),
                           json_extract(body, '$.quality.modifier')
                       FROM media_file WHERE path LIKE 'Dune%'
                           AND json_extract(body, '$.replaced_by') IS NULL
                           AND json_extract(body, '$.gone_at') IS NULL";
            Ok(c.query_row(sql, [], |row| Ok([row.get(0)?, row.get(1)?]))?)
        };
        self.store.call(read).await.unwrap()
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

const FIRST_RELEASE: &str = "Dune.2021.720p.WEB-DL-GROUP";
const OLD_PATH: &str = "Dune (2021)/Dune (2021) [WEBDL-720p].mkv";
const NEW_PATH: &str = "Dune (2021)/Dune (2021) [WEBDL-1080p].mkv";

/// An upgrade deletes the Part's own file, and leaves its subtitles, artwork, extras and other
/// Titles, and the Download.
#[tokio::test]
async fn an_upgrade_deletes_the_parts_own_file_and_nothing_beside_it() {
    let lib = films();
    let (title, _) = lib.dune_at(OLD_PATH).await;
    let beside = [
        "films/Dune (2021)/Dune (2021).en.srt",
        "films/Dune (2021)/poster.jpg",
        "films/Dune (2021)/Extras/Behind the Scenes.mkv",
        "films/Arrival (2016)/Arrival (2016).mkv",
    ];
    for path in beside {
        lib.write(path, path.as_bytes());
    }

    let (job, steps) = lib.upgrade_dune(&title).await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(lib.film_bytes(NEW_PATH), NEW);
    assert!(!lib.exists(OLD_PATH), "the old file stayed");
    for path in beside {
        assert_eq!(read(&lib.path(path)), path.as_bytes(), "{path}");
    }
    assert_eq!(read(&lib.path("downloads/dune.mkv")), NEW, "the download");
}

/// Until the disk confirms the new file, a power cut can take its name back, so the old file
/// stays on the disk, and the next scan lists it. A folder that cannot be opened stands in for a
/// disk that does not confirm.
#[tokio::test]
async fn an_upgrade_the_disk_does_not_confirm_keeps_the_old_file() {
    let lib = films();
    let (title, part) = lib.dune_at(OLD_PATH).await;
    let folder = lib.path("films/Dune (2021)");
    set_mode(&folder, 0o300);
    let (job, steps) = lib.upgrade_dune(&title).await;
    set_mode(&folder, 0o755);

    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(lib.film_bytes(OLD_PATH), OLD);
    assert_eq!(lib.film_bytes(NEW_PATH), NEW);
    let said = guard_step(&steps).unwrap_or_default();
    assert!(said.contains(OLD_PATH), "names the file: {steps:#?}");
    assert_eq!(lib.live().await, [format!("films:{NEW_PATH}")]);
    assert_eq!(lib.state(&part).await, PartState::Available);
    assert_eq!(told_replaced(&lib).await, [json!([]), json!([])]);
    assert_eq!(extras(&lib.scan().await), [OLD_PATH]);
}

/// What the Event and then the History of the one Job that placed name as replaced.
async fn told_replaced(lib: &Lib) -> [serde_json::Value; 2] {
    let replaced =
        "SELECT json_extract(payload, '$.replaced') FROM event WHERE name = 'title.placed'";
    let event: String = (lib.store)
        .call(move |c| Ok(c.query_row(replaced, [], |row| row.get(0))?))
        .await
        .unwrap();
    let jobs = lib.call("job_list", json!({})).await;
    [
        serde_json::from_str(&event).unwrap(),
        jobs["items"][0]["replaced"].clone(),
    ]
}

fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, PermissionsExt::from_mode(mode)).unwrap();
}

/// The real Placer, on a disk whose folder of the new file is read-only once that has its name.
struct TurnsReadOnly;

impl Placer for TurnsReadOnly {
    fn write_placing(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        let named = destination.as_path().to_owned();
        let placing = destination.placing_path(job).unwrap();
        let writing = FilePlacer.write_placing(source, destination, job, methods);
        Box::pin(async move {
            let written = writing.await;
            // `Files` finds its own file under the name, and is done.
            std::fs::hard_link(placing, &named).unwrap();
            set_mode(named.parent().unwrap(), 0o500);
            written
        })
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        FilePlacer.probe(dir)
    }
}

/// A folder whose names cannot change stands in for a disk that refuses the delete. The new file
/// is in use, the Job says what stayed, and the next scan lists that file with Keep this, which
/// deletes it.
#[tokio::test]
async fn an_old_file_the_disk_did_not_delete_ends_as_a_duplicate_file() {
    let lib = lib_with(|_| Vec::new(), true, |_| Arc::new(TurnsReadOnly));
    let (title, _) = lib.dune_at(OLD_PATH).await;
    let (job, steps) = lib.upgrade_dune(&title).await;
    set_mode(&lib.path("films/Dune (2021)"), 0o755);

    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(lib.live().await, [format!("films:{NEW_PATH}")]);
    assert_eq!(lib.film_bytes(OLD_PATH), OLD);
    let said = guard_step(&steps).unwrap_or_default();
    for told in [OLD_PATH, FileFault::NoPermission.as_str()] {
        assert!(said.contains(told), "{told}: {steps:#?}");
    }
    assert_eq!(told_replaced(&lib).await, [json!([]), json!([])]);

    for _ in 0..2 {
        assert_eq!(extras(&lib.scan().await), [OLD_PATH]);
        assert_eq!(lib.live().await, [format!("films:{NEW_PATH}")]);
    }
    let at = |path: &str| json!({"media_path_id": "films", "path": path});
    let change = json!({"kind": "file.keep", "keep": at(NEW_PATH), "drop": [at(OLD_PATH)], "deletes_files": true});
    lib.call("task_add", json!({"changes": [change], "search": true}))
        .await;
    lib.engine.run_tasks().await;
    assert!(!lib.exists(OLD_PATH));
    assert_eq!(lib.film_bytes(NEW_PATH), NEW);
    assert!(extras(&lib.scan().await).is_empty());
}

/// Keep this on the older of two files. History and the Title's file then follow the one kept: its
/// Job holds it, with its Release, and the newer Job's file is gone.
#[tokio::test]
async fn an_older_file_kept_over_its_upgrade_is_its_own_releases_again() {
    let lib = lib(|_| Vec::new(), true);
    let folder = lib.path("films/Dune (2021)");
    let (title, _, first) = lib.dune_placed().await;
    // A disk that does not confirm the new file, so the old one stays.
    set_mode(&folder, 0o300);
    let (second, steps) = lib.upgrade_dune(&title).await;
    set_mode(&folder, 0o755);
    assert_eq!(second.state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(extras(&lib.scan().await), [OLD_PATH]);
    let upgraded = [json!([second.id, "held"]), json!([first.id, "replaced"])];
    assert_eq!(lib.history(&title).await, upgraded);

    let at = |path: &str| json!({"media_path_id": "films", "path": path});
    let change = json!({"kind": "file.keep", "keep": at(OLD_PATH), "drop": [at(NEW_PATH)], "deletes_files": true});
    lib.call("task_add", json!({"changes": [change], "search": true}))
        .await;
    lib.engine.run_tasks().await;
    lib.scan().await;
    assert!(!lib.exists(NEW_PATH));
    let kept = [json!([second.id, "gone"]), json!([first.id, "held"])];
    assert_eq!(lib.history(&title).await, kept);
    let read = lib.call("title_read", json!({"title_id": title})).await;
    assert_eq!(
        read["media_files"][0]["release_name"], FIRST_RELEASE,
        "{read}"
    );
}

/// A placed file's source is its Release's. Renamed to a bare name outside Bowerbird, it keeps
/// it through scans, a second read of its headers and a refresh of its Title.
#[tokio::test]
async fn a_placed_file_keeps_its_releases_source() {
    let reader = Arc::new(FullHd);
    let mut lib = lib_reading(|_| Vec::new(), false, |_| Arc::new(FilePlacer), reader);
    lib.another_film_stays("films").await;
    let (want, _) = lib
        .matched_film("Dune", 2021, "up", PartState::Missing, None)
        .await;
    let release = release_from("fake", "Dune.2021.1080p.BluRay.REMUX.AVC-GROUP");
    lib.feed.find(vec![release]);
    let jobs = lib.engine.search_title(want.title.id).await.unwrap();
    lib.engine.tick().await.unwrap();
    lib.write("downloads/dune.mkv", NEW);
    let (job, steps) = lib.complete(&jobs[0], &["downloads/dune.mkv"]).await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    let remux = [Some("blu_ray".to_owned()), Some("remux".to_owned())];
    assert_eq!(lib.source_of_dune().await, remux, "placed");

    let placed = lib.live().await;
    let placed = (placed.iter())
        .find_map(|at| at.strip_prefix("films:Dune (2021)/"))
        .unwrap();
    let folder = lib.path("films/Dune (2021)");
    std::fs::rename(folder.join(placed), folder.join("Dune (2021).mkv")).unwrap();
    lib.scan().await;
    let bare = "films:Dune (2021)/Dune (2021).mkv".to_owned();
    assert!(lib.live().await.contains(&bare), "renamed");
    assert_eq!(lib.source_of_dune().await, remux, "renamed");

    lib.store
        .call(|c| {
            Ok(c.execute_batch(
                "UPDATE media_file SET body = json_remove(body, '$.headers_read');
                 UPDATE title SET body = json_set(body, '$.metadata_at', '2020-01-01T00:00:00Z')
                     WHERE json_extract(body, '$.name') = 'Dune';",
            )?)
        })
        .await
        .unwrap();
    lib.scan().await;
    assert_eq!(lib.source_of_dune().await, remux, "read again");

    let id = "SELECT json_extract(body, '$.ids.tmdb_id') FROM title
              WHERE json_extract(body, '$.name') = 'Dune'";
    let film = TitleMetadata {
        ids: ExternalIds {
            tmdb_id: u64::try_from(lib.count(id).await).ok(),
            ..ExternalIds::default()
        },
        parts: vec![PartMetadata::default()],
        ..TitleMetadata::new(Kind::Film, "Dune", Some(2021))
    };
    let source = Arc::new(ChangingSource::default());
    source.set(film.clone());
    lib.rig.plugins.metadata_source = source.clone();
    lib.rig.restart();
    let now = common::now();
    lib.engine.refresh_titles_since(now).await.unwrap();
    lib.engine.work_background_at(now).await.unwrap();
    assert_eq!(source.lookups(&film), 1, "refreshed");
    lib.scan().await;
    assert_eq!(lib.source_of_dune().await, remux, "refreshed");
}

/// An upgrade deletes the old file, and its row keeps the path. A file put back there is new: a
/// scan lists it beside the held file. Once that is gone a scan adopts it under a new id, and it
/// ends a Shadow choice waiting for the Part. The Job that placed the deleted file is held again
/// by the same file, and reads Replaced beside another.
#[tokio::test]
async fn a_file_put_back_where_an_upgrade_deleted_one_is_new() {
    for (choice_waits, back, first_reads) in [
        (false, OLD, "held"),
        (false, b"another file", "replaced"),
        (true, OLD, "held"),
    ] {
        let case = format!("choice_waits {choice_waits}, {first_reads}");
        let lib = films();
        let (title, part, first) = lib.dune_placed().await;
        let [old] = lib.ids_at_old_path().await.try_into().unwrap();

        let (second, steps) = lib.upgrade_dune(&title).await;
        assert_eq!(second.state, JobState::Succeeded, "upgraded: {steps:#?}");
        assert!(!lib.exists(OLD_PATH), "{case}: upgraded");

        // Shadow, under a Profile that wants more than the 1080p file placed: the Feed's
        // 2160p Release is the Shadow choice.
        let shadow = if choice_waits {
            let feed = FakeFeed::new(true);
            feed.publish([release_from("fake", "Dune.2021.2160p.WEB-DL-GROUP")]);
            let plugins = Plugins {
                trackers: common::trackers(vec![("fake", feed)]),
                profiles: common::profiles(json!({ "up": levels(&["2160p", "1080p"]) })),
                ..lib.world.plugins()
            };
            let library = lib.live_library.clone();
            let engine = lib.engine_as(Mode::Shadow, lib.settings.clone(), plugins, library);
            let now = common::now();
            engine.follow(now).await;
            engine.tick_at(now).await.unwrap();
            engine.tick_at(now + 60).await.unwrap();
            assert_eq!(newest_job(&lib).await, (1, "running".into()), "chosen");
            Some(engine)
        } else {
            None
        };

        lib.write(&format!("films/{OLD_PATH}"), back);
        let engine = shadow.as_ref().unwrap_or(&lib.engine);
        let scanned = engine.scan_library().await.unwrap().unwrap();
        let films = &scanned.media_paths[&MediaPathId::new("films")];
        assert_eq!(extras(films), [OLD_PATH], "{case}: put back");
        assert_eq!(lib.live().await, [format!("films:{NEW_PATH}")], "{case}");

        std::fs::remove_file(lib.path(format!("films/{NEW_PATH}"))).unwrap();
        engine.scan_library().await.unwrap().unwrap();
        assert_eq!(lib.live().await, [format!("films:{OLD_PATH}")], "{case}");
        let [new] = lib.ids_at_old_path().await.try_into().unwrap();
        assert_ne!(new, old, "{case}: a new id, not the replaced row's");
        assert_eq!(lib.state(&part).await, PartState::Available, "{case}");

        if let Some(engine) = &shadow {
            engine.tick_at(common::now() + 120).await.unwrap();
            assert_eq!(newest_job(&lib).await, (1, "canceled".into()), "put back");
            continue;
        }
        assert_eq!(
            lib.history(&title).await,
            [json!([second.id, "gone"]), json!([first.id, first_reads])],
            "{case}"
        );
    }
}

/// A video put beside a film or an episode that holds a file is not its second copy. A
/// scan lists it as an extra video, and the upgrade deletes only the Part's own file.
#[tokio::test]
async fn a_video_dropped_beside_a_held_file_survives_its_upgrade() {
    for (release, own, dropped, upgraded) in [
        (
            "Harbor.Lights.2019",
            "Harbor Lights (2019)/Harbor Lights (2019) [WEBDL-720p].mkv",
            "Harbor Lights (2019)/Harbor Lights Returns.mkv",
            "Harbor Lights (2019)/Harbor Lights (2019) [WEBDL-1080p].mkv",
        ),
        (
            "Quiet.Harbor.S01E01",
            OWN_E01,
            "Quiet Harbor (2019)/Season 01/Quiet Harbor S01E01 Commentary.mkv",
            "Quiet Harbor (2019)/Season 01/Quiet Harbor - S01E01 [WEBDL-1080p].mkv",
        ),
    ] {
        let lib = films();
        let title = if own == OWN_E01 {
            let episodes = [(1, 1)];
            lib.matched_show("Quiet Harbor", 2019, "up", &episodes, None)
                .await
                .title
                .id
        } else {
            lib.film("Harbor Lights", 2019).await.0
        };
        let part = lib.parts(&title).await.remove(0);
        lib.write(&format!("films/{own}"), OLD);
        lib.scan().await;
        assert_eq!(lib.live().await, [format!("films:{own}")], "held");
        let theirs = b"another video a person put in this folder, larger than the held one";
        lib.write(&format!("films/{dropped}"), theirs);

        let films = lib.scan().await;
        assert_eq!(films.adopted, 0, "dropped: {films:#?}");
        assert_eq!(lib.live().await, [format!("films:{own}")], "dropped");
        assert_eq!(extras(&films), [dropped], "dropped");
        assert_eq!(lib.state(&part).await, PartState::Available, "dropped");

        lib.write("downloads/new.mkv", NEW);
        let (job, steps) = lib.upgrade(&title, release, &["downloads/new.mkv"]).await;
        assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
        assert!(!lib.exists(own), "{own} stayed");
        assert_eq!(lib.film_bytes(dropped), theirs, "upgraded");
        assert_eq!(lib.live().await, [format!("films:{upgraded}")]);
    }
}

const OWN_E01: &str = "Quiet Harbor (2019)/Season 01/Quiet Harbor S01E01 720p WEB-DL.mkv";
const DOUBLE_E01_E02: &str = "Quiet Harbor (2019)/Season 01/Quiet Harbor S01E01E02.mkv";

/// A new file is recorded only for what holds nothing: a double episode beside E01's own
/// file for E02 only, and a film's second new copy in another folder is listed. The scan that
/// finds E01's own file gone records the double for E01 too. E01's own file put back is
/// then listed, so E01 holds one file.
#[tokio::test]
async fn a_double_episode_is_recorded_only_for_an_episode_that_holds_no_file() {
    let lib = films();
    let show = lib
        .matched_show("Quiet Harbor", 2019, "up", &[(1, 1), (1, 2)], None)
        .await;
    let episodes = lib.parts(&show.title.id).await;
    let (_, film) = lib.film("Harbor Lights", 2019).await;
    lib.write(&format!("films/{OWN_E01}"), OLD);
    lib.scan().await;
    let double = b"both episodes, larger than the first";
    lib.write(&format!("films/{DOUBLE_E01_E02}"), double);
    let copy = "Harbor Lights (2019)/Harbor Lights (2019).mkv";
    let second = "Harbor Lights 2019 Extended/Harbor Lights 2019 Extended.mkv";
    lib.write(&format!("films/{copy}"), OLD);
    lib.write(&format!("films/{second}"), OLD);

    let films = lib.scan().await;
    assert_eq!(films.adopted, 2, "double beside own: {films:#?}");
    assert_eq!(
        lib.live().await,
        [copy, OWN_E01, DOUBLE_E01_E02].map(|path| format!("films:{path}")),
        "double beside own"
    );
    assert_eq!(extras(&films), [second], "double beside own");
    assert_eq!(
        lib.state(&film).await,
        PartState::Available,
        "double beside own"
    );
    let each_its_own = [held(1, OWN_E01), held(2, DOUBLE_E01_E02)];
    assert_eq!(lib.holding().await, each_its_own, "double beside own");
    lib.scan().await;
    assert_eq!(lib.holding().await, each_its_own, "scanned again");

    std::fs::remove_file(lib.path(format!("films/{OWN_E01}"))).unwrap();
    let films = lib.scan().await;
    assert_eq!((films.adopted, films.gone), (1, 1), "own gone: {films:#?}");
    let both = [held(1, DOUBLE_E01_E02), held(2, DOUBLE_E01_E02)];
    assert_eq!(lib.holding().await, both, "own gone");
    let state = lib.state(&episodes[0]).await;
    assert_eq!(state, PartState::Available, "own gone");
    let gone = lib.open_warnings(WarningKind::FileGone).await;
    assert!(gone.is_empty(), "own gone: {gone:?}");

    lib.write(&format!("films/{OWN_E01}"), OLD);
    let films = lib.scan().await;
    assert_eq!(lib.holding().await, both, "own put back");
    assert_eq!(extras(&films), [second, OWN_E01], "own put back");
}

impl Lib {
    /// Each episode's live files: its number and path.
    async fn holding(&self) -> Vec<(u32, String)> {
        self.store
            .call(|c| {
                let mut statement = c.prepare(
                    "SELECT json_extract(part.body, '$.number') AS number, media_file.path
                     FROM media_file JOIN part ON part.id = media_file.part_id
                     WHERE json_extract(media_file.body, '$.replaced_by') IS NULL
                         AND json_extract(media_file.body, '$.gone_at') IS NULL
                         AND number IS NOT NULL
                     ORDER BY 1, 2",
                )?;
                let rows = statement.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap()
    }

    async fn parts(&self, title: &TitleId) -> Vec<PartId> {
        let title = title.clone();
        self.store
            .call(move |c| Ok(want::parts(c, &title)?.into_iter().map(|p| p.id).collect()))
            .await
            .unwrap()
    }

    /// Every media file row at [`OLD_PATH`], replaced ones too.
    async fn ids_at_old_path(&self) -> Vec<MediaFileId> {
        self.store
            .call(|c| {
                let mut statement = c.prepare("SELECT id FROM media_file WHERE path = ?1")?;
                let rows = statement.query_map([OLD_PATH], |r| r.get(0))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap()
    }
}

/// The paths `films` lists, each an `extra_video`.
fn extras(films: &MediaPathScan) -> Vec<&str> {
    for unmatched in &films.unmatched_list {
        assert_eq!(unmatched.reason, Unmatchable::ExtraVideo, "{films:#?}");
    }
    let listed = films.unmatched_list.iter();
    listed.map(|unmatched| unmatched.path.as_str()).collect()
}

fn held(number: u32, path: &str) -> (u32, String) {
    (number, path.to_string())
}

/// How many Shadow choices were recorded, and the newest Job's state.
async fn newest_job(lib: &Lib) -> (i64, String) {
    lib.store
        .call(|c| {
            let choices = c.query_row(
                "SELECT count(*) FROM event WHERE name = 'title.shadow_matched'",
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
    let (title, _) = lib.dune_at(OLD_PATH).await;

    let (job, steps) = lib.upgrade_dune(&title).await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(read(&lib.path(format!("pool/films/{NEW_PATH}"))), NEW);
    assert!(!lib.path(format!("pool/films/{OLD_PATH}")).exists());
}

/// `TitleRemoval` is not exported, so no fn here can name it. An apply carries the value a plan
/// answers now.
macro_rules! remove {
    ($lib:expr, $title:expr, $commit:ident) => {
        ($lib.engine)
            .remove_title(
                $title.clone(),
                Commit::$commit,
                "local".into(),
                Some($lib.world.storage.delete_files_of_removed_titles),
            )
            .await
    };
}

/// A folder of the Title's that is a symlink to elsewhere, and a row whose path climbs out with
/// `..`: nothing is written or deleted outside the Media path, by an upgrade or by removing the
/// Title, which names what it kept.
#[tokio::test]
async fn nothing_outside_the_media_path_is_written_or_deleted() {
    let lib = lib(|_| Vec::new(), true);
    lib.another_film_stays("films").await;
    let (title, part) = lib.dune_recorded_at(OLD_PATH).await;
    let outside = "elsewhere/Dune (2021) [WEBDL-720p].mkv";
    lib.write(outside, OLD);
    symlink(lib.path("elsewhere"), lib.path("films/Dune (2021)")).unwrap();

    let (job, steps) = lib.upgrade_dune(&title).await;
    assert_eq!(job.state, JobState::Failed, "upgrade: {steps:#?}");
    assert!(
        guard_step(&steps).is_some_and(|r| r.contains("leads out of media path films")),
        "upgrade: {steps:#?}"
    );
    assert_eq!(lib.state(&part).await, PartState::Available, "upgrade");
    let untouched = [(outside.to_owned(), OLD.to_vec())];
    assert_eq!(tree(&lib, "elsewhere"), untouched, "upgrade");

    let removed = remove!(lib, title, Apply).unwrap();
    assert!(removed.title.removed, "removal");
    assert!(
        removed.kept.len() == 1 && removed.kept[0].contains("leads out of media path films"),
        "removal: {:?}",
        removed.kept
    );
    assert_eq!(tree(&lib, "elsewhere"), untouched, "removal");

    let lib = films();
    let climbing = "Dune (2021)/../../outside.mkv";
    let (title, part) = lib.dune_recorded_at(climbing).await;
    lib.write("outside.mkv", OLD);
    std::fs::create_dir(lib.path("films/Dune (2021)")).unwrap();
    let (_, steps) = lib.upgrade_dune(&title).await;
    assert!(
        guard_step(&steps).is_some_and(|r| r.contains("not a plain path")),
        "climbing: {steps:#?}"
    );
    assert_eq!(read(&lib.path("outside.mkv")), OLD, "climbing");
    assert_eq!(lib.state(&part).await, PartState::Available, "climbing");
}

/// A person linked a film in from another disk. Only a file itself is ever deleted: an upgrade
/// leaves the link and says so, and removing the Title deletes the new file only.
#[tokio::test]
async fn a_file_symlinked_into_the_media_path_is_never_deleted() {
    let lib = lib(|_| Vec::new(), true);
    let (title, part) = lib.dune_recorded_at(OLD_PATH).await;
    let other_disk = lib.write("other disk/Dune.mkv", OLD);
    std::fs::create_dir_all(lib.path("films/Dune (2021)")).unwrap();
    symlink(&other_disk, lib.path(format!("films/{OLD_PATH}"))).unwrap();

    let (job, steps) = lib.upgrade_dune(&title).await;
    assert_eq!(job.state, JobState::Succeeded, "upgrade: {steps:#?}");
    assert!(
        guard_step(&steps).is_some_and(|r| r.contains(OLD_PATH)),
        "upgrade: {steps:#?}"
    );
    assert_eq!(lib.state(&part).await, PartState::Available, "upgrade");
    assert_eq!(lib.film_bytes(OLD_PATH), OLD, "upgrade: the link");
    assert_eq!(read(&other_disk), OLD, "upgrade");
    assert_eq!(lib.live().await, [format!("films:{NEW_PATH}")], "upgrade");

    let removed = remove!(lib, title, Apply).unwrap();
    assert!(removed.title.removed, "removal");
    assert_eq!(lib.film_bytes(OLD_PATH), OLD, "removal: the link");
    assert_eq!(read(&other_disk), OLD, "removal");
    assert!(!lib.exists(NEW_PATH), "removal: the new file stayed");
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
        let (_, steps) = lib.upgrade_dune(&dune).await;
        let declined = steps.iter().any(|s| s.reason.starts_with("file_shared"));
        assert!(
            declined != nested
                && (declined
                    || guard_step(&steps).is_some_and(|r| r.contains("is inside media path all"))),
            "nested {nested}: {steps:#?}"
        );
        assert_eq!(
            read(&lib.path(format!("{films}/{OLD_PATH}"))),
            OLD,
            "nested {nested}"
        );

        let removed = remove!(lib, other_title, Apply).unwrap();
        // Nested Media paths delete nothing either.
        let why = if nested {
            "is inside media path all"
        } else {
            "the library still needs the file"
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
    let lib = films();
    lib.another_film_stays("films").await;
    let (title, _) = lib.dune_at(OLD_PATH).await;
    std::fs::rename(
        lib.path("films/Dune (2021)"),
        lib.path("films/Dune (my cut)"),
    )
    .unwrap();

    let (job, steps) = lib.upgrade_dune(&title).await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(
        lib.film_bytes("Dune (my cut)/Dune (2021) [WEBDL-720p].mkv"),
        OLD
    );
    assert_eq!(lib.film_bytes(NEW_PATH), NEW);
}

/// On a case-insensitive filesystem (the macOS default) the old file under a lowercase
/// name is the new file's name too; retiring the old row must not delete the new file.
#[tokio::test]
async fn a_name_differing_only_by_case_keeps_the_new_file() {
    let lib = films();
    // Only the file name: the next file goes into the Title's existing folder, so a
    // lowercase folder would put the new file there on a case-sensitive filesystem.
    let (folder, name) = NEW_PATH.split_once('/').unwrap();
    let lower = format!("{folder}/{}", name.to_lowercase());
    let (title, _) = lib.dune_at(&lower).await;
    let insensitive = lib.exists(NEW_PATH);

    let (job, steps) = lib.upgrade_dune(&title).await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(lib.film_bytes(NEW_PATH), NEW, "insensitive {insensitive}");
    assert_eq!(
        lib.exists(&lower),
        insensitive,
        "the old name is the new file only where case does not count"
    );
}

/// Two names of one file that differ by more than ASCII case, as `É` and `é` do on a Mac: a
/// hard link stands in for them. The file under the new name is known as the film's own and is
/// replaced.
#[tokio::test]
async fn an_old_name_that_is_the_new_file_is_known_as_the_same_file() {
    let old = "Dune (2021)/Düne.mkv";
    let lib = films();
    let (title, _) = lib.dune_at(old).await;
    std::fs::hard_link(
        lib.path(format!("films/{old}")),
        lib.path(format!("films/{NEW_PATH}")),
    )
    .unwrap();

    let (job, steps) = lib.upgrade_dune(&title).await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(lib.live().await, [format!("films:{NEW_PATH}")]);
    assert_eq!(lib.film_bytes(NEW_PATH), NEW);
    assert!(!lib.exists(old));
}

/// A file at the destination that the Job did not name is never replaced, not even one of the
/// new file's size.
#[tokio::test]
async fn a_strangers_file_at_the_destination_is_kept() {
    for left in [NEW, b"a different film of another size".as_slice()] {
        let lib = films();
        let (title, _) = lib.dune_at(OLD_PATH).await;
        lib.write(&format!("films/{NEW_PATH}"), left);

        let (job, steps) = lib.upgrade_dune(&title).await;
        assert_eq!(job.state, JobState::Failed, "{steps:#?}");
        let said = guard_step(&steps).unwrap_or_default();
        assert!(said.contains(FileFault::Taken.as_str()), "{steps:#?}");
        assert_eq!(lib.film_bytes(OLD_PATH), OLD);
        assert_eq!(lib.film_bytes(NEW_PATH), left);
    }
}

/// Removing a Title: a plan answers the `change` its apply logs and touches nothing.
/// `delete_files_of_removed_titles` deletes the Title's media files only: its subtitles,
/// artwork, an unrecorded video and the folder that holds them stay for a person to clear. With it
/// off nothing is deleted (BEHAVIORS.md 1.7, 8.5). Removed again, nothing changes or is logged.
#[tokio::test]
async fn removing_a_title_deletes_only_its_videos_and_only_when_set_to() {
    for delete in [false, true] {
        let lib = lib(|_| Vec::new(), delete);
        let (title, _) = lib.dune_at(OLD_PATH).await;
        let beside = [
            "films/Dune (2021)/Dune (2021) [WEBDL-720p].en.srt",
            "films/Dune (2021)/folder.jpg",
            "films/Dune (2021)/Dune (2021).nfo",
            "films/Dune (2021)/Dune Part Two (2024).mkv",
        ];
        for path in beside {
            lib.write(path, path.as_bytes());
        }

        let plan = remove!(lib, title, Plan).unwrap();
        assert_eq!((plan.files, plan.deletes_files), (1, delete), "plan");
        assert!(!plan.title.removed, "{delete}: a plan removed it");
        assert!(lib.exists(OLD_PATH), "{delete}: a plan deleted");

        let applied = remove!(lib, title, Apply).unwrap();
        let logged = if delete {
            "removed · 1 file deleted"
        } else {
            "removed"
        };
        assert_eq!(applied.change.as_deref(), Some(logged), "apply");
        assert_eq!(plan.change, applied.change, "{delete}: apply");
        assert_eq!(applied.deletes_files, delete, "apply");
        assert!(applied.title.removed, "{delete}: apply");
        if delete {
            assert!(!lib.exists(OLD_PATH), "apply: not deleted");
        } else {
            assert_eq!(lib.film_bytes(OLD_PATH), OLD, "apply: deleted");
        }
        for path in beside {
            assert_eq!(read(&lib.path(path)), path.as_bytes(), "apply: {path}");
        }

        let events = "SELECT count(*) FROM event";
        let before = lib.count(events).await;
        let again = remove!(lib, title, Apply).unwrap();
        assert!(
            again.change.is_none() && again.title.removed,
            "{delete}: again: {:?}",
            again.change
        );
        assert_eq!(lib.count(events).await, before, "{delete}: again: no event");
        let plan = remove!(lib, title, Plan).unwrap();
        assert_eq!(plan.change, None, "{delete}: planned again");
    }
}

/// A plan said the files stay; `delete_files_of_removed_titles` was then saved on. The apply
/// carrying that plan, or no plan, deletes nothing and removes nothing; planned again, it deletes.
#[tokio::test]
async fn an_apply_refuses_when_deleting_changed_since_its_plan() {
    const FILM: &str = "Copper Harbor (2019)/Copper Harbor (2019).mkv";
    let lib = films();
    let (engine, saving) = lib.world.saving_engine(Plugins {
        placer: Arc::new(FilePlacer),
        ..lib.world.plugins()
    });
    saving.save("storage.delete_files_of_removed_titles", json!(false));
    let (title, part) = lib.film("Copper Harbor", 2019).await;
    lib.write(&format!("films/{FILM}"), OLD);
    lib.row("films", FILM, &part).await;
    let remove = |commit, shown| engine.remove_title(title.clone(), commit, "local".into(), shown);
    let plan = remove(Commit::Plan, None).await.unwrap();
    assert_eq!((plan.files, plan.deletes_files), (1, false));

    saving.save("storage.delete_files_of_removed_titles", json!(true));
    for (shown, kind) in [
        (Some(plan.deletes_files), ErrorKind::Conflict),
        (None, ErrorKind::InvalidInput),
    ] {
        let refused = remove(Commit::Apply, shown).await.err().unwrap();
        assert_eq!(refused.kind, kind, "{shown:?}: {refused:?}");
    }
    assert_eq!(read(&lib.path(format!("films/{FILM}"))), OLD);
    let id = title.clone();
    let kept = lib.store.call(move |c| want::title(c, &id)).await.unwrap();
    assert!(!kept.removed, "the title was removed");

    let plan = remove(Commit::Plan, None).await.unwrap();
    assert!(plan.deletes_files);
    remove(Commit::Apply, Some(plan.deletes_files))
        .await
        .unwrap();
    assert!(!lib.path(format!("films/{FILM}")).exists());
    assert!(
        !lib.path("films/Copper Harbor (2019)").exists(),
        "its empty folder"
    );
}

/// The download client saving into a Media path: nothing is placed from it. A canceled Job's
/// Download is removed with its files only when Bowerbird sees them outside the Library: not
/// those in a Media path, nor those the client names and Bowerbird cannot see, as with its save
/// path unmapped, nor those another torrent uses, or may use.
#[tokio::test]
async fn a_download_inside_the_library_out_of_sight_or_shared_keeps_its_files() {
    let lib = films();
    let (title, _) = lib.dune_at(OLD_PATH).await;
    let incoming = "films/incoming/Dune.2021.1080p/dune.mkv";
    lib.write(incoming, NEW);
    let (job, steps) = lib.upgrade(&title, "Dune.2021", &[incoming]).await;
    assert_eq!(job.state, JobState::Failed, "placing: {steps:#?}");
    let said = "give downloads their own folder";
    assert!(
        steps.iter().any(|s| s.reason.contains(said)),
        "placing: {steps:#?}"
    );
    assert_eq!(lib.film_bytes(OLD_PATH), OLD, "placing");
    assert!(!lib.exists(NEW_PATH), "placing");
    assert!(lib.client.kept_files().is_empty(), "placing");

    let no_answer = OperationError::new(ErrorKind::Internal, "no answer");
    for (name, path, written, shared, keeps) in [
        (
            "Arrival",
            "films/incoming/Arrival/arrival.mkv",
            true,
            Ok(false),
            true,
        ),
        (
            "Sicario",
            "client-only/Sicario/sicario.mkv",
            false,
            Ok(false),
            true,
        ),
        (
            "Prisoners",
            "downloads/Prisoners/prisoners.mkv",
            true,
            Ok(false),
            false,
        ),
        // Another torrent in the client uses the file, or the client does not say.
        ("Enemy", "downloads/Enemy/enemy.mkv", true, Ok(true), true),
        (
            "Incendies",
            "downloads/Incendies/incendies.mkv",
            true,
            Err(no_answer),
            true,
        ),
    ] {
        lib.client.set_shares_files(shared);
        if written {
            lib.write(path, b"half");
        }
        let (title, part) = lib.film(name, 2016).await;
        lib.set_missing(&part).await;
        let job = lib.start_upgrade(&title, &format!("{name}.2016")).await;
        let id = ClientDownloadId::new(format!("fake-{}", lib.client.added().len()));
        lib.client
            .set_status(&id, DownloadState::Downloading, 0.5, Default::default());
        let path = lib.path(path);
        let partial = DownloadFile {
            path: path.clone(),
            bytes: 4,
        };
        lib.client.set_files(&id, vec![partial]);
        let (removed, mut kept) = (lib.client.removed().len(), lib.client.kept_files());
        remove!(lib, title, Apply).unwrap();
        lib.engine.tick().await.unwrap();

        let (job, steps) = lib.world.job(&lib.engine, &job).await;
        assert_eq!(job.state, JobState::Canceled, "{name}: {steps:#?}");
        assert_eq!(
            lib.client.removed()[removed..],
            *std::slice::from_ref(&id),
            "{name}"
        );
        if keeps {
            kept.push(id);
        }
        assert_eq!(lib.client.kept_files(), kept, "{name}: {steps:#?}");
        if written {
            assert_eq!(read(&path), b"half", "{name}");
        } else {
            assert!(
                (steps.iter())
                    .any(|s| s.reason.contains("its files kept")
                        && s.reason.contains("not found here")),
                "{name}: {steps:#?}"
            );
        }
    }
}

/// A canceled Job's Download with no file yet has none to keep, so its step reads as when its
/// files went with it. The client is still told to delete nothing: what it names was not seen.
/// Out of sight, a Download with data, or one the client checks, has files that stay. So has one
/// with a file in a Media path, though the client has not a byte.
#[tokio::test]
async fn a_download_with_nothing_written_reads_as_one_whose_files_went() {
    let lib = films();
    let mut went = None;
    // Of two files, how many are on disk; whether the client keeps files, and the step says so.
    for (name, folder, written, progress, checking, keeps, says_so) in [
        ("Arrival", "downloads", 2, 0.5, false, false, false),
        ("Sicario", "downloads", 1, 0.5, false, false, false),
        ("Prisoners", "downloads", 0, 0.0, false, true, false),
        ("Enemy", "downloads", 0, 0.5, false, true, true),
        ("Incendies", "downloads", 0, 0.0, true, true, true),
        ("Polytechnique", "films/incoming", 1, 0.0, false, true, true),
    ] {
        let (title, part) = lib.film(name, 2016).await;
        lib.set_missing(&part).await;
        let job = lib.start_upgrade(&title, &format!("{name}.2016")).await;
        let id = ClientDownloadId::new(format!("fake-{}", lib.client.added().len()));
        let files = ["film.mkv", "Player.exe"].map(|file| format!("{folder}/{name}/{file}"));
        for path in &files[..written] {
            lib.write(path, b"half");
        }
        let figures = DownloadFigures {
            bytes_done: Some(if progress > 0.0 { 4 } else { 0 }),
            ..Default::default()
        };
        lib.client
            .set_status(&id, DownloadState::Downloading, progress, figures);
        if checking {
            lib.client.check(&id, progress);
        }
        let listed = files.map(|path| DownloadFile {
            path: lib.path(path),
            bytes: 4,
        });
        lib.client.set_files(&id, listed.to_vec());
        remove!(lib, title, Apply).unwrap();
        lib.engine.tick().await.unwrap();

        let (job, steps) = lib.world.job(&lib.engine, &job).await;
        assert_eq!(job.state, JobState::Canceled, "{name}: {steps:#?}");
        assert_eq!(lib.client.removed().last(), Some(&id), "{name}");
        assert_eq!(lib.client.kept_files().contains(&id), keeps, "{name}");
        let step = (steps.iter().rev()).find(|step| step.step == "download client");
        let step = step.unwrap_or_else(|| panic!("{name}: {steps:#?}"));
        assert_eq!(step.outcome, StepOutcome::Ok, "{name}");
        let went = went.get_or_insert_with(|| step.reason.clone());
        assert_eq!(*went != step.reason, says_so, "{name}: {}", step.reason);
    }
}

/// `job`'s placing file for `relative` in `films`.
fn placing(lib: &Lib, job: &Job, relative: &str) -> PathBuf {
    DestinationPath::new(lib.path(format!("films/{relative}")))
        .placing_path(&job.id)
        .unwrap()
}

/// A scan removes a placing file nothing in flight is to rename, with the folder it alone was in,
/// and lists no folder for it. One whose Job named the destination before a crash stays, and the Job
/// places over it; so do look-alikes.
#[tokio::test]
async fn a_scan_removes_what_a_crash_left_while_placing_and_nothing_else() {
    let lib = films();
    let (title, _) = lib.dune_at(OLD_PATH).await;
    let job = lib.start_upgrade(&title, "Dune.2021").await;

    let partial = placing(&lib, &job, NEW_PATH);
    let at = FileAt {
        media_path_id: MediaPathId::new("films"),
        path: LibraryPath::new(NEW_PATH),
    };
    let owner = job.id.clone();
    (lib.store
        .call(move |c| in_flight::record(c, owner.as_str(), &at)))
    .await
    .unwrap();
    let left = [
        "Dune (2021)/Left.mkv",
        "Arrival (2016)/Arrival.mkv",
        "Loose.mkv",
    ]
    .map(|name| placing(&lib, &job, name));
    std::fs::create_dir(lib.path("films/Arrival (2016)")).unwrap();
    for file in left.iter().chain([&partial]) {
        std::fs::write(file, &NEW[..4]).unwrap();
    }
    let strangers = [
        "films/Dune (2021)/.Dune (2021).mkv.bowerbird-123-4-5".to_owned(),
        format!("films/Dune (2021)/Dune (2021).mkv.bowerbird-{}", job.id),
        format!("films/.bowerbird-probe-{}", job.id),
    ];
    for stranger in &strangers {
        lib.write(stranger, b"a person's");
    }

    let scanned = lib.engine.scan_library().await.unwrap().unwrap();
    for file in &left {
        assert!(!file.exists(), "{}", file.display());
    }
    assert!(!lib.path("films/Arrival (2016)").exists());
    let unmatched = scanned.media_paths[&MediaPathId::new("films")].unmatched;
    assert_eq!(unmatched, 0, "no emptied folder is listed");
    assert_eq!(read(&partial), NEW[..4]);
    for stranger in &strangers {
        assert_eq!(read(&lib.path(stranger)), b"a person's", "{stranger}");
    }

    let (job, steps) = lib.complete(&job, &["downloads/dune.mkv"]).await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(read(&lib.path(format!("films/{NEW_PATH}"))), NEW);
    assert!(!partial.exists(), "its own placing file stays");
}

/// The disk goes in the middle of a Download's copy. A scan leaves the partial copy to the Job that waits, and the Job places over it.
#[tokio::test]
async fn a_downloads_partial_copy_is_left_to_its_job_which_places_over_it() {
    let pulled = Across {
        pulled: true,
        ..Across::default()
    };
    let lib = lib_with(|_| Vec::new(), false, |_| Arc::new(pulled));
    let (title, _) = lib.dune_at(OLD_PATH).await;
    let (job, steps) = lib.upgrade_dune(&title).await;
    assert_eq!(job.state, JobState::Running, "{steps:#?}");
    std::fs::rename(lib.path("away"), lib.path("films")).unwrap();

    lib.call("library_scan", json!({})).await;
    lib.engine.run_tasks().await;
    assert_eq!(
        tree(&lib, "films").len(),
        2,
        "the film and the partial copy"
    );
    let (job, steps) = lib.complete(&job, &["downloads/dune.mkv"]).await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(tree(&lib, "films").len(), 1);
    assert_eq!(lib.film_bytes(NEW_PATH), NEW);
}

/// A Media path a symlink, changed after Config accepted it, now leads into the cache
/// folder: nothing is placed there. With deleting allowed, removing the Title deletes nothing
/// there either, says why, and removes the Title.
#[tokio::test]
async fn nothing_changes_in_a_media_path_that_now_overlaps_an_own_folder() {
    let lib = lib(
        |dir| {
            std::fs::create_dir_all(dir.join("cache")).unwrap();
            symlink(dir.join("cache"), dir.join("films")).unwrap();
            vec![("films", dir.join("films"))]
        },
        true,
    );
    let (title, part) = lib.dune_recorded_at(OLD_PATH).await;
    let old = lib.write(&format!("cache/{OLD_PATH}"), OLD);

    let (job, steps) = lib.upgrade_dune(&title).await;
    assert_eq!(job.state, JobState::Failed, "upgrade: {steps:#?}");
    assert!(
        guard_step(&steps).is_some_and(|r| r.contains("the cache folder")),
        "upgrade: {steps:#?}"
    );
    assert_eq!(lib.state(&part).await, PartState::Available, "upgrade");
    assert!(!lib.exists(NEW_PATH), "upgrade");
    assert_eq!(read(&old), OLD, "upgrade");

    let removed = remove!(lib, title, Apply).unwrap();
    assert!(removed.title.removed, "removal");
    assert!(
        removed.kept.len() == 1 && removed.kept[0].contains("the cache folder"),
        "removal: {:?}",
        removed.kept
    );
    assert_eq!(read(&old), OLD, "removal");
}

/// A case's name, what makes `films` absent, and the end of the reason.
type AbsentCase = (&'static str, fn(&Lib), &'static str);

/// The ways a Media path with a file recorded may be a drive not mounted, as the scan reads
/// them: its folder gone, empty, holding a stray entry, or a bare mount point holding only hidden
/// names and a symlink into what is not mounted.
fn absent_media_paths() -> [AbsentCase; 4] {
    fn missing(lib: &Lib) {
        std::fs::remove_dir_all(lib.path("films")).unwrap();
    }
    fn empty(lib: &Lib) {
        missing(lib);
        std::fs::create_dir_all(lib.path("films")).unwrap();
    }
    fn stray(lib: &Lib) {
        empty(lib);
        lib.write("films/stray.txt", b"written while the disk was away");
    }
    fn bare(lib: &Lib) {
        empty(lib);
        lib.write("films/.zfs", b"hidden entries do not count");
        symlink(lib.path("unmounted/Dune"), lib.path("films/Dune (2021)")).unwrap();
    }
    let recorded = "holds none of the 1 media file recorded there";
    [
        ("missing", missing, "does not exist"),
        ("empty", empty, recorded),
        ("a stray entry", stray, recorded),
        ("bare", bare, recorded),
    ]
}

/// Removing with deleting from an absent Media path is refused whole, plan too, with the scan's
/// reason, and no row changes. Removing that deletes nothing goes ahead whatever the Media path
/// looks like.
#[tokio::test]
async fn an_absent_media_path_takes_no_removal_that_deletes() {
    for (case, make_absent, why) in absent_media_paths() {
        let mut lib = lib(|_| Vec::new(), true);
        let (title, _) = lib.dune_recorded_at(OLD_PATH).await;
        make_absent(&lib);
        let why = format!("Media path films: {} {why}", lib.path("films").display());

        for refused in [remove!(lib, title, Plan), remove!(lib, title, Apply)] {
            let Err(refused) = refused else {
                panic!("{case}: removed from an absent media path");
            };
            assert_eq!(refused.kind, bowerbird_core::ErrorKind::Conflict, "{case}");
            assert_eq!(refused.message, format!("{why}; nothing removed"), "{case}");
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
        assert_eq!((removed, live), (false, 1), "{case}: removal refused");

        lib.rig.world.storage.delete_files_of_removed_titles = false;
        lib.rig.restart();
        let removal = remove!(lib, title, Apply).unwrap();
        assert_eq!(removal.change.as_deref(), Some("removed"), "{case}: kept");
    }
}

/// An empty Media path with nothing recorded is present.
#[tokio::test]
async fn the_first_film_is_placed_in_an_empty_media_path() {
    let lib = films();
    let (title, part) = lib.film("Dune", 2021).await;
    lib.set_missing(&part).await;
    lib.write("films/.zfs", b"hidden entries do not count");
    lib.write("downloads/dune.mkv", NEW);

    let (job, steps) = lib.upgrade_dune(&title).await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(lib.film_bytes(NEW_PATH), NEW);
}

/// One lost mount stops no other: a Title in `films` is removed while `shows` is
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
    let (title, _) = lib.dune_at(OLD_PATH).await;

    let removal = remove!(lib, title, Apply).unwrap();
    assert_eq!(removal.change.as_deref(), Some("removed · 1 file deleted"));
    assert!(!lib.exists(OLD_PATH));
}

/// The real Placer, with a person's file put at the destination after the Guard checked
/// it, just before the written file gets its name. With `rename_fails`, that rename fails
/// instead. Notes the Parts' states whenever it writes.
struct Intruding {
    db: PathBuf,
    stranger: bool,
    rename_fails: bool,
    states_when_placing: Mutex<Vec<String>>,
}

const STRANGER: &[u8] = b"a person's file, put there a moment ago";

impl Intruding {
    fn new(dir: &Path, stranger: bool, rename_fails: bool) -> Arc<Self> {
        Arc::new(Self {
            db: dir.join("bowerbird.db"),
            stranger,
            rename_fails,
            states_when_placing: Mutex::new(Vec::new()),
        })
    }
}

impl Placer for Intruding {
    fn write_placing(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        let connection = rusqlite::Connection::open(&self.db).unwrap();
        let mut statement = connection
            .prepare("SELECT json_extract(body, '$.state') FROM part")
            .unwrap();
        let states = statement.query_map([], |r| r.get::<_, String>(0)).unwrap();
        self.states_when_placing
            .lock()
            .unwrap()
            .extend(states.map(Result::unwrap));
        let at = destination.as_path().to_path_buf();
        let placing = destination.placing_path(job).unwrap();
        let writing = FilePlacer.write_placing(source, destination, job, methods);
        Box::pin(async move {
            let written = writing.await;
            if self.stranger {
                // A new file in place of the old one, as a person's editor saves.
                let saved = at.with_extension("saving");
                std::fs::write(&saved, STRANGER).unwrap();
                std::fs::rename(&saved, &at).unwrap();
            }
            if self.rename_fails {
                // There is nothing at the name it renames from.
                std::fs::remove_file(placing).unwrap();
            }
            written
        })
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        FilePlacer.probe(dir)
    }
}

/// An upgrade whose new file takes the old one's name: the old file is replaced by one
/// rename, so the Part stays `available` throughout. When that rename fails, the Job
/// fails and the old file is kept as it was, under its row. Either way no placing file is left.
#[tokio::test]
async fn an_upgrade_under_the_same_name_replaces_the_old_file_in_one_rename_or_keeps_it() {
    for rename_fails in [false, true] {
        let case = format!("rename_fails {rename_fails}");
        let placer = Mutex::new(None);
        let lib = lib_with(
            |_| Vec::new(),
            false,
            |dir| {
                let intruding = Intruding::new(dir, false, rename_fails);
                *placer.lock().unwrap() = Some(Arc::clone(&intruding));
                intruding
            },
        );
        let (title, part) = lib.dune_at(NEW_PATH).await;

        let (job, steps) = lib.upgrade_dune(&title).await;
        let (state, bytes) = if rename_fails {
            assert!(
                (steps.iter()).any(|s| s.step == "placer" && s.outcome == StepOutcome::Failed),
                "{case}: {steps:#?}"
            );
            (JobState::Failed, OLD)
        } else {
            (JobState::Succeeded, NEW)
        };
        assert_eq!(job.state, state, "{case}: {steps:#?}");
        assert_eq!(lib.film_bytes(NEW_PATH), bytes, "{case}");
        assert_eq!(lib.live().await, [format!("films:{NEW_PATH}")], "{case}");
        assert_eq!(lib.state(&part).await, PartState::Available, "{case}");
        let placer = placer.lock().unwrap().clone().unwrap();
        let states = placer.states_when_placing.lock().unwrap().clone();
        assert_eq!(states, ["available"], "{case}");
        let left = tree(&lib, "films");
        assert_eq!(left.len(), 1, "{case}: a placing file left: {left:?}");
    }
}

/// The Title's Profile does not load once its Download is complete: nothing is placed
/// unchecked. The Job tries again, 10, 20, 40 and 80 minutes apart, and the fifth failed try
/// refuses the Release and searches again, with nobody asked. One that loads by then places.
#[tokio::test]
async fn a_profile_that_does_not_load_places_nothing_and_then_refuses_the_release() {
    for loads_at_last in [true, false] {
        let mut lib = films();
        let (title, _) = lib.dune_at(OLD_PATH).await;
        let job = lib.start_upgrade(&title, "Dune.2021").await;
        let loaded = lib.rig.plugins.profiles.clone();
        lib.rig.plugins.profiles = common::profiles(json!({}));
        lib.rig.restart();
        for failed in 1..=4 {
            let (now, steps) = lib.complete(&job, &["downloads/dune.mkv"]).await;
            assert_eq!(now.state, JobState::Running, "{steps:#?}");
            let (now, steps) = lib.complete(&job, &["downloads/dune.mkv"]).await;
            assert_eq!(now.state, JobState::Running, "{steps:#?}");
            let tried = steps.iter().filter(|step| step.step == "profile").count();
            assert_eq!(tried, failed, "none before its wait is over: {steps:#?}");
            assert_eq!(tree(&lib, "films").len(), 1, "{steps:#?}");
            let over = "UPDATE job SET body =
                json_set(body, '$.link_tries.next_at', '2000-01-01T00:00:00Z')";
            (lib.store.call(move |c| Ok(c.execute(over, [])?)))
                .await
                .unwrap();
        }
        if loads_at_last {
            lib.rig.plugins.profiles = loaded.clone();
            lib.rig.restart();
        }
        let (now, steps) = lib.complete(&job, &["downloads/dune.mkv"]).await;
        let refused = lib.call("title_list_refusals", json!({ "title_id": title }));
        let refused = refused.await["refusals"].clone();
        if loads_at_last {
            assert_eq!(now.state, JobState::Succeeded, "{steps:#?}");
            assert_eq!(lib.film_bytes(NEW_PATH), NEW);
            assert_eq!(refused, json!([]));
            continue;
        }
        assert_eq!(lib.film_bytes(OLD_PATH), OLD);
        assert!(!lib.exists(NEW_PATH));
        assert_eq!(refused[0]["cause"], "verify", "{refused}");
        lib.engine.tick().await.unwrap();
        let (_, steps) = lib.world.job(&lib.engine, &job).await;
        let refused_at = steps
            .iter()
            .rposition(|step| step.step == "profile")
            .unwrap();
        let searched = (steps[refused_at..].iter()).any(|step| {
            step.stage == bowerbird_engine::Stage::Search
                || step.stage == bowerbird_engine::Stage::Decide
        });
        assert!(searched, "{steps:#?}");

        let flags = async |lib: &Lib| {
            let got = lib.call("title_read", json!({ "title_id": title }));
            got.await["flags"].clone()
        };
        assert_eq!(lib.engine.search_again().await.unwrap(), 0, "not loaded");
        assert_eq!(flags(&lib).await, json!(["search_again"]));
        lib.rig.plugins.profiles = loaded;
        lib.rig.restart();
        assert_eq!(lib.engine.search_again().await.unwrap(), 1, "loaded");
    }
}

/// A Placer that answers every placement with a full disk.
struct Full;

impl Placer for Full {
    fn write_placing(
        &self,
        _: SourcePath,
        _: DestinationPath,
        _: &JobId,
        _: &[PlacementMethod],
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

/// A matched, verified file the Placer could not place reads as the Placer's error,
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
    assert_eq!(lib.state(&part).await, PartState::Missing);

    let listed = lib.call("job_list", json!({})).await;
    let last = &listed["items"][0]["last_step"];
    assert_eq!(last["step"], "placer", "{listed}");
    assert!(
        last["reason"]
            .as_str()
            .is_some_and(|r| r.contains("disk_full")),
        "{listed}"
    );
}

/// The real Placer, whose first placement never ends: the process dies after its rename.
#[derive(Default)]
struct DiesPlaced {
    dead: AtomicBool,
    placed: tokio::sync::Notify,
}

impl Placer for DiesPlaced {
    fn write_placing(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        let job = job.clone();
        let methods = methods.to_vec();
        Box::pin(async move {
            let written = (FilePlacer)
                .write_placing(source, destination.clone(), &job, &methods)
                .await;
            if !self.dead.swap(true, Ordering::SeqCst) {
                common::name_written(&destination, &job);
                self.placed.notify_one();
                std::future::pending::<()>().await;
            }
            written
        })
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        FilePlacer.probe(dir)
    }
}

/// A crash between the new file's rename and its record, under the old file's name or another.
/// The Job named the destination, so the file there is its own and is placed again, whatever a
/// power cut left of it.
#[tokio::test]
async fn an_upgrade_places_again_over_the_file_its_cut_run_placed() {
    for (old, cut) in [
        (OLD_PATH, false),
        (OLD_PATH, true),
        (NEW_PATH, false),
        (NEW_PATH, true),
    ] {
        let case = format!("over {old}, cut {cut}");
        let placer = Arc::new(DiesPlaced::default());
        let mut lib = lib_with(|_| Vec::new(), false, |_| placer.clone());
        let (title, part) = lib.dune_at(old).await;
        let job = lib.start_upgrade(&title, "Dune.2021").await;
        tokio::select! {
            ended = lib.complete(&job, &["downloads/dune.mkv"]) => panic!("{case}: {ended:?}"),
            () = placer.placed.notified() => {}
        }
        if cut {
            // Its own bytes: the placed file can be a second name of the download.
            std::fs::remove_file(lib.path(format!("films/{NEW_PATH}"))).unwrap();
            lib.write(&format!("films/{NEW_PATH}"), &NEW[..4]);
        }

        lib.rig.restart();
        let (job, steps) = lib.complete(&job, &["downloads/dune.mkv"]).await;
        assert_eq!(job.state, JobState::Succeeded, "{case}: {steps:#?}");
        assert_eq!(lib.film_bytes(NEW_PATH), NEW, "{case}");
        assert_eq!(lib.live().await, [format!("films:{NEW_PATH}")], "{case}");
        assert_eq!(lib.state(&part).await, PartState::Available, "{case}");
        assert_eq!(tree(&lib, "films").len(), 1, "{case}: nothing else is left");
    }
}

/// A crash while the copy of an upgrade under the same name is written, then a restart, which
/// finishes the upgrade.
#[tokio::test]
async fn an_upgrade_under_the_same_name_finishes_after_a_crash_in_its_copy() {
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Crash {
        MidCopy,
        CopyWhole,
    }
    for crash in [Crash::MidCopy, Crash::CopyWhole] {
        let lib = films();
        let (title, part) = lib.dune_at(NEW_PATH).await;
        let job = lib.start_upgrade(&title, "Dune.2021").await;

        let temp = placing(&lib, &job, NEW_PATH);
        let destination = lib.path(format!("films/{NEW_PATH}"));
        match crash {
            Crash::MidCopy => std::fs::write(&temp, &NEW[..4]).unwrap(),
            Crash::CopyWhole => std::fs::write(&temp, NEW).unwrap(),
        }

        let (job, steps) = lib.complete(&job, &["downloads/dune.mkv"]).await;
        assert_eq!(job.state, JobState::Succeeded, "{crash:?}: {steps:#?}");
        assert_eq!(read(&destination), NEW, "{crash:?}");
        assert!(!temp.exists(), "{crash:?}");
        assert_eq!(lib.live().await, [format!("films:{NEW_PATH}")], "{crash:?}");
        assert_eq!(lib.state(&part).await, PartState::Available, "{crash:?}");
    }
}

/// A person's file put at the destination after the Guard checked it, under a new name
/// and in place of the old file: kept.
#[tokio::test]
async fn a_file_put_at_the_destination_after_the_check_is_kept() {
    for same_name in [false, true] {
        let lib = lib_with(
            |_| Vec::new(),
            false,
            |dir| Intruding::new(dir, true, false),
        );
        let old = if same_name { NEW_PATH } else { OLD_PATH };
        let (title, part) = lib.dune_at(old).await;

        let (job, steps) = lib.upgrade_dune(&title).await;
        assert_eq!(job.state, JobState::Failed, "{steps:#?}");
        assert!(guard_step(&steps).is_some(), "{steps:#?}");
        assert_eq!(lib.film_bytes(NEW_PATH), STRANGER);
        assert_eq!(lib.state(&part).await, PartState::Available);
        if !same_name {
            assert_eq!(lib.film_bytes(OLD_PATH), OLD);
        }
        assert_eq!(lib.live().await, [format!("films:{old}")]);
        let left = tree(&lib, "films");
        assert!(
            left.iter().all(|(path, _)| !path.contains(".bowerbird-")),
            "{left:?}"
        );
    }
}

/// The real Placer, while a person writes [`THEIRS`] to `at` during the copy, over the bytes of
/// a file there. With `scans`, a Library scan ends before the new file is in place.
struct PersonWrites {
    at: PathBuf,
    scans: bool,
    engine: OnceLock<Engine>,
}

const THEIRS: &[u8] = b"the person's own 2160p film, put there while Bowerbird placed another";

impl Placer for PersonWrites {
    fn write_placing(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        let placing = FilePlacer.write_placing(source, destination, job, methods);
        Box::pin(async move {
            std::fs::create_dir_all(self.at.parent().unwrap()).unwrap();
            std::fs::write(&self.at, THEIRS).unwrap();
            if self.scans {
                let engine = self.engine.get().unwrap();
                engine.scan_library().await.unwrap().unwrap();
            }
            placing.await
        })
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        FilePlacer.probe(dir)
    }
}

/// A person's file that the new one was never judged against stays, whatever name it has: one
/// a scan takes in during the copy, and a held one rewritten in place, before or during it.
#[tokio::test]
async fn an_upgrade_keeps_a_file_it_was_not_judged_against() {
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Written {
        Before,
        During,
        DuringThenScanned,
    }
    use Written::{Before, During, DuringThenScanned};
    const REMUX: &str = "Dune (2021)/Dune (2021) [Remux-2160p].mkv";
    for (held, theirs, written) in [
        (None, REMUX, DuringThenScanned),
        (Some(OLD_PATH), OLD_PATH, Before),
        (Some(OLD_PATH), OLD_PATH, During),
        (Some(OLD_PATH), OLD_PATH, DuringThenScanned),
        (Some(NEW_PATH), NEW_PATH, Before),
        (Some(NEW_PATH), NEW_PATH, During),
        (Some(NEW_PATH), NEW_PATH, DuringThenScanned),
    ] {
        let case = format!("held {held:?}, theirs {theirs}, written {written:?}");
        let before = written == Before;
        let writes = Mutex::new(None);
        let lib = lib_with(
            |_| Vec::new(),
            false,
            |dir| {
                if before {
                    return Arc::new(FilePlacer);
                }
                let person = Arc::new(PersonWrites {
                    at: dir.join("films").join(theirs),
                    scans: written == DuringThenScanned,
                    engine: OnceLock::new(),
                });
                *writes.lock().unwrap() = Some(Arc::clone(&person));
                person
            },
        );
        if let Some(person) = writes.lock().unwrap().take() {
            person.engine.set(lib.engine.clone()).ok().unwrap();
        }
        let title = if let Some(held) = held {
            lib.dune_at(held).await.0
        } else {
            let (title, part) = lib.film("Dune", 2021).await;
            lib.set_missing(&part).await;
            lib.write("downloads/dune.mkv", NEW);
            title
        };
        if before {
            lib.write(&format!("films/{theirs}"), THEIRS);
        }

        let (mut job, mut steps) = lib.upgrade_dune(&title).await;
        // After a scan during the copy, the next round ends the Job.
        if job.state == JobState::Running {
            lib.engine.tick().await.unwrap();
            (job, steps) = lib.world.job(&lib.engine, &job).await;
        }
        assert_eq!(lib.film_bytes(theirs), THEIRS, "{case}: {steps:#?}");
        let same_name = theirs == NEW_PATH;
        let state = if same_name {
            assert!(guard_step(&steps).is_some(), "{case}: {steps:#?}");
            JobState::Failed
        } else {
            assert!(lib.exists(NEW_PATH), "{case}: {steps:#?}");
            assert_eq!(lib.film_bytes(NEW_PATH), NEW, "{case}");
            JobState::Succeeded
        };
        assert_eq!(job.state, state, "{case}: {steps:#?}");
        // One file is the film's, and the other is listed beside it.
        let beside: &[&str] = if same_name { &[] } else { &[theirs] };
        for scanned in [false, true] {
            if scanned {
                assert_eq!(extras(&lib.scan().await), beside, "{case}");
            }
            let live = lib.live().await;
            assert_eq!(live, [format!("films:{NEW_PATH}")], "{case}: {scanned}");
        }
    }
}

/// The real Placer, then a whole Library scan while the file it wrote has its name and is not yet
/// recorded.
#[derive(Default)]
struct ScanningAfter {
    engine: OnceLock<Engine>,
    scans: Mutex<Vec<LibraryScanOutput>>,
}

impl Placer for ScanningAfter {
    fn write_placing(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        let named = destination.as_path().to_owned();
        let placing = destination.placing_path(job).unwrap();
        let writing = FilePlacer.write_placing(source, destination, job, methods);
        Box::pin(async move {
            let written = writing.await;
            // `Files` finds its own file under the name, and is done.
            std::fs::hard_link(placing, named).unwrap();
            let engine = self.engine.get().unwrap();
            let scanned = engine.scan_library().await.unwrap().unwrap();
            self.scans.lock().unwrap().push(scanned);
            written
        })
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        FilePlacer.probe(dir)
    }
}

/// A scan between a placement's rename and its record leaves the file to the
/// placement, which records it once, as its own.
#[tokio::test]
async fn a_scan_while_a_file_is_placed_leaves_it_to_the_placement() {
    let scanning = Arc::new(ScanningAfter::default());
    let placer = Arc::clone(&scanning);
    let lib = lib_with(|_| Vec::new(), false, move |_| placer);
    scanning.engine.set(lib.engine.clone()).ok().unwrap();
    let (title, part) = lib.film("Dune", 2021).await;
    lib.set_missing(&part).await;
    lib.write("downloads/dune.mkv", NEW);

    let (job, steps) = lib.upgrade_dune(&title).await;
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
    assert_eq!(lib.scan().await.known, 1);
}

/// The video every RAR fixture holds, split across three volumes.
const VIDEO: &[u8] = &[0; 2048];
const VOLUMES: [&[u8]; 3] = [
    include_bytes!("../../bowerbird-library/tests/fixtures/rar/volumes/1.rar"),
    include_bytes!("../../bowerbird-library/tests/fixtures/rar/volumes/2.rar"),
    include_bytes!("../../bowerbird-library/tests/fixtures/rar/volumes/3.rar"),
];
const NFO: &[u8] = b"Dune.2021.1080p.WEB-DL-GROUP nfo";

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

fn paths(download: &[(String, Vec<u8>)]) -> Vec<&str> {
    download.iter().map(|(path, _)| path.as_str()).collect()
}

/// The real Placer, noting the inode of each file it places from an Unpack folder.
#[derive(Default)]
struct Noting {
    unpacked: Mutex<Vec<u64>>,
}

impl Placer for Noting {
    fn write_placing(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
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
        FilePlacer.write_placing(source, destination, job, methods)
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        FilePlacer.probe(dir)
    }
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

/// A RAR set and a loose file: the volumes stay byte for byte where they seed, the video is
/// unpacked once and renamed into the Library, and the loose file is copied nowhere. A damaged
/// subtitle archive beside the set holds no wanted video, so the video is placed all the same
/// and the Job says in one line what it left alone.
#[tokio::test]
async fn an_unpacked_video_is_moved_into_the_library_and_the_download_is_untouched() {
    use std::os::unix::fs::MetadataExt;
    for damaged_subs in [false, true] {
        let case = format!("damaged_subs {damaged_subs}");
        let noting = Arc::new(Noting::default());
        let shared = Arc::clone(&noting);
        let lib = lib_with(|_| Vec::new(), false, move |_| shared);
        let (title, _) = lib.dune_held(OLD_PATH).await;
        let mut download = rar_download(&lib, VOLUMES);
        if damaged_subs {
            let subs = subs_zip();
            let half = subs[..subs.len() / 2].to_vec();
            let path = "downloads/Dune/Subs/dune-subs.zip";
            lib.write(path, &half);
            download.push((path.to_owned(), half));
            download.sort();
        }

        let (job, steps) = lib.upgrade(&title, "Dune.2021", &paths(&download)).await;
        assert_eq!(job.state, JobState::Succeeded, "{case}: {steps:#?}");
        assert_eq!(tree(&lib, "downloads"), download, "{case}: it changed");
        let placed = lib.path(format!("films/{NEW_PATH}"));
        assert_eq!(read(&placed), VIDEO, "{case}");
        assert_eq!(
            *noting.unpacked.lock().unwrap(),
            [std::fs::metadata(&placed).unwrap().ino()],
            "{case}: not the unpacked file itself"
        );
        assert!(
            (steps.iter()).any(|s| s.step == "placer" && s.reason.ends_with(": move")),
            "{case}: {steps:#?}"
        );
        // The old file was retired; nothing else, and no Unpack folder, is left.
        assert_eq!(
            tree(&lib, "films"),
            [(format!("films/{NEW_PATH}"), VIDEO.to_vec())],
            "{case}"
        );
        let everything = tree(&lib, "");
        let nfo_copies = everything.iter().filter(|(_, bytes)| bytes == NFO);
        assert_eq!(nfo_copies.count(), 1, "{case}: the loose file was copied");
        if damaged_subs {
            let left: Vec<&str> = (steps.iter())
                .filter(|s| s.step == "processor")
                .map(|s| s.reason.as_str())
                .collect();
            let said =
                "done; unread, not needed: dune-subs.zip: invalid Zip archive: Could not find EOCD";
            assert_eq!(left, [said], "{case}");
        }
    }
}

/// A damaged last volume: the Release is refused, and neither the Library nor the
/// Download's folder holds anything it did not before. A loose video beside it changes nothing:
/// an archive big enough to hold the film may hold a better one.
#[tokio::test]
async fn a_failed_unpack_refuses_the_release_and_leaves_nothing_behind() {
    for loose in [false, true] {
        let lib = films();
        let (title, _) = lib.dune_held(OLD_PATH).await;
        let mut damaged = VOLUMES[2].to_vec();
        damaged[40] ^= 0xff;
        let mut download = rar_download(&lib, [VOLUMES[0], VOLUMES[1], &damaged]);
        if loose {
            let path = "downloads/Dune/dune.mkv";
            lib.write(path, NEW);
            download.push((path.to_owned(), NEW.to_vec()));
            download.sort();
        }

        let (job, steps) = lib.upgrade(&title, "Dune.2021", &paths(&download)).await;
        assert_ne!(job.state, JobState::Succeeded, "loose {loose}: {steps:#?}");
        assert!(
            (steps.iter()).any(|s| s.step == "processor"
                && s.outcome == StepOutcome::Rejected
                && s.reason.starts_with("dune.part1.rar: ")),
            "loose {loose}: {steps:#?}"
        );
        assert_eq!(tree(&lib, "downloads"), download, "loose {loose}");
        assert_eq!(
            tree(&lib, "films"),
            [(format!("films/{OLD_PATH}"), OLD.to_vec())],
            "loose {loose}"
        );
    }
}

/// A loose video beside a subtitle archive is placed as if the archive were not
/// there; nothing is unpacked, so no room is asked and no Unpack folder is made.
#[tokio::test]
async fn a_loose_video_beside_a_subtitle_archive_is_placed_as_without_it() {
    let lib = films();
    let (title, _) = lib.dune_held(OLD_PATH).await;
    let download = [
        "downloads/Dune/dune.mkv",
        "downloads/Dune/Subs/dune-subs.zip",
    ];
    lib.write(download[0], NEW);
    lib.write(download[1], &subs_zip());

    let (job, steps) = lib.upgrade(&title, "Dune.2021", &download).await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(
        tree(&lib, "films"),
        [(format!("films/{NEW_PATH}"), NEW.to_vec())]
    );
}

/// A crash mid-unpack leaves a partial file in the Job's Unpack folder. Startup removes
/// every Unpack folder and nothing that only looks like one; a run that finds its own
/// folder again starts it afresh, and places the whole video.
#[tokio::test]
async fn an_unpack_cut_short_is_cleared_and_the_next_run_places() {
    let lib = films();
    let (title, _) = lib.dune_held(OLD_PATH).await;
    let download = rar_download(&lib, VOLUMES);
    let job = lib.start_upgrade(&title, "Dune.2021").await;
    let own = format!("films/.bowerbird-unpack-{}/Film.2021.mkv", job.id);
    lib.write(&own, &VIDEO[..10]);
    lib.write(
        "films/.bowerbird-unpack-job_0000000000000000x/Film.2021.mkv",
        &VIDEO[..10],
    );
    let a_persons = "films/.bowerbird-unpack-film/kept.mkv";
    lib.write(a_persons, b"a person's");

    lib.engine.remove_unpack_folders().await;
    assert_eq!(
        tree(&lib, "films"),
        [
            (a_persons.to_owned(), b"a person's".to_vec()),
            (format!("films/{OLD_PATH}"), OLD.to_vec()),
        ]
    );

    // Cut short again, and this time the run comes back without a restart's sweep.
    lib.write(&own, &VIDEO[..10]);
    let (job, steps) = lib.complete(&job, &paths(&download)).await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    assert_eq!(
        tree(&lib, "films"),
        [
            (a_persons.to_owned(), b"a person's".to_vec()),
            (format!("films/{NEW_PATH}"), VIDEO.to_vec()),
        ]
    );
    assert_eq!(tree(&lib, "downloads"), download);
}

/// Reads a video's length from its file name, never the temp folder: each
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

/// Reads every video as 1080p.
struct FullHd;

impl ContainerReader for FullHd {
    fn read<'a>(&'a self, _: &'a Path) -> BoxFuture<'a, Result<Option<Container>, ReadFailure>> {
        let container = Container {
            picture: Some(Picture {
                width: 1920,
                height: 1080,
            }),
            duration: Some(std::time::Duration::from_secs(155 * 60)),
            ..Container::default()
        };
        Box::pin(std::future::ready(Ok(Some(container))))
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
    let (title, _) = lib.dune_at(OLD_PATH).await;
    lib.write("private", b"private");
    let (job, steps) = lib.upgrade_dune(&title).await;
    assert_eq!(job.state, JobState::Failed, "{steps:#?}");
    assert!(format!("{steps:?}").contains("leads outside"), "{steps:#?}");
    assert!(!lib.exists(NEW_PATH));
    assert_eq!(lib.film_bytes(OLD_PATH), OLD, "kept");
}

/// BEHAVIORS.md 8.9: a scan joins `cd1` and `cd2` of 50 minutes each into one copy, two
/// live rows of one Part, and one file's upgrade replaces both. The trailer beside them stays,
/// and a scan after finds nothing gone.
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

    let films = lib.scan().await;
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
    let (job, steps) = lib.upgrade_dune(&title).await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
    for piece in &pieces {
        assert!(!lib.exists(piece), "{piece} stayed");
    }
    assert_eq!(read(&lib.path(trailer)), trailer.as_bytes(), "upgraded");
    assert_eq!(lib.film_bytes(NEW_PATH), NEW, "upgraded");
    assert_eq!(lib.live().await, [format!("films:{NEW_PATH}")], "upgraded");
    assert_eq!(lib.state(&part).await, PartState::Available, "upgraded");

    let films = lib.scan().await;
    assert_eq!(
        (films.adopted, films.known, films.gone),
        (0, 1, 0),
        "scanned after: {films:?}"
    );
    assert_eq!(
        lib.live().await,
        [format!("films:{NEW_PATH}")],
        "scanned after"
    );
    let gone = lib.open_warnings(WarningKind::FileGone).await;
    assert!(gone.is_empty(), "scanned after: {gone:?}");
}

/// BEHAVIORS.md 8.9: numbered files not clearly one film (two pieces of feature length, or
/// `Part` pieces of unknown length) are not joined. The largest is the film. An upgrade
/// replaces only it; the other stays. A scan after does not make the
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

        let films = lib.scan().await;
        assert_eq!(
            (films.adopted, films.unmatched),
            (1, 1),
            "{piece}: {films:?}"
        );
        assert_eq!(extras(&films), [two.as_str()], "{piece}");
        assert_eq!(lib.live().await, [format!("films:{one}")], "{piece}");

        lib.write("downloads/dune.mkv", NEW);
        let (job, steps) = lib.upgrade_dune(&title).await;
        assert_eq!(job.state, JobState::Succeeded, "{piece}: {steps:#?}");
        assert!(!lib.exists(&one), "{piece}");
        assert_eq!(lib.film_bytes(&two), second, "{piece}");
        assert_eq!(lib.state(&part).await, PartState::Available);

        lib.scan().await;
        assert_eq!(lib.live().await, [format!("films:{NEW_PATH}")], "{piece}");
        assert_eq!(lib.film_bytes(&two), second, "{piece}: scanned after");
    }
}

/// A scan of the whole Library that takes files gone from disk as gone, however many.
async fn scan_confirmed(lib: &Lib) -> LibraryScanOutput {
    let scan = bowerbird_library::LibraryScan::new(
        lib.store.clone(),
        lib.bus.clone(),
        lib.live_library.clone(),
        lib.plugins.container_reader.clone(),
    );
    let input = bowerbird_library::LibraryScanInput {
        confirm_gone: true,
        ..Default::default()
    };
    scan.scan_taking(input).await.unwrap()
}

/// Once the film's own file is gone, the scan that finds it gone takes in the video it had
/// listed `extra_video` beside it (library.md).
#[tokio::test]
async fn an_extra_is_taken_in_once_the_films_file_is_gone() {
    let reader = Arc::new(Lengths(vec![("- cd", 100)]));
    let lib = lib_reading(|_| Vec::new(), false, |_| Arc::new(FilePlacer), reader);
    lib.film("Dune", 2021).await;
    let one = "Dune (2021)/Dune (2021) - cd1.mkv";
    let two = "Dune (2021)/Dune (2021) - cd2.mkv";
    let largest = b"the first film, the largest of the two";
    lib.write(&format!("films/{one}"), largest);
    lib.write(&format!("films/{two}"), b"the second, a little smaller");
    lib.scan().await;
    assert_eq!(lib.live().await, [format!("films:{one}")]);

    std::fs::remove_file(lib.path(format!("films/{one}"))).unwrap();
    scan_confirmed(&lib).await;
    assert_eq!(lib.live().await, [format!("films:{two}")]);
}

/// BEHAVIORS.md 8.5: a film's old pieces put back after it took new pieces are
/// listed `extra_video`, and no upgrade deletes them.
#[tokio::test]
async fn old_pieces_put_back_beside_new_pieces_survive_an_upgrade() {
    let reader = Arc::new(Lengths(vec![("cd", 50)]));
    let lib = lib_reading(|_| Vec::new(), false, |_| Arc::new(FilePlacer), reader);
    let (title, _) = lib.film("Glass Orchard", 2021).await;
    lib.write("films/Paper Kite (2016)/Paper Kite (2016).mkv", OLD);
    let old =
        ["cd1", "cd2"].map(|p| format!("Glass Orchard (2021)/Glass Orchard (2021) - {p}.mkv"));
    for piece in &old {
        lib.write(&format!("films/{piece}"), OLD);
    }
    scan_confirmed(&lib).await;
    let aside = lib.path("aside");
    std::fs::rename(lib.path("films/Glass Orchard (2021)"), &aside).unwrap();
    scan_confirmed(&lib).await;
    let new = ["cd1", "cd2"]
        .map(|p| format!("Glass.Orchard.2021.720p.WEB-DL/Glass.Orchard.2021.720p.WEB-DL.{p}.mkv"));
    for piece in &new {
        lib.write(&format!("films/{piece}"), NEW);
    }
    scan_confirmed(&lib).await;
    std::fs::rename(&aside, lib.path("films/Glass Orchard (2021)")).unwrap();
    let back = scan_confirmed(&lib).await;
    let mut extras: Vec<String> = back.media_paths[&MediaPathId::new("films")]
        .unmatched_list
        .iter()
        .filter(|u| u.reason == Unmatchable::ExtraVideo)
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

/// A download named as the held film that holds a program and no video is refused, and the held
/// film stays.
#[tokio::test]
async fn a_download_holding_only_a_program_keeps_the_held_film() {
    let lib = films();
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
            .any(|s| s.outcome == StepOutcome::Failed && s.reason.starts_with("holds_program · ")),
        "{steps:#?}"
    );
    assert_eq!(
        tree(&lib, "films"),
        [(format!("films/{held}"), OLD.to_vec())]
    );
}

/// `library_adopt` at `path`, as the film, or as episode `at` of the show.
async fn say_which(lib: &Lib, title_id: &TitleId, path: &str, at: Option<(u32, u32)>) {
    let mut registry = lib.registry();
    bowerbird_library::register(
        &mut registry,
        &lib.store,
        &lib.bus,
        &lib.live_library,
        &lib.profiles,
        lib.engine.library_scan(),
        &Default::default(),
        &bowerbird_titles::testing::no_remove_refused(),
        &lib.engine.facts_of(),
    )
    .unwrap();
    let title = title_id.clone();
    let title = (lib.store.call(move |c| want::title(c, &title)).await).unwrap();
    let input = json!({
        "media_path_id": "films", "path": path, "profile_id": "up",
        "kind": title.kind, "name": title.name, "year": title.year, "ids": title.ids,
        "episode": at.map(|(season, number)| json!({ "season": season, "number": number })),
    });
    let adopted = common::call(&registry, "library_adopt", input).await;
    assert_eq!(adopted["adopted"], json!([]), "{path}");
}

/// A video whose name does not say what it is, which a person says is a film or episode that
/// holds a file: listed as its second copy, again at the next scan, and an upgrade of the held
/// file leaves it (8.5).
#[tokio::test]
async fn a_second_copy_a_person_names_is_listed_and_survives_the_upgrade() {
    let film = "Harbor Lights (2019)/Harbor Lights (2019) [WEBDL-720p].mkv";
    let season = "Quiet Harbor (2019)/Season 01";
    for (reason, copy, at) in [
        (Unmatchable::NoYear, "Harbor Lights.mkv".to_owned(), None),
        (Unmatchable::NoTitle, "_.mkv".to_owned(), None),
        (
            Unmatchable::NoEpisode,
            format!("{season}/The Pilot.mkv"),
            Some((1, 1)),
        ),
        (
            Unmatchable::NoShowFolder,
            "Quiet.Harbor.S01E01.720p.mkv".to_owned(),
            Some((1, 1)),
        ),
    ] {
        let lib = films();
        let (title, own, release) = if at.is_some() {
            let episodes = [(1, 1)];
            let want = lib.matched_show("Quiet Harbor", 2019, "up", &episodes, None);
            (want.await.title.id, OWN_E01, "Quiet.Harbor.S01E01")
        } else {
            let (title, _) = lib.film("Harbor Lights", 2019).await;
            (title, film, "Harbor.Lights.2019")
        };
        lib.write(&format!("films/{own}"), OLD);
        lib.scan().await;
        let theirs = b"a second copy a person put here";
        lib.write(&format!("films/{copy}"), theirs);
        let scanned = lib.scan().await.unmatched_list;
        let listed: Vec<_> = scanned
            .iter()
            .map(|u| (u.path.as_str(), u.reason))
            .collect();
        assert_eq!(listed, [(copy.as_str(), reason)]);

        say_which(&lib, &title, &copy, at).await;
        assert_eq!(lib.live().await, [format!("films:{own}")], "{reason:?}");
        assert_eq!(extras(&lib.scan().await), [copy.as_str()], "{reason:?}");

        lib.write("downloads/new.mkv", NEW);
        let (job, steps) = lib.upgrade(&title, release, &["downloads/new.mkv"]).await;
        assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
        assert!(!lib.exists(own), "{own} stayed");
        assert_eq!(lib.film_bytes(&copy), theirs, "{reason:?}");
        assert_eq!(extras(&lib.scan().await), [copy.as_str()], "upgraded");
    }
}

/// A second copy recorded beside the held file: an upgrade deletes only the film's first file and
/// takes its folder.
#[tokio::test]
async fn a_second_copy_recorded_is_never_deleted_by_an_upgrade() {
    for by_hand in [true, false] {
        let case = format!("by_hand {by_hand}");
        let lib = films();
        let (title, part) = lib.dune_at(OLD_PATH).await;
        let copy = "Dune.mkv";
        let theirs = b"a second copy a person put here";
        lib.write(&format!("films/{copy}"), theirs);
        let second = lib.row("films", copy, &part).await;
        lib.store
            .call(move |c| {
                Ok(c.execute(
                    // Recorded later than the first file: `added_at` alone, in seconds, can tie.
                    "UPDATE media_file SET body = json_set(body, '$.by_hand', json(?2),
                         '$.added_at', '2999-01-01T00:00:00Z')
                     WHERE id = ?1",
                    (&second, by_hand.to_string()),
                )?)
            })
            .await
            .unwrap();

        let (job, steps) = lib.upgrade_dune(&title).await;
        assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
        assert!(!lib.exists(OLD_PATH), "{case}: the first file stayed");
        assert_eq!(lib.film_bytes(copy), theirs, "{case}");
        assert_eq!(lib.live().await, [format!("films:{NEW_PATH}")], "{case}");
        assert_eq!(extras(&lib.scan().await), [copy], "{case}");
    }
}
