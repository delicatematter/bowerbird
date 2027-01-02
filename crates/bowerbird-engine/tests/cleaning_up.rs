//! What Cleanup deletes, when, and what it never does (BEHAVIORS.md 5.56), on real files in a temp
//! folder. Each test compares every file of the Library before and after.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(clippy::disallowed_methods, reason = "tests set up their own files")]

use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{JobId, TitleId};
use bowerbird_core::plugin::{
    ClientDownloadId, DestinationPath, DownloadFile, Placed, PlacedAs, PlacementMethod, Placer,
    SourcePath, StorageProbe, TrackerProtocol,
};
use bowerbird_core::{
    Announced, Kind, Mode, Nudge, OperationError, PartState, Release, Size, SizePer,
};
use bowerbird_engine::CleanupSettings;
use bowerbird_library::LiveLibrary;
use bowerbird_library::placer::FilePlacer;
use bowerbird_titles::want;
use futures::future::BoxFuture;
use serde_json::{Value, json};

use crate::common::{self, Rig, World, hd, now, release_from};

const DAY: i64 = 86_400;

/// Real disks of a made-up size: what is free on one is its size less the files in its folders,
/// a file with two names there counted once. A folder inside another's is a disk mounted there.
struct Disks(Mutex<Vec<Disk>>);

#[derive(Default)]
struct Disk {
    folders: Vec<PathBuf>,
    /// `None` when it cannot be read.
    bytes: Option<u64>,
    /// The files whose bytes are taken, by inode, on a disk that gives the room of a delete back
    /// only once it is settled, as btrfs does.
    late: Option<BTreeMap<u64, u64>>,
}

impl Disks {
    fn set(&self, disk: usize, bytes: impl Into<Option<u64>>) {
        self.0.lock().unwrap()[disk].bytes = bytes.into();
    }

    fn of(&self, path: &Path) -> Option<usize> {
        disk_of(&self.0.lock().unwrap(), path)
    }

    /// Every disk gives the room of a delete back late.
    fn late(&self) {
        for disk in &mut *self.0.lock().unwrap() {
            disk.late = Some(BTreeMap::new());
        }
    }
}

fn disk_of(disks: &[Disk], path: &Path) -> Option<usize> {
    let depth = |disk: &Disk| {
        (disk.folders.iter())
            .filter(|at| path.starts_with(at))
            .map(|at| at.iter().count())
            .max()
    };
    (disks.iter().enumerate())
        .filter_map(|(n, disk)| Some((depth(disk)?, n)))
        .max()
        .map(|(_, n)| n)
}

/// The bytes of each file on disk `at`, by inode.
fn files_on(disks: &[Disk], at: usize) -> BTreeMap<u64, u64> {
    let mut files = BTreeMap::new();
    for folder in &disks[at].folders {
        files_in(folder, &mut files);
    }
    files.retain(|path, _| disk_of(disks, path) == Some(at));
    files.into_values().collect()
}

fn files_in(folder: &Path, all: &mut BTreeMap<PathBuf, (u64, u64)>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten() {
        let path = entry.unwrap().path();
        let metadata = std::fs::symlink_metadata(&path).unwrap();
        if metadata.is_dir() {
            files_in(&path, all);
        } else {
            all.insert(path, (metadata.ino(), metadata.len()));
        }
    }
}

impl Placer for Disks {
    fn write_placing(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        let bytes = std::fs::metadata(source.as_path()).unwrap().len();
        if self.free_bytes(destination.as_path()).unwrap() >= bytes {
            return FilePlacer.write_placing(source, destination, job, methods);
        }
        let error = bowerbird_library::placer::PlacementError::Method {
            method: PlacementMethod::Copy,
            source: std::io::ErrorKind::StorageFull.into(),
        };
        Box::pin(std::future::ready(Err(error.into())))
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        FilePlacer.probe(dir)
    }

    fn check_copy(
        &self,
        from: PathBuf,
        into: PathBuf,
    ) -> BoxFuture<'_, Result<PlacedAs, OperationError>> {
        let placed = if self.of(&from) == self.of(&into) {
            PlacedAs::HardLink
        } else {
            PlacedAs::Copy
        };
        Box::pin(std::future::ready(Ok(placed)))
    }

    fn free_bytes(&self, dir: &Path) -> Option<u64> {
        let at = self.of(dir)?;
        let mut disks = self.0.lock().unwrap();
        let mut files = files_on(&disks, at);
        if let Some(late) = &mut disks[at].late {
            late.append(&mut files);
            files = late.clone();
        }
        Some(disks[at].bytes?.saturating_sub(files.values().sum()))
    }

    fn settle(&self, dir: &Path) {
        let Some(at) = self.of(dir) else {
            return;
        };
        let mut disks = self.0.lock().unwrap();
        let files = files_on(&disks, at);
        if let Some(late) = &mut disks[at].late {
            *late = files;
        }
    }
}

/// `films` and `downloads` on disk 0, `shows` on disk 1, both with plenty free until a test says
/// otherwise. Room is needed under 100 bytes free, and 1,000 may go in a day.
struct Shelf {
    rig: Rig,
    disks: Arc<Disks>,
    tracker: Arc<FakeFeed>,
}

const FILMS: usize = 0;
const SHOWS: usize = 1;

impl std::ops::Deref for Shelf {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

const DUNE: &str = "Dune.2021.1080p.WEB-DL-GROUP";

fn dune(bytes: u64) -> Release {
    Release {
        bytes: Some(bytes),
        ..release_from("tracker", DUNE)
    }
}

fn limits(below: u64, at_most: &str) -> CleanupSettings {
    CleanupSettings {
        free_space_below: Size::from_bytes(below),
        delete_at_most: at_most.parse::<SizePer>().unwrap(),
        ..CleanupSettings::default()
    }
}

impl Shelf {
    fn new() -> Self {
        Self::over(vec![], limits(100, "1000B/d"))
    }

    fn over(found: Vec<Release>, cleanup: CleanupSettings) -> Self {
        let mut world = World::with_media_paths(|dir| {
            vec![("films", dir.join("films")), ("shows", dir.join("shows"))]
        });
        let paths = ["films", "shows"].map(|id| (id, world.path(id)));
        let mut items = (*common::library(&paths)).clone();
        for library in items.values_mut() {
            library.media_paths[0].shows = false;
            library.media_paths[1].shows = true;
        }
        world.live_library = LiveLibrary::new(tokio::sync::watch::channel(Arc::new(items)).1);
        world.cleanup = cleanup;
        std::fs::create_dir_all(world.path("downloads")).unwrap();
        let disks = Arc::new(Disks(Mutex::new(vec![
            Disk {
                folders: vec![world.path("films"), world.path("downloads")],
                bytes: Some(1_000_000),
                ..Disk::default()
            },
            Disk {
                folders: vec![world.path("shows")],
                bytes: Some(1_000_000),
                ..Disk::default()
            },
        ])));
        let tracker = FakeFeed::finding(found);
        let rig = Rig::with(world, hd(), |plugins| {
            let tracker = tracker.clone() as Arc<dyn TrackerProtocol>;
            plugins.trackers = common::trackers(vec![("tracker", tracker)]);
            plugins.placer = disks.clone();
        });
        Self {
            rig,
            disks,
            tracker,
        }
    }

    /// Puts each folder on the disk named, each disk with `free` bytes free.
    fn lay(&self, on: &[(&str, usize)], free: &[u64]) {
        let mut disks: Vec<Disk> = free.iter().map(|_| Disk::default()).collect();
        for (folder, disk) in on {
            disks[*disk].folders.push(self.path(folder));
        }
        for (at, free) in free.iter().enumerate() {
            let used: u64 = files_on(&disks, at).values().sum();
            disks[at].bytes = Some(used + free);
        }
        *self.disks.0.lock().unwrap() = disks;
    }

    /// Asks for Dune, whose one Release [`dune`] is.
    async fn ask_for_dune(&self) {
        self.engine.check_copies(true).await.unwrap();
        let state = PartState::Missing;
        let (want, _) = self.matched_film("Dune", 2021, "hd", state, None).await;
        self.engine.search(want.id).await.unwrap();
        self.tick().await;
    }

    fn restart_with(&mut self, mode: Mode, cleanup: CleanupSettings) {
        self.rig.world.mode = mode;
        self.rig.world.cleanup = cleanup;
        self.rig.restart();
    }

