//! BEHAVIORS.md 4.4 (#2184): a show found on disk with its first season, three of its six
//! episodes at 1080p, is given a Profile whose best Level is 2160p on its page (2.11). Its
//! Want covers that season. A 2160p pack of both seasons upgrades the three, though it also
//! holds season 2: nobody left that one out. Real scan over a temp folder.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out their own Library files"
)]

use crate::common;

use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::{MediaPathId, PartId, TitleId, UserId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile, ShowStatus};
use bowerbird_core::{CallContext, Caller, ExternalIds, Kind};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_profiles::Profiles;
use bowerbird_wants::want;
use common::{World, now};
use serde_json::{Value, json};

const TMDB: u64 = 9_207;
const DAY: i64 = 24 * 3600;
const PACK: &str = "Copper.Fen.S01-S02.2160p.WEB-DL-GRP";

/// `uhd`'s best Level is 2160p; `hd` has 1080p alone.
fn profiles() -> Profiles {
    common::profiles(json!({
        "uhd": {
            "levels": [{ "resolution": "2160p" }, { "resolution": "1080p" }],
        },
        "hd": { "levels": [{ "resolution": "1080p" }] },
    }))
}

/// Both seasons, as the pack holds them.
const EPISODES: [(u32, u32); 7] = [(1, 1), (1, 2), (1, 3), (1, 4), (1, 5), (1, 6), (2, 1)];

/// Season 1 alone.
const SEASON_PACK: &str = "Copper.Fen.S01.2160p.WEB-DL-GRP";

fn single(number: u32) -> String {
    format!("Copper.Fen.S01E{number:02}.2160p.WEB-DL-GRP")
}

struct Harness {
    world: World,
    tracker: Arc<FakeFeed>,
    engine: Engine,
    title_id: TitleId,
}

