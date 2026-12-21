//! BEHAVIORS.md 8.2 and 8.11 across a whole flow (#994): over a Library laid out the way a person
//! might have it, two scans change nothing on disk, and an upgrade and a removal change only
//! the files they must. Real Placer, Verify and container reader on a temp folder.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out and read their own Library"
)]

mod common;

use std::collections::BTreeMap;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::{Arc, Mutex};

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, MediaPathId, PartId, ProfileId, TitleId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile, IndexerProtocol};
use bowerbird_core::want::{FileNumbering, PartNumber};
use bowerbird_core::{ExternalIds, Kind, PartState, Release, Scope};
use bowerbird_engine::{Engine, EngineSettings, Indexers, JobState, Plugins};
use bowerbird_files::placer::FilePlacer;
use bowerbird_library::{LibraryConfig, LibraryScanOutput, OwnFolders, Unmatchable};
use bowerbird_wants::want::{self, Commit, NewWant};
use common::{World, release_from};
use tokio::sync::watch;

/// Verify reads 1h52m and a 1920x800 picture.
const FILM: &[u8] = include_bytes!("fixtures/ffmpeg/film-1h52m-1920x800.avi");

/// The Library before Bowerbird saw it, under the Media path: each file and its bytes.
/// Nothing follows Bowerbird's naming.
const LAID_OUT: &[(&str, Option<&[u8]>)] = &[
    ("dune_2021_bluray/Dune.2021.720p.WEB-DL.avi", None),
    (
        "dune_2021_bluray/Dune.2021.720p.WEB-DL.en.srt",
        Some(b"1\n00:00:01,000 --> 00:00:02,000\nhi\n"),
    ),
    (
        "dune_2021_bluray/notes.txt",
        Some(b"ripped from my own copy"),
    ),
    ("dune_2021_bluray/Extras/Behind the Scenes.avi", None),
    ("Severance (2022)/S1/Severance.S01E01.720p.WEB-DL.avi", None),
    (
        "Severance (2022)/S1/Severance.S01E01.720p.WEB-DL.en.srt",
        Some(b"subtitles"),
    ),
    (
        "Severance (2022)/S1/Severance.S01E02.1080p.WEB-DL.avi",
        None,
    ),
    (
        "Severance (2022)/tvshow.nfo",
        Some(b"<tvshow><title>Severance</title></tvshow>"),
    ),
    // Two films loose side by side: removing one leaves the other.
    ("Arrival.2016.720p.WEB-DL.avi", None),
    (
        "Arrival.2016.720p.WEB-DL.en.srt",
        Some(b"arrival subtitles"),
    ),
    ("Heat.1995.1080p.BluRay.avi", None),
    // A name that places nothing; its .nfo does.
    ("kodi rip/movie.avi", None),
    (
        "kodi rip/movie.nfo",
        Some(b"<movie><title>Night Raid</title><year>2024</year></movie>"),
    ),
    // No year anywhere: unmatched.
    ("Holiday clips/beach.avi", None),
];

const DUNE_HELD: &str = "dune_2021_bluray/Dune.2021.720p.WEB-DL.avi";
const EPISODE_HELD: &str = "Severance (2022)/S1/Severance.S01E01.720p.WEB-DL.avi";
const ARRIVAL: &str = "Arrival.2016.720p.WEB-DL.avi";
/// Recorded before the first scan, never on disk: the scan marks it gone.
const GONE: &str = "Collateral (2004)/Collateral.2004.720p.WEB-DL.avi";

/// What one entry under the Media path is. A folder's own size and time change whenever a
/// file in it comes or goes, so only its inode is kept: it is not renamed or replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Entry {
    File {
        bytes: u64,
        mtime_ns: i64,
        inode: u64,
    },
    Folder {
        inode: u64,
    },
}

/// Every entry under `root`, by path relative to it.
fn snapshot(root: &Path) -> BTreeMap<String, Entry> {
    fn walk(root: &Path, dir: &Path, into: &mut BTreeMap<String, Entry>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let metadata = std::fs::symlink_metadata(&path).unwrap();
            let relative = path.strip_prefix(root).unwrap().display().to_string();
            if metadata.is_dir() {
                into.insert(
                    relative,
                    Entry::Folder {
                        inode: metadata.ino(),
                    },
                );
                walk(root, &path, into);
            } else {
                let mtime_ns = metadata.mtime() * 1_000_000_000 + metadata.mtime_nsec();
                let file = Entry::File {
                    bytes: metadata.len(),
                    mtime_ns,
                    inode: metadata.ino(),
                };
                into.insert(relative, file);
            }
        }
    }
    let mut found = BTreeMap::new();
    walk(root, root, &mut found);
    found
}

