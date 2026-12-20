//! A show's life with the real Placer and Verify (#1002): each Download is small Matroska
//! files written in the test, read by `HeaderReader` and placed by `FilePlacer` into a temp
//! Media path. The end state is the folder tree and what `title_get` and `refusal_list` say.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests write their Downloads and read the Media path"
)]

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::{JobId, ProfileId, TitleId};
use bowerbird_core::plugin::{
    ClientDownloadId, DestinationPath, DownloadFile, PartMetadata, Placed, PlacementMethod, Placer,
    ReleaseDates, Retire, SourcePath, StorageProbe, TitleMetadata,
};
use bowerbird_core::{ExternalIds, Kind, OperationError, Release, Scope, Selection};
use bowerbird_engine::{Engine, EngineSettings, Plugins};
use bowerbird_library::OwnFolders;
use bowerbird_placer::FilePlacer;
use bowerbird_wants::want::{self, NewWant};
use common::World;
use futures::future::BoxFuture;
use serde_json::{Value, json};

const SHOW: &str = "Paper Lanterns (2023)";

/// Every Download's videos: Matroska headers, so Verify reads a running time and a picture.
#[derive(Clone, Copy)]
enum Video {
    Hd,
    FullHd,
    /// A one-minute 720p sample: Verify refuses it for a 45-minute episode.
    Sample,
}

impl Video {
    fn quality(self) -> &'static str {
        match self {
            Video::Hd | Video::Sample => "720p",
            Video::FullHd => "1080p",
        }
    }

    /// The recorded sample with its duration set to 45 minutes and its picture to the size.
    fn bytes(self) -> Vec<u8> {
        let mut bytes = include_bytes!("fixtures/recorded/sample-1m00s-1280x720.mkv").to_vec();
        let (width, height): (u16, u16) = match self {
            Video::Hd => (1280, 720),
            Video::FullHd => (1920, 1080),
            Video::Sample => return bytes,
        };
        // Duration (0x4489, 4-byte float, milliseconds), PixelWidth (0xB0), PixelHeight (0xBA).
        patch(
            &mut bytes,
            &[0x44, 0x89, 0x84],
            &(45.0 * 60_000.0_f32).to_be_bytes(),
        );
        patch(&mut bytes, &[0xB0, 0x82], &width.to_be_bytes());
        patch(&mut bytes, &[0xBA, 0x82], &height.to_be_bytes());
        bytes
    }
}

/// Overwrites the bytes after the first `element` (an id and its size).
fn patch(bytes: &mut [u8], element: &[u8], value: &[u8]) {
    let at = bytes
        .windows(element.len())
        .position(|window| window == element)
        .unwrap()
        + element.len();
    bytes[at..at + value.len()].copy_from_slice(value);
}

/// Season 1 of `episodes`, and with `special` a season 0 of one, all aired.
fn metadata(episodes: u32, special: bool) -> TitleMetadata {
    let part = |season: u32, number: u32| PartMetadata {
        absolute: None,
        running_minutes: Some(45),
        season: Some(season),
        number: Some(number),
        name: None,
        release_dates: ReleaseDates {
            air: Some(format!("2026-01-{number:02}")),
            ..ReleaseDates::default()
        },
        tvdb_id: None,
    };
    let mut parts: Vec<PartMetadata> = (1..=episodes).map(|number| part(1, number)).collect();
    if special {
        parts.insert(0, part(0, 1));
    }
    TitleMetadata {
        kind: Kind::Show,
        status: None,
        name: "Paper Lanterns".into(),
        year: Some(2023),
        ids: ExternalIds {
            tmdb_id: Some(900_001),
            ..ExternalIds::default()
        },
        parts,
        poster: None,
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        facts: Default::default(),
        orders: Vec::new(),
        language_names: Vec::new(),
    }
}

fn release(short: &str) -> Release {
    Release {
        bytes: None,
        ..common::release_from("tracker", &format!("Paper.Lanterns.{short}.WEB-DL-X"))
    }
}

/// The real Placer, noting the show's folder tree as it was before each file it placed there.
#[derive(Default)]
struct Watching {
    shows: PathBuf,
    /// `(destination, tree)`, relative to `shows`.
    seen: Mutex<Vec<(String, Vec<String>)>>,
}