impl Harness {
    /// Copper Fen, an ended show of six episodes and a second season of one. A scan finds
    /// 1 to 3 at 1080p and 4 to 6 at 2160p; season 2 was never downloaded. The worker matches it. No Profile yet. The
    /// Tracker finds `found` for every search.
    async fn new(found: &[String]) -> Self {
        let world = World::new();
        let releases = (found.iter())
            .map(|name| common::release_from("tracker", name))
            .collect();
        let tracker = FakeFeed::finding(releases);
        let episodes: Vec<(u32, u32, String)> = (EPISODES.iter())
            .map(|&(season, number)| (season, number, format!("2024-0{season}-{:02}", number * 3)))
            .collect();
        let episodes: Vec<(u32, u32, &str)> = (episodes.iter())
            .map(|(season, number, air)| (*season, *number, air.as_str()))
            .collect();
        let metadata = common::show("Copper Fen", TMDB, ShowStatus::Ended, &episodes);
        let plugins = Plugins {
            metadata_source: Arc::new(FakeMetadataSource {
                titles: vec![metadata],
            }),
            indexers: common::indexers(vec![("tracker", tracker.clone())]),
            profiles: profiles(),
            ..world.plugins()
        };
        let engine = world.engine(world.settings(), plugins);
        for number in 1..=6 {
            let resolution = if number <= 3 { "1080p" } else { "2160p" };
            let relative = format!(
                "Copper Fen (2024)/Season 01/Copper.Fen.S01E0{number}.{resolution}.WEB-DL-GRP.mkv"
            );
            let path = world.path("films").join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"video").unwrap();
        }
        let scanned = engine.scan_library().await.unwrap().unwrap();
        assert_eq!(
            scanned.media_paths[&MediaPathId::new("films")].adopted,
            6,
            "six episodes"
        );
        engine.match_adopted_at(now()).await.unwrap();
        let title_id = world
            .store
            .call(|c| {
                let ids = ExternalIds {
                    tmdb_id: Some(TMDB),
                    ..ExternalIds::default()
                };
                Ok(want::find(c, Kind::Show, "-", None, &ids)?.unwrap().id)
            })
            .await
            .unwrap();
        Self {
            world,
            tracker,
            engine,
            title_id,
        }
    }

    async fn call(&self, operation: &str, input: Value) -> Value {
        let registry = self.world.registry_with(&profiles(), &self.engine);
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        registry.call(context, operation, input).await.unwrap()
    }

    /// A person gives the show `profile` on its page (2.11): its Want covers what it holds.
    async fn give_profile(&self, profile: &str) -> String {
        let input = json!({ "title_id": self.title_id, "profile_id": profile });
        self.call("title_set", input).await;
        let title = self.title().await;
        title["want"]["id"].as_str().unwrap().to_owned()
    }

    /// A person sets the Want's seasons.
    async fn choose(&self, want_id: &str, seasons: &[u32]) {
        let scope = json!({ "selection": { "seasons": seasons }, "future": false });
        let input = json!({ "want_id": want_id, "scope": scope });
        self.call("want_rescope", input).await;
    }

    /// The worker for a day from `start`, then every Download finishes, a file per episode
    /// its name holds, and is placed.
    async fn run_a_day(&self, start: i64) {
        for at in (0..DAY).step_by(common::LOOK) {
            self.engine.pace_at(start + at).await;
            self.engine.tick_at(start + at).await.unwrap();
        }
        for (index, release) in self.taken().iter().enumerate() {
            let held: Vec<(u32, u32)> = if release == PACK {
                EPISODES.to_vec()
            } else if release == SEASON_PACK {
                EPISODES[..6].to_vec()
            } else {
                vec![(1, release[15..17].parse().unwrap())]
            };
            let files = (held.into_iter())
                .map(|(season, number)| DownloadFile {
                    path: PathBuf::from(format!(
                        "/downloads/{release}/Copper.Fen.S{season:02}E{number:02}.2160p.WEB-DL-GRP.mkv"
                    )),
                    bytes: 1000,
                })
                .collect();
            let id = ClientDownloadId::new(format!("fake-{}", index + 1));
            self.world.client.complete(&id, files);
        }
        for minute in 0..30 {
            self.engine
                .tick_at(start + DAY + minute * 60)
                .await
                .unwrap();
        }
    }

    async fn title(&self) -> Value {
        let input = json!({ "title_id": self.title_id, "seasons": [1, 2] });
        self.call("title_get", input).await
    }

    fn taken(&self) -> Vec<String> {
        let added = self.world.client.added().into_iter();
        added.map(|release| release.name).collect()
    }

    /// The episode numbers the Job that took `release` holds.
    async fn taken_for(&self, release: &str) -> Vec<u32> {
        let release = release.to_owned();
        let mut numbers: Vec<u32> = self
            .world
            .store
            .call(move |c| {
                let mut statement = c.prepare(
                    "SELECT job_part.part_id FROM job_part JOIN job ON job.id = job_part.job_id
                     WHERE json_extract(job.body, '$.release.name') = ?1",
                )?;
                let rows = statement.query_map([release], |r| r.get::<_, PartId>(0))?;
                let mut numbers = Vec::new();
                for id in rows {
                    numbers.extend(want::part(c, &id?)?.number);
                }
                Ok(numbers)
            })
            .await
            .unwrap();
        numbers.sort_unstable();
        numbers
    }

    /// Each episode's state and the names of its live files, on `title_get`.
    async fn episodes(&self) -> Vec<(u64, String, Vec<String>)> {
        let title = self.title().await;
        let files = title["media_files"].as_array().unwrap().clone();
        let mut parts: Vec<Value> = (title["seasons"].as_array().unwrap().iter())
            .flat_map(|season| season["parts"].as_array().unwrap().clone())
            .collect();
        parts.sort_by_key(|part| (part["season"].as_u64(), part["number"].as_u64()));
        (parts.iter())
            .map(|part| {
                let number = part["number"].as_u64().unwrap();
                let names = (files.iter())
                    .filter(|file| file["part_id"] == part["id"])
                    .map(|file| {
                        let path = file["path"].as_str().unwrap();
                        path.rsplit('/').next().unwrap().to_owned()
                    })
                    .collect();
                (number, part["state"].as_str().unwrap().to_owned(), names)
            })
            .collect()
    }

    /// The reason of each search's judged step for the pack, on `job_get`.
    async fn pack_judged(&self) -> Vec<String> {
        let input = json!({ "title_id": self.title_id });
        let jobs = self.call("job_list", input).await;
        let mut reasons = Vec::new();
        for job in jobs["items"].as_array().unwrap() {
            let job = self.call("job_get", json!({ "job_id": job["id"] })).await;
            let steps = job["steps"].as_array().unwrap().iter();
            reasons.extend(
                steps
                    .filter(|s| s["release_name"] == PACK && s["detail"]["name"] == "judged")
                    .map(|s| s["reason"].as_str().unwrap().to_owned()),
            );
        }
        reasons
    }
}

