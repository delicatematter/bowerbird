//! A Media path that is not loaded, its disk not mounted: nothing is placed, deleted or
//! downloaded there, and it all goes on by itself once the disk is back (BEHAVIORS.md 8.4).
#![allow(
    clippy::unwrap_used,
    clippy::disallowed_methods,
    reason = "tests set up and remove their own files"
)]

use crate::common;

use std::collections::BTreeMap;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use bowerbird_core::fake::{FakeContainerReader, FakeFeed};
use bowerbird_core::id::{JobId, LibraryId, MediaPathId, PartId, TitleId};
use bowerbird_core::plugin::{
    ClientDownloadId, Container, ContainerReader, DestinationPath, DownloadFile, Placed,
    PlacementMethod, Placer, ReadFailure, Retire, SourcePath, StorageProbe,
};
use bowerbird_core::{ErrorKind, Library, OperationError, PartState, Release, WarningKind};
use bowerbird_engine::{Job, JobState, OWN};
use bowerbird_files::placer::FilePlacer;
use bowerbird_library::{LibraryConfig, LibraryScanInput, STANDS_TO_START};
use bowerbird_wants::want;
use common::{Rig, World, levels, now, release_from};
use futures::future::BoxFuture;
use serde_json::{Value, json};
use tokio::sync::watch;

const HELD: &str = "films/Dune (2021)/Dune (2021) [WEBDL-720p].mkv";
const PLACED: &str = "films/Dune (2021)/Dune (2021) [WEBDL-1080p].mkv";
const RELEASE: &str = "Dune.2021.1080p.WEB-DL-GROUP";
const HD: &str =
    r#"{"source":"web_dl","resolution":"720p","modifier":null,"three_d":false,"interlaced":false}"#;

/// Media paths `films`, taking every Title, and `more`; a film held at 720p at [`HELD`].
struct Disk {
    rig: Rig,
    feed: Arc<FakeFeed>,
    title_id: TitleId,
    library: watch::Sender<Arc<BTreeMap<LibraryId, Library>>>,
}

impl Deref for Disk {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Disk {
    async fn new() -> Self {
        Self::placing(Arc::new(FilePlacer)).await
    }

    async fn placing(placer: Arc<dyn Placer>) -> Self {
        Self::reading(placer, Arc::new(FakeContainerReader)).await
    }

    async fn reading(placer: Arc<dyn Placer>, reader: Arc<dyn ContainerReader>) -> Self {
        let mut world = World::with_media_paths(|dir| {
            vec![("films", dir.join("films")), ("more", dir.join("more"))]
        });
        world.storage.delete_files_of_removed_titles = true;
        let library = world.library_config.library().unwrap();
        let library = Arc::new(BTreeMap::from([(LibraryId::new(Library::ID), library)]));
        let library = watch::Sender::new(library);
        world.library_config = LibraryConfig::new(library.subscribe());
        let feed = FakeFeed::new(true);
        let up = json!({ "up": levels(&["1080p", "720p"]) });
        let rig = Rig::with(world, up, |plugins| {
            plugins.indexers = common::indexers(vec![("tracker", feed.clone())]);
            plugins.placer = placer;
            plugins.container_reader = reader;
        });
        let (want, part) = rig
            .matched_film("Dune", 2021, "up", PartState::Available, None)
            .await;
        let disk = Self {
            rig,
            feed,
            title_id: want.title.id,
            library,
        };
        let path = HELD.strip_prefix("films/").unwrap();
        disk.store
            .call(move |c| common::hold(c, &part, "films", path, 8, HD))
            .await
            .unwrap();
        disk
    }

    /// The disk goes, leaving its mount point empty but for `left`.
    fn unmount(&self, left: Option<&str>) {
        unmount(self.dir.path());
        if let Some(left) = left {
            std::fs::write(self.path("films").join(left), b"").unwrap();
        }
    }

    fn mount(&self) {
        std::fs::remove_dir_all(self.path("films")).unwrap();
        std::fs::rename(self.path("disk"), self.path("films")).unwrap();
    }

    /// The film's 1080p Release is sent to the client.
    async fn downloading(&self) -> Job {
        self.feed.find(vec![release_from("tracker", RELEASE)]);
        let search = self.engine.search_title(self.title_id.clone()).await;
        self.engine.tick().await.unwrap();
        search.unwrap().remove(0)
    }

