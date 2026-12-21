//! #1220: a file a tidy script moved or renamed keeps its record (#1219, cases a to e, g
//! and h). A placed and an adopted film and episode, real Matroska headers read by
//! `HeaderReader`, placed by `FilePlacer` and scanned in two temp Media paths.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out, move and delete their own Library files"
)]

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, MediaPathId, TitleId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile, IndexerProtocol};
use bowerbird_core::{PartState, Release, WarningKind};
use bowerbird_engine::{Engine, Indexers, Plugins};
use bowerbird_files::placer::FilePlacer;
use bowerbird_library::{
    LibraryConfig, LibraryScan, LibraryScanInput, LibraryScanOutput, MediaPathScan, OwnFolders,
    ScanRefusalCause,
};
use common::World;
use serde_json::json;
use tokio::sync::watch;

const SAMPLE: &[u8] = include_bytes!("fixtures/recorded/sample-1m00s-1280x720.mkv");

const PLACED_FILM: &str = "Arrow.Lake.2019.1080p.WEB-DL.DDP5.1.H.265-GROUP";
const PLACED_EPISODE: &str = "Glass.Harbour.S01E01.1080p.WEB-DL.DDP5.1.H.265-GROUP";
const ADOPTED_FILM: &str = "Brass Kite (2011)/Brass.Kite.2011.720p.BluRay.x264-OLD.mkv";
const ADOPTED_EPISODE: &str = "Copper Fields/Season 01/Copper.Fields.S01E01.720p.HDTV.x264-OLD.mkv";
/// Never moved: a Media path left empty is refused, whatever moved out of it.
const STAYS: &str = "Dim Lantern (2001)/Dim.Lantern.2001.720p.BluRay.x264-OLD.mkv";

/// The sample running `minutes`, 1280x720, `padding` bytes longer: each file its own size.
fn video(minutes: f64, padding: usize) -> Vec<u8> {
    let mut bytes = SAMPLE.to_vec();
    // Duration: element 0x4489, a 4-byte float as mkvmerge writes it, in milliseconds.
    let at = bytes
        .windows(3)
        .position(|window| window == [0x44, 0x89, 0x84])
        .unwrap()
        + 3;
    bytes[at..at + 4].copy_from_slice(&((minutes * 60_000.0) as f32).to_be_bytes());
    // PixelWidth (0xB0) and PixelHeight (0xBA): the recorded sample is 1280x720.
    for (id, value) in [(0xB0, 1920_u16), (0xBA, 1080)] {
        let at = bytes.windows(2).position(|w| w == [id, 0x82]).unwrap() + 2;
        bytes[at..at + 2].copy_from_slice(&value.to_be_bytes());
    }
    bytes.extend(std::iter::repeat_n(0, padding));
    bytes
}

/// A media file row as the move must leave it: all but its path.
#[derive(Debug, Clone, PartialEq)]
struct Kept {
    id: String,
    part_id: String,
    quality: serde_json::Value,
    revision: serde_json::Value,
    judged_bytes: Option<u64>,
    running_seconds: Option<u32>,
}

struct Lib {
    world: World,
    engine: Engine,
    /// Where the placed film and episode, then the adopted ones, are now: `(media path, path)`.
    at: Vec<(&'static str, String)>,
}

impl std::ops::Deref for Lib {
    type Target = World;

