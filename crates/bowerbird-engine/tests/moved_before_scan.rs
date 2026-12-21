//! #1221: a tidy script moves a file, then an upgrade or a removal acts on it before any
//! scan (#1219, case f). The Job scans first and acts on the file where it is now. A placed
//! and an adopted film and episode, placed by `FilePlacer` in a temp Media path.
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
use std::sync::{Arc, Mutex};

use bowerbird_core::LibraryPath;
use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, MediaPathId, TitleId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile, IndexerProtocol};
use bowerbird_core::{PartState, Release, WarningKind};
use bowerbird_engine::{Engine, EngineSettings, Indexers, JobState, Plugins};
use bowerbird_files::placer::FilePlacer;
use bowerbird_library::{LibraryConfig, MediaPathScan, OwnFolders};
use bowerbird_wants::want::{self, Commit};
use common::{World, release_from};
use tokio::sync::watch;

/// A placed film and episode, at Bowerbird's names, then an adopted film and episode:
/// each Release's name and its file in the Media path, every file its own size.
const FILES: [(&str, &str); 4] = [
    (
        "Arrow.Lake.2019",
        "Arrow Lake (2019)/Arrow Lake (2019) [WEBDL-720p].mkv",
    ),
    (
        "Glass.Harbour.S01E01",
        "Glass Harbour (2020)/Season 01/Glass Harbour - S01E01 [WEBDL-720p].mkv",
    ),
    (
        "Brass.Kite.2011",
        "Brass.Kite.2011.720p.WEB-DL/Brass.Kite.2011.720p.WEB-DL.mkv",
    ),
    (
        "Copper.Fields.S01E01",
        "Copper Fields/Season 01/Copper.Fields.S01E01.720p.WEB-DL.mkv",
    ),
];
/// Each Title's folder, renamed by the tidy script.
const RENAMED: [(&str, &str); 4] = [
    ("Arrow Lake (2019)", "Arrow Lake [2019]"),
    ("Glass Harbour (2020)", "Glass Harbour"),
    ("Brass.Kite.2011.720p.WEB-DL", "Brass Kite [2011]"),
    ("Copper Fields", "Copper Fields (2015)"),
];

struct Lib {
    world: World,
    offered: Arc<Mutex<Vec<Release>>>,
    engine: Engine,
    titles: Vec<TitleId>,
    /// Each Title's file, relative to the Media path.
    at: Vec<String>,
}

impl std::ops::Deref for Lib {
    type Target = World;

    fn deref(&self) -> &World {
        &self.world
    }
}