    /// Its Download completes with one file.
    async fn completes(&self) {
        let path = self.path("downloads/dune.mkv");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"the new file").unwrap();
        let files = vec![DownloadFile { path, bytes: 12 }];
        self.client
            .complete(&ClientDownloadId::new("fake-1"), files);
        self.tick().await;
    }

    /// Heat, missing in `films`.
    async fn wanted_heat(&self) -> (TitleId, PartId) {
        let (want, part) = self
            .matched_film("Heat", 1995, "up", PartState::Missing, None)
            .await;
        (want.title.id, part)
    }

    async fn job_state(&self, job: &Job) -> JobState {
        self.job(&self.engine, job).await.0.state
    }

    /// Every Media path is scanned, as the `library_scan` Schedule does.
    async fn scanned(&self) {
        let every = LibraryScanInput::default();
        self.engine.queue_scans(every, OWN).await.unwrap();
        self.work(30).await;
    }

    /// The Title's flags.
    async fn flags(&self) -> Value {
        let input = json!({ "title_id": self.title_id });
        self.call("title_read", input).await["flags"].clone()
    }

    async fn not_loaded(&self) -> usize {
        self.open_warnings(WarningKind::ScanRefused).await.len()
    }
}

fn unmount(dir: &Path) {
    std::fs::rename(dir.join("films"), dir.join("disk")).unwrap();
    std::fs::create_dir(dir.join("films")).unwrap();
}

fn files(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).unwrap();
    entries.map(|entry| entry.unwrap().path()).collect()
}

/// A Download completes while the disk is away: nothing is written in the mount point, a stray
/// entry in it or none, no delete is let through, and the Job waits under one Warning. Once the
/// disk is back, nothing looks at it until a scan, at a start or on its Schedule: then the
/// Warning closes and the file is placed.
#[tokio::test(start_paused = true)]
async fn a_finished_download_waits_for_the_disk_and_is_placed_once_it_is_back() {
    for (left, at_a_start) in [(None, true), (Some("stray.txt"), false)] {
        let disk = Disk::new().await;
        let job = disk.downloading().await;
        disk.unmount(left);
        disk.age_looks(60);
        let before = files(&disk.path("films"));

        disk.completes().await;
        let (now_is, steps) = disk.job(&disk.engine, &job).await;
        assert_eq!(now_is.state, JobState::Running, "{left:?}: {steps:#?}");
        assert_eq!(files(&disk.path("films")), before, "{left:?}: written");
        assert_eq!(disk.not_loaded().await, 1, "{left:?}");
        let input = json!({ "title_id": disk.title_id, "deletes_files": true });
        let refused = disk.try_call("title_delete", input).await.unwrap_err();
        assert_eq!(refused.kind, ErrorKind::Conflict, "{left:?}: {refused:?}");
        disk.scanned().await;
        disk.tick().await;
        let (now_is, steps) = disk.job(&disk.engine, &job).await;
        assert_eq!(now_is.state, JobState::Running, "{left:?}: {steps:#?}");
        assert_eq!(disk.not_loaded().await, 1, "{left:?}: still away");

        disk.mount();
        disk.age_looks(STANDS_TO_START.as_secs() + 1);
        disk.work(30).await;
        let search = disk.engine.search_title(disk.title_id.clone()).await;
        assert_eq!(search.unwrap_err().kind, ErrorKind::Conflict, "{left:?}");
        assert_eq!(disk.not_loaded().await, 1, "{left:?}: not scanned yet");
        if at_a_start {
            disk.engine.scan_not_loaded().await.unwrap();
            disk.work(30).await;
        } else {
            disk.scanned().await;
        }
        assert_eq!(disk.not_loaded().await, 0, "{left:?}: back");
        disk.tick().await;
        assert_eq!(disk.job_state(&job).await, JobState::Succeeded, "{left:?}");
        assert!(disk.path(PLACED).exists(), "{left:?}: placed");
        assert!(!disk.path(HELD).exists(), "{left:?}: replaced");
    }
}

/// The real Placer, whose disk goes just before its first copy, or once that is written.
#[derive(Default)]
struct DiskGoes {
    before_copy: bool,
    dir: OnceLock<PathBuf>,
    gone: AtomicBool,
}