    /// `files`: season, number, path under `media_path`, bytes. A path given twice is one file.
    async fn hold(
        &self,
        title: &TitleId,
        media_path: &'static str,
        files: Vec<(Option<u32>, Option<u32>, String, usize)>,
        days: i64,
    ) {
        for (.., path, bytes) in &files {
            let file = self.path(media_path).join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, vec![7; *bytes]).unwrap();
        }
        let title = title.clone();
        let at = bowerbird_core::date::timestamp(now() - days * DAY);
        (self.store)
            .call(move |c| {
                let parts = want::parts(c, &title)?;
                for (season, number, path, bytes) in files {
                    let part = (parts.iter())
                        .find(|part| (part.season, part.number) == (season, number))
                        .unwrap();
                    want::set_part_state(c, &part.id, PartState::Available)?;
                    let quality = r#"{"resolution":"1080p","three_d":false,"interlaced":false}"#;
                    let bytes = bytes as u64;
                    let id = common::hold(c, &part.id, media_path, &path, bytes, quality)?;
                    c.execute(
                        "UPDATE media_file SET body = json_set(body, '$.arrived_at', ?2)
                         WHERE id = ?1",
                        (id, &at),
                    )?;
                }
                Ok(())
            })
            .await
            .unwrap();
    }

    /// A held film of `bytes`, added `days` ago.
    async fn film(&self, name: &str, bytes: usize, days: i64) -> TitleId {
        let state = PartState::Missing;
        let (want, _) = self.matched_film(name, 2001, "hd", state, None).await;
        let path = format!("{name} (2001)/{name}.mkv");
        self.hold(
            &want.title.id,
            "films",
            vec![(None, None, path, bytes)],
            days,
        )
        .await;
        want.title.id
    }

    /// A show of `seasons`: number, the bytes of each episode, days since added.
    async fn show(&self, name: &str, seasons: &[(u32, &[usize], i64)]) -> TitleId {
        let episodes: Vec<(u32, u32)> = (seasons.iter())
            .flat_map(|(season, files, _)| (1..).zip(*files).map(|(n, _)| (*season, n)))
            .collect();
        let want = self.matched_show(name, 2002, "hd", &episodes, None).await;
        for (season, files, days) in seasons {
            let files = (1..).zip(*files).map(|(n, bytes)| {
                let path =
                    format!("{name} (2002)/Season {season:02}/{name} S{season:02}E{n:02}.mkv");
                (Some(*season), Some(n), path, *bytes)
            });
            let files = files.collect();
            self.hold(&want.title.id, "shows", files, *days).await;
        }
        want.title.id
    }

    /// Marks every film and season there is, and approves none.
    async fn mark(&self) {
        self.automate(
            "films",
            json!({"name": "Films", "triggers": ["title.enumerated"],
                "code": "fn run(event) { if event.title.kind == \"film\" { [cleanup_mark()] } else { [] } }"}),
        )
        .await;
        self.automate(
            "seasons",
            json!({"name": "Seasons", "triggers": ["season.enumerated"],
                "code": "fn run(event) { [cleanup_mark()] }"}),
        )
        .await;
        self.engine.enumerate().await.unwrap();
    }

    /// Marks every film, show and season there is.
    async fn mark_whole(&self) {
        self.automate(
            "shows",
            json!({"name": "Shows", "triggers": ["title.enumerated"],
                "code": "fn run(event) { [cleanup_mark()] }"}),
        )
        .await;
        self.mark().await;
    }

    async fn approve(&self, title: &TitleId, season: Option<u32>) {
        let input = json!({"title_id": title, "season": season});
        self.call("cleanup_approve", input).await;
    }

    /// Marks and approves every film and season there is.
    async fn approve_all(&self) {
        self.mark().await;
        for row in self.listed().await {
            let title = title_of(&row);
            let season = row["season"].as_u64().map(|n| u32::try_from(n).unwrap());
            self.approve(&title, season).await;
        }
    }

    async fn listed(&self) -> Vec<Value> {
        let listed = self.call("cleanup_list", json!({})).await;
        listed["items"].as_array().unwrap().clone()
    }

    /// Why each approved row still stands, by its Title's name and season.
    async fn passed(&self) -> Vec<(String, Option<u64>, Option<String>)> {
        (self.listed().await.into_iter())
            .map(|row| {
                (
                    row["title"]["name"].as_str().unwrap().to_owned(),
                    row["season"].as_u64(),
                    row["not_deleted"].as_str().map(str::to_owned),
                )
            })
            .collect()
    }

    /// One look and what its Task does.
    async fn look(&self) {
        self.engine.clean_up().await.unwrap();
        self.engine.run_tasks().await;
    }

    /// Looks until one deletes nothing. How many Tasks ran.
    async fn settle(&self) -> i64 {
        for _ in 0..200 {
            let before = self.tasks().await;
            self.look().await;
            if self.tasks().await == before {
                return before;
            }
        }
        panic!("the looks never end");
    }

    async fn tasks(&self) -> i64 {
        self.count(
            "SELECT count(*) FROM task WHERE json_extract(body, '$.change.kind') LIKE '%.clean_up'",
        )
        .await
    }

    /// Every file of the Library and the download folder.
    fn files(&self) -> BTreeSet<String> {
        let mut files = BTreeMap::new();
        for folder in ["films", "shows", "downloads"] {
            files_in(&self.path(folder), &mut files);
        }
        let root = self.path("");
        (files.into_keys())
            .map(|path| path.strip_prefix(&root).unwrap().display().to_string())
            .collect()
    }

    /// The file names gone since `before`.
    fn gone(&self, before: &BTreeSet<String>) -> Vec<String> {
        let now = self.files();
        assert!(now.is_subset(before), "nothing is written: {now:?}");
        (before.difference(&now))
            .map(|path| path.rsplit('/').next().unwrap().replace(".mkv", ""))
            .collect()
    }

    /// Names and payloads of the Events `like`, in order.
    async fn events(&self, like: &'static str) -> Vec<(String, Value)> {
        (self.store)
            .call(move |c| {
                let mut rows =
                    c.prepare("SELECT name, payload FROM event WHERE name LIKE ?1 ORDER BY seq")?;
                let rows =
                    rows.query_map([like], |row| Ok((row.get(0)?, row.get::<_, String>(1)?)))?;
                let mut all = Vec::new();
                for row in rows {
                    let (name, payload) = row?;
                    all.push((name, serde_json::from_str(&payload)?));
                }
                Ok(all)
            })
            .await
            .unwrap()
    }

    /// `title_read`, None once removed.
    async fn is_removed(&self, title: &TitleId) -> bool {
        let title = title.clone();
        (self.store)
            .call(move |c| Ok(want::title(c, &title)?.removed))
            .await
            .unwrap()
    }

    /// `(season, wanted)` of a show, and whether its new episodes are.
    async fn wanted(&self, title: &TitleId) -> (Vec<u64>, bool) {
        let got = self.call("title_read", json!({"title_id": title})).await;
        let seasons = (got["seasons"].as_array().unwrap().iter())
            .filter(|season| season["wanted"].as_bool().unwrap())
            .map(|season| season["season"].as_u64().unwrap())
            .collect();
        let title = title.clone();
        let want = (self.store)
            .call(move |c| want::of_title(c, &title))
            .await
            .unwrap();
        (seasons, want.is_some_and(|want| want.scope.future))
    }

    /// `then` runs inside the delete's own transaction: at `INSERT` once every check is made and
    /// before a file goes, at `UPDATE` once they went. `false` fails it, as a stop there does.
    async fn at(&self, write: &'static str, then: impl Fn() -> bool + Send + 'static) {
        (self.store)
            .call(move |c| {
                let flags = rusqlite::functions::FunctionFlags::SQLITE_UTF8;
                c.create_scalar_function(format!("at_{write}").as_str(), 0, flags, move |_| {
                    let stopped = rusqlite::Error::UserFunctionError("stopped".into());
                    if then() { Ok(0) } else { Err(stopped) }
                })?;
                c.execute_batch(&format!(
                    "CREATE TEMP TRIGGER on_{write} AFTER {write} ON main.cleanup_deleted
                     BEGIN SELECT at_{write}(); END"
                ))?;
                Ok(())
            })
            .await
            .unwrap();
    }

    async fn as_before(&self) {
        (self.store)
            .call(|c| {
                let drop = "DROP TRIGGER IF EXISTS on_INSERT; DROP TRIGGER IF EXISTS on_UPDATE;";
                Ok(c.execute_batch(drop)?)
            })
            .await
            .unwrap();
    }

    /// The show's one file of season 1 is its season 2 as well.
    async fn one_file_of_both(&self, show: &TitleId, name: &str) {
        std::fs::remove_file(self.path("shows/Harbor (2002)/Season 02/Harbor S02E01.mkv")).unwrap();
        (self.store)
            .call(|c| {
                let sql =
                    "DELETE FROM media_file WHERE json_extract(body, '$.path') LIKE '%S02E01%'";
                assert_eq!(c.execute(sql, [])?, 1, "one row is changed");
                Ok(())
            })
            .await
            .unwrap();
        let path = format!("Harbor (2002)/Season 01/{name}.mkv");
        self.hold(show, "shows", vec![(Some(2), Some(1), path, 10)], 1)
            .await;
    }