    fn deref(&self) -> &World {
        &self.world
    }
}

impl Lib {
    /// Media paths `films` (every film and show placed there) and `other`; a placed film
    /// and episode from Downloads, an adopted film and episode, and [`STAYS`].
    async fn new(max_gone_percent: u8) -> Self {
        let mut world = World::with_media_paths(|dir| {
            vec![("films", dir.join("films")), ("other", dir.join("other"))]
        });
        let own_folders = OwnFolders::state(world.dir.path())
            .with("engine.workspace_dir", world.path("workspaces"));
        let media_paths = [
            ("films", world.path("films")),
            ("other", world.path("other")),
        ];
        let mut libraries = (*common::library(&media_paths)).clone();
        for library in libraries.values_mut() {
            library.ask_before_dropping_more_than =
                bowerbird_core::Percent::whole(max_gone_percent);
        }
        let libraries = watch::channel(Arc::new(libraries)).1;
        world.library_config = LibraryConfig::new(libraries).with_own_folders(own_folders);
        let found: Vec<Release> = [PLACED_FILM, PLACED_EPISODE]
            .iter()
            .map(|name| Release {
                bytes: Some(SAMPLE.len() as u64 + 12),
                ..common::release_from("tracker", name)
            })
            .collect();
        let indexers: Arc<Indexers> = Arc::new(move || {
            let indexer: Arc<dyn IndexerProtocol> = FakeFeed::finding(found.clone());
            BTreeMap::from([(IndexerId::new("tracker"), indexer)])
        });
        let plugins = Plugins {
            indexers,
            profiles: common::profiles(json!({"hd": {
                "levels": [{ "resolution": "1080p" }],
                "choose_after": "0s",
            }})),
            container_reader: Arc::new(bowerbird_files::process::HeaderReader),
            placer: Arc::new(FilePlacer),
            ..world.plugins()
        };
        let engine = world.engine(world.settings(), plugins);
        let lib = Self {
            world,
            engine,
            at: Vec::new(),
        };
        let (film, _) = lib
            .matched_film("Arrow Lake", 2019, "hd", PartState::Missing, None)
            .await;
        lib.place(film.title.id, "fake-1", "Arrow.Lake.2019.mkv", 120.0, 11)
            .await;
        let show = lib
            .matched_show("Glass Harbour", 2020, "hd", &[(1, 1)], Some(45))
            .await;
        lib.place(
            show.title.id,
            "fake-2",
            "Glass.Harbour.S01E01.mkv",
            45.0,
            12,
        )
        .await;
        lib.write("films", ADOPTED_FILM, &video(100.0, 13));
        lib.write("films", ADOPTED_EPISODE, &video(44.0, 14));
        lib.write("films", STAYS, &video(90.0, 15));
        let first = lib.scan().await;
        assert_eq!(first["films"].adopted, 3, "{first:#?}");
        let mut lib = lib;
        let live = lib.live().await;
        lib.at = ["Arrow Lake", "Glass Harbour", "Brass Kite", "Copper Fields"]
            .iter()
            .map(|title| {
                let row = live
                    .iter()
                    .find(|row| row.starts_with(&format!("films:{title}")));
                ("films", row.unwrap()["films:".len()..].to_owned())
            })
            .collect();
        assert_eq!(lib.at.len(), 4, "{:?}", lib.at);
        lib
    }

    /// Searches the Title and completes its Download `id` with one video.
    async fn place(&self, title: TitleId, id: &str, name: &str, minutes: f64, padding: usize) {
        let before = self.client.added().len();
        let jobs = self.engine.search_title(title).await.unwrap();
        self.engine.tick().await.unwrap();
        assert_eq!(self.client.added().len(), before + 1, "{name} taken");
        let path = self.path("downloads").join(id).join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let bytes = video(minutes, padding);
        std::fs::write(&path, &bytes).unwrap();
        let file = DownloadFile {
            path,
            bytes: bytes.len() as u64,
        };
        self.client.complete(&ClientDownloadId::new(id), vec![file]);
        for _ in 0..3 {
            self.engine.tick().await.unwrap();
        }
        let (job, _) = self.job(&self.engine, &jobs[0]).await;
        assert_eq!(job.state, bowerbird_engine::JobState::Succeeded, "{name}");
    }

    fn write(&self, media_path: &str, relative: &str, bytes: &[u8]) {
        let path = self.path(media_path).join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
    }

    /// As a tidy script moves a file: renamed into place, emptied folders removed.
    fn shift(&mut self, which: usize, media_path: &'static str, to: &str) {
        let (from_media_path, from) = self.at[which].clone();
        let source = self.path(from_media_path).join(&from);
        let target = self.path(media_path).join(to);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::rename(&source, &target).unwrap();
        let root = self.path(from_media_path);
        let mut dir = source.parent();
        while let Some(folder) = dir.filter(|d| *d != root) {
            if std::fs::remove_dir(folder).is_err() {
                break;
            }
            dir = folder.parent();
        }
        self.at[which] = (media_path, to.to_owned());
    }