impl Placer for Watching {
    fn place(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
        retire: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        if let Ok(relative) = destination.as_path().strip_prefix(&self.shows) {
            let seen = (relative.display().to_string(), tree(&self.shows));
            self.seen.lock().unwrap().push(seen);
        }
        FilePlacer.place(source, destination, job, methods, retire)
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        FilePlacer.probe(dir)
    }
}

/// Every file under `dir`, relative and sorted.
fn tree(dir: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, into: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, into);
            } else {
                into.push(path.strip_prefix(root).unwrap().display().to_string());
            }
        }
    }
    let mut files = Vec::new();
    walk(dir, dir, &mut files);
    files.sort();
    files
}

/// `Season 01/Paper Lanterns - S01E01 [WEBDL-1080p].mkv` under the show's folder.
fn episode(season: u32, code: &str, quality: &str) -> String {
    format!("{SHOW}/Season {season:02}/Paper Lanterns - {code} [WEBDL-{quality}].mkv")
}

struct Show {
    world: World,
    indexer: Arc<FakeFeed>,
    placer: Arc<Watching>,
    engine: Engine,
    title_id: TitleId,
    /// Downloads completed so far, `fake-1` first.
    completed: usize,
    /// The Feed's clock, Unix seconds.
    now: i64,
}

impl std::ops::Deref for Show {
    type Target = World;

    fn deref(&self) -> &World {
        &self.world
    }
}

impl Show {
    /// A Want for Paper Lanterns under `hd` (1080p, then 720p), matched and searched once
    /// with nothing out yet.
    async fn new(episodes: u32, specials: bool) -> Self {
        let mut world = World::with_media_paths(|dir| vec![("shows", dir.join("shows"))]);
        let own_folders = OwnFolders::state(world.dir.path())
            .with("engine.workspace_dir", world.path("workspaces"));
        world.library_config = world.library_config.clone().with_own_folders(own_folders);
        let indexer = FakeFeed::new(true);
        let placer = Arc::new(Watching {
            shows: world.path("shows"),
            ..Watching::default()
        });
        let plugins = Plugins {
            metadata_source: Arc::new(FakeMetadataSource {
                titles: vec![metadata(episodes, specials)],
            }),
            indexers: common::indexers(vec![("tracker", indexer.clone())]),
            profiles: common::profiles(json!({"hd": {
                "levels": [{ "resolution": "1080p" }, { "resolution": "720p" }],
                "choose_after": "0s",
            }})),
            container_reader: Arc::new(bowerbird_process::HeaderReader),
            placer: placer.clone(),
            ..world.plugins()
        };
        // Every video is read: nothing is placed on its size alone.
        let settings = EngineSettings {
            place_unchecked: false,
            ..world.settings()
        };
        let engine = world.engine(settings, plugins);
        let input = NewWant {
            kind: Kind::Show,
            name: "Paper Lanterns".into(),
            year: Some(2023),
            ids: ExternalIds::default(),
            scope: Scope {
                selection: Selection::All,
                future: true,
                specials,
            },
            profile_id: ProfileId::new("hd"),
        };
        let bus = world.bus.clone();
        let want = (world.store)
            .call(move |c| want::add(c, &bus, input, "local"))
            .await
            .unwrap();
        let show = Self {
            world,
            indexer,
            placer,
            engine,
            title_id: want.title.id,
            completed: 0,
            now: common::now(),
        };
        show.engine.pace_at(show.now).await;
        show.tick().await;
        show
    }

    async fn tick(&self) {
        for _ in 0..3 {
            self.engine.tick().await.unwrap();
        }
    }

    /// Searches the Title, which finds `shorts`: the names of what it added.
    async fn search(&self, shorts: &[&str]) -> Vec<String> {
        let before = self.client.added().len();
        self.indexer
            .find(shorts.iter().map(|short| release(short)).collect());
        self.engine
            .search_title(self.title_id.clone())
            .await
            .unwrap();
        self.tick().await;
        self.added_since(before)
    }

    /// `shorts` show up in the Feed, polled one Feed interval later: the names of what it
    /// added.
    async fn feed(&mut self, shorts: &[&str]) -> Vec<String> {
        let before = self.client.added().len();
        self.indexer
            .publish(shorts.iter().map(|short| release(short)));
        self.now += 16 * 60; // past the default 15-minute Feed interval
        self.engine.follow(self.now).await;
        self.tick().await;
        self.added_since(before)
    }