    /// A Download of the show's `season` that moves into the Library.
    async fn moving_in(&self, title: &TitleId, season: u32) {
        let state = PartState::Missing;
        let (want, _) = self.matched_film("Carrier", 2003, "hd", state, None).await;
        self.engine.search(want.id).await.unwrap();
        let release = release_from("tracker", "Harbor.S01E01.1080p.WEB-DL-GRP");
        let body = json!({"stage": "process", "client_download_id": "hash", "release": release,
            "title_id": title});
        let title = title.clone();
        (self.store)
            .call(move |c| {
                let part = (want::parts(c, &title)?.into_iter())
                    .find(|part| part.season == Some(season))
                    .unwrap();
                let sql = "UPDATE job SET title_id = ?2, body = json_patch(body, ?1)";
                assert_eq!(c.execute(sql, (body.to_string(), &title))?, 1, "one job");
                c.execute("UPDATE job_part SET part_id = ?1", [&part.id])?;
                Ok(())
            })
            .await
            .unwrap();
    }
}

fn title_of(row: &Value) -> TitleId {
    serde_json::from_value(row["title"]["id"].clone()).unwrap()
}

fn may_write(folder: &Path, may: bool) {
    let mode = if may { 0o755 } else { 0o555 };
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// Enough room: nothing goes. Under the setting: the first added, one at a time, until there is
/// enough on that disk; a film on a disk with room is not touched.
#[tokio::test]
async fn only_what_room_is_needed_for_goes_and_the_first_added_first() {
    let shelf = Shelf::new();
    shelf.film("Newest", 50, 1).await;
    shelf.film("Oldest", 50, 30).await;
    shelf.film("Middle", 50, 20).await;
    shelf.show("Elsewhere", &[(1, &[50], 90)]).await;
    shelf.approve_all().await;
    let before = shelf.files();

    // 150 used: exactly 100 free is enough.
    shelf.disks.set(FILMS, 250);
    assert_eq!(shelf.settle().await, 0);
    assert!(shelf.gone(&before).is_empty(), "enough room");

    shelf.disks.set(FILMS, 249);
    assert_eq!(shelf.settle().await, 1);
    assert_eq!(shelf.gone(&before), ["Oldest"]);

    shelf.disks.set(FILMS, 160);
    shelf.settle().await;
    assert_eq!(shelf.gone(&before), ["Middle", "Oldest"]);
    let folder = |name| shelf.path("films").join(name).exists();
    let folders = ["Newest (2001)", "Middle (2001)", "Oldest (2001)"].map(folder);
    assert_eq!(folders, [true, false, false], "the empty folders");
    let events = shelf.events("%.cleaned_up").await;
    assert_eq!(events.len(), 2);
    let (name, event) = &events[0];
    assert_eq!(name, "title.cleaned_up");
    assert_eq!(event["title"]["name"], "Oldest");
    assert_eq!(
        (&event["bytes"], &event["reason"]),
        (&json!(50), &json!("low_space"))
    );
    assert_eq!(event["files"].as_array().unwrap().len(), 1);
    assert_eq!(shelf.passed().await.len(), 2, "what stays is listed on");
}

/// Marked is not approved, and kept is neither: with no room at all, only what is approved goes.
#[tokio::test]
async fn nothing_goes_that_is_not_approved_or_is_kept() {
    let shelf = Shelf::new();
    let approved = shelf.film("Approved", 10, 5).await;
    shelf.film("Marked", 10, 50).await;
    let kept = shelf.film("Kept", 10, 60).await;
    let show = shelf
        .show("Harbor", &[(1, &[10], 70), (2, &[10], 80), (3, &[10], 90)])
        .await;
    shelf.mark().await;
    shelf.film("Never marked", 10, 99).await;
    for title in [&approved, &kept] {
        shelf.approve(title, None).await;
    }
    shelf.approve(&show, Some(1)).await;
    shelf.approve(&show, Some(2)).await;
    let keep = json!({"title_id": kept, "keep": true});
    shelf.call("title_update", keep).await;
    let keep = json!({"title_id": show, "seasons_kept": [2]});
    shelf.call("title_update", keep).await;
    let before = shelf.files();
    shelf.disks.set(FILMS, 0);
    shelf.disks.set(SHOWS, 0);
    shelf.settle().await;
    assert_eq!(shelf.gone(&before), ["Approved", "Harbor S01E01"]);
}

/// Season 0 goes as any other, and the timer's approval is a person's. A Keep on the whole show
/// holds over what was approved of its seasons.
#[tokio::test]
async fn the_timer_approves_and_a_kept_show_keeps_every_season() {
    let shelf = Shelf::new();
    let seasons: &[(u32, &[usize], i64)] = &[(0, &[10], 90), (1, &[10], 80)];
    shelf.show("Harbor", seasons).await;
    let kept = shelf.show("Kept", seasons).await;
    shelf.mark_whole().await;
    for season in [0, 1] {
        shelf.approve(&kept, Some(season)).await;
    }
    let keep = json!({"title_id": kept, "keep": true});
    shelf.call("title_update", keep).await;
    shelf.disks.set(SHOWS, 0);
    let before = shelf.files();
    shelf.engine.approve_marks().await.unwrap();
    assert_eq!(shelf.settle().await, 0, "its day has not come");
    (shelf.store)
        .call(|c| {
            let at = bowerbird_core::date::timestamp(now() - 14 * DAY);
            let sql = "UPDATE cleanup SET body = json_set(body, '$.marked_at', ?1)
                WHERE json_extract(body, '$.marked_at') IS NOT NULL";
            assert!(c.execute(sql, [at])? > 0);
            Ok(())
        })
        .await
        .unwrap();
    shelf.engine.approve_marks().await.unwrap();
    shelf.settle().await;
    assert_eq!(shelf.gone(&before), ["Harbor S00E01", "Harbor S01E01"]);
}

/// A download moving in for season 2 holds back season 2 alone.
#[tokio::test]
async fn a_download_of_another_season_holds_nothing_back() {
    let shelf = Shelf::new();
    let show = shelf
        .show("Harbor", &[(1, &[10], 90), (2, &[10], 95)])
        .await;
    shelf.approve_all().await;
    shelf.moving_in(&show, 2).await;
    shelf.disks.set(SHOWS, 0);
    let before = shelf.files();
    shelf.settle().await;
    assert_eq!(shelf.gone(&before), ["Harbor S01E01"]);
}

/// The whole show's mark, and one season of it kept.
#[tokio::test]
async fn a_kept_season_stays_when_its_whole_show_is_approved() {
    let shelf = Shelf::new();
    let show = shelf
        .show(
            "Harbor",
            &[(1, &[10, 10], 70), (2, &[10], 80), (3, &[10], 90)],
        )
        .await;
    shelf.mark_whole().await;
    shelf.approve(&show, None).await;
    let keep = json!({"title_id": show, "seasons_kept": [2]});
    shelf.call("title_update", keep).await;
    let before = shelf.files();
    shelf.disks.set(SHOWS, 0);
    assert_eq!(shelf.settle().await, 2, "season by season");
    let gone = ["Harbor S01E01", "Harbor S01E02", "Harbor S03E01"];
    assert_eq!(shelf.gone(&before), gone);
    assert_eq!(shelf.wanted(&show).await, (vec![2], false));
    assert!(!shelf.is_removed(&show).await);
    let order: Vec<_> = (shelf.events("season.cleaned_up").await.into_iter())
        .map(|(_, event)| event["season"].as_u64().unwrap())
        .collect();
    assert_eq!(order, [3, 1], "the season added first goes first");
}

/// The limit holds over looks and a restart, in bytes that went, and comes back after its day. A
/// season it does not cover stays whole, and one it does goes in its place.
#[tokio::test]
async fn never_more_than_the_limit_goes() {
    let mut shelf = Shelf::over(vec![], limits(100, "100B/d"));
    shelf.film("First", 60, 90).await;
    shelf.show("Harbor", &[(1, &[30, 30], 80)]).await;
    shelf.film("Larger than all of it", 101, 70).await;
    shelf.film("Fits", 40, 60).await;
    shelf.film("One too many", 1, 50).await;
    shelf.approve_all().await;
    let before = shelf.files();
    shelf.disks.set(FILMS, 0);
    shelf.disks.set(SHOWS, 0);
    shelf.settle().await;
    assert_eq!(shelf.gone(&before), ["First", "Fits"]);
    let why = |name: &str, season, why: &str| (name.to_owned(), season, Some(why.to_owned()));
    let passed = [
        why("Harbor", Some(1), "limit_reached"),
        why("Larger than all of it", None, "over_limit"),
        why("One too many", None, "limit_reached"),
    ];
    assert_eq!(shelf.passed().await, passed);
    let listed = shelf.call("cleanup_list", json!({})).await;
    let used = json!({"bytes": 100, "at_most": "100B/d"});
    assert_eq!(listed["limit"], used, "what they are held against");

    shelf.restart_with(Mode::Active, limits(100, "100B/d"));
    shelf.settle().await;
    assert_eq!(shelf.gone(&before).len(), 2, "a restart gives no more");

    let earlier = async |shelf: &Shelf, seconds: i64| {
        (shelf.store)
            .call(move |c| {
                let at = bowerbird_core::date::timestamp(now() - seconds);
                c.execute(
                    "UPDATE cleanup_deleted SET body = json_set(body, '$.at', ?1)",
                    [at],
                )?;
                Ok(())
            })
            .await
            .unwrap();
    };
    earlier(&shelf, DAY - 60).await;
    shelf.settle().await;
    assert_eq!(shelf.gone(&before).len(), 2, "still the same day");
    // A week's limit counts what a day's no longer does.
    earlier(&shelf, DAY).await;
    shelf.restart_with(Mode::Active, limits(100, "100B/w"));
    shelf.settle().await;
    assert_eq!(shelf.gone(&before).len(), 2, "the same week");
    shelf.restart_with(Mode::Active, limits(100, "100B/d"));
    shelf.settle().await;
    let gone = [
        "First",
        "Fits",
        "One too many",
        "Harbor S01E01",
        "Harbor S01E02",
    ];
    assert_eq!(shelf.gone(&before), gone);
}

/// A limit of nothing deletes nothing.
#[tokio::test]
async fn a_limit_of_0_deletes_nothing() {
    let shelf = Shelf::over(vec![], limits(100, "0B/d"));
    shelf.film("Stays", 1, 90).await;
    shelf.approve_all().await;
    let before = shelf.files();
    shelf.disks.set(FILMS, 0);
    assert_eq!(shelf.settle().await, 0);
    assert!(shelf.gone(&before).is_empty());
}

/// A file that still seeds has a second name, so its delete frees nothing. It counts to the limit,
/// the next one goes without a wait, and the download is not touched.
#[tokio::test]
async fn a_delete_that_frees_nothing_does_not_stop_the_next() {
    let shelf = Shelf::over(vec![], limits(100, "100B/d"));
    for (name, days) in [("One", 90), ("Two", 80), ("Three", 70)] {
        shelf.film(name, 50, days).await;
        let held = shelf.path(format!("films/{name} (2001)/{name}.mkv"));
        std::fs::hard_link(held, shelf.path(format!("downloads/{name}.mkv"))).unwrap();
    }
    shelf.approve_all().await;
    shelf.disks.set(FILMS, 200);
    let before = shelf.files();
    assert_eq!(shelf.settle().await, 2);
    assert_eq!(shelf.gone(&before), ["One", "Two"]);
    let left = shelf.files();
    for name in ["One", "Two", "Three"] {
        assert!(left.contains(&format!("downloads/{name}.mkv")), "{name}");
    }
    assert_eq!(shelf.disks.free_bytes(&shelf.path("films")), Some(50));
}

/// Free space that cannot be read is no reason to delete.
#[tokio::test]
async fn an_unread_disk_needs_no_room() {
    let shelf = Shelf::new();
    shelf.film("Stays", 50, 90).await;
    shelf.approve_all().await;
    let before = shelf.files();
    shelf.disks.set(FILMS, None);
    assert_eq!(shelf.settle().await, 0);
    assert!(shelf.gone(&before).is_empty());
    let why = Some("not_loaded".to_owned());
    assert_eq!(shelf.passed().await, [("Stays".to_owned(), None, why)]);
}

/// An open page hears that a row's reason came or went, and nothing while it stays.
#[tokio::test]
async fn a_changed_reason_is_told_to_open_pages() {
    let shelf = Shelf::over(vec![], limits(100, "10B/d"));
    shelf.film("Too large", 50, 90).await;
    shelf.approve_all().await;
    shelf.look().await;
    let mut nudges = shelf.store.bus().subscribe_nudges();
    let mut told = async |free: u64| {
        shelf.disks.set(FILMS, free);
        shelf.look().await;
        shelf.look().await;
        let mut told = 0;
        while let Ok(nudge) = nudges.try_recv() {
            told += u32::from(nudge == Nudge::Cleanup);
        }
        (told, shelf.passed().await[0].2.clone())
    };
    assert_eq!(told(60).await, (1, Some("over_limit".to_owned())));
    assert_eq!(told(1_000).await, (1, None));
}

/// Each way the files cannot all go now: nothing of the film or season goes, it stays approved,
/// the row says why, and what was added after it goes in its place.
#[tokio::test]
async fn what_cannot_go_stays_whole_and_the_next_goes() {
    const HELD: &str = "shows/Harbor (2002)/Season 01/Harbor S01E02.mkv";
    for why in [
        "not_loaded",
        "read_only",
        "changed",
        "shared",
        "refused",
        "not_found",
        "moving",
        "outside",
    ] {
        let shelf = Shelf::new();
        let files: &[usize] = if why == "shared" { &[10] } else { &[10, 10] };
        let show = shelf.show("Harbor", &[(1, files, 90), (2, &[10], 1)]).await;
        if why == "shared" {
            shelf.one_file_of_both(&show, "Harbor S01E01").await;
        }
        shelf.film("Next", 10, 50).await;
        shelf.mark().await;
        shelf.approve(&show, Some(1)).await;
        let next = shelf.listed().await;
        let next = next.iter().find(|row| row["season"].is_null()).unwrap();
        shelf.approve(&title_of(next), None).await;
        let season = shelf.path("shows/Harbor (2002)/Season 01");
        let aside = shelf.path("aside");
        match why {
            "not_loaded" => std::fs::rename(shelf.path("shows"), &aside).unwrap(),
            "read_only" => may_write(&season, false),
            "changed" => std::fs::write(shelf.path(HELD), [7; 11]).unwrap(),
            "refused" => {
                // Both are links to files that are not the Library's.
                std::fs::create_dir_all(&aside).unwrap();
                for n in 1..=2 {
                    let name = format!("Harbor S01E0{n}.mkv");
                    std::fs::rename(season.join(&name), aside.join(&name)).unwrap();
                    std::os::unix::fs::symlink(aside.join(&name), season.join(&name)).unwrap();
                }
            }
            // The season's folder is a link out of the Media path.
            "outside" => {
                std::fs::rename(&season, &aside).unwrap();
                std::os::unix::fs::symlink(&aside, &season).unwrap();
            }
            "not_found" => std::fs::rename(&season, &aside).unwrap(),
            "moving" => shelf.moving_in(&show, 1).await,
            _ => {}
        }
        shelf.disks.set(FILMS, 0);
        shelf.disks.set(SHOWS, 0);
        let before = shelf.files();
        shelf.settle().await;
        assert_eq!(shelf.gone(&before), ["Next"], "{why}");
        if aside.exists() && why != "not_loaded" {
            assert_eq!(std::fs::read_dir(&aside).unwrap().count(), 2, "{why}");
        }
        let said = if why == "outside" { "refused" } else { why };
        let row = ("Harbor".to_owned(), Some(1), Some(said.to_owned()));
        assert!(
            shelf.passed().await.contains(&row),
            "{why}: {:?}",
            shelf.passed().await
        );
        assert!(shelf.events("season.cleaned_up").await.is_empty(), "{why}");
        assert_eq!(shelf.tasks().await, 1, "{why}: only what can go is queued");

        // Put right, it goes at the next look.
        match why {
            "read_only" => may_write(&season, true),
            "not_loaded" => std::fs::rename(&aside, shelf.path("shows")).unwrap(),
            _ => continue,
        }
        shelf.age_looks(3600);
        shelf.settle().await;
        let left = shelf.files();
        assert!(
            !left.iter().any(|path| path.contains("S01")),
            "{why}: {left:?}"
        );
        assert!(
            left.iter().any(|path| path.contains("S02")),
            "{why}: {left:?}"
        );
    }
}

/// One of a season's two files also holds an episode of season 2: that one stays, the other goes.
#[tokio::test]
async fn a_file_another_season_needs_stays() {
    let shelf = Shelf::new();
    let show = shelf
        .show("Harbor", &[(1, &[10, 10], 90), (2, &[10], 1)])
        .await;
    shelf.one_file_of_both(&show, "Harbor S01E02").await;
    shelf.mark().await;
    shelf.approve(&show, Some(1)).await;
    shelf.disks.set(SHOWS, 0);
    let before = shelf.files();
    shelf.look().await;
    assert_eq!(shelf.gone(&before), ["Harbor S01E01"]);
    let (_, event) = shelf.events("season.cleaned_up").await.remove(0);
    assert_eq!(event["bytes"], 10);
    assert_eq!(event["kept"].as_array().unwrap().len(), 1, "{event}");
    assert!(!shelf.is_removed(&show).await);
}

/// Two Titles hold one file. By one path, it stays for both; by two names, one goes and the other
/// Title's stays, whole.
#[tokio::test]
async fn a_file_of_two_titles_stays() {
    for two_names in [false, true] {
        let shelf = Shelf::new();
        let one = shelf.film("One", 10, 90).await;
        let two = shelf.film("Two", 10, 80).await;
        let (from, to) = (
            shelf.path("films/One (2001)/One.mkv"),
            shelf.path("films/Two (2001)/Two.mkv"),
        );
        std::fs::remove_file(&to).unwrap();
        if two_names {
            std::fs::hard_link(&from, &to).unwrap();
        } else {
            let title = two.clone();
            (shelf.store)
                .call(move |c| {
                    c.execute(
                        "DELETE FROM media_file WHERE part_id IN
                             (SELECT id FROM part WHERE title_id = ?1)",
                        [&title],
                    )?;
                    Ok(())
                })
                .await
                .unwrap();
            let path = "One (2001)/One.mkv".to_owned();
            shelf
                .hold(&two, "films", vec![(None, None, path, 10)], 80)
                .await;
        }
        shelf.mark().await;
        shelf.approve(&one, None).await;
        shelf.disks.set(FILMS, 0);
        let before = shelf.files();
        shelf.settle().await;
        if two_names {
            assert_eq!(shelf.gone(&before), ["One"]);
            assert_eq!(std::fs::read(&to).unwrap(), [7; 10]);
        } else {
            assert!(shelf.gone(&before).is_empty());
            assert_eq!(shelf.passed().await[0].2.as_deref(), Some("refused"));
        }
    }
}

/// Between the look and its Task a person keeps it, or there is room again, or the file changes:
/// the Task judges again and deletes nothing.
#[tokio::test]
async fn the_task_judges_again() {
    for change in ["kept", "room", "changed", "limit", "shadow"] {
        let mut shelf = Shelf::new();
        let film = shelf.film("Dune", 10, 90).await;
        shelf.approve_all().await;
        shelf.disks.set(FILMS, 50);
        let before = shelf.files();
        shelf.engine.clean_up().await.unwrap();
        assert_eq!(shelf.tasks().await, 1, "{change}: queued");
        match change {
            "kept" => {
                let keep = json!({"title_id": film, "keep": true});
                shelf.call("title_update", keep).await;
            }
            "room" => shelf.disks.set(FILMS, 500),
            "changed" => std::fs::write(shelf.path("films/Dune (2001)/Dune.mkv"), [1; 9]).unwrap(),
            "limit" => shelf.restart_with(Mode::Active, limits(100, "9B/d")),
            _ => shelf.restart_with(Mode::Shadow, limits(100, "1000B/d")),
        }
        shelf.engine.run_tasks().await;
        assert!(shelf.gone(&before).is_empty(), "{change}");
        assert!(
            shelf.events("title.cleaned_up").await.is_empty(),
            "{change}"
        );
        assert!(!shelf.is_removed(&film).await, "{change}");
        // Refused in Shadow, as a move is.
        let ended = match change {
            "shadow" => "SELECT count(*) FROM task WHERE json_extract(body, '$.state') = 'failed'",
            _ => "SELECT count(*) FROM task WHERE json_extract(body, '$.state') = 'done'",
        };
        assert_eq!(shelf.count(ended).await, 1, "{change}: it ends");
    }
}

/// Two looks at once, and a look while its Task is still queued, delete one film.
#[tokio::test]
async fn two_looks_at_once_queue_one_delete() {
    let shelf = Shelf::new();
    shelf.film("One", 60, 90).await;
    shelf.film("Two", 60, 80).await;
    shelf.approve_all().await;
    shelf.disks.set(FILMS, 200);
    let before = shelf.files();
    let (one, two) = tokio::join!(shelf.engine.clean_up(), shelf.engine.clean_up());
    one.unwrap();
    two.unwrap();
    shelf.engine.clean_up().await.unwrap();
    assert_eq!(shelf.tasks().await, 1);
    tokio::join!(shelf.engine.run_tasks(), shelf.engine.run_tasks());
    shelf.settle().await;
    assert_eq!(shelf.gone(&before), ["One"]);
}

/// What is deleted is no longer wanted and nothing searches for it: a film, one season, and a
/// season under its show's mark with the show's new episodes.
#[tokio::test]
async fn what_is_deleted_is_no_longer_wanted() {
    let shelf = Shelf::new();
    let show = shelf
        .show("Harbor", &[(1, &[10], 90), (2, &[10], 80)])
        .await;
    shelf.mark().await;
    let keep = json!({"title_id": show, "seasons_kept": [2]});
    shelf.call("title_update", keep).await;
    shelf.approve(&show, Some(1)).await;
    // The mark wants nothing more; the delete says so again whatever changed since.
    let title = show.clone();
    (shelf.store)
        .call(move |c| {
            c.execute(
                "UPDATE want SET body = json_patch(body, ?2) WHERE title_id = ?1",
                (
                    &title,
                    serde_json::to_string(&bowerbird_core::Scope::default())?,
                ),
            )?;
            Ok(())
        })
        .await
        .unwrap();
    shelf.disks.set(SHOWS, 0);
    shelf.look().await;
    assert_eq!(shelf.wanted(&show).await, (vec![2], true));
    assert!(
        !shelf.is_removed(&show).await,
        "season 2 is wanted and held"
    );
    let jobs = shelf.jobs_made().await;
    shelf.rig.search_again().await;
    assert_eq!(shelf.jobs_made().await, jobs, "nothing looks for it");
    // Nor would an episode announced later be.
    let scope = (shelf.store)
        .call(move |c| Ok(want::of_title(c, &show)?.unwrap().scope))
        .await
        .unwrap();
    let wants = |season| scope.includes_season(Some(season), Announced::Before);
    assert!(!wants(1) && wants(2), "{scope:?}");
}

/// The last files gone and nothing more wanted: the Title is removed, as a person removes one,
/// with an Event by Bowerbird. In no other case. An ended show has no new episode to want.
#[tokio::test]
async fn a_title_left_empty_and_unwanted_is_removed() {
    let shelf = Shelf::new();
    let film = shelf.film("Dune", 10, 90).await;
    let whole = shelf.show("Whole", &[(1, &[10], 90), (2, &[10], 80)]).await;
    let part = shelf.show("Part", &[(1, &[10], 90), (2, &[10], 80)]).await;
    let later = shelf.show("Later", &[(1, &[10], 90)]).await;
    let ended = shelf.show("Ended", &[(1, &[10], 90)]).await;
    let ended_part = shelf
        .show("Ended part", &[(1, &[10], 90), (2, &[10], 80)])
        .await;
    for title in [ended.clone(), ended_part.clone()] {
        (shelf.store)
            .call(move |c| {
                let sql = "UPDATE title SET body = json_set(body, '$.status', 'ended')
                    WHERE id = ?1";
                assert_eq!(c.execute(sql, [&title])?, 1);
                Ok(())
            })
            .await
            .unwrap();
    }
    shelf.approve_all().await;
    let keep = json!({"title_id": ended_part, "seasons_kept": [2]});
    shelf.call("title_update", keep).await;
    let keep = json!({"title_id": part, "seasons_kept": [2]});
    shelf.call("title_update", keep).await;
    for (title, wanted) in [(&whole, false), (&later, true)] {
        let input = json!({"title_id": title, "new_episodes": wanted});
        shelf.call("title_update", input).await;
    }
    for title in [&ended, &ended_part] {
        assert!(shelf.wanted(title).await.1, "New episodes is stored on");
    }
    shelf.disks.set(FILMS, 0);
    shelf.disks.set(SHOWS, 0);
    shelf.settle().await;
    for (title, name, removed) in [
        (&ended, "an ended show", true),
        (&ended_part, "an ended show with a kept season", false),
        (&film, "a film", true),
        (&whole, "every season, new episodes off", true),
        (&part, "a season is kept", false),
        (&later, "new episodes are wanted", false),
    ] {
        assert_eq!(shelf.is_removed(title).await, removed, "{name}");
    }
    let events = shelf.events("title.removed").await;
    assert_eq!(events.len(), 3);
    for (_, event) in events {
        assert_eq!(event["by"], "bowerbird", "{event}");
        assert_eq!(
            event["files_deleted"], false,
            "its files are in the event before"
        );
    }
    // Remembered as a person's Remove is: no List asks for it again.
    let away = (shelf.store)
        .call(move |c| {
            let ids = want::title(c, &film)?.ids;
            let had = bowerbird_titles::listed::HadByIds::read(c)?;
            Ok(had.get(Kind::Film, &ids).is_some_and(|had| had.away))
        })
        .await
        .unwrap();
    assert!(away);
}

/// A person who deletes the files, or unticks the seasons, keeps the Title.
#[tokio::test]
async fn a_person_who_deletes_the_last_files_keeps_the_title() {
    let shelf = Shelf::new();
    let show = shelf.show("Harbor", &[(1, &[10], 90)]).await;
    let off = json!({"title_id": show, "new_episodes": false, "seasons_unwanted": [1], "seasons_deleted": [1]});
    shelf.call("title_update", off).await;
    shelf.disks.set(SHOWS, 0);
    shelf.settle().await;
    assert!(!shelf.is_removed(&show).await);
}

/// A Release waits for room, or a downloaded file has none: room is needed though the free space
/// is over the setting. What goes makes room, and the download goes on.
#[tokio::test]
async fn a_download_or_a_file_with_no_room_deletes_too() {
    let name = DUNE;
    // Once Old went, 60 bytes are free: room for a download of 60. A file that did not fit is
    // tried again only above what it needed.
    for (reason, listed, goes) in [
        ("no_room_for_download", 60, vec!["Old"]),
        ("no_room_to_place", 5, vec!["Newer", "Old"]),
    ] {
        let shelf = Shelf::over(vec![dune(listed)], limits(1, "1000B/d"));
        shelf.film("Old", 40, 90).await;
        shelf.film("Newer", 50, 10).await;
        shelf.show("Elsewhere", &[(1, &[50], 99)]).await;
        shelf.approve_all().await;
        shelf.disks.set(FILMS, 110);
        shelf.ask_for_dune().await;
        let before = shelf.files();
        if reason == "no_room_to_place" {
            assert_eq!(shelf.taken(), [name]);
            // Another disk's: placed as a copy.
            let path = shelf.path(format!("{name}.mkv"));
            std::fs::write(&path, vec![0; 60]).unwrap();
            let file = DownloadFile { path, bytes: 60 };
            (shelf.client).complete(&ClientDownloadId::new("fake-1"), vec![file]);
            shelf.tick().await;
        } else {
            assert!(shelf.taken().is_empty(), "no room for it");
        }
        shelf.settle().await;
        assert_eq!(shelf.gone(&before), goes, "{reason}");
        let (_, event) = shelf.events("title.cleaned_up").await.remove(0);
        assert_eq!(event["reason"], reason);
        shelf.engine.follow_room().await.unwrap();
        shelf.tick().await;
        if reason == "no_room_for_download" {
            assert_eq!(shelf.taken(), [name], "it starts");
        } else {
            assert!(
                shelf.live().await.iter().any(|path| path.contains("Dune")),
                "it is placed"
            );
        }
        assert_eq!(shelf.tracker.searches(), 1);
    }
}

/// In Shadow nothing is queued, deleted or removed, each approved row says that Shadow holds it
/// where room is needed, and Active then deletes with its whole limit.
#[tokio::test]
async fn in_shadow_nothing_is_deleted() {
    let mut shelf = Shelf::over(vec![], limits(100, "20B/d"));
    let film = shelf.film("One", 10, 90).await;
    shelf.show("Harbor", &[(1, &[10], 80)]).await;
    shelf.approve_all().await;
    shelf.disks.set(FILMS, 0);
    shelf.disks.set(SHOWS, 0);
    shelf.restart_with(Mode::Shadow, limits(100, "20B/d"));
    let before = shelf.files();
    assert_eq!(shelf.settle().await, 0);
    assert!(shelf.gone(&before).is_empty());
    assert!(!shelf.is_removed(&film).await);
    assert!(shelf.events("%cleaned_up").await.is_empty());
    let held = |season| ("Harbor".to_owned(), season, Some("shadow".to_owned()));
    let film_row = |why: Option<&str>| ("One".to_owned(), None, why.map(str::to_owned));
    assert_eq!(
        shelf.passed().await,
        [film_row(Some("shadow")), held(Some(1))]
    );

    shelf.disks.set(FILMS, 1_000_000);
    shelf.look().await;
    let why = shelf.passed().await;
    assert_eq!(why, [film_row(None), held(Some(1))], "films have room");
    shelf.disks.set(FILMS, 0);

    shelf.restart_with(Mode::Active, limits(100, "20B/d"));
    shelf.settle().await;
    assert_eq!(shelf.gone(&before), ["One", "Harbor S01E01"]);
}

/// A delete that fails part way: the rest goes, the Event names what went and what stayed, only
/// that is counted, the Task fails, and the Title stays.
#[tokio::test]
async fn a_delete_that_fails_part_way_says_what_went() {
    let shelf = Shelf::over(vec![], limits(100, "30B/d"));
    let show = shelf.show("Harbor", &[(1, &[10, 10], 90)]).await;
    let off = json!({"title_id": show, "new_episodes": false});
    shelf.call("title_update", off).await;
    // Each in its own folder, so one can fail alone.
    let season = shelf.path("shows/Harbor (2002)/Season 01");
    let folder = season.join("Second");
    std::fs::create_dir(&folder).unwrap();
    std::fs::rename(
        season.join("Harbor S01E02.mkv"),
        folder.join("Harbor S01E02.mkv"),
    )
    .unwrap();
    (shelf.store)
        .call(|c| {
            let sql = "UPDATE media_file SET
                path = 'Harbor (2002)/Season 01/Second/Harbor S01E02.mkv',
                body = json_set(body, '$.path',
                'Harbor (2002)/Season 01/Second/Harbor S01E02.mkv')
                WHERE json_extract(body, '$.path') LIKE '%S01E02%'";
            assert_eq!(c.execute(sql, [])?, 1, "one row is changed");
            Ok(())
        })
        .await
        .unwrap();
    shelf.approve_all().await;
    shelf.disks.set(SHOWS, 0);
    let before = shelf.files();
    shelf.engine.clean_up().await.unwrap();
    // The folder turns read-only after the checks.
    let at = folder.clone();
    let turns = move || {
        may_write(&at, false);
        true
    };
    shelf.at("INSERT", turns).await;
    shelf.engine.run_tasks().await;
    shelf.as_before().await;
    may_write(&folder, true);
    let gone = shelf.gone(&before);
    let events = shelf.events("season.cleaned_up").await;
    assert_eq!(gone, ["Harbor S01E01"], "{events:?}");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].1["bytes"], 10);
    assert_eq!(events[0].1["kept"].as_array().unwrap().len(), 1);
    let failed = "SELECT count(*) FROM task WHERE json_extract(body, '$.state') = 'failed'";
    assert_eq!(shelf.count(failed).await, 1);
    assert!(
        !shelf.is_removed(&show).await,
        "a file of it is still there"
    );
}