    async fn scan(&self) -> BTreeMap<String, MediaPathScan> {
        let scanned: LibraryScanOutput = self.engine.scan_library().await.unwrap().unwrap();
        let by_id = scanned.media_paths.into_iter();
        by_id.map(|(id, scan)| (id.to_string(), scan)).collect()
    }

    /// Each of the four's row, in order.
    async fn kept(&self) -> Vec<Kept> {
        self.kept_of(&[0, 1, 2, 3]).await
    }

    /// The row of each of `which` of the four, in order.
    async fn kept_of(&self, which: &[usize]) -> Vec<Kept> {
        let mut kept = Vec::new();
        for (media_path, path) in which.iter().map(|&w| &self.at[w]) {
            let (media_path, path) = (MediaPathId::new(*media_path), path.clone());
            let row = self
                .store
                .call(move |c| {
                    Ok(c.query_row(
                        "SELECT body FROM media_file WHERE media_path_id = ?1 AND path = ?2
                             AND json_extract(body, '$.gone_at') IS NULL",
                        (media_path.as_str(), &path),
                        |row| row.get::<_, String>(0),
                    )?)
                })
                .await
                .unwrap();
            let body: serde_json::Value = serde_json::from_str(&row).unwrap();
            kept.push(Kept {
                id: body["id"].as_str().unwrap().to_owned(),
                part_id: body["part_id"].as_str().unwrap().to_owned(),
                quality: body["quality"].clone(),
                revision: body["revision"].clone(),
                judged_bytes: body["judged_bytes"].as_u64(),
                running_seconds: body["running_seconds"].as_u64().map(|s| s as u32),
            });
        }
        kept
    }

    /// Paths whose live row reads not found.
    async fn not_found(&self) -> Vec<String> {
        self.store
            .call(|c| {
                let mut statement = c.prepare(
                    "SELECT path FROM media_file WHERE json_extract(body, '$.not_found') = 1
                     ORDER BY path",
                )?;
                let rows = statement.query_map([], |row| row.get(0))?;
                Ok(rows.collect::<Result<Vec<String>, _>>()?)
            })
            .await
            .unwrap()
    }

