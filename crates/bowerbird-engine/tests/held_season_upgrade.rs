//! BEHAVIORS.md 4.4: a show found on disk with its first season, three of its six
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
use bowerbird_core::id::{MediaPathId, PartId, TitleId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile, ShowStatus};
use bowerbird_core::{ExternalIds, Kind};
use bowerbird_wants::want;
use common::{DAY, Rig, World, levels, now};
use serde_json::{Value, json};

const TMDB: u64 = 9_207;
const PACK: &str = "Copper.Fen.S01-S02.2160p.WEB-DL-GRP";

/// Both seasons, as the pack holds them.
const EPISODES: [(u32, u32); 7] = [(1, 1), (1, 2), (1, 3), (1, 4), (1, 5), (1, 6), (2, 1)];

/// A third season, in neither pack.
const LAST: (u32, u32) = (3, 1);

/// Season 1 alone.
const SEASON_PACK: &str = "Copper.Fen.S01.2160p.WEB-DL-GRP";

fn single(number: u32) -> String {
    format!("Copper.Fen.S01E{number:02}.2160p.WEB-DL-GRP")
}

struct Harness {
    rig: Rig,
    tracker: Arc<FakeFeed>,
    title_id: TitleId,
}

impl std::ops::Deref for Harness {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Harness {
    /// Copper Fen, an ended show of six episodes and a second and a third season of one. A scan finds
    /// 1 to 3 at 1080p and 4 to 6 at 2160p; the others were never downloaded. The worker matches
    /// it. No Profile yet: `uhd`'s best Level is 2160p, `hd` has 1080p alone. The Tracker finds
    /// `found` for every search.
    async fn new(found: &[String]) -> Self {
        let releases = (found.iter())
            .map(|name| common::release_from("tracker", name))
            .collect();
        let tracker = FakeFeed::finding(releases);
        let episodes: Vec<(u32, u32, String)> = (EPISODES.iter().chain([&LAST]))
            .map(|&(season, number)| (season, number, format!("2024-0{season}-{:02}", number * 3)))
            .collect();
        let episodes: Vec<(u32, u32, &str)> = (episodes.iter())
            .map(|(season, number, air)| (*season, *number, air.as_str()))
            .collect();
        let metadata = common::show("Copper Fen", TMDB, ShowStatus::Ended, &episodes);
        let profiles = json!({ "uhd": levels(&["2160p", "1080p"]), "hd": levels(&["1080p"]) });
        let rig = Rig::with(World::new(), profiles, |plugins| {
            plugins.metadata_source = Arc::new(FakeMetadataSource {
                titles: vec![metadata],
            });
            plugins.indexers = common::indexers(vec![("tracker", tracker.clone())]);
        });
        for number in 1..=6 {
            let resolution = if number <= 3 { "1080p" } else { "2160p" };
            let relative = format!(
                "Copper Fen (2024)/Season 01/Copper.Fen.S01E0{number}.{resolution}.WEB-DL-GRP.mkv"
            );
            let path = rig.path("films").join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"video").unwrap();
        }
        let scanned = rig.engine.scan_library().await.unwrap().unwrap();
        assert_eq!(
            scanned.media_paths[&MediaPathId::new("films")].adopted,
            6,
            "six episodes"
        );
        rig.engine.match_adopted_at(now()).await.unwrap();
        let title_id = rig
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
            rig,
            tracker,
            title_id,
        }
    }

    /// A person gives the show `profile` on its page (2.11): its Want covers what it holds.
    async fn give_profile(&self, profile: &str) -> String {
        let input = json!({ "title_id": self.title_id, "profile_id": profile });
        self.call("title_set_profile", input).await;
        let title = self.title().await;
        title["want"]["id"].as_str().unwrap().to_owned()
    }

    /// The worker for a day from `start`, then every Download finishes, a file per episode
    /// its name holds, and is placed.
    async fn run_a_day(&self, start: i64) {
        for at in (0..DAY).step_by(common::LOOK) {
            self.pace(start + at).await;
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
            self.client.complete(&id, files);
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
        self.call("title_read", input).await
    }

    /// The episode numbers the Job that took `release` holds.
    async fn taken_for(&self, release: &str) -> Vec<u32> {
        let release = release.to_owned();
        let mut numbers: Vec<u32> = self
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

    /// Each episode's state and the names of its live files, on `title_read`.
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

/// The Profile allows 4K, so the whole held season is upgraded. Episode 3 has no single
/// anywhere. The pack is taken for 1 to 3, which are upgraded; 4 to 6 keep their files; season
/// 2 is not placed. One season search, no other call.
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
    let placed: Vec<String> = (h.placer.destinations().iter())
        .map(|placed| placed.as_path().display().to_string())
        .collect();
    assert_eq!(placed.len(), 3, "{placed:#?}");
    assert!(
        placed.iter().all(|path| !path.contains("S02E01")),
        "{placed:#?}"
    );
}

/// Under a Profile of 1080p alone, the 2160p pack meets no Level and nothing is taken.
#[tokio::test(start_paused = true)]
async fn the_same_season_under_a_1080p_profile_takes_nothing() {
    let h = Harness::new(&[PACK.to_owned()]).await;
    h.give_profile("hd").await;
    h.run_a_day(now()).await;
    assert_eq!(h.taken(), Vec::<String>::new());
}

/// A person who unselected season 2 after asking for it, or who canceled the Want and then
/// asked for season 1, left season 2 out by hand: the pack is refused for it (4.4), and the
/// singles on offer are taken instead.
#[tokio::test(start_paused = true)]
async fn the_same_season_with_the_other_left_out_by_hand_refuses_the_pack() {
    for case in ["unselected", "canceled, then season 1 asked for"] {
        let h = Harness::new(&[PACK.to_owned(), single(1), single(2)]).await;
        h.give_profile("uhd").await;
        let scope =
            |seasons: &[u32]| json!({ "selection": { "seasons": seasons }, "future": false });
        if case == "unselected" {
            for (field, seasons) in [("seasons_wanted", &[1, 2][..]), ("seasons_unwanted", &[2])] {
                let input = json!({ "title_id": h.title_id, field: seasons });
                h.call("title_update", input).await;
            }
        } else {
            h.call("title_cancel", json!({ "title_id": h.title_id }))
                .await;
            let input = json!({
                "kind": "show",
                "name": "Copper Fen",
                "ids": { "tmdb_id": TMDB },
                "scope": scope(&[1]),
            });
            h.call("title_create", input).await;
        }
        h.run_a_day(now()).await;

        let mut taken = h.taken();
        taken.sort();
        assert_eq!(taken, [single(1), single(2)], "{case}");
        let judged = h.pack_judged().await;
        assert!(!judged.is_empty(), "{case}");
        for reason in judged {
            assert_eq!(reason, "also holds S02E01, left out by hand", "{case}");
        }
    }
}

/// 4.4: a season asked for on the show's page leaves out no other, so the pack that also holds
/// season 2 still upgrades season 1. One taken out there is left out by hand.
#[tokio::test(start_paused = true)]
async fn a_season_added_on_the_page_leaves_out_no_other() {
    for (saves, expected) in [
        (
            vec![json!({ "seasons_wanted": [3] })],
            vec![PACK.to_owned()],
        ),
        (
            vec![
                json!({ "seasons_wanted": [2, 3] }),
                json!({ "seasons_unwanted": [2] }),
            ],
            vec![single(1), single(2)],
        ),
    ] {
        let h = Harness::new(&[PACK.to_owned(), single(1), single(2)]).await;
        h.give_profile("uhd").await;
        for seasons in &saves {
            let mut input = seasons.clone();
            input["title_id"] = json!(h.title_id);
            h.call("title_update", input).await;
        }
        h.run_a_day(now()).await;
        let mut taken = h.taken();
        taken.sort();
        assert_eq!(taken, expected, "{saves:?}");
    }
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