/// Bowerbird stops between the commit that lets the files go and their delete, or between their
/// delete and the Event. The next start says what went and what stayed, deletes no more of it, and
/// counts what went.
#[tokio::test]
async fn a_delete_cut_short_is_ended_and_not_made_again() {
    for deleted in [false, true] {
        let mut shelf = Shelf::over(vec![], limits(100, "30B/d"));
        let show = shelf.show("Harbor", &[(1, &[10, 10], 90)]).await;
        let off = json!({"title_id": show, "new_episodes": false});
        shelf.call("title_update", off).await;
        shelf.show("Next", &[(1, &[20], 50)]).await;
        shelf.approve_all().await;
        shelf.disks.set(SHOWS, 0);
        let before = shelf.files();
        shelf.engine.clean_up().await.unwrap();
        let season = shelf.path("shows/Harbor (2002)/Season 01");
        if !deleted {
            let at = season.clone();
            let stops = move || {
                may_write(&at, false);
                true
            };
            shelf.at("INSERT", stops).await;
        }
        shelf.at("UPDATE", || false).await;
        shelf.engine.run_tasks().await;
        if !deleted {
            may_write(&season, true);
        }
        shelf.as_before().await;
        assert!(
            shelf.events("season.cleaned_up").await.is_empty(),
            "cut short"
        );

        shelf.restart_with(Mode::Active, limits(100, "30B/d"));
        shelf.settle().await;
        let went = ["Harbor S01E01", "Harbor S01E02"];
        // 10 are left of the limit, or all 30, and Next is 20.
        let went = if deleted { &went[..] } else { &["Next S01E01"] };
        assert_eq!(shelf.gone(&before), went, "deleted: {deleted}");
        let (_, event) = shelf.events("season.cleaned_up").await.remove(0);
        assert_eq!(event["title"]["name"], "Harbor");
        let kept = event["kept"].as_array().unwrap().len();
        let said = if deleted { (20, 0) } else { (0, 2) };
        assert_eq!((event["bytes"].as_u64().unwrap(), kept), said);
        assert_eq!(shelf.is_removed(&show).await, deleted);
        assert_eq!(
            shelf.passed().await.len(),
            usize::from(deleted),
            "Harbor is off the list"
        );
    }
}

