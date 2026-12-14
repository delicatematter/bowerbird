//! #1423: a Release's size per hour is over the episodes it holds, never over the Job's.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::{PartState, Release};
use bowerbird_engine::Plugins;
use bowerbird_wants::want;
use common::World;
use serde_json::{Value, json};

const MB: u64 = 1_000_000;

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