impl Placer for DiskGoes {
    fn place_file(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
        retire: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        let goes = !self.gone.swap(true, Ordering::SeqCst);
        let dir = self.dir.get().unwrap().clone();
        if goes && self.before_copy {
            unmount(&dir);
        }
        let goes = goes && !self.before_copy;
        let retire = retire.map(|retire| -> Retire {
            Box::new(move |placing: &Path| {
                if goes {
                    unmount(&dir);
                }
                retire(placing)
            })
        });
        FilePlacer.place_file(source, destination, job, methods, retire)
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        FilePlacer.probe(dir)
    }
}

/// The disk takes the file being written with it, so nothing gets its final name: the held file is
/// not replaced, and the Job waits.
#[tokio::test(start_paused = true)]
async fn a_disk_that_goes_while_a_file_is_placed_gives_it_no_final_name() {
    for before_copy in [true, false] {
        let placer = Arc::new(DiskGoes {
            before_copy,
            ..DiskGoes::default()
        });
        let disk = Disk::placing(placer.clone()).await;
        placer.dir.set(disk.dir.path().to_owned()).unwrap();
        let job = disk.downloading().await;

        disk.completes().await;
        assert_eq!(
            disk.job_state(&job).await,
            JobState::Running,
            "{before_copy}"
        );
        assert!(!disk.path(PLACED).exists(), "{before_copy}: placed");
        assert_eq!(disk.not_loaded().await, 1, "{before_copy}");

        disk.mount();
        assert!(disk.path(HELD).exists() && !disk.path(PLACED).exists());
        disk.scanned().await;
        disk.tick().await;
        assert_eq!(
            disk.job_state(&job).await,
            JobState::Succeeded,
            "{before_copy}"
        );
    }
}

/// Runs `then` once a file is placed, with how many were before it.
#[derive(Default)]
struct AfterPlacing {
    then: OnceLock<Box<dyn Fn(usize) -> BoxFuture<'static, ()> + Send + Sync>>,
    placed: AtomicUsize,
}

impl Placer for AfterPlacing {
    fn place_file(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
        retire: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        let placing = FilePlacer.place_file(source, destination, job, methods, retire);
        Box::pin(async move {
            let placed = placing.await;
            let before = self.placed.fetch_add(1, Ordering::Relaxed);
            self.then.get().unwrap()(before).await;
            placed
        })
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        FilePlacer.probe(dir)
    }
}

/// A person copied `films` to a new folder and saves that one while an upgrade is placed in the
/// old: the new folder's only file of the film is not deleted for it.
#[tokio::test(start_paused = true)]
async fn a_media_path_moved_while_an_upgrade_is_placed_keeps_its_held_file() {
    let placer = Arc::new(AfterPlacing::default());
    let disk = Disk::placing(placer.clone()).await;
    let held = disk.path(HELD.replace("films/", "new/"));
    std::fs::create_dir_all(held.parent().unwrap()).unwrap();
    std::fs::copy(disk.path(HELD), &held).unwrap();
    let (library, new) = (disk.library.clone(), disk.path("new"));
    let save = move |_| -> BoxFuture<'static, ()> {
        library.send_modify(|libraries| {
            for library in Arc::make_mut(libraries).values_mut() {
                library.media_paths[0].path = new.clone();
            }
        });
        Box::pin(std::future::ready(()))
    };
    assert!(placer.then.set(Box::new(save)).is_ok());
    let job = disk.downloading().await;

    disk.completes().await;
    assert_eq!(disk.job_state(&job).await, JobState::Succeeded);
    assert!(disk.path(PLACED).exists(), "placed in the old folder");
    assert!(held.exists(), "deleted");
}

/// Every video is 1080p and runs 50 minutes.
struct Runs;

impl ContainerReader for Runs {
    fn read<'a>(&'a self, _: &'a Path) -> BoxFuture<'a, Result<Option<Container>, ReadFailure>> {
        let container = Container {
            picture: Some(bowerbird_core::plugin::Picture {
                width: 1920,
                height: 1080,
            }),
            duration: Some(Duration::from_secs(50 * 60)),
            ..Container::default()
        };
        Box::pin(std::future::ready(Ok(Some(container))))
    }
}