/// The Profile allows 4K, so the whole held season is upgraded. Episode 3 has no single anywhere. The pack is taken for 1 to 3, which are
/// upgraded; 4 to 6 keep their files; season 2 is not placed. One season search, no other call.
#[tokio::test(start_paused = true)]
async fn a_held_season_upgrades_from_a_4k_pack_that_also_holds_a_season_not_held() {
    let h = Harness::new(&[PACK.to_owned(), single(1), single(2)]).await;
    h.give_profile("uhd").await;
    h.run_a_day(now()).await;

    assert_eq!(h.taken(), [PACK]);
    assert_eq!(h.taken_for(PACK).await, [1, 2, 3]);
    let asked: Vec<_> = (h.tracker.queries().into_iter())
        .map(|query| (query.season, query.number))
        .collect();
    assert_eq!(asked, [(Some(1), None)], "one season search");
    let episodes = h.episodes().await;
    let file = |number: u32| match number {
        1..=3 => format!("Copper Fen - S01E{number:02} [WEBDL-2160p].mkv"),
        _ => format!("Copper.Fen.S01E{number:02}.2160p.WEB-DL-GRP.mkv"),
    };
    let mut expected: Vec<(u64, String, Vec<String>)> = (1..=6)
        .map(|number| {
            (
                u64::from(number),
                "available".to_owned(),
                vec![file(number)],
            )
        })
        .collect();
    expected.push((1, "skipped".to_owned(), Vec::new()));
    assert_eq!(episodes, expected);
    let placed: Vec<String> = (h.world.placer.destinations().iter())
        .map(|placed| placed.as_path().display().to_string())
        .collect();
    assert_eq!(placed.len(), 3, "{placed:#?}");
    assert!(
        placed.iter().all(|path| !path.contains("S02E01")),
        "{placed:#?}"
    );
}

/// Under a Profile of 1080p alone, the 2160p pack
/// meets no Level and nothing is taken.
#[tokio::test(start_paused = true)]
async fn the_same_season_under_a_1080p_profile_takes_nothing() {
    let h = Harness::new(&[PACK.to_owned()]).await;
    h.give_profile("hd").await;
    h.run_a_day(now()).await;
    assert_eq!(h.taken(), Vec::<String>::new());
}

/// A person who asked for season 2 and then unselected it left it out: the pack is refused
/// for it (4.4), and the singles on offer are taken instead.
#[tokio::test(start_paused = true)]
async fn the_same_season_after_a_person_unselected_the_other_refuses_the_pack() {
    let h = Harness::new(&[PACK.to_owned(), single(1), single(2)]).await;
    let want_id = h.give_profile("uhd").await;
    h.choose(&want_id, &[1, 2]).await;
    h.choose(&want_id, &[1]).await;
    h.run_a_day(now()).await;

    let mut taken = h.taken();
    taken.sort();
    assert_eq!(taken, [single(1), single(2)]);
    let judged = h.pack_judged().await;
    assert!(!judged.is_empty());
    assert!(
        (judged.iter()).all(|reason| reason == "also holds S02E01, left out by hand"),
        "{judged:#?}"
    );
}

/// A person who canceled the Want and then asked for season 1 set its Scope: season 2 is
/// left out by hand, so the pack is refused.
#[tokio::test(start_paused = true)]
async fn asking_for_a_season_after_a_cancel_refuses_the_pack() {
    let h = Harness::new(&[PACK.to_owned(), single(1), single(2)]).await;
    let want_id = h.give_profile("uhd").await;
    h.call("want_cancel", json!({ "want_id": want_id })).await;
    let input = json!({
        "kind": "show",
        "name": "Copper Fen",
        "ids": { "tmdb_id": TMDB },
        "scope": { "selection": { "seasons": [1] }, "future": false },
    });
    h.call("want_add", input).await;
    h.run_a_day(now()).await;

    let mut taken = h.taken();
    taken.sort();
    assert_eq!(taken, [single(1), single(2)]);
    let judged = h.pack_judged().await;
    assert!(!judged.is_empty());
    assert!(
        judged
            .iter()
            .all(|reason| reason.ends_with("left out by hand")),
        "{judged:#?}"
    );
}

/// 4.5: a full season wins over singles. With a 2160p single of each of 1 to 3 on offer, the
/// pack still covers more of them and is downloaded once.
#[tokio::test(start_paused = true)]
async fn the_pack_wins_when_each_1080p_episode_has_its_own_4k_single() {
    let h = Harness::new(&[SEASON_PACK.to_owned(), single(1), single(2), single(3)]).await;
    h.give_profile("uhd").await;
    h.run_a_day(now()).await;
    assert_eq!(h.taken(), [SEASON_PACK]);
    assert_eq!(h.taken_for(SEASON_PACK).await, [1, 2, 3]);
}
