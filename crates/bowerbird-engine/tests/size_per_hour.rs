//! #1423: a Release's size per hour is over the episodes it holds, never over the Job's.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out their own Library files"
)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{TitleId, UserId};
use bowerbird_core::plugin::{
    ClientDownloadId, Container, ContainerReader, DownloadFile, Picture, ReadFailure,
};
use bowerbird_core::{CallContext, Caller, PartState, Release};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_rules::Profiles;
use bowerbird_wants::want;
use common::World;
use futures::FutureExt as _;
use futures::future::BoxFuture;
use serde_json::{Value, json};

const MB: u64 = 1_000_000;
const GB: u64 = 1_000_000_000;

fn release(name: &str, bytes: u64) -> Release {
    Release {
        bytes: Some(bytes),
        ..common::release_from("fake", name)
    }
}

/// The Judged detail of each Release a search for episodes 1 to 3 judges. The Title also
/// has episode 5, skipped, so outside the Job. Every episode runs 25 minutes.
async fn judged(releases: Vec<Release>) -> Vec<(String, Value)> {
    let world = World::new();
    let plugins = Plugins {
        indexers: common::indexers(vec![("fake", FakeFeed::finding(releases))]),
        profiles: common::profiles(json!({"hd": {
            "levels": [{ "resolution": "720p" }],
            "choose_after": "0s",
        }})),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let episodes = [(1, 1), (1, 2), (1, 3), (1, 5)];
    let want = world
        .matched_show("Copper Street", 2019, "hd", &episodes, Some(25))
        .await;
    let title_id = want.title.id.clone();
    world
        .store
        .call(move |c| {
            let fifth = want::parts(c, &title_id)?
                .into_iter()
                .find(|part| part.number == Some(5))
                .unwrap();
            want::set_part_state(c, &fifth.id, PartState::Skipped)
        })
        .await
        .unwrap();
    let jobs = engine.search_title(want.title.id).await.unwrap();
    assert_eq!(jobs.len(), 1, "one Job for episodes 1 to 3");
    engine.tick_at(common::now()).await.unwrap();
    let output = world.job_output(&engine, &jobs[0]).await;
    (output["steps"].as_array().unwrap().iter())
        .filter(|step| step["detail"]["name"] == "judged")
        .map(|step| {
            let name = step["release_name"].as_str().unwrap().to_owned();
            (name, step["detail"].clone())
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn a_release_for_other_episodes_reads_its_own_size_per_hour() {
    let fifth = "Copper.Street.S01E05.720p.WEB-DL-GROUP";
    let sixth = "Copper.Street.S01E06.720p.WEB-DL-GROUP";
    let judged = judged(vec![release(fifth, 740 * MB), release(sixth, 740 * MB)]).await;
    let of = |name: &str| {
        let (_, detail) = judged.iter().find(|(n, _)| n == name).unwrap();
        (
            detail["ruled_out"].clone(),
            detail["per_hour"].clone(),
            detail["size"].clone(),
        )
    };

    // Over episode 5's 25 minutes, not the Job's 75.
    assert_eq!(
        of(fifth),
        (json!("parts"), json!("1.78GB/h"), json!(740 * MB))
    );
    // Episode 6 is no Part of the Title: its running time is unknown.
    assert_eq!(of(sixth), (json!("parts"), Value::Null, json!(740 * MB)));
}

/// Every video runs an hour at 1080p.
struct Hour;

impl ContainerReader for Hour {
    fn read<'a>(&'a self, _: &'a Path) -> BoxFuture<'a, Result<Option<Container>, ReadFailure>> {
        let container = Container {
            duration: Some(Duration::from_secs(3600)),
            picture: Some(Picture {
                width: 1920,
                height: 1080,
            }),
            ..Container::default()
        };
        futures::future::ready(Ok(Some(container))).boxed()
    }
}

const PACK: &str = "Copper.Street.S01.1080p.WEB-DL-GROUP";

struct Placed {
    world: World,
    engine: Engine,
    profiles: Profiles,
    feed: Arc<FakeFeed>,
    title_id: TitleId,
}

impl Placed {
    /// Ten hour-long episodes, the first eight held at 4 GB, under 1080p aiming at 4 GB an
    /// hour up to `max`. A search finds a 40 GB pack of the season, 4 GB an hour, whose Job
    /// takes episodes 9 and 10. Its ten 4 GB files are downloaded and placed.
    async fn pack(max: &str) -> Self {
        let world = World::new();
        let feed = FakeFeed::finding(vec![release(PACK, 40 * GB)]);
        let profiles = common::profiles(json!({"hd": {
            "levels": [{ "resolution": "1080p", "min": "1GB/h", "max": max, "target": "4GB/h" }],
            "choose_after": "0s",
        }}));
        let plugins = Plugins {
            indexers: common::indexers(vec![("fake", feed.clone())]),
            profiles: profiles.clone(),
            container_reader: Arc::new(Hour),
            ..world.plugins()
        };
        let engine = world.engine(world.settings(), plugins);
        let episodes: Vec<(u32, u32)> = (1..=10).map(|number| (1, number)).collect();
        let want = world
            .matched_show("Copper Street", 2019, "hd", &episodes, Some(60))
            .await;
        let title_id = want.title.id.clone();
        let (id, films) = (title_id.clone(), world.path("films"));
        world
            .store
            .call(move |c| {
                for part in want::parts(c, &id)? {
                    let number = part.number.unwrap();
                    if number > 8 {
                        continue;
                    }
                    want::set_part_state(c, &part.id, PartState::Available)?;
                    let path = format!("Copper Street/Season 01/S01E{number:02}.mkv");
                    let on_disk = films.join(&path);
                    std::fs::create_dir_all(on_disk.parent().unwrap()).unwrap();
                    std::fs::write(on_disk, b"video").unwrap();
                    let quality = r#"{"source":"web_dl","resolution":"1080p","modifier":null}"#;
                    common::hold(c, &part.id, "films", &path, 4 * GB, quality)?;
                }
                Ok(())
            })
            .await
            .unwrap();
        let jobs = engine.search_title(title_id.clone()).await.unwrap();
        assert_eq!(jobs.len(), 1, "one Job for episodes 9 and 10");
        engine.tick_at(common::now()).await.unwrap();
        let added: Vec<String> = world.client.added().into_iter().map(|r| r.name).collect();
        assert_eq!(added, [PACK], "the pack is grabbed");
        let files = (1..=10)
            .map(|number| DownloadFile {
                path: PathBuf::from(format!(
                    "/downloads/{PACK}/Copper.Street.S01E{number:02}.1080p.WEB-DL-GROUP.mkv"
                )),
                bytes: 4 * GB,
            })
            .collect();
        world
            .client
            .complete(&ClientDownloadId::new("fake-1"), files);
        engine.tick_at(common::now()).await.unwrap();
        Self {
            world,
            engine,
            profiles,
            feed,
            title_id,
        }
    }

    /// Episode `number`'s live file in `title_get`: its judged bytes, its Level and whether
    /// its Profile looks for better.
    async fn file(&self, number: u32) -> Option<(Value, Value, Value)> {
        let registry = self.world.registry_with(&self.profiles, &self.engine);
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        let input = json!({ "title_id": self.title_id, "held_or_wanted": true });
        let got = registry.call(context, "title_get", input).await.unwrap();
        let episode = format!("S01E{number:02}");
        (got["media_files"].as_array().unwrap().iter())
            .find(|file| file["path"].as_str().unwrap().contains(&episode))
            .map(|file| {
                (
                    file["judged_bytes"].clone(),
                    file["level"].clone(),
                    file["wants_better"].clone(),
                )
            })
    }
}

/// #2395: each placed file's share of the pack is over the ten episodes Decide measured it
/// over: 4 GB, 4 GB an hour, inside the Level's 10 GB/h.
#[tokio::test(start_paused = true)]
async fn a_pack_taken_for_two_of_ten_episodes_gives_each_file_a_tenth() {
    let placed = Placed::pack("10GB/h").await;
    for number in [9, 10] {
        let file = placed.file(number).await;
        assert_eq!(
            file,
            Some((json!(4 * GB), json!(1), json!(false))),
            "episode {number}"
        );
    }
}

/// #2395: a file placed from the pack is judged at the 4 GB an hour Decide measured: on
/// target, so a later 4 GB single is no better.
#[tokio::test(start_paused = true)]
async fn a_file_placed_from_a_pack_is_judged_at_the_packs_size_per_hour() {
    let placed = Placed::pack("30GB/h").await;
    assert_eq!(
        placed.file(9).await,
        Some((json!(4 * GB), json!(1), json!(false)))
    );
    let single = "Copper.Street.S01E09.1080p.WEB-DL-OTHER";
    placed.feed.find(vec![release(single, 4 * GB)]);
    placed
        .engine
        .search_title(placed.title_id.clone())
        .await
        .unwrap();
    placed.engine.tick_at(common::now()).await.unwrap();
    let added: Vec<String> = (placed.world.client.added().into_iter())
        .map(|release| release.name)
        .collect();
    assert_eq!(added, [PACK]);
}
