//! A multi-episode file of two episodes against single episodes, placed by the real Placer into a real
//! folder: its name carries both numbers, and an upgrade either way leaves no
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

use std::ops::Deref;
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::ProfileId;
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFile, PartMetadata, ReleaseDates, TitleMetadata,
};
use bowerbird_core::{ExternalIds, Kind, Scope};
use bowerbird_library::OwnFolders;
use bowerbird_library::placer::FilePlacer;
use bowerbird_titles::want::{self, NewWant};
use common::{Rig, World, levels, release_from};
use serde_json::json;

const SEASON: &str = "shows/Moss Lane (2021)/Season 02";

struct Show {
    rig: Rig,
    indexer: Arc<FakeFeed>,
    now: i64,
    finished: usize,
    /// A downloaded video nobody may open: placed by a hard link, it cannot be confirmed.
    unconfirmed: Option<&'static str>,
}

impl Deref for Show {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Show {
    /// Moss Lane, `numbers` of season 2, wanted under 2160p, 1080p then 720p.
    async fn new(numbers: &[u32]) -> Self {
        let mut world = World::with_media_paths(|dir| vec![("shows", dir.join("shows"))]);
        let own_folders = OwnFolders::config(world.dir.path())
            .with("engine.workspace_dir", world.path("workspaces"));
        world.live_library = world.live_library.clone().with_own_folders(own_folders);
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
        let hd = json!({ "hd": levels(&["2160p", "1080p", "720p"]) });
        let rig = Rig::with(world, hd, |plugins| {
            plugins.metadata_source = Arc::new(FakeMetadataSource {
                titles: vec![metadata],
            });
            plugins.indexers = common::indexers(vec![("tracker", indexer.clone())]);
            plugins.placer = Arc::new(FilePlacer);
        });
        let input = NewWant {
            kind: Kind::Show,
            name: "Moss Lane".into(),
            year: Some(2021),
            ids: ExternalIds::default(),
            scope: Scope::default(),
            profile_id: ProfileId::new("hd"),
        };
        let bus = rig.bus.clone();
        (rig.store)
            .call(move |c| want::add(c, &bus, input, "local"))
            .await
            .unwrap();
        let now = common::now();
        rig.engine.pace_at(now).await;
        rig.tick().await;
        Self {
            rig,
            indexer,
            now,
            finished: 0,
            unconfirmed: None,
        }
    }

    /// The Feed brings `Moss.Lane.<short>.WEB-DL-GROUP`, and its Download completes with a
    /// video per entry of `videos` (`S02E05.1080p`); one with none brings `<short>` alone.
    async fn grab(&mut self, short: &str, videos: &[&str]) {
        let named = |short: &str| format!("Moss.Lane.{short}.WEB-DL-GROUP");
        let name = named(short);
        self.indexer.publish([release_from("tracker", &name)]);
        self.now += 16 * 60;
        self.engine.follow(self.now).await;
        self.tick().await;
        let added = self.client.added();
        assert_eq!(added.len(), self.finished + 1, "{name} is taken");
        let videos = if videos.is_empty() { &[short] } else { videos };
        let unconfirmed = self.unconfirmed.map(named);
        let files = (videos.iter().map(|video| named(video)))
            .map(|video| {
                let path = self.path(format!("downloads/{name}/{video}.mkv"));
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, video.as_bytes()).unwrap();
                if unconfirmed.as_ref() == Some(&video) {
                    std::fs::set_permissions(&path, PermissionsExt::from_mode(0o000)).unwrap();
                }
                let bytes = u64::try_from(video.len()).unwrap();
                DownloadFile { path, bytes }
            })
            .collect();
        let id = ClientDownloadId::new(format!("fake-{}", added.len()));
        self.client.complete(&id, files);
        self.finished = added.len();
        self.tick().await;
    }