/// Films and seasons of made-up sizes, dates, marks, Keeps, disks and limits, with a restart in
/// the middle, against the rule in ten lines: what goes is what it says, whatever comes together.
#[tokio::test]
async fn random_shelves_lose_what_the_rule_says_and_no_more() {
    struct One {
        file: String,
        disk: usize,
        days: i64,
        bytes: u64,
        may_go: bool,
    }
    for seed in 1..=25_u64 {
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut random = |below: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % below
        };
        let (below, limit) = (random(120), random(300));
        let limits = limits(below, &format!("{limit}B/d"));
        let mut shelf = Shelf::over(vec![], limits.clone());
        // No two come on one day.
        let mut days: Vec<i64> = (1..=60).collect();
        let mut day = |at: u64| days.remove(usize::try_from(at).unwrap() % days.len());
        let mut all = Vec::new();
        // 0: only marked. 1: approved, then kept. The rest: approved.
        let mut films = Vec::new();
        for n in 0..6 {
            let (bytes, days, stands) = (1 + random(60), day(random(60)), random(4));
            let name = format!("Film {n}");
            let id = (shelf.film(&name, usize::try_from(bytes).unwrap(), days)).await;
            films.push((id, stands));
            all.push(One {
                file: name,
                disk: FILMS,
                days,
                bytes,
                may_go: stands > 1,
            });
        }
        let mut shows = Vec::new();
        for n in 0..3 {
            let name = format!("Show {n}");
            let (whole, whole_kept) = (random(2) == 0, random(4) == 0);
            let seasons: Vec<(u32, usize, i64, u64)> = (0..3)
                .map(|season| {
                    let bytes = 1 + usize::try_from(random(60)).unwrap();
                    (season, bytes, day(random(60)), random(4))
                })
                .collect();
            let files: Vec<[usize; 1]> = seasons.iter().map(|one| [one.1]).collect();
            let held: Vec<(u32, &[usize], i64)> = (seasons.iter().zip(&files))
                .map(|(one, files)| (one.0, &files[..], one.2))
                .collect();
            let id = shelf.show(&name, &held).await;
            for (season, bytes, days, stands) in &seasons {
                all.push(One {
                    file: format!("{name} S{season:02}E01"),
                    disk: SHOWS,
                    days: *days,
                    bytes: *bytes as u64,
                    may_go: !whole_kept && *stands != 1 && (whole || *stands > 1),
                });
            }
            shows.push((id, whole, whole_kept, seasons));
        }
        shelf.mark_whole().await;
        for (id, stands) in &films {
            if *stands > 0 {
                shelf.approve(id, None).await;
            }
            if *stands == 1 {
                let keep = json!({"title_id": id, "keep": true});
                shelf.call("title_update", keep).await;
            }
        }
        for (id, whole, whole_kept, seasons) in &shows {
            for (season, _, _, stands) in seasons {
                if *stands > 0 {
                    shelf.approve(id, Some(*season)).await;
                }
                if *stands == 1 {
                    let keep = json!({"title_id": id, "seasons_kept": [season]});
                    shelf.call("title_update", keep).await;
                }
            }
            let every_kept = seasons.iter().all(|one| one.3 == 1);
            if *whole && !every_kept {
                shelf.approve(id, None).await;
            }
            if *whole_kept && !every_kept {
                let keep = json!({"title_id": id, "keep": true});
                shelf.call("title_update", keep).await;
            }
        }
        let mut free = [random(120), random(120)];
        for disk in [FILMS, SHOWS] {
            let used: u64 = (all.iter().filter(|one| one.disk == disk))
                .map(|one| one.bytes)
                .sum();
            shelf.disks.set(disk, used + free[disk]);
        }
        let before = shelf.files();
        for _ in 0..random(3) {
            shelf.look().await;
        }
        shelf.restart_with(Mode::Active, limits);
        shelf.settle().await;

        all.sort_by_key(|one| -one.days);
        let (mut spent, mut goes) = (0, Vec::new());
        for one in &all {
            if one.may_go && free[one.disk] < below && spent + one.bytes <= limit {
                spent += one.bytes;
                free[one.disk] += one.bytes;
                goes.push(one.file.clone());
            }
        }
        goes.sort_unstable();
        let mut gone = shelf.gone(&before);
        gone.sort_unstable();
        assert_eq!(gone, goes, "seed {seed}");
    }
}

