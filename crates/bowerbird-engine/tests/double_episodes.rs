//! A multi-episode file of two episodes against single episodes, placed by the real Placer into a real
//! folder (#1013): its name carries both numbers, and an upgrade either way leaves no
//! stale file.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests set up and read their own files"
)]

use crate::common;

use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::ProfileId;
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFile, PartMetadata, ReleaseDates, TitleMetadata,
};
use bowerbird_core::{ExternalIds, Kind, Release, Scope};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_files::placer::FilePlacer;
use bowerbird_library::OwnFolders;
use bowerbird_wants::want::{self, NewWant};
use common::World;
use serde_json::json;

const SEASON: &str = "shows/Moss Lane (2021)/Season 02";

struct Show {
    world: World,
    indexer: Arc<FakeFeed>,
    engine: Engine,
    now: i64,
    finished: usize,
}

impl Show {
    /// Moss Lane, season 2 episodes 5 and 6, wanted under 1080p web then 720p web.
    async fn new() -> Self {
        Self::with(&[5, 6]).await
    }

    async fn with(numbers: &[u32]) -> Self {
        let mut world = World::with_media_paths(|dir| vec![("shows", dir.join("shows"))]);
        let own_folders = OwnFolders::state(world.dir.path())
            .with("engine.workspace_dir", world.path("workspaces"));
        world.library_config = world.library_config.clone().with_own_folders(own_folders);
        let episode = |number: u32| PartMetadata {
            absolute: None,
            running_minutes: None,
            season: Some(2),
            number: Some(number),
            name: None,
            release_dates: ReleaseDates {
                air: Some("2026-01-05".to_owned()),
                ..ReleaseDates::default()
            },
            tvdb_id: None,
        };
        let metadata = TitleMetadata {
            ids: ExternalIds {
                tmdb_id: Some(10_013),
                ..ExternalIds::default()
            },
            parts: numbers.iter().map(|&number| episode(number)).collect(),
            ..TitleMetadata::new(Kind::Show, "Moss Lane", Some(2021))
        };
        let indexer = FakeFeed::new(true);
        let plugins = Plugins {
            metadata_source: Arc::new(FakeMetadataSource {
                titles: vec![metadata],
            }),
            indexers: common::indexers(vec![("tracker", indexer.clone())]),
            profiles: common::profiles(json!({"hd": {
                "levels": [{ "resolution": "1080p" }, { "resolution": "720p" }],
            }})),
            placer: Arc::new(FilePlacer),
            ..world.plugins()
        };
        let engine = world.engine(world.settings(), plugins);
        let input = NewWant {
            kind: Kind::Show,
            name: "Moss Lane".into(),
            year: Some(2021),
            ids: ExternalIds::default(),
            scope: Scope::default(),
            profile_id: ProfileId::new("hd"),
        };
        let bus = world.bus.clone();
        (world.store)
            .call(move |c| want::add(c, &bus, input, "local"))
            .await
            .unwrap();
        let now = common::now();
        engine.pace_at(now).await;
        let show = Self {
            world,
            indexer,
            engine,
            now,
            finished: 0,
        };
        show.tick().await;
        show
    }

    async fn tick(&self) {
        for _ in 0..3 {
            self.engine.tick().await.unwrap();
        }
    }