    fn added_since(&self, before: usize) -> Vec<String> {
        self.client.added()[before..]
            .iter()
            .map(|release| release.name.clone())
            .collect()
    }

    /// The next Download completes with a video per `(code, video)`, named the scene way
    /// and written under `downloads/` first.
    async fn complete(&mut self, files: &[(&str, Video)]) {
        self.completed += 1;
        let id = ClientDownloadId::new(format!("fake-{}", self.completed));
        let release = &self.client.added()[self.completed - 1].name;
        let files = files
            .iter()
            .map(|(code, video)| {
                let name = format!("Paper.Lanterns.{code}.{}.WEB-DL-X.mkv", video.quality());
                let path = self.path(format!("downloads/{release}/{name}"));
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                let bytes = video.bytes();
                std::fs::write(&path, &bytes).unwrap();
                DownloadFile {
                    path,
                    bytes: bytes.len() as u64,
                }
            })
            .collect();
        self.client.complete(&id, files);
        self.tick().await;
    }

    fn tree(&self) -> Vec<String> {
        tree(&self.path("shows"))
    }

    /// What the Placer saw since the last call.
    fn seen(&self) -> Vec<(String, Vec<String>)> {
        std::mem::take(&mut *self.placer.seen.lock().unwrap())
    }

    async fn call(&self, operation: &str, input: Value) -> Value {
        let mut registry = bowerbird_core::Registry::default();
        bowerbird_engine::register(&mut registry, &self.engine, &self.store).unwrap();
        let context = bowerbird_core::CallContext {
            caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
        };
        registry.call(context, operation, input).await.unwrap()
    }

    async fn title(&self) -> Value {
        self.call(
            "title_get",
            json!({"title_id": self.title_id, "held_or_wanted": true}),
        )
        .await
    }

    /// Each served Part's id and `S01E03`.
    fn codes(title: &Value) -> BTreeMap<String, String> {
        let mut codes = BTreeMap::new();
        for season in title["seasons"].as_array().unwrap() {
            for part in season["parts"].as_array().unwrap() {
                let code = format!(
                    "S{:02}E{:02}",
                    part["season"].as_u64().unwrap(),
                    part["number"].as_u64().unwrap()
                );
                codes.insert(part["id"].as_str().unwrap().to_owned(), code);
            }
        }
        codes
    }

    /// `S01E03 available` for each served Part, in order.
    async fn states(&self) -> Vec<String> {
        let title = self.title().await;
        let codes = Self::codes(&title);
        let mut states = Vec::new();
        for season in title["seasons"].as_array().unwrap() {
            for part in season["parts"].as_array().unwrap() {
                let code = &codes[part["id"].as_str().unwrap()];
                states.push(format!("{code} {}", part["state"].as_str().unwrap()));
            }
        }
        states
    }

    /// Each live media file's path with the Parts it serves.
    async fn files(&self) -> Vec<(String, Vec<String>)> {
        let title = self.title().await;
        let codes = Self::codes(&title);
        let mut files: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for file in title["media_files"].as_array().unwrap() {
            let code = codes[file["part_id"].as_str().unwrap()].clone();
            let path = file["path"].as_str().unwrap().to_owned();
            files.entry(path).or_default().push(code);
        }
        files.into_iter().collect()
    }

    /// Whether the Title's Want is still open.
    async fn wanted(&self) -> bool {
        !self.title().await["want"].is_null()
    }