/// What changed between two snapshots, by path.
#[derive(Debug, Default, PartialEq, Eq)]
struct Differences<'a> {
    gone: Vec<&'a str>,
    /// Written to or replaced; for a folder, made anew.
    changed: Vec<&'a str>,
    new: Vec<String>,
}

fn differences<'a>(
    before: &'a BTreeMap<String, Entry>,
    after: &BTreeMap<String, Entry>,
) -> Differences<'a> {
    let mut differences = Differences::default();
    for (path, entry) in before {
        match after.get(path) {
            None => differences.gone.push(path),
            Some(now) if now != entry => differences.changed.push(path),
            Some(_) => {}
        }
    }
    differences.new = after
        .keys()
        .filter(|path| !before.contains_key(*path))
        .cloned()
        .collect();
    differences
}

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

impl Lib {
    /// Media path `media`, taking films and shows, laid out as [`LAID_OUT`]. Deleting removed
    /// Titles' files is allowed; nothing is placed unread.
    fn new() -> Self {
        let mut world = World::with_media_paths(|dir| vec![("media", dir.join("media"))]);
        // One file in ten gone would refuse the scan; this Library is small.
        let mut libraries = (*common::library(&[("media", world.path("media"))])).clone();
        for library in libraries.values_mut() {
            library.ask_before_dropping_more_than = bowerbird_core::Percent::whole(100);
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
            container_reader: Arc::new(bowerbird_files::process::HeaderReader),
            placer: Arc::new(FilePlacer),
            ..world.plugins()
        };
        let settings = EngineSettings {
            take_files_it_cannot_check: false,
            delete_files_of_removed_titles: true,
            ..world.settings()
        };
        let engine = world.engine(settings, plugins);
        for (path, bytes) in LAID_OUT {
            let path = world.path("media").join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, bytes.unwrap_or(FILM)).unwrap();
        }
        Self {
            world,
            offered,
            engine,
        }
    }

    fn snapshot(&self) -> BTreeMap<String, Entry> {
        snapshot(&self.path("media"))
    }

    /// Wants for Dune and Severance's first two episodes under `up`, nothing held yet, and a
    /// film recorded at [`GONE`].
    async fn wants(&self) -> (TitleId, TitleId) {
        let (dune, _) = self
            .matched_film("Dune", 2021, "up", PartState::Missing, None)
            .await;
        let bus = self.bus.clone();
        let severance = self
            .store
            .call(move |c| {
                let new = NewWant {
                    kind: Kind::Show,
                    name: "Severance".into(),
                    year: Some(2022),
                    ids: ExternalIds {
                        tvdb_id: Some(371_980),
                        ..ExternalIds::default()
                    },
                    scope: Scope::default(),
                    profile_id: ProfileId::new("up"),
                };
                let want = want::add(c, &bus, new, "local")?;
                c.execute(
                    "UPDATE want SET body = json_set(body, '$.matched_at', '2026-12-11T00:00:00Z')
                     WHERE id = ?1",
                    [&want.id],
                )?;
                for number in [1, 2] {
                    let numbering = FileNumbering::Numbered(PartNumber { season: 1, number });
                    let part = want::show_part(c, &want.title.id, &numbering)?;
                    c.execute(
                        "UPDATE part SET body = json_set(body, '$.release_dates.air', '2022-02-18')
                         WHERE id = ?1",
                        [&part],
                    )?;
                }
                let (collateral, _) = want::title_for(
                    c,
                    Kind::Film,
                    "Collateral",
                    Some(2004),
                    &ExternalIds::default(),
                )?
                .unwrap();
                let part: PartId = want::film_part(c, &collateral)?;
                want::set_part_state(c, &part, PartState::Available)?;
                common::hold(
                    c,
                    &part,
                    "media",
                    GONE,
                    FILM.len() as u64,
                    r#"{"source":"web_dl","resolution":"720p","modifier":null}"#,
                )?;
                Ok(want.title.id)
            })
            .await
            .unwrap();
        (dune.title.id, severance)
    }

    async fn scan(&self) -> LibraryScanOutput {
        self.engine.scan_library().await.unwrap().unwrap()
    }

    /// Searches the Title, which finds `<name>.1080p.WEB-DL-GROUP`, and completes its
    /// Download with one video written under `downloads/`.
    async fn upgrade(&self, title: &TitleId, name: &str) {
        let found = format!("{name}.1080p.WEB-DL-GROUP");
        *self.offered.lock().unwrap() = vec![release_from("fake", &found)];
        let mut jobs = self.engine.search_title(title.clone()).await.unwrap();
        assert_eq!(jobs.len(), 1, "{name}: an upgrade starts");
        let job = jobs.remove(0);
        self.engine.tick().await.unwrap();
        let added = self.client.added();
        assert_eq!(
            added.last().unwrap().name,
            found,
            "{name}: the found release is grabbed"
        );
        let path = self.path(format!("downloads/{found}/{found}.avi"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, FILM).unwrap();
        let file = DownloadFile {
            path,
            bytes: FILM.len() as u64,
        };
        let id = ClientDownloadId::new(format!("fake-{}", added.len()));
        self.client.complete(&id, vec![file]);
        self.engine.tick().await.unwrap();
        let (job, steps) = self.world.job(&self.engine, &job).await;
        assert_eq!(job.state, JobState::Succeeded, "{name}: {steps:#?}");
    }
}