/// A Release waits for room, or a downloaded file has none, over every way the folders lie on
/// disks: what is approved goes only from the Media path it is placed on, and only where that one
/// has too little free.
#[tokio::test]
async fn nothing_goes_from_a_disk_that_has_room() {
    // The disks of `downloads`, `films` and `shows`, the bytes free on each, and whether the film
    // in `films` goes. The season in `shows` never does.
    let cases: [(&str, [usize; 3], &[u64], bool); 10] = [
        ("all on one disk", [0, 0, 0], &[20], true),
        ("one full disk, one roomy", [0, 0, 1], &[20, 9_000], true),
        ("nearly as full, with room", [0, 0, 1], &[20, 61], true),
        ("two full disks", [0, 0, 1], &[20, 20], true),
        ("both full to the last byte", [0, 0, 1], &[0, 0], true),
        ("full downloads", [0, 1, 2], &[20, 9_000, 8_000], false),
        (
            "full downloads, as many free",
            [0, 1, 2],
            &[20, 60, 60],
            false,
        ),
        ("full films", [0, 1, 2], &[9_000, 20, 8_000], true),
        ("shows with full downloads", [0, 1, 0], &[20, 9_000], false),
        ("each on a full disk", [0, 1, 2], &[20, 20, 20], true),
    ];
    for (name, [downloads, films, shows], free, goes) in cases {
        for to_place in [false, true] {
            let case = format!("{name}, to place: {to_place}");
            let listed = if to_place { 0 } else { 60 };
            let shelf = Shelf::over(vec![dune(listed)], limits(0, "1000B/d"));
            shelf.film("Here", 61, 90).await;
            shelf.show("Elsewhere", &[(1, &[61], 99)]).await;
            shelf.approve_all().await;
            let on = [("downloads", downloads), ("films", films), ("shows", shows)];
            shelf.lay(&on, free);
            shelf.ask_for_dune().await;
            // Only a file that lands on the disk of the films can fail there.
            if to_place && free[films] >= 60 {
                continue;
            }
            if to_place {
                assert_eq!(shelf.taken(), [DUNE], "{case}");
                let path = shelf.path(format!("{DUNE}.mkv"));
                std::fs::write(&path, vec![0; 60]).unwrap();
                let file = DownloadFile { path, bytes: 60 };
                (shelf.client).complete(&ClientDownloadId::new("fake-1"), vec![file]);
                shelf.tick().await;
            }
            let before = shelf.files();
            let ran = shelf.settle().await;
            let gone = shelf.gone(&before);
            let goes: &[&str] = if goes { &["Here"] } else { &[] };
            assert_eq!(gone, goes, "{case}");
            assert_eq!(ran, i64::try_from(goes.len()).unwrap(), "{case}");
            let stands = ("Elsewhere".to_owned(), Some(1), None);
            let passed = shelf.passed().await;
            assert!(
                passed.contains(&stands),
                "{case}: still approved: {passed:?}"
            );
        }
    }
}