/// A removal that deletes the file the last look found, and then a scan of a Media path with no
/// file recorded, end while a film in three pieces is placed: each piece is placed once.
#[tokio::test(start_paused = true)]
async fn a_removal_and_a_scan_that_end_in_the_middle_of_a_pack_do_not_stop_it() {
    let placer = Arc::new(AfterPlacing::default());
    let disk = Disk::reading(placer.clone(), Arc::new(Runs)).await;
    let (heat, _) = disk.wanted_heat().await;
    let release = release_from("tracker", "Heat.1995.1080p.WEB-DL-GROUP");
    disk.feed.find(vec![release]);
    let job = disk.engine.search_title(heat).await.unwrap().remove(0);
    disk.engine.tick().await.unwrap();
    let (engine, dune) = (disk.engine.clone(), disk.title_id.clone());
    let then = move |placed| -> BoxFuture<'static, ()> {
        let (engine, dune) = (engine.clone(), dune.clone());
        Box::pin(async move {
            if placed == 0 {
                let apply = want::Commit::Apply;
                let removed = engine.remove_title(dune, apply, OWN.to_owned(), Some(true));
                assert!(removed.await.unwrap().kept.is_empty());
            } else {
                engine.scan_library().await.unwrap().unwrap();
            }
        })
    };
    assert!(placer.then.set(Box::new(then)).is_ok());

    std::fs::create_dir_all(disk.path("downloads")).unwrap();
    let pieces = ["cd1", "cd2", "cd3"].map(|piece| {
        let path = disk.path(format!("downloads/Heat.1995.{piece}.mkv"));
        std::fs::write(&path, piece).unwrap();
        DownloadFile { path, bytes: 3 }
    });
    (disk.client).complete(&ClientDownloadId::new("fake-1"), pieces.into());
    disk.tick().await;
    let (now_is, steps) = disk.job(&disk.engine, &job).await;
    assert_eq!(now_is.state, JobState::Succeeded, "{steps:#?}");
    assert!(!disk.path(HELD).exists(), "removed");
    assert_eq!(files(&disk.path("films/Heat (1995)")).len(), 3);
    assert_eq!(placer.placed.load(Ordering::Relaxed), 3, "once each");
}

/// The real Placer, counting its calls.
#[derive(Default)]
struct Counting(AtomicUsize);

impl Placer for Counting {
    fn place_file(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
        retire: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        self.0.fetch_add(1, Ordering::Relaxed);
        FilePlacer.place_file(source, destination, job, methods, retire)
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        FilePlacer.probe(dir)
    }
}

/// An upgrade deletes the file the last look at the disk found, and another film is placed before
/// that look is 30 seconds old: it is written once.
#[tokio::test(start_paused = true)]
async fn a_film_placed_right_after_an_upgrade_is_copied_once() {
    let placer = Arc::new(Counting::default());
    let disk = Disk::placing(placer.clone()).await;
    disk.downloading().await;
    disk.completes().await;
    assert!(!disk.path(HELD).exists(), "replaced");
    assert_eq!(placer.0.load(Ordering::Relaxed), 1, "the upgrade");

    let (heat, _) = disk.wanted_heat().await;
    let release = release_from("tracker", "Heat.1995.1080p.WEB-DL-GROUP");
    disk.feed.find(vec![release]);
    let job = disk.engine.search_title(heat).await.unwrap().remove(0);
    disk.engine.tick().await.unwrap();
    let path = disk.path("downloads/heat.mkv");
    std::fs::write(&path, b"another file").unwrap();
    let files = vec![DownloadFile { path, bytes: 12 }];
    (disk.client).complete(&ClientDownloadId::new("fake-2"), files);
    disk.tick().await;
    assert_eq!(disk.job_state(&job).await, JobState::Succeeded);
    assert_eq!(placer.0.load(Ordering::Relaxed), 2, "copied once");
}

