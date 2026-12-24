//! A Media path that is not loaded, its disk not mounted: nothing is placed, deleted or
//! downloaded there, and it all goes on by itself once the disk is back (BEHAVIORS.md 8.4).
#![allow(
    clippy::unwrap_used,
    clippy::disallowed_methods,
    reason = "tests set up and remove their own files"
)]

use crate::common;

use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{JobId, MediaPathId, PartId, TitleId};
use bowerbird_core::plugin::{
    ClientDownloadId, DestinationPath, DownloadFile, Placed, PlacementMethod, Placer, Retire,
    SourcePath, StorageProbe,
};
use bowerbird_core::{ErrorKind, OperationError, PartState, Release, WarningKind};
use bowerbird_engine::{Job, JobState};
use bowerbird_files::placer::FilePlacer;
use bowerbird_library::{LibraryScanInput, STANDS_TO_START};
use bowerbird_wants::want;
use common::{Rig, World, levels, now, release_from};
use futures::future::BoxFuture;
use serde_json::json;

const HELD: &str = "films/Dune (2021)/Dune (2021) [WEBDL-720p].mkv";
const PLACED: &str = "films/Dune (2021)/Dune (2021) [WEBDL-1080p].mkv";
const RELEASE: &str = "Dune.2021.1080p.WEB-DL-GROUP";
const HD: &str = r#"{"source":"web_dl","resolution":"720p","modifier":null}"#;

/// Media paths `films`, taking every Title, and `more`; a film held at 720p at [`HELD`].
struct Disk {
    rig: Rig,
    feed: Arc<FakeFeed>,
    title_id: TitleId,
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
        let mut world = World::with_media_paths(|dir| {
            vec![("films", dir.join("films")), ("more", dir.join("more"))]
        });
        world.storage.delete_files_of_removed_titles = true;
        let feed = FakeFeed::new(true);
        let up = json!({ "up": levels(&["1080p", "720p"]) });
        let rig = Rig::with(world, up, |plugins| {
            plugins.indexers = common::indexers(vec![("tracker", feed.clone())]);
            plugins.placer = placer;
        });
        let (want, part) = rig
            .matched_film("Dune", 2021, "up", PartState::Available, None)
            .await;
        let disk = Self {
            rig,
            feed,
            title_id: want.title.id,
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

    /// Ten minutes go by, the worker looks again, and it works for half a minute.
    async fn ten_minutes(&self) {
        tokio::time::advance(Duration::from_secs(601)).await;
        self.engine.look_again().await.unwrap();
        self.work(30).await;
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
/// entry in it or none, no delete is let through, and the Job waits under one Warning. Looked at
/// again ten minutes after the disk is back, with no scan due, the Warning closes and the
/// file is placed.
#[tokio::test(start_paused = true)]
async fn a_finished_download_waits_for_the_disk_and_is_placed_once_it_is_back() {
    for left in [None, Some("stray.txt")] {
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
        let input = json!({ "title_id": disk.title_id });
        let refused = disk.try_call("title_remove", input).await.unwrap_err();
        assert_eq!(refused.kind, ErrorKind::Conflict, "{left:?}: {refused:?}");
        disk.ten_minutes().await;
        disk.tick().await;
        let (now_is, steps) = disk.job(&disk.engine, &job).await;
        assert_eq!(now_is.state, JobState::Running, "{left:?}: {steps:#?}");
        assert_eq!(disk.not_loaded().await, 1, "{left:?}: still away");

        disk.mount();
        disk.engine.look_again().await.unwrap();
        assert_eq!(disk.not_loaded().await, 1, "{left:?}: looked just now");
        disk.ten_minutes().await;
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
    fn place(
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
        FilePlacer.place(source, destination, job, methods, retire)
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        FilePlacer.probe(dir)
    }
}

/// The answer from before the copy is seconds old, yet the disk is looked at again before the
/// file takes its final name: it takes none, the held file is not replaced, and the Job waits.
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
        disk.ten_minutes().await;
        disk.tick().await;
        assert_eq!(
            disk.job_state(&job).await,
            JobState::Succeeded,
            "{before_copy}"
        );
    }
}

/// With `films` not loaded, a Feed's Release for a Title there is passed over and noted, and a
/// search asked for is refused, while a Title in `more` gets its Release. Once the disk is back
/// the Title passed over is searched for once, and not again.
#[tokio::test(start_paused = true)]
async fn a_title_passed_over_is_searched_once_when_its_disk_is_back() {
    let disk = Disk::new().await;
    let start = now();
    disk.engine.follow(start).await;
    let added = json!({"kind": "film", "name": "Heat", "year": 1995, "media_path_id": "more"});
    let more = disk.call("want_add", added).await;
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
    let title = disk.call("title_get", search.clone()).await;
    assert_eq!(title["flags"], json!(["search_when_loaded"]), "{title:#}");
    let noted = "SELECT count(*) FROM feed_reject WHERE json_extract(body, '$.not_loaded')";
    assert_eq!(disk.count(noted).await, 1, "the Release passed over");
    let asked = disk.call("want_search", search.clone()).await;
    assert_eq!(asked["not_searched"], "not_loaded", "{asked}");
    assert_eq!(disk.feed.searches(), 0);

    disk.mount();
    disk.feed.find(releases);
    disk.ten_minutes().await;
    assert_eq!(disk.feed.searches(), 1, "searched once");
    disk.tick().await;
    assert!(disk.taken().contains(&RELEASE.to_owned()));
    disk.ten_minutes().await;
    assert_eq!(disk.feed.searches(), 1, "not again");
}

/// The Want `want_add` made, matched and missing.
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
    disk.ten_minutes().await;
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
