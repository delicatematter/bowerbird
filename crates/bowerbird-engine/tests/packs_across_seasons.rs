//! BEHAVIORS.md 4.5: a pack of several seasons counts once across a show's separate
//! season searches. Each wanted season is its own Job; a pack one Job takes brings the
//! episodes of the others that have not chosen, and those take no second Release.
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::sync::{Arc, Mutex};

use bowerbird_core::fake::FakeMetadataSource;
use bowerbird_core::plugin::{PartMetadata, ReleaseDates, TitleMetadata};
use bowerbird_core::{ExternalIds, Kind, Release};
use common::{Answering, Rig, World, hd, now, release_gb};
use serde_json::json;

const MINUTE: i64 = 60;
const SHOW: u64 = 703_044;
const S01: &str = "Quay.Street.S01.1080p.WEB-DL.DDP5.1.H.264-GRP";
const S01_S02: &str = "Quay.Street.S01-S02.1080p.WEB-DL.DDP5.1.H.264-GRP";
const S02: &str = "Quay.Street.S02.1080p.WEB-DL.DDP5.1.H.264-GRP";
const S03: &str = "Quay.Street.S03.1080p.WEB-DL.DDP5.1.H.264-GRP";

/// Three seasons of three hour-long episodes, all out.
fn metadata() -> TitleMetadata {
    let episode = |(season, number)| PartMetadata {
        running_minutes: Some(60),
        season: Some(season),
        number: Some(number),
        release_dates: ReleaseDates {
            air: Some(format!("202{season}-03-0{number}")),
            ..ReleaseDates::default()
        },
        ..PartMetadata::default()
    };
    TitleMetadata {
        ids: ExternalIds {
            tmdb_id: Some(SHOW),
            ..ExternalIds::default()
        },
        parts: (1..=3)
            .flat_map(|season| (1..=3).map(move |number| (season, number)))
            .map(episode)
            .collect(),
        ..TitleMetadata::new(Kind::Show, "Quay Street", Some(2021))
    }
}

/// A site's word search: asked `Sxx` it finds the Releases of `out` naming that season, so
/// `S01-S02` is found by both seasons' searches. 10 GB a season.
fn season_search(out: &Arc<Mutex<Vec<&'static str>>>) -> Arc<Answering> {
    let out = out.clone();
    Answering::new(move |query| {
        let season = query.season.map(|season| format!("S{season:02}"));
        (out.lock().unwrap().iter())
            .filter(|name| {
                (season.as_ref()).is_none_or(|season| {
                    (name.split(|c: char| !c.is_ascii_alphanumeric())).any(|word| word == season)
                })
            })
            .map(|name| Release {
                seeders: Some(20),
                ..release_gb(name, 10 * name.matches(".S0").count().max(1) as u64)
            })
            .collect()
    })
}

/// A few minutes of the worker.
async fn run(rig: &Rig) {
    let start = now();
    for minute in 0..3 {
        rig.run(start + minute * MINUTE).await;
    }
}

/// What was sent to the client, each with the episodes its Job holds.
async fn taken(rig: &Rig, case: &str) -> Vec<(String, Vec<String>)> {
    let listed = rig.call("job_list", json!({})).await;
    let mut taken: Vec<(String, Vec<String>)> = (listed["items"].as_array().unwrap().iter())
        .filter(|job| job["state"] != "canceled" && job["state"] != "failed")
        .filter_map(|job| {
            let name = job["release_name"].as_str()?.to_owned();
            let mut parts: Vec<String> = (job["part_numbers"].as_array().unwrap().iter())
                .map(|part| {
                    let n = |key: &str| part[key].as_u64().unwrap();
                    format!("S{:02}E{:02}", n("season"), n("number"))
                })
                .collect();
            parts.sort();
            Some((name, parts))
        })
        .collect();
    taken.sort();
    let names: Vec<&String> = taken.iter().map(|(name, _)| name).collect();
    let mut added = rig.taken();
    added.sort();
    assert_eq!(
        added.iter().collect::<Vec<_>>(),
        names,
        "{case}: each Job's Release is added once"
    );
    taken
}

/// Each case: the seasons wanted, what is out at first, what is out when a person searches
/// again, and each Release taken with the seasons it is taken for.
#[tokio::test(start_paused = true)]
async fn a_pack_of_two_seasons_is_taken_once_for_each_season_that_has_not_chosen() {
    for (case, wanted, first, later, expected) in [
        (
            // Season 1's search passes over the pack for its own and waits for season 2's
            // search, which takes `S01-S02` for both.
            "season 2 is out only inside the pack",
            &[1, 2][..],
            &[S01, S01_S02][..],
            None,
            vec![(S01_S02, &[1, 2][..])],
        ),
        (
            "season 3 has its own pack",
            &[1, 2, 3],
            &[S01_S02, S03],
            None,
            vec![(S01_S02, &[1, 2]), (S03, &[3])],
        ),
        (
            "season 1 took its own pack before the pack of both was out",
            &[1, 2],
            &[S01],
            Some(vec![S01, S01_S02]),
            vec![(S01_S02, &[2]), (S01, &[1])],
        ),
        (
            "season 2's own pack is out after the pack of both was taken",
            &[1, 2],
            &[S01_S02],
            Some(vec![S01_S02, S02]),
            vec![(S01_S02, &[1, 2])],
        ),
    ] {
        let out = Arc::new(Mutex::new(first.to_vec()));
        let rig = Rig::with(World::new(), hd(), |plugins| {
            plugins.metadata_source = Arc::new(FakeMetadataSource {
                titles: vec![metadata()],
            });
            plugins.indexers = common::indexers(vec![("tracker", season_search(&out))]);
        });
        let input = json!({
            "kind": "show", "name": "Quay Street", "year": 2021, "ids": {"tmdb_id": SHOW},
            "profile_id": "hd",
            "scope": {"selection": {"seasons": wanted}, "future": false},
        });
        rig.call("title_create", input).await;
        run(&rig).await;
        if let Some(later) = later {
            *out.lock().unwrap() = later;
            let listed = rig.call("title_list_wanted", json!({})).await;
            let title_id = &listed["items"][0]["title"]["id"];
            rig.call("title_search", json!({ "title_id": title_id }))
                .await;
            run(&rig).await;
        }
        let expected: Vec<(String, Vec<String>)> = (expected.into_iter())
            .map(|(name, seasons)| {
                let parts = (seasons.iter())
                    .flat_map(|season| (1..=3).map(move |n| format!("S{season:02}E{n:02}")))
                    .collect();
                (name.to_owned(), parts)
            })
            .collect();
        assert_eq!(taken(&rig, case).await, expected, "{case}");
    }
}