/// A download held back only by the others underway deletes nothing: it waits for them.
#[tokio::test]
async fn room_that_other_downloads_take_deletes_nothing() {
    const ARRIVAL: &str = "Arrival.2016.1080p.WEB-DL-GROUP";
    let arrival = Release {
        bytes: Some(60),
        ..release_from("tracker", ARRIVAL)
    };
    let shelf = Shelf::over(vec![dune(60), arrival], limits(0, "1000B/d"));
    shelf.film("Here", 50, 90).await;
    shelf.approve_all().await;
    let on = [("downloads", 0), ("films", 0), ("shows", 0)];
    shelf.lay(&on, &[100]);
    shelf.ask_for_dune().await;
    assert_eq!(shelf.taken(), [DUNE]);
    let state = PartState::Missing;
    let (want, _) = (shelf.matched_film("Arrival", 2016, "hd", state, None)).await;
    shelf.engine.search(want.id).await.unwrap();
    shelf.tick().await;
    assert_eq!(shelf.taken(), [DUNE], "the second waits");
    let waits = "SELECT count(*) FROM job WHERE json_extract(body, '$.no_room') IS NOT NULL";
    assert_eq!(shelf.count(waits).await, 1);
    let before = shelf.files();
    assert_eq!(shelf.settle().await, 0);
    assert!(shelf.gone(&before).is_empty());
}