#[tokio::test]
async fn a_scan_an_upgrade_and_a_removal_change_only_their_own_files() {
    let lib = Lib::new();
    let (dune, severance) = lib.wants().await;
    let before = lib.snapshot();

    let first = lib.scan().await;
    let media = &first.media_paths[&MediaPathId::new("media")];
    assert_eq!(media.refused, None, "{first:#?}");
    let mut adopted: Vec<&str> = media.adopted_list.iter().map(|a| a.path.as_str()).collect();
    adopted.sort_unstable();
    assert_eq!(
        adopted,
        [
            ARRIVAL,
            "Heat.1995.1080p.BluRay.avi",
            "Severance (2022)/S1/Severance.S01E01.720p.WEB-DL.avi",
            "Severance (2022)/S1/Severance.S01E02.1080p.WEB-DL.avi",
            DUNE_HELD,
            "kodi rip/movie.avi",
        ],
        "{media:#?}"
    );
    let unmatched: Vec<(&str, Unmatchable)> = media
        .unmatched_list
        .iter()
        .map(|u| (u.path.as_str(), u.reason))
        .collect();
    assert_eq!(
        unmatched,
        [("Holiday clips/beach.avi", Unmatchable::NoYear)]
    );
    let gone: Vec<&str> = media.gone_list.iter().map(|p| p.as_str()).collect();
    assert_eq!(gone, [GONE]);
    assert_eq!(
        differences(&before, &lib.snapshot()),
        Differences::default()
    );

    let second = lib.scan().await;
    let media = &second.media_paths[&MediaPathId::new("media")];
    assert_eq!(
        (media.adopted, media.known, media.gone),
        (0, 6, 0),
        "{media:#?}"
    );
    assert_eq!(
        differences(&before, &lib.snapshot()),
        Differences::default()
    );

    let arrival = first.media_paths[&MediaPathId::new("media")]
        .adopted_list
        .iter()
        .find(|a| a.path.as_str() == ARRIVAL)
        .unwrap()
        .title_id
        .clone();
    lib.upgrade(&dune, "Dune.2021").await;
    lib.upgrade(&severance, "Severance.S01E01").await;
    let removal = lib
        .engine
        .remove_title(arrival, Commit::Apply, "local".into(), None)
        .await
        .unwrap();
    assert_eq!(removal.kept, Vec::<String>::new());

    // Only the two retired files and the removed Title's video go; new files join the
    // folders already there.
    assert_eq!(
        differences(&before, &lib.snapshot()),
        Differences {
            gone: vec![ARRIVAL, EPISODE_HELD, DUNE_HELD],
            changed: Vec::new(),
            new: vec![
                "Severance (2022)/S1/Severance - S01E01 [WEBDL-1080p].avi".into(),
                "dune_2021_bluray/Dune (2021) [WEBDL-1080p].avi".into(),
            ],
        }
    );
}