    /// `(part, release name)` of each Refusal, newest first.
    async fn refusals(&self) -> Vec<(String, String)> {
        let codes = Self::codes(&self.title().await);
        let listed = self
            .call("refusal_list", json!({"title_id": self.title_id}))
            .await;
        listed["refusals"]
            .as_array()
            .unwrap()
            .iter()
            .map(|refusal| {
                (
                    codes[refusal["part_id"].as_str().unwrap()].clone(),
                    refusal["release_name"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    }

    /// The `cause` of each `release_refused` Event, oldest first.
    async fn refused_causes(&self) -> Vec<String> {
        self.store
            .call(|c| {
                let mut statement = c.prepare(
                    "SELECT json_extract(payload, '$.cause') FROM event
                     WHERE name = 'release_refused' ORDER BY id",
                )?;
                let rows = statement.query_map([], |r| r.get(0))?;
                Ok(rows.collect::<Result<_, _>>()?)
            })
            .await
            .unwrap()
    }
}

fn names(shorts: &[&str]) -> Vec<String> {
    shorts.iter().map(|short| release(short).name).collect()
}

/// `episode(1, code, quality)` for each code.
fn placed(codes: &[&str], quality: &str) -> Vec<String> {
    codes.iter().map(|code| episode(1, code, quality)).collect()
}

#[tokio::test]
async fn a_pack_missing_an_episode_places_the_rest_and_a_later_search_finds_it() {
    let mut show = Show::new(5, false).await;
    assert_eq!(show.search(&["S01.1080p"]).await, names(&["S01.1080p"]));
    let pack = ["S01E01", "S01E02", "S01E04", "S01E05"];
    show.complete(&pack.map(|code| (code, Video::FullHd))).await;

    assert_eq!(show.tree(), placed(&pack, "1080p"));
    assert_eq!(
        show.states().await,
        [
            "S01E01 available",
            "S01E02 available",
            "S01E03 missing",
            "S01E04 available",
            "S01E05 available",
        ]
    );
    assert_eq!(
        show.refusals().await,
        [("S01E03".to_owned(), release("S01.1080p").name)]
    );
    assert_eq!(show.refused_causes().await, ["no_video"]);
    assert!(show.wanted().await);

    // The pack is found again, refused for S01E03: its single is taken instead.
    assert_eq!(
        show.search(&["S01.1080p", "S01E03.1080p"]).await,
        names(&["S01E03.1080p"])
    );
    show.complete(&[("S01E03", Video::FullHd)]).await;
    assert_eq!(
        show.tree(),
        placed(&["S01E01", "S01E02", "S01E03", "S01E04", "S01E05"], "1080p")
    );
    assert!(
        show.states()
            .await
            .iter()
            .all(|s| s.ends_with(" available")),
        "{:?}",
        show.states().await
    );
    assert!(show.wanted().await, "the show may get more");
}

#[tokio::test]
async fn a_double_episode_file_serves_both_parts() {
    let mut show = Show::new(5, false).await;
    // A double is no full season, so it scores as the single (#2657): each fills its own
    // episodes (4.7), the single first.
    assert_eq!(
        show.search(&["S01E01.1080p", "S01E04E05.1080p"]).await,
        names(&["S01E01.1080p", "S01E04E05.1080p"])
    );
    show.complete(&[("S01E01", Video::FullHd)]).await;
    show.complete(&[("S01E04E05", Video::FullHd)]).await;

    // The name gives both episodes (#1013).
    let single = episode(1, "S01E01", "1080p");
    let file = episode(1, "S01E04-E05", "1080p");
    assert_eq!(show.tree(), [single.clone(), file.clone()]);
    assert_eq!(
        show.files().await,
        [
            (single, vec!["S01E01".to_owned()]),
            (file, vec!["S01E04".to_owned(), "S01E05".to_owned()])
        ]
    );
    assert_eq!(
        show.states().await,
        [
            "S01E01 available",
            "S01E02 missing",
            "S01E03 missing",
            "S01E04 available",
            "S01E05 available",
        ]
    );
}

#[tokio::test]
async fn a_wanted_special_is_placed_under_season_00() {
    let mut show = Show::new(3, true).await;
    assert_eq!(
        show.search(&["S00E01.1080p", "S01.1080p"]).await,
        names(&["S00E01.1080p", "S01.1080p"])
    );
    show.complete(&[("S00E01", Video::FullHd)]).await;
    let season = ["S01E01", "S01E02", "S01E03"];
    show.complete(&season.map(|code| (code, Video::FullHd)))
        .await;

    let mut placed = placed(&season, "1080p");
    placed.insert(0, episode(0, "S00E01", "1080p"));
    assert_eq!(show.tree(), placed);
    assert_eq!(
        show.states().await,
        [
            "S00E01 available",
            "S01E01 available",
            "S01E02 available",
            "S01E03 available",
        ]
    );
    assert!(show.wanted().await, "the show may get more");
}

/// A single upgrades one episode, then a pack from the Feed the four left at 720p. Each new
/// file goes in while the old one is still there; the old one is gone after.
#[tokio::test]
async fn an_upgrade_removes_the_old_files_only_after_the_new_are_in() {
    let mut show = Show::new(5, false).await;
    assert_eq!(show.search(&["S01.720p"]).await, names(&["S01.720p"]));
    let all = ["S01E01", "S01E02", "S01E03", "S01E04", "S01E05"];
    show.complete(&all.map(|code| (code, Video::Hd))).await;
    assert_eq!(show.tree(), placed(&all, "720p"));
    show.seen();

    assert_eq!(
        show.search(&["S01E02.1080p"]).await,
        names(&["S01E02.1080p"])
    );
    let neighbors = ["S01E01", "S01E03", "S01E04", "S01E05"];
    let inodes = |show: &Show| -> Vec<u64> {
        placed(&neighbors, "720p")
            .iter()
            .map(|path| {
                let path = show.path("shows").join(path);
                std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(path).unwrap())
            })
            .collect()
    };
    let before = inodes(&show);
    show.complete(&[("S01E02", Video::FullHd)]).await;
    let mut expected = placed(&neighbors, "720p");
    expected.push(episode(1, "S01E02", "1080p"));
    expected.sort();
    assert_eq!(show.tree(), expected);
    assert_eq!(inodes(&show), before, "the neighbors are the same files");
    let old = episode(1, "S01E02", "720p");
    assert_eq!(
        show.seen(),
        [(episode(1, "S01E02", "1080p"), placed(&all, "720p"))],
        "{old} still there when its upgrade was placed"
    );

    assert_eq!(show.feed(&["S01.1080p"]).await, names(&["S01.1080p"]));
    show.complete(&all.map(|code| (code, Video::FullHd))).await;
    assert_eq!(show.tree(), placed(&all, "1080p"));
    let seen = show.seen();
    let destinations: Vec<&str> = seen.iter().map(|(to, _)| to.as_str()).collect();
    assert_eq!(destinations, placed(&neighbors, "1080p"));
    for (to, tree) in &seen {
        let old = to.replace("1080p", "720p");
        assert!(tree.contains(&old), "{old} was gone before {to} was placed");
    }
    assert!(
        show.states()
            .await
            .iter()
            .all(|s| s.ends_with(" available")),
        "{:?}",
        show.states().await
    );
}

/// #1666: a season pack picked over two held episodes and one missing. One episode fails
/// Verify, so the pack places nothing (5.4). The held files stay Bowerbird's choice; the
/// missing episode waits at needs help for the person (4.9).
/// Mutation: `start_picked` marks every Part: S01E01 and S01E02 read picked.
/// Mutation: `start_picked` marks no Part: S01E03 does not read picked.
#[tokio::test]
async fn a_failed_pack_pick_marks_only_the_missing_episode() {
    let mut show = Show::new(3, false).await;
    assert_eq!(show.search(&["S01.1080p"]).await, names(&["S01.1080p"]));
    let held = ["S01E01", "S01E02"];
    show.complete(&held.map(|code| (code, Video::FullHd))).await;
    assert_eq!(show.tree(), placed(&held, "1080p"));

    show.indexer.find(vec![release("S01.720p")]);
    let pick = json!({"title_id": show.title_id, "release_name": release("S01.720p").name});
    show.call("want_search", pick).await;
    show.tick().await;
    assert_eq!(show.added_since(1), names(&["S01.720p"]));
    show.complete(&[
        ("S01E01", Video::Hd),
        ("S01E02", Video::Sample),
        ("S01E03", Video::Hd),
    ])
    .await;

    assert_eq!(show.tree(), placed(&held, "1080p"));
    assert_eq!(
        show.states().await,
        ["S01E01 available", "S01E02 available", "S01E03 needs_help"]
    );
    assert_eq!(show.picked().await, ["S01E03"]);
}

impl Show {
    /// The codes of the Parts marked picked, in order.
    async fn picked(&self) -> Vec<String> {
        let codes = Self::codes(&self.title().await);
        let title_id = self.title_id.clone();
        let ids = self
            .store
            .call(move |c| want::picked(c, &title_id))
            .await
            .unwrap();
        let mut picked: Vec<String> = ids.iter().map(|id| codes[id.as_str()].clone()).collect();
        picked.sort();
        picked
    }
}