/// A disk mounted inside a Media path has room of its own. What is on it goes only when it and
/// the Media path both have too little, and its row says nothing while it has room.
#[tokio::test]
async fn a_disk_inside_a_media_path_loses_files_only_when_both_need_room() {
    for (name, free, goes) in [
        ("only the media path is full", [40, 9_000], vec!["Outer"]),
        ("only the disk inside is full", [9_000, 40], vec![]),
        ("both are full", [40, 40], vec!["Inner", "Outer"]),
        ("neither is", [100, 100], vec![]),
    ] {
        let mut shelf = Shelf::new();
        shelf.film("Inner", 60, 90).await;
        shelf.film("Outer", 60, 80).await;
        shelf.approve_all().await;
        let on = [("films", 0), ("downloads", 0), ("shows", 0)];
        shelf.lay(&[&on[..], &[("films/Inner (2001)", 1)]].concat(), &free);
        let before = shelf.files();

        shelf.restart_with(Mode::Shadow, limits(100, "1000B/d"));
        shelf.look().await;
        let mut held = shelf.passed().await;
        held.retain(|(.., why)| why.as_deref() == Some("shadow"));
        let mut held: Vec<String> = held.into_iter().map(|(name, ..)| name).collect();
        held.sort_unstable();
        assert_eq!(held, goes, "{name}: in shadow");

        shelf.restart_with(Mode::Active, limits(100, "1000B/d"));
        shelf.settle().await;
        assert_eq!(shelf.gone(&before), goes, "{name}");
        assert!(
            shelf.passed().await.iter().all(|(.., why)| why.is_none()),
            "{name}: no reason where room is not needed"
        );
    }
}

/// A season with files on two Media paths goes only when both need room.
#[tokio::test]
async fn a_season_on_two_media_paths_goes_only_when_both_need_room() {
    for (films, shows, goes) in [(9_000, 40, false), (40, 9_000, false), (40, 40, true)] {
        let shelf = Shelf::new();
        let want = shelf.matched_show("Harbor", 2002, "hd", &[(1, 1), (1, 2)], None);
        let show = want.await.title.id;
        for (n, media_path) in [(1, "shows"), (2, "films")] {
            let path = format!("Harbor (2002)/Season 01/Harbor S01E0{n}.mkv");
            let file = (Some(1), Some(n), path, 10);
            shelf.hold(&show, media_path, vec![file], 90).await;
        }
        shelf.approve_all().await;
        let on = [("films", 0), ("downloads", 0), ("shows", 1)];
        shelf.lay(&on, &[films, shows]);
        let before = shelf.files();
        shelf.settle().await;
        let gone = shelf.gone(&before).len();
        assert_eq!(gone, if goes { 2 } else { 0 }, "{films} and {shows} free");
    }
}

/// A disk that gives the room of a delete back late, as btrfs does, loses no file too many,
/// whoever deleted there, also where only one of a file's two disks has room on its way.
#[tokio::test]
async fn room_on_its_way_back_deletes_nothing_more() {
    // The free bytes of the films and of the disk inside them, and what goes.
    for (name, inner, free, goes) in [
        ("one disk", 0, &[60][..], "First"),
        ("the disk inside", 1, &[10, 60], "First"),
        ("the media path", 1, &[60, 10], "Outer"),
    ] {
        for by_hand in [false, true] {
            let case = format!("{name}, by hand: {by_hand}");
            let shelf = Shelf::new();
            let outer = if goes == "Outer" { 99 } else { 1 };
            shelf.film("Outer", 50, outer).await;
            shelf.film("First", 50, 90).await;
            shelf.film("Second", 50, 80).await;
            shelf.approve_all().await;
            let on = [
                ("films", 0),
                ("downloads", 0),
                ("shows", 0),
                ("films/First (2001)", inner),
                ("films/Second (2001)", inner),
            ];
            shelf.lay(&on, free);
            shelf.disks.late();
            let before = shelf.files();
            if by_hand {
                let read = |folder: &str| shelf.disks.free_bytes(&shelf.path(folder));
                read("films").zip(read("films/First (2001)")).unwrap();
                std::fs::remove_file(shelf.path(format!("films/{goes} (2001)/{goes}.mkv")))
                    .unwrap();
            } else {
                shelf.look().await;
            }
            assert_eq!(shelf.gone(&before), [goes], "{case}");
            let all = if name == "the disk inside" {
                // The media path still needs room, which Outer gives it.
                vec!["First", "Outer"]
            } else {
                vec![goes]
            };
            shelf.settle().await;
            assert_eq!(shelf.gone(&before), all, "{case}");
            let ran = i64::try_from(all.len()).unwrap();
            assert!(
                by_hand || shelf.tasks().await == ran,
                "{case}: a Task for each"
            );
        }
    }
}

/// The folders on one to four disks, one of them mounted inside a Media path, some giving room
/// back late, and a Release that waits for room, against the rule in a few lines: what goes, in
/// which order and why.
#[tokio::test]
async fn random_disks_lose_files_only_where_room_is_needed() {
    struct One {
        file: String,
        /// The folder of its Media path, and the one whose disk it is on.
        top: usize,
        folder: usize,
        days: i64,
        bytes: u64,
        approved: bool,
    }
    const DOWNLOADS: usize = 0;
    const FILMS: usize = 1;
    const SHOWS: usize = 2;
    const INNER: usize = 3;
    let (mut waited, mut spared, mut went, mut inner_went) = (0, 0, 0, 0);
    for seed in 1..=120_u64 {
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut random = |below: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % below
        };
        let (below, limit, listed) = (1 + random(60), 60 + random(300), 1 + random(180));
        let shelf = Shelf::over(vec![dune(listed)], limits(below, &format!("{limit}B/d")));
        let mut all = Vec::new();
        let mut inside = Vec::new();
        for n in 0..8_i64 {
            let (bytes, days, approved) = (1 + random(60), 10 * n + 1, random(4) > 0);
            let size = usize::try_from(bytes).unwrap();
            let kind = random(3);
            let (file, top, folder, title, season) = if kind < 2 {
                let name = format!("Film {n}");
                let id = shelf.film(&name, size, days).await;
                if kind == 1 {
                    inside.push(format!("films/{name} (2001)"));
                }
                let folder = if kind == 1 { INNER } else { FILMS };
                (name, FILMS, folder, id, None)
            } else {
                let name = format!("Show {n}");
                let id = shelf.show(&name, &[(1, &[size], days)]).await;
                (format!("{name} S01E01"), SHOWS, SHOWS, id, Some(1))
            };
            let one = One {
                file,
                top,
                folder,
                days,
                bytes,
                approved,
            };
            all.push((one, title, season));
        }
        shelf.mark().await;
        for (one, title, season) in &all {
            if one.approved {
                shelf.approve(title, *season).await;
            }
        }
        let on = [(); 4].map(|()| usize::try_from(random(4)).unwrap());
        // Often as many free on two disks, which says nothing.
        let mut free = [(); 4].map(|()| 20 * random(10));
        let folders = [("downloads", DOWNLOADS), ("films", FILMS), ("shows", SHOWS)];
        let laid: Vec<(&str, usize)> = (folders.into_iter())
            .chain(inside.iter().map(|folder| (folder.as_str(), INNER)))
            .map(|(name, folder)| (name, on[folder]))
            .collect();
        shelf.lay(&laid, &free);
        if random(2) == 0 {
            shelf.disks.late();
        }
        shelf.ask_for_dune().await;
        let before = shelf.files();
        shelf.settle().await;

        let copied = on[DOWNLOADS] != on[FILMS];
        let waits = free[on[DOWNLOADS]] < listed || (copied && free[on[FILMS]] < listed);
        assert_eq!(shelf.taken().is_empty(), waits, "seed {seed}: it waits");
        waited += u32::from(waits);
        all.sort_by_key(|(one, ..)| -one.days);
        let (mut spent, mut goes) = (0, Vec::new());
        loop {
            let why = |one: &One| {
                let (top, own) = (free[on[one.top]], free[on[one.folder]]);
                let (reason, enough) = if top < below {
                    ("low_space", below)
                } else if waits && one.top == FILMS && top < listed {
                    ("no_room_for_download", listed)
                } else {
                    return None;
                };
                (own < enough).then_some(reason)
            };
            let next = all.iter().position(|(one, ..)| {
                one.approved && spent + one.bytes <= limit && why(one).is_some()
            });
            let Some(at) = next else {
                break;
            };
            let reason = why(&all[at].0).unwrap();
            let (one, ..) = all.remove(at);
            spent += one.bytes;
            free[on[one.folder]] += one.bytes;
            inner_went += usize::from(one.folder == INNER);
            goes.push((one.file, reason.to_owned()));
        }
        let went_now: Vec<(String, String)> = (shelf.events("%.cleaned_up").await.iter())
            .map(|(_, event)| {
                let file = event["files"][0].as_str().unwrap();
                let name = file.rsplit('/').next().unwrap().replace(".mkv", "");
                (name, event["reason"].as_str().unwrap().to_owned())
            })
            .collect();
        assert_eq!(went_now, goes, "seed {seed}");
        let mut gone = shelf.gone(&before);
        gone.sort_unstable();
        let mut files: Vec<String> = goes.into_iter().map(|(file, _)| file).collect();
        files.sort_unstable();
        assert_eq!(gone, files, "seed {seed}");
        went += gone.len();
        spared += (all.iter())
            .filter(|(one, ..)| one.approved && free[on[one.folder]] >= below.max(listed))
            .count();
    }
    assert!(
        waited > 40 && went > 120 && inner_went > 20 && spared > 40,
        "{waited} {went} {inner_went} {spared}"
    );
}