impl Lib {
    /// Media path `media` holding the four at 720p, under Profile `up` (1080p, then 720p).
    /// Removing deletes files.
    async fn new(max_gone_percent: u8) -> Self {
        let mut world = World::with_media_paths(|dir| vec![("media", dir.join("media"))]);
        let mut libraries = (*common::library(&[("media", world.path("media"))])).clone();
        for library in libraries.values_mut() {
            library.ask_before_dropping_more_than =
                bowerbird_core::Percent::whole(max_gone_percent);
        }
        let own_folders = OwnFolders::state(world.dir.path())
            .with("engine.workspace_dir", world.path("workspaces"));
        world.library_config =
            LibraryConfig::new(watch::channel(Arc::new(libraries)).1).with_own_folders(own_folders);
        let offered = Arc::new(Mutex::new(Vec::<Release>::new()));
        let shared = Arc::clone(&offered);
        let indexers: Arc<Indexers> = Arc::new(move || {
            let indexer: Arc<dyn IndexerProtocol> =
                FakeFeed::finding(shared.lock().unwrap().clone());
            BTreeMap::from([(IndexerId::new("fake"), indexer)])
        });
        let plugins = Plugins {
            indexers,
            profiles: common::profiles(serde_json::json!({"up": {
                "levels": [{ "resolution": "1080p" }, { "resolution": "720p" }],
                "choose_after": "0s",
            }})),
            placer: Arc::new(FilePlacer),
            ..world.plugins()
        };
        let settings = EngineSettings {
            delete_files_of_removed_titles: true,
            ..world.settings()
        };
        let engine = world.engine(settings, plugins);
        let missing = PartState::Missing;
        let (arrow, _) = world
            .matched_film("Arrow Lake", 2019, "up", missing, None)
            .await;
        let glass = world
            .matched_show("Glass Harbour", 2020, "up", &[(1, 1)], None)
            .await;
        let (brass, _) = world
            .matched_film("Brass Kite", 2011, "up", missing, None)
            .await;
        let copper = world
            .matched_show("Copper Fields", 2015, "up", &[(1, 1)], None)
            .await;
        let lib = Self {
            world,
            offered,
            engine,
            titles: vec![
                arrow.title.id,
                glass.title.id,
                brass.title.id,
                copper.title.id,
            ],
            at: FILES.iter().map(|(_, path)| (*path).to_owned()).collect(),
        };
        for (which, (_, path)) in FILES.iter().enumerate() {
            let bytes = 100 + which;
            let file = lib.path("media").join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, vec![1; bytes]).unwrap();
            if which >= 2 {
                continue;
            }
            let title = lib.titles[which].clone();
            lib.store
                .call(move |c| {
                    let part = want::parts(c, &title)?.remove(0);
                    want::set_part_state(c, &part.id, PartState::Available)?;
                    let quality = r#"{"source":"web_dl","resolution":"720p","modifier":null}"#;
                    common::hold(c, &part.id, "media", path, bytes as u64, quality)
                })
                .await
                .unwrap();
        }
        assert_eq!(lib.scan().await.adopted, 2, "the two adopted");
        lib
    }

    /// Upgrades the Titles `which` at once: each search finds its name at 1080p, and each
    /// Download completes with one video. Every Job succeeds.
    async fn upgrade(&self, which: &[usize]) {
        let found: Vec<String> = which
            .iter()
            .map(|&at| format!("{}.1080p.WEB-DL-GROUP", FILES[at].0))
            .collect();
        *self.offered.lock().unwrap() = found.iter().map(|n| release_from("fake", n)).collect();
        let mut jobs = Vec::new();
        for &at in which {
            let started = self.engine.search_title(self.titles[at].clone()).await;
            jobs.extend(started.unwrap());
        }
        assert_eq!(jobs.len(), which.len(), "an upgrade each");
        self.engine.tick().await.unwrap();
        for (at, added) in self.client.added().iter().enumerate() {
            let Some(name) = found.iter().find(|name| **name == added.name) else {
                continue;
            };
            let path = self.path(format!("downloads/{name}/{name}.mkv"));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let bytes = 200 + at;
            std::fs::write(&path, vec![2; bytes]).unwrap();
            let file = DownloadFile {
                path,
                bytes: bytes as u64,
            };
            let id = ClientDownloadId::new(format!("fake-{}", at + 1));
            self.client.complete(&id, vec![file]);
        }
        for _ in 0..3 {
            self.engine.tick().await.unwrap();
        }
        for job in &jobs {
            let (job, steps) = self.world.job(&self.engine, job).await;
            assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
        }
    }

    async fn scan(&self) -> MediaPathScan {
        let mut scanned = self.engine.scan_library().await.unwrap().unwrap();
        scanned
            .media_paths
            .remove(&MediaPathId::new("media"))
            .unwrap()
    }

    /// As a tidy script renames every Title's folder.
    fn rename_folders(&mut self) {
        let media = self.path("media");
        for (from, to) in RENAMED {
            std::fs::rename(media.join(from), media.join(to)).unwrap();
        }
        for (at, (from, to)) in self.at.iter_mut().zip(RENAMED) {
            *at = format!("{to}{}", &at[from.len()..]);
        }
    }

    /// Every file under the Media path, relative to it.
    fn on_disk(&self) -> Vec<String> {
        fn walk(root: &Path, dir: &Path, into: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(root, &path, into);
                } else {
                    into.push(path.strip_prefix(root).unwrap().display().to_string());
                }
            }
        }
        let mut found = Vec::new();
        let media = self.path("media");
        walk(&media, &media, &mut found);
        found.sort();
        found
    }

    /// The top folders under the Media path.
    fn folders(&self) -> Vec<String> {
        let mut folders: Vec<String> = std::fs::read_dir(self.path("media"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        folders.sort();
        folders
    }
}

/// The folders renamed, then each upgraded before any scan: the new file replaces the
/// moved one in its new folder, no old folder is made again, and a scan after finds nothing
/// new.
#[tokio::test(start_paused = true)]
async fn an_upgrade_replaces_a_moved_file_where_it_is_now() {
    let mut lib = Lib::new(100).await;
    lib.rename_folders();
    let renamed = lib.folders();
    lib.upgrade(&[0, 1, 2, 3]).await;
    let upgraded = [
        "Arrow Lake [2019]/Arrow Lake (2019) [WEBDL-1080p].mkv",
        "Brass Kite [2011]/Brass Kite (2011) [WEBDL-1080p].mkv",
        "Copper Fields (2015)/Season 01/Copper Fields - S01E01 [WEBDL-1080p].mkv",
        "Glass Harbour/Season 01/Glass Harbour - S01E01 [WEBDL-1080p].mkv",
    ];
    assert_eq!(lib.on_disk(), upgraded, "one copy each, in the new folder");
    assert_eq!(lib.folders(), renamed, "no old folder made again");
    let live: Vec<String> = upgraded
        .iter()
        .map(|path| format!("media:{path}"))
        .collect();
    assert_eq!(lib.live().await, live, "one live file each");
    let after = lib.scan().await;
    assert_eq!(
        (after.adopted, after.gone, after.moved),
        (0, 0, 0),
        "{after:#?}"
    );
    assert_eq!(after.unmatched_list, [], "{after:#?}");
}

/// The folders renamed, then each Title removed with deleting before any scan: the moved
/// files are deleted.
#[tokio::test(start_paused = true)]
async fn a_removal_deletes_a_moved_file_where_it_is_now() {
    let mut lib = Lib::new(100).await;
    lib.rename_folders();
    for title in lib.titles.clone() {
        let removal = lib
            .engine
            .remove_title(title, Commit::Apply, "local".into(), None)
            .await
            .unwrap();
        assert_eq!(
            (
                removal.kept,
                removal.files_not_found,
                removal.change.as_deref()
            ),
            (Vec::new(), Vec::new(), Some("removed · 1 file deleted")),
            "the moved file deleted"
        );
    }
    assert_eq!(lib.on_disk(), Vec::<String>::new(), "nothing left");
}

/// The files deleted: an upgrade places as for a Part with no file, in the one folder the
/// Title has, and a removal names its file in `files_not_found`. The `file_gone` Warning the
/// Job's scan raises is closed by that same placement or removal.
#[tokio::test(start_paused = true)]
async fn a_deleted_file_is_upgraded_as_none_and_a_removal_names_it_files_not_found() {
    let lib = Lib::new(100).await;
    let folders = lib.folders();
    // One at a time: a scan that finds a file gone cancels a Download for its Part.
    for (which, at) in lib.at.iter().enumerate() {
        std::fs::remove_file(lib.path("media").join(at)).unwrap();
        if which < 2 {
            lib.upgrade(&[which]).await;
        } else {
            let removal = lib
                .engine
                .remove_title(
                    lib.titles[which].clone(),
                    Commit::Apply,
                    "local".into(),
                    None,
                )
                .await
                .unwrap();
            assert_eq!(
                (removal.kept, removal.files_not_found),
                (Vec::new(), vec![LibraryPath::new(at.as_str())]),
                "named not found"
            );
        }
        let open = lib.open_warnings(WarningKind::FileGone).await;
        assert_eq!(open, [], "{at}");
        let closed = lib
            .store
            .call(|c| {
                Ok(c.query_row(
                    "SELECT count(*) FROM event WHERE name = 'warning_closed'
                         AND json_extract(payload, '$.warning.kind') = 'file_gone'",
                    [],
                    |row| row.get::<_, i64>(0),
                )?)
            })
            .await
            .unwrap();
        assert_eq!(closed, which as i64 + 1, "raised and closed for {at}");
    }
    assert_eq!(
        lib.on_disk(),
        [
            "Arrow Lake (2019)/Arrow Lake (2019) [WEBDL-1080p].mkv",
            "Glass Harbour (2020)/Season 01/Glass Harbour - S01E01 [WEBDL-1080p].mkv",
        ],
        "the upgrades placed"
    );
    assert_eq!(lib.folders(), folders, "no folder made twice");
}

/// The adopted film's folder moved out of the Media path: one file of four gone is past
/// `ask_before_dropping_more_than`, so the Job's scan is refused. The upgrade goes on as for a gone file:
/// placed under Bowerbird's name, its old folder not made again.
#[tokio::test(start_paused = true)]
async fn an_upgrade_whose_scan_is_refused_goes_on_as_for_a_gone_file() {
    let lib = Lib::new(10).await;
    std::fs::rename(
        lib.path("media/Brass.Kite.2011.720p.WEB-DL"),
        lib.path("elsewhere"),
    )
    .unwrap();
    // Refused, a scan changes nothing: the Job's own is refused the same way.
    let refused = lib.engine.scan_library().await.unwrap_err();
    assert!(
        refused.message.contains("ask_before_dropping_more_than ("),
        "{refused:?}"
    );
    lib.upgrade(&[2]).await;
    assert_eq!(
        lib.folders(),
        [
            "Arrow Lake (2019)",
            "Brass Kite (2011)",
            "Copper Fields",
            "Glass Harbour (2020)"
        ],
        "the old folder not made again"
    );
    let placed = lib.path("media/Brass Kite (2011)/Brass Kite (2011) [WEBDL-1080p].mkv");
    assert!(placed.is_file(), "placed under its own name");
}