    /// Every Part's state and every Want's done time, then each Job's
    /// `[id, state, placed]` as `job_list` serves it: what a pairing must leave as it was.
    async fn standing(&self) -> (Vec<(String, String)>, serde_json::Value) {
        let states = self
            .store
            .call(|c| {
                let mut statement = c.prepare(
                    "SELECT id, json_extract(body, '$.state') FROM part
                     UNION ALL
                     SELECT id, coalesce(json_extract(body, '$.done_at'), 'open') FROM want
                     ORDER BY 1",
                )?;
                let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
                Ok(rows.collect::<Result<Vec<(String, String)>, _>>()?)
            })
            .await
            .unwrap();
        let mut registry = bowerbird_core::Registry::default();
        bowerbird_engine::register(&mut registry, &self.engine, &self.store).unwrap();
        let context = bowerbird_core::CallContext {
            caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let listed = registry.call(context, "job_list", json!({})).await.unwrap();
        let placed = listed["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|job| json!([job["id"], job["state"], job["placed"]]))
            .collect();
        (states, placed)
    }

    /// Every Event's name since `events` subscribed.
    fn names(
        events: &mut tokio::sync::broadcast::Receiver<bowerbird_core::LoggedEvent>,
    ) -> Vec<String> {
        std::iter::from_fn(|| events.try_recv().ok())
            .map(|e| e.event.name().to_owned())
            .collect()
    }
}

fn file_name(path: &str) -> &str {
    Path::new(path).file_name().unwrap().to_str().unwrap()
}

/// Cases a to e: renamed in its folder (every file of the Media path at once), moved into
/// a subfolder, its folder renamed, and moved to another Media path. Each time the record
/// follows: the same row, quality words, revision, judged size and header, no Warning, and
/// nothing adopted, gone or refused.
#[tokio::test(start_paused = true)]
async fn a_moved_or_renamed_file_keeps_its_record() {
    // 4 of 5 files renamed at once is past `ask_before_dropping_more_than` unless they follow.
    let mut lib = Lib::new(10).await;
    let before = lib.kept().await;
    assert_eq!(
        before[0].quality["codec"], "h265",
        "the placed film's Release named its codec: {before:#?}"
    );
    assert!(before[0].judged_bytes.is_some(), "{before:#?}");
    assert!(
        before.iter().all(|k| k.running_seconds.is_some()),
        "{before:#?}"
    );
    let mut events = lib.bus.subscribe();

    let cases: [(&str, [(&'static str, String); 4]); 4] = [
        (
            "a, e: renamed in its folder, four of five files in the Media path",
            [
                ("films", "Arrow Lake (2019)/Arrow Lake.mkv".into()),
                (
                    "films",
                    "Glass Harbour/Season 01/Glass Harbour 1x01.mkv".into(),
                ),
                ("films", "Brass Kite (2011)/Brass Kite.mkv".into()),
                (
                    "films",
                    "Copper Fields/Season 01/Copper Fields 1x01.mkv".into(),
                ),
            ],
        ),
        (
            "b: moved into a new subfolder",
            [
                ("films", "Arrow Lake (2019)/Feature/Arrow Lake.mkv".into()),
                (
                    "films",
                    "Glass Harbour/Season 01/Pilot/Glass Harbour 1x01.mkv".into(),
                ),
                ("films", "Brass Kite (2011)/Feature/Brass Kite.mkv".into()),
                (
                    "films",
                    "Copper Fields/Season 01/Pilot/Copper Fields 1x01.mkv".into(),
                ),
            ],
        ),
        (
            "c: its Title's folder renamed",
            [
                ("films", "Arrow Lake [2019]/Feature/Arrow Lake.mkv".into()),
                (
                    "films",
                    "Glass Harbour (2020)/Season 01/Pilot/Glass Harbour 1x01.mkv".into(),
                ),
                ("films", "Brass Kite [2011]/Feature/Brass Kite.mkv".into()),
                (
                    "films",
                    "Copper Fields (2015)/Season 01/Pilot/Copper Fields 1x01.mkv".into(),
                ),
            ],
        ),
        (
            "d: moved to another Media path",
            [
                ("other", "Arrow Lake (2019)/Arrow Lake.mkv".into()),
                (
                    "other",
                    "Glass Harbour/Season 01/Glass Harbour 1x01.mkv".into(),
                ),
                ("other", "Brass Kite (2011)/Brass Kite.mkv".into()),
                (
                    "other",
                    "Copper Fields/Season 01/Copper Fields 1x01.mkv".into(),
                ),
            ],
        ),
    ];
    for (case, moves) in cases {
        for (which, (media_path, to)) in moves.iter().enumerate() {
            lib.shift(which, media_path, to);
        }
        let scanned = lib.scan().await;
        let films = &scanned["films"];
        assert_eq!(films.refused, None, "{case}: {scanned:#?}");
        assert_eq!(
            (films.moved, films.adopted, films.gone),
            (4, 0, 0),
            "{case}: {scanned:#?}"
        );
        assert_eq!(scanned["other"].adopted, 0, "{case}: {scanned:#?}");
        for scan in scanned.values() {
            assert_eq!(scan.unmatched_list, [], "{case}: {scanned:#?}");
        }
        assert_eq!(lib.kept().await, before, "{case}: the same rows");
        assert_eq!(lib.open_warnings(WarningKind::FileGone).await, [], "{case}");
        let names = Lib::names(&mut events);
        assert!(
            !names.iter().any(|name| name.starts_with("warning_")),
            "{case}: {names:?}"
        );
        assert_eq!(lib.live().await.len(), 5, "{case}: nothing adopted twice");
    }
    let again = lib.scan().await;
    assert_eq!(
        (
            again["films"].moved,
            again["other"].moved,
            again["other"].known
        ),
        (0, 0, 4),
        "{again:#?}"
    );
}

/// #1438, design #1219: "Under a refusal, pairs found and Not found marks are kept. Nothing
/// becomes gone and nothing is adopted." The placed film and episode are renamed while the
/// adopted film is away, which alone is past `ask_before_dropping_more_than`. The scan is refused, yet both
/// records follow their files. Once the adopted film is back, a scan changes nothing more.
#[tokio::test(start_paused = true)]
async fn a_file_paired_during_a_refused_scan_keeps_its_record() {
    let mut lib = Lib::new(10).await;
    let before = lib.kept().await;
    let standing = lib.standing().await;
    assert!(
        standing
            .1
            .as_array()
            .unwrap()
            .iter()
            .all(|job| job[2] == "held"),
        "{standing:#?}"
    );
    lib.shift(0, "films", "Arrow Lake (2019)/Arrow Lake.mkv");
    lib.shift(1, "films", "Glass Harbour/Season 01/Glass Harbour 1x01.mkv");
    let away = lib.path("films").join(&lib.at[2].1);
    let outside = lib.path("outside.mkv");
    std::fs::rename(&away, &outside).unwrap();

    let refused = lib.scan().await;
    let films = &refused["films"];
    assert!(
        matches!(
            films.refused.as_ref().map(|r| &r.cause),
            Some(ScanRefusalCause::TooManyGone(_))
        ),
        "{refused:#?}"
    );
    assert_eq!(films.moved, 2, "{refused:#?}");
    assert_eq!(
        lib.kept_of(&[0, 1, 3]).await,
        [&before[0], &before[1], &before[3]].map(Clone::clone),
        "the moved files' rows at their new paths"
    );
    assert_eq!(lib.not_found().await, [ADOPTED_FILM], "only the one away");
    assert_eq!(lib.standing().await, standing);
    assert_eq!(lib.open_warnings(WarningKind::FileGone).await, []);
    assert_eq!(lib.live().await.len(), 5, "nothing adopted");

    std::fs::rename(&outside, &away).unwrap();
    let settled = lib.scan().await;
    let films = &settled["films"];
    assert_eq!(
        (
            films.refused.as_ref(),
            films.moved,
            films.gone,
            films.adopted
        ),
        (None, 0, 0, 0),
        "{settled:#?}"
    );
    assert_eq!(lib.kept().await, before, "the same rows");
    assert_eq!(lib.not_found().await, Vec::<String>::new());
    assert_eq!(lib.standing().await, standing);
    assert_eq!(lib.open_warnings(WarningKind::FileGone).await, []);
    assert_eq!(lib.live().await.len(), 5);
}

/// Every file moved out of one Media path into another: the emptied one stays refused and
/// the other adopts none of its files, so each Title still holds one. `confirm_gone` then
/// lets each record follow its file (#1253).
#[tokio::test(start_paused = true)]
async fn a_file_moved_out_of_an_emptied_media_path_is_not_recorded_twice() {
    let mut lib = Lib::new(10).await;
    let before = lib.kept().await;
    for (which, to) in [
        "Arrow Lake (2019)/Arrow Lake.mkv",
        "Glass Harbour/Season 01/Glass Harbour 1x01.mkv",
        "Brass Kite (2011)/Brass Kite.mkv",
        "Copper Fields/Season 01/Copper Fields 1x01.mkv",
    ]
    .into_iter()
    .enumerate()
    {
        lib.shift(which, "other", to);
    }
    let stays = lib.path("films").join(STAYS);
    lib.write("other", STAYS, &std::fs::read(&stays).unwrap());
    std::fs::remove_file(&stays).unwrap();
    std::fs::remove_dir(stays.parent().unwrap()).unwrap();
    let live = lib.live().await;

    let refused = lib.scan().await;
    assert!(refused["films"].refused.is_some(), "{refused:#?}");
    let other = &refused["other"];
    assert_eq!(
        (other.adopted, other.unmatched_list.len()),
        (0, 0),
        "{refused:#?}"
    );
    assert_eq!(lib.live().await, live, "no second record");

    let scan = LibraryScan::new(
        lib.store.clone(),
        lib.bus.clone(),
        lib.library_config.clone(),
        Arc::new(bowerbird_files::process::HeaderReader),
    );
    let confirmed = scan
        .scan(LibraryScanInput {
            confirm_gone: true,
            ..LibraryScanInput::default()
        })
        .await
        .unwrap();
    let films = &confirmed.media_paths[&MediaPathId::new("films")];
    let other = &confirmed.media_paths[&MediaPathId::new("other")];
    assert_eq!(
        (
            films.refused.as_ref(),
            films.moved,
            films.gone,
            other.adopted
        ),
        (None, 5, 0, 0),
        "{confirmed:#?}"
    );
    assert_eq!(lib.kept().await, before, "the same rows, in other");
    assert_eq!(lib.live().await.len(), 5);
    assert_eq!(lib.open_warnings(WarningKind::FileGone).await, []);
}

/// Case g, and what is not the same file: a file deleted is gone; one re-encoded to another
/// size, or of the same size and another running time, is gone plus new; two copies whose
/// names do not decide are gone and listed. A file marked gone and found later is back on
/// its row, and its Warning closes. Case h: two files of one size swapping names change
/// nothing.
#[tokio::test(start_paused = true)]
async fn what_is_not_the_same_file_is_gone_and_a_gone_one_found_comes_back() {
    let mut lib = Lib::new(100).await;
    let before = lib.kept().await;
    let film = lib.path("films").join(&lib.at[0].1);
    let bytes = std::fs::read(&film).unwrap();

    // g: deleted.
    let outside = lib.path("outside.mkv");
    std::fs::rename(&film, &outside).unwrap();
    let gone = lib.scan().await;
    assert_eq!(
        (gone["films"].moved, gone["films"].gone),
        (0, 1),
        "{gone:#?}"
    );
    let warnings = lib.open_warnings(WarningKind::FileGone).await;
    assert_eq!(warnings.len(), 1, "{warnings:#?}");

    // Found at another path a scan later: the same row, the Warning closed.
    std::fs::rename(&outside, film.with_file_name("Arrow Lake.mkv")).unwrap();
    lib.at[0].1 = "Arrow Lake (2019)/Arrow Lake.mkv".into();
    let back = lib.scan().await;
    assert_eq!(
        (back["films"].moved, back["films"].adopted),
        (1, 0),
        "{back:#?}"
    );
    assert_eq!(lib.kept().await, before, "the gone row is back");
    assert_eq!(lib.open_warnings(WarningKind::FileGone).await, []);

    // Re-encoded: another size.
    let adopted = lib.path("films").join(&lib.at[2].1);
    std::fs::remove_file(&adopted).unwrap();
    let smaller = video(100.0, 3);
    lib.write("films", "Brass Kite (2011)/Brass Kite.mkv", &smaller);
    let encoded = lib.scan().await;
    assert_eq!(
        (
            encoded["films"].moved,
            encoded["films"].gone,
            encoded["films"].adopted
        ),
        (0, 1, 1),
        "{encoded:#?}"
    );

    // The same size, another running time: the header tells them apart.
    let episode = lib.path("films").join(&lib.at[3].1);
    let length = std::fs::metadata(&episode).unwrap().len() as usize;
    std::fs::remove_file(&episode).unwrap();
    let mut other = video(30.0, 0);
    other.resize(length, 0);
    lib.write(
        "films",
        "Copper Fields/Season 01/Copper Fields 1x01.mkv",
        &other,
    );
    let relength = lib.scan().await;
    assert_eq!(
        (
            relength["films"].moved,
            relength["films"].gone,
            relength["films"].adopted
        ),
        (0, 1, 1),
        "{relength:#?}"
    );

    // Two copies of one file whose names place nothing: neither is it.
    let placed = lib.path("films").join(&lib.at[1].1);
    let copy = std::fs::read(&placed).unwrap();
    std::fs::remove_file(&placed).unwrap();
    lib.write("films", "Loose/one.mkv", &copy);
    lib.write("films", "Loose/two.mkv", &copy);
    let twins = lib.scan().await;
    assert_eq!(
        (twins["films"].moved, twins["films"].gone),
        (0, 1),
        "{twins:#?}"
    );

    // h: two of one size swap names: nothing is missing, so nothing moves.
    let (a, b) = ("Swap/Swap.S01E01.mkv", "Swap/Swap.S01E02.mkv");
    lib.write("films", a, &bytes);
    lib.write("films", b, &bytes);
    lib.scan().await;
    let rows = lib.live().await;
    let swap = lib.path("films").join("Swap");
    std::fs::rename(swap.join(file_name(a)), swap.join("tmp.mkv")).unwrap();
    std::fs::rename(swap.join(file_name(b)), swap.join(file_name(a))).unwrap();
    std::fs::rename(swap.join("tmp.mkv"), swap.join(file_name(b))).unwrap();
    let swapped = lib.scan().await;
    assert_eq!(
        (
            swapped["films"].moved,
            swapped["films"].gone,
            swapped["films"].adopted
        ),
        (0, 0, 0),
        "{swapped:#?}"
    );
    assert_eq!(lib.live().await, rows);
}

/// The Brass Kite upgrade of [`an_outside_upgrade_is_not_refused_as_unmounted`].
const UPGRADE: &str = "Brass Kite (2011)/Brass.Kite.2011.1080p.BluRay.x264-NEW.mkv";

/// #1451: Radarr upgrades a film in place: the old file is deleted, and the new one arrives
/// under a new name and size in the same folder. The default ask_before_dropping_more_than applies, in a Media
/// path of 5 files. The old file is gone, and its Part has the new one: no Warning.
#[tokio::test(start_paused = true)]
async fn an_outside_upgrade_is_not_refused_as_unmounted() {
    let lib = Lib::new(10).await;
    let old = lib.path("films").join(&lib.at[2].1);
    std::fs::remove_file(&old).unwrap();
    lib.write("films", UPGRADE, &video(100.0, 999));
    let scanned = lib.scan().await;
    assert!(
        scanned["films"].refused.is_none(),
        "{:#?}",
        scanned["films"]
    );
    assert_eq!(scanned["films"].adopted, 1, "{:#?}", scanned["films"]);
    assert_eq!(scanned["films"].gone, 1, "{:#?}", scanned["films"]);
    assert_eq!(lib.open_warnings(WarningKind::FileGone).await, []);
    let live = lib.live().await;
    assert!(live.contains(&format!("films:{UPGRADE}")), "{live:#?}");
    assert!(
        !live.contains(&format!("films:{}", lib.at[2].1)),
        "{live:#?}"
    );
}

/// In Shadow the hourly Import reads Radarr's upgrade first and adopts the new file;
/// the next scan finds the old one gone. That is the same outside upgrade, and the Media path
/// is not refused as unmounted.
#[tokio::test(start_paused = true)]
async fn an_outside_upgrade_the_import_took_in_first_is_not_refused_as_unmounted() {
    let lib = Lib::new(10).await;
    std::fs::remove_file(lib.path("films").join(&lib.at[2].1)).unwrap();
    import_upgrade(&lib).await;
    let scanned = lib.scan().await;
    assert!(
        scanned["films"].refused.is_none(),
        "{:#?}",
        scanned["films"]
    );
    assert_eq!(lib.open_warnings(WarningKind::FileGone).await, []);
}

/// #1673's neighbor: the upgrade an Import took in excuses its own file only, so an emptied
/// Media path is still refused.
#[tokio::test(start_paused = true)]
async fn an_imported_upgrade_does_not_excuse_an_emptied_media_path() {
    let lib = Lib::new(10).await;
    for which in 0..4 {
        std::fs::remove_file(lib.path("films").join(&lib.at[which].1)).unwrap();
    }
    import_upgrade(&lib).await;
    let live = lib.live().await;
    let scanned = lib.scan().await;
    let refused = scanned["films"].refused.as_ref();
    let Some(ScanRefusalCause::TooManyGone(counts)) = refused.map(|r| &r.cause) else {
        panic!("{:#?}", scanned["films"]);
    };
    assert_eq!((counts.gone, counts.recorded), (3, 6));
    assert_eq!(lib.live().await, live, "nothing marked gone");
}

/// As the Import takes in Radarr's upgrade of Brass Kite, with no scan: [`UPGRADE`] written
/// and adopted for the film's Part.
async fn import_upgrade(lib: &Lib) {
    use bowerbird_compare::import::{FoundFile, Mapped, SourceFile, SourceItem, Upgrades};
    use bowerbird_core::{ExternalIds, Kind};
    lib.write("films", UPGRADE, &video(100.0, 999));
    let bytes = std::fs::metadata(lib.path("films").join(UPGRADE))
        .unwrap()
        .len();
    let full = lib.path("films").join(UPGRADE);
    let brought = lib
        .store
        .call(move |c| {
            let item = SourceItem {
                kind: Kind::Film,
                name: "Brass Kite".into(),
                year: Some(2011),
                ids: ExternalIds {
                    tmdb_id: Some(4_242_001),
                    ..ExternalIds::default()
                },
                monitored: true,
                show: None,
                files: vec![SourceFile {
                    path: full,
                    episodes: vec![],
                    cutoff_met: None,
                }],
                tags: vec![],
                root_folder: None,
                media_path_id: None,
                quality_profile: None,
            };
            let file = FoundFile {
                media_path_id: MediaPathId::new("films"),
                path: bowerbird_core::LibraryPath::new(UPGRADE.to_owned()),
                bytes,
                episodes: vec![],
            };
            let tx = c.unchecked_transaction()?;
            let brought = bowerbird_compare::import::import_item(
                &tx,
                &item,
                &[file],
                &[],
                Mapped {
                    profile_id: &bowerbird_core::id::ProfileId::new("hd"),
                    upgrades: Upgrades::On,
                },
                None,
            )?;
            tx.commit()?;
            Ok(brought.counts)
        })
        .await
        .unwrap();
    assert_eq!(
        (brought.files_adopted, brought.titles_added),
        (1, 0),
        "{brought:?}"
    );
}

/// #1451: only a new file for the same Part excuses a gone one. Each case deletes files and
/// writes one new file: the scan still refuses, adopting nothing and marking nothing gone.
#[tokio::test(start_paused = true)]
async fn a_new_file_for_another_part_does_not_excuse_a_gone_one() {
    let cases: [(&str, &[usize], &str, u32); 3] = [
        // A film of another Title.
        (
            "unrelated",
            &[2],
            "Iron Meadow (2015)/Iron.Meadow.2015.1080p.BluRay.x264-NEW.mkv",
            1,
        ),
        // The next episode of the same show, in the same folder.
        (
            "next episode",
            &[3],
            "Copper Fields/Season 01/Copper.Fields.S01E02.720p.HDTV.x264-NEW.mkv",
            1,
        ),
        // Most of the Media path lost: the upgrade excuses its own file only.
        ("emptied", &[0, 1, 2, 3], UPGRADE, 3),
    ];
    for (case, deleted, new, gone) in cases {
        let lib = Lib::new(10).await;
        for &which in deleted {
            std::fs::remove_file(lib.path("films").join(&lib.at[which].1)).unwrap();
        }
        lib.write("films", new, &video(100.0, 999));
        let live = lib.live().await;
        let scanned = lib.scan().await;
        let refused = scanned["films"].refused.as_ref();
        let Some(ScanRefusalCause::TooManyGone(counts)) = refused.map(|r| &r.cause) else {
            panic!("{case}: {:#?}", scanned["films"]);
        };
        assert_eq!((counts.gone, counts.recorded), (gone, 5), "{case}");
        assert_eq!(
            lib.live().await,
            live,
            "{case}: nothing adopted or marked gone"
        );
    }
}