    /// The Feed brings `Moss.Lane.<short>.WEB-DL-GROUP`, and its Download completes with a
    /// video per entry of `videos` (`S02E05`); one with none brings `<short>` alone.
    async fn grab(&mut self, short: &str, videos: &[&str]) {
        let name = format!("Moss.Lane.{short}.WEB-DL-GROUP");
        self.indexer.publish([release(&name)]);
        self.now += 16 * 60;
        self.engine.follow(self.now).await;
        self.tick().await;
        let added = self.world.client.added();
        assert_eq!(added.len(), self.finished + 1, "{name} is taken");
        let videos: Vec<String> = match videos {
            [] => vec![name.clone()],
            codes => codes
                .iter()
                .map(|code| format!("Moss.Lane.{code}.1080p.WEB-DL-GROUP"))
                .collect(),
        };
        let files = videos
            .iter()
            .map(|video| {
                let path = self.world.path(format!("downloads/{name}/{video}.mkv"));
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, video.as_bytes()).unwrap();
                let bytes = u64::try_from(video.len()).unwrap();
                DownloadFile { path, bytes }
            })
            .collect();
        let id = ClientDownloadId::new(format!("fake-{}", added.len()));
        self.world.client.complete(&id, files);
        self.finished = added.len();
        self.tick().await;
    }

    /// The videos in the season's folder, by name.
    fn season(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.world.path(SEASON))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// The live media files' paths, one per Part.
    async fn live(&self) -> Vec<String> {
        self.world
            .store
            .call(|c| {
                let mut statement = c.prepare(
                    "SELECT json_extract(body, '$.path') FROM media_file
                     WHERE json_extract(body, '$.replaced_by') IS NULL
                         AND json_extract(body, '$.gone_at') IS NULL
                     ORDER BY 1",
                )?;
                let rows = statement.query_map([], |r| r.get::<_, String>(0))?;
                Ok(rows.collect::<Result<Vec<String>, _>>()?)
            })
            .await
            .unwrap()
    }
}

fn release(name: &str) -> Release {
    common::release_from("tracker", name)
}

const DOUBLE_720: &str = "Moss Lane - S02E05-E06 [WEBDL-720p].mkv";
const DOUBLE_1080: &str = "Moss Lane - S02E05-E06 [WEBDL-1080p].mkv";
const E05_720: &str = "Moss Lane - S02E05 [WEBDL-720p].mkv";
const E06_720: &str = "Moss Lane - S02E06 [WEBDL-720p].mkv";
const E05_1080: &str = "Moss Lane - S02E05 [WEBDL-1080p].mkv";
const E06_1080: &str = "Moss Lane - S02E06 [WEBDL-1080p].mkv";

fn in_season(name: &str) -> String {
    format!("Moss Lane (2021)/Season 02/{name}")
}

/// An upgrade of a multi-episode file must hold both episodes (engine.md): here a pack
/// of two single files.
#[tokio::test]
async fn two_singles_replace_a_double_episode_file() {
    let mut show = Show::new().await;
    show.grab("S02E05E06.720p", &[]).await;
    assert_eq!(show.season(), [DOUBLE_720]);
    assert_eq!(
        show.live().await,
        [in_season(DOUBLE_720), in_season(DOUBLE_720)]
    );

    show.grab("S02.1080p", &["S02E05", "S02E06"]).await;
    assert_eq!(show.season(), [E05_1080, E06_1080]);
    assert_eq!(
        show.live().await,
        [in_season(E05_1080), in_season(E06_1080)]
    );
}

#[tokio::test]
async fn a_double_episode_file_replaces_both_singles() {
    let mut show = Show::new().await;
    show.grab("S02E05.720p", &[]).await;
    show.grab("S02E06.720p", &[]).await;
    assert_eq!(show.season(), [E05_720, E06_720]);

    show.grab("S02E05E06.1080p", &[]).await;
    assert_eq!(show.season(), [DOUBLE_1080]);
    assert_eq!(
        show.live().await,
        [in_season(DOUBLE_1080), in_season(DOUBLE_1080)]
    );
}

/// The name has no room for 60 episodes with gaps; the rows hold them all, and a scan after
/// placing changes none.
#[tokio::test]
async fn a_file_whose_name_leaves_episodes_out_holds_them_all_after_a_scan() {
    let numbers: Vec<u32> = (0..60).map(|n| n * 2 + 1).collect();
    let mut show = Show::with(&numbers).await;
    let codes: String = numbers.iter().map(|n| format!("E{n:02}")).collect();
    show.grab(&format!("S02{codes}.1080p"), &[]).await;
    let [name] = &show.season()[..] else {
        panic!("one file: {:?}", show.season());
    };
    assert!(name.contains(" more [WEBDL-1080p] ["), "{name}");
    let held = vec![in_season(name); 60];
    assert_eq!(show.live().await, held);
    show.engine.scan_library().await.unwrap().unwrap();
    assert_eq!(show.live().await, held);
}