    /// The videos in the season's folder, by name.
    fn season(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.path(SEASON))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// The live media files' paths, one per Part.
    async fn live(&self) -> Vec<String> {
        self.rig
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

const DOUBLE_1080: &str = "Moss Lane - S02E05-E06 [WEBDL-1080p].mkv";
const E05_720: &str = "Moss Lane - S02E05 [WEBDL-720p].mkv";
const E06_720: &str = "Moss Lane - S02E06 [WEBDL-720p].mkv";
const E05_2160: &str = "Moss Lane - S02E05 [WEBDL-2160p].mkv";
const E06_2160: &str = "Moss Lane - S02E06 [WEBDL-2160p].mkv";

fn in_season(name: &str) -> String {
    format!("Moss Lane (2021)/Season 02/{name}")
}

/// An upgrade of a multi-episode file must hold both episodes (engine.md): here a pack
/// of two single files.
#[tokio::test]
async fn a_double_episode_file_replaces_both_singles_and_two_singles_replace_it() {
    let mut show = Show::new(&[5, 6]).await;
    show.grab("S02E05.720p", &[]).await;
    show.grab("S02E06.720p", &[]).await;
    assert_eq!(show.season(), [E05_720, E06_720], "two singles");

    show.grab("S02E05E06.1080p", &[]).await;
    assert_eq!(show.season(), [DOUBLE_1080], "the double");
    let both = [in_season(DOUBLE_1080), in_season(DOUBLE_1080)];
    assert_eq!(show.live().await, both, "the double");

    show.grab("S02.2160p", &["S02E05.2160p", "S02E06.2160p"])
        .await;
    assert_eq!(show.season(), [E05_2160, E06_2160], "singles again");
    let singles = [in_season(E05_2160), in_season(E06_2160)];
    assert_eq!(show.live().await, singles, "singles again");
}

/// The disk does not confirm one of a download's two files: no held file of it goes, the one the
/// confirmed file replaces too.
#[tokio::test]
async fn one_file_not_confirmed_keeps_every_old_file_of_the_download() {
    let mut show = Show::new(&[5, 6]).await;
    show.grab("S02.1080p", &["S02E05.1080p", "S02E06.1080p"])
        .await;
    let old = show.season();
    assert_eq!(old.len(), 2);
    show.unconfirmed = Some("S02E06.2160p");
    show.grab("S02.2160p", &["S02E05.2160p", "S02E06.2160p"])
        .await;
    let season = show.season();
    assert_eq!(season.len(), 4, "{season:?}");
    for name in old {
        assert!(season.contains(&name), "{name}: {season:?}");
    }
    let new = [E05_2160, E06_2160].map(in_season);
    assert_eq!(show.live().await, new, "the upgrade is done");
}

/// A download placed in part: its job names the file that failed, not the one placed after it.
#[tokio::test]
async fn a_pack_placed_in_part_ends_on_the_file_that_failed() {
    const E05: &str = "Moss Lane - S02E05 [WEBDL-1080p].mkv";
    let mut show = Show::new(&[5, 6]).await;
    let taken = show.path(SEASON).join(E05);
    std::fs::create_dir_all(taken.parent().unwrap()).unwrap();
    std::fs::write(&taken, b"not in the library").unwrap();
    show.grab("S02.1080p", &["S02E05.1080p", "S02E06.1080p"])
        .await;
    assert_eq!(show.live().await.len(), 1, "one is placed");
    let jobs = common::call(&show.rig.registry(), "job_list", json!({})).await;
    let job = &jobs["items"][0];
    assert_eq!(job["state"], "failed");
    assert!(
        job["last_step"]["reason"].as_str().unwrap().contains(E05),
        "{job}"
    );
}

/// The name has no room for 60 episodes with gaps; the rows hold them all, and a scan after
/// placing changes none.
#[tokio::test]
async fn a_file_whose_name_leaves_episodes_out_holds_them_all_after_a_scan() {
    let numbers: Vec<u32> = (0..60).map(|n| n * 2 + 1).collect();
    let mut show = Show::new(&numbers).await;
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