/// With `films` not loaded, a Feed's Release for a Title there is passed over and noted, and a
/// search asked for is refused, while a Title in `more` gets its Release. The `search_again`
/// Schedule leaves the Title passed over alone until a scan finds the disk back, which starts no
/// search itself. It then queues one search, which waits until its Tracker has answered, and not
/// again.
#[tokio::test(start_paused = true)]
async fn a_title_passed_over_is_searched_again_once_its_disk_is_back() {
    let disk = Disk::new().await;
    let start = now();
    disk.engine.follow(start).await;
    let added = json!({"kind": "film", "name": "Heat", "year": 1995, "media_path_id": "more"});
    let more = disk.call("title_create", added).await;
    let more = serde_json::from_value(more["title"]["id"].clone()).unwrap();
    matched(&disk, more).await;
    disk.unmount(None);
    disk.age_looks(STANDS_TO_START.as_secs() + 1);

    let releases = [RELEASE, "Heat.1995.1080p.WEB-DL-GROUP"];
    let releases: Vec<Release> = releases.map(|name| release_from("tracker", name)).into();
    disk.feed.publish(releases.clone());
    disk.run(start + 60).await;
    disk.tick().await;
    assert_eq!(disk.taken(), ["Heat.1995.1080p.WEB-DL-GROUP"]);
    let search = json!({ "title_id": disk.title_id });
    let flagged = json!(["search_again"]);
    assert_eq!(disk.flags().await, flagged);
    let noted = "SELECT count(*) FROM feed_reject WHERE json_extract(body, '$.not_loaded')";
    assert_eq!(disk.count(noted).await, 1, "the release passed over");
    let asked = disk.call("title_search", search.clone()).await;
    assert_eq!(asked["not_searched"], "not_loaded", "{asked}");
    assert_eq!(disk.search_again().await, 0, "not loaded");
    assert_eq!(disk.flags().await, flagged, "not loaded");

    disk.mount();
    disk.feed.find(releases);
    disk.scanned().await;
    assert_eq!(disk.feed.searches(), 0, "a scan searches nothing");
    *disk.feed.down.lock().unwrap() = true;
    for (run, queued) in [(1, 1), (2, 0)] {
        assert_eq!(disk.search_again().await, queued, "down: {run}");
        disk.tick().await;
        assert_eq!(disk.flags().await, flagged, "down: {run}");
    }
    *disk.feed.down.lock().unwrap() = false;
    tokio::time::advance(std::time::Duration::from_secs(601)).await;
    assert_eq!(disk.search_again().await, 0, "answers");
    disk.tick().await;
    assert!(disk.taken().contains(&RELEASE.to_owned()));
    assert_eq!(disk.flags().await, Value::Null, "answered");
    assert_eq!(disk.search_again().await, 0, "not again");
}

/// The Want `title_create` made, matched and missing.
async fn matched(rig: &Rig, title_id: TitleId) {
    rig.store
        .call(move |c| {
            c.execute(
                "UPDATE title SET body = json_set(body, '$.ids.tmdb_id', json(?2)) WHERE id = ?1",
                (&title_id, common::matched_id().to_string()),
            )?;
            c.execute(
                "UPDATE want SET body = json_set(body, '$.matched_at', '2026-12-11T00:00:00Z')
                 WHERE title_id = ?1",
                [&title_id],
            )?;
            let part: PartId = want::film_part(c, &title_id)?;
            want::set_part_state(c, &part, PartState::Missing)
        })
        .await
        .unwrap();
}

/// A download starts on an answer up to an hour old, so no sleeping disk is woken for one, and
/// the worker's rounds look at no disk while every Media path is loaded.
#[tokio::test(start_paused = true)]
async fn a_disk_is_looked_at_only_when_an_answer_is_needed() {
    let disk = Disk::new().await;
    disk.downloading().await;

    disk.unmount(None);
    disk.age_looks(STANDS_TO_START.as_secs() - 60);
    disk.work(30).await;
    assert_eq!(disk.not_loaded().await, 0, "nobody asked");
    let (heat, _) = disk.wanted_heat().await;
    let search = || disk.engine.search_title(heat.clone());
    assert_eq!(search().await.unwrap().len(), 1, "within the hour");

    disk.age_looks(120);
    let refused = search().await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict, "{refused:?}");
    assert_eq!(disk.not_loaded().await, 1);
}

/// Every file deleted by hand reads as a disk not mounted until a person says the files are
/// gone; the Media path is then loaded, and takes downloads again.
#[tokio::test(start_paused = true)]
async fn a_library_really_deleted_waits_for_a_person_to_say_so() {
    let disk = Disk::new().await;
    disk.unmount(None);
    let films = MediaPathId::new("films");
    let scan = |confirm_gone: bool| {
        let input = LibraryScanInput {
            media_path_id: Some(films.clone()),
            confirm_gone,
            ..Default::default()
        };
        let scan = disk.engine.library_scan();
        async move { scan.scan(input).await }
    };
    let (heat, _) = disk.wanted_heat().await;
    let refused = scan(false).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Unavailable, "{refused:?}");
    disk.engine.search_title(heat.clone()).await.unwrap_err();

    let scanned = scan(true).await.unwrap();
    assert_eq!(scanned.media_paths[&films].gone, 1);
    assert_eq!(disk.not_loaded().await, 0);
    assert_eq!(disk.engine.search_title(heat).await.unwrap().len(), 1);
}
