//! Pick Release on the whole season of a Want for one episode (BEHAVIORS.md 1.13, 4.8).
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::ops::Deref;
use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::plugin::{PartMetadata, ReleaseDates, TitleMetadata};
use bowerbird_core::{ExternalIds, Kind};
use common::{Rig, World, levels, now, release_gb, unsized_release as release};
use serde_json::{Value, json};

const MINUTE: i64 = 60;
const SHOW: u64 = 700_104;
const E1: &str = "Fernhollow.S01E01.1080p.WEB-DL-GROUP";
const E1_UHD: &str = "Fernhollow.S01E01.2160p.WEB-DL-OTHER";
const E2_UHD: &str = "Fernhollow.S01E02.2160p.WEB-DL-GROUP";
const PACK: &str = "Fernhollow.S01.1080p.WEB-DL-GROUP";
const PACK_UHD: &str = "Fernhollow.S01.2160p.WEB-DL-GROUP";

/// One season of `episodes` episodes of `running_minutes` each, all out.
fn fernhollow(running_minutes: Option<u32>, episodes: u32) -> TitleMetadata {
    let episode = |number| PartMetadata {
        absolute: None,
        tvdb_id: None,
        running_minutes,
        season: Some(1),
        number: Some(number),
        name: None,
        release_dates: ReleaseDates {
            air: Some(format!("2021-03-0{number}")),
            ..ReleaseDates::default()
        },
    };
    TitleMetadata {
        ids: ExternalIds {
            tmdb_id: Some(SHOW),
            ..ExternalIds::default()
        },
        parts: (1..=episodes).map(episode).collect(),
        ..TitleMetadata::new(Kind::Show, "Fernhollow", Some(2021))
    }
}

struct Harness {
    rig: Rig,
    tracker: Arc<FakeFeed>,
    listed: TitleMetadata,
}

impl Deref for Harness {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Harness {
    fn new() -> Self {
        Self::of(Some(60), 2)
    }

    fn of(running_minutes: Option<u32>, episodes: u32) -> Self {
        let tracker = FakeFeed::new(true);
        let listed = fernhollow(running_minutes, episodes);
        let uhd = json!({ "uhd": levels(&["2160p", "1080p"]) });
        let rig = Rig::with(World::new(), uhd, |plugins| {
            plugins.metadata_source = Arc::new(FakeMetadataSource {
                titles: vec![listed.clone()],
            });
            plugins.indexers = common::indexers(vec![("tracker", tracker.clone())]);
        });
        Self {
            rig,
            tracker,
            listed,
        }
    }

    /// Fernhollow wanted for S01E01 alone, searched; its Title's id.
    async fn wanted_first_episode(&self) -> Value {
        self.wanted(&[1]).await["want"]["title"]["id"].clone()
    }

    /// Fernhollow wanted for these episodes of season 1, the rest left out by hand,
    /// searched; its `title_read` answer.
    async fn wanted(&self, episodes: &[u32]) -> Value {
        let input = json!({
            "kind": "show", "name": "Fernhollow", "year": 2021, "ids": {"tmdb_id": SHOW},
            "profile_id": "uhd",
            "scope": {"selection": {"seasons": [1]}, "future": false},
        });
        let added = self.call("title_create", input).await;
        let want_id = serde_json::from_value(added["id"].clone()).unwrap();
        let kept: Vec<_> = episodes.iter().map(|number| (1, *number)).collect();
        let listed = self.listed.clone();
        self.match_keeping(&want_id, listed, &kept).await;
        let start = now();
        for minute in 0..3 {
            self.run(start + minute * MINUTE).await;
        }
        self.call("title_read", json!({"want_id": added["id"]}))
            .await
    }

    async fn season_list(&self, title_id: &Value) -> Vec<Value> {
        let input = json!({"title_id": title_id, "season": 1});
        let listed = self.call("title_list_releases", input).await;
        listed["releases"].as_array().unwrap().clone()
    }
}

fn row<'a>(rows: &'a [Value], name: &str) -> &'a Value {
    rows.iter().find(|row| row["name"] == name).unwrap()
}

/// The season list for a one-episode Want marks that episode's Release Best, not a better
/// one of an episode the Want leaves out, which reads Not wanted and stays pickable. Each row
/// reads its size per hour of the episodes it holds, as the Profile judges it: a season pack of
/// two hour-long episodes at 6GB reads as one episode at 3GB does.
#[tokio::test(start_paused = true)]
async fn a_one_episode_wants_season_list_judges_each_row_by_what_it_holds() {
    let h = Harness::new();
    let title_id = h.wanted_first_episode().await;
    h.tracker.find(vec![
        release_gb(E1, 3),
        release(E2_UHD),
        release_gb(PACK, 6),
    ]);
    let rows = h.season_list(&title_id).await;
    let (first, second) = (row(&rows, E1), row(&rows, E2_UHD));
    assert_eq!(first["best"], true, "{rows:#?}");
    assert_eq!(second["best"], false, "{rows:#?}");
    assert_eq!(second["ruled_out"], "Not wanted", "{rows:#?}");
    assert_eq!(second["pickable"], true, "{rows:#?}");

    let pack = row(&rows, PACK);
    assert_eq!(first["per_hour"], "3GB/h", "{rows:#?}");
    assert_eq!(pack["per_hour"], "3GB/h", "{rows:#?}");
    // Pick Release lists only the pack for a whole season.
    assert_eq!(pack["pack"], true, "{rows:#?}");
    assert_eq!(first["pack"], false, "{rows:#?}");
}

/// With no running time from the metadata source, no row reads a size per hour: an assumed
/// length would make up a rate.
#[tokio::test(start_paused = true)]
async fn a_season_list_reads_no_size_per_hour_over_an_assumed_running_time() {
    let h = Harness::of(None, 2);
    let title_id = h.wanted_first_episode().await;
    h.tracker.find(vec![release_gb(E1, 3)]);
    let rows = h.season_list(&title_id).await;
    assert!(row(&rows, E1)["per_hour"].is_null(), "{rows:#?}");
}

/// With a download running for the one episode wanted, that episode's Releases read
/// Running, not Other episodes, and nothing is Best.
#[tokio::test(start_paused = true)]
async fn a_running_episode_reads_running_on_its_season_list() {
    let h = Harness::new();
    h.tracker.find(vec![release(E1)]);
    let title_id = h.wanted_first_episode().await;
    assert_eq!(h.taken(), [E1]);
    h.tracker
        .find(vec![release(E1), release(E1_UHD), release(E2_UHD)]);
    let rows = h.season_list(&title_id).await;
    for name in [E1, E1_UHD] {
        let one = row(&rows, name);
        assert_eq!(one["ruled_out"], "Running", "{rows:#?}");
        assert_eq!(one["pickable"], false, "{rows:#?}");
    }
    assert!(rows.iter().all(|row| row["best"] == false), "{rows:#?}");
    assert_eq!(row(&rows, E2_UHD)["ruled_out"], "Not wanted", "{rows:#?}");
}

/// A pick asks for its whole season: it answers the left-out episode it brings back.
#[tokio::test(start_paused = true)]
async fn a_pick_answers_the_episodes_it_brings_back() {
    let widened = json!([{"season": 1, "number": 2}]);
    for name in [E1_UHD, PACK_UHD] {
        let h = Harness::new();
        let title_id = h.wanted_first_episode().await;
        h.tracker.find(vec![release(E1_UHD), release(PACK_UHD)]);
        h.season_list(&title_id).await;
        let input = json!({"title_id": title_id, "release_name": name});
        let taken = h.call("title_set_pick", input).await;
        assert_eq!(taken["widened"], widened, "{name}: {taken:#?}");
    }
}

/// A Want for two of three episodes whose search finds only a season pack takes nothing (4.4),
/// and its miss names the cause: the pack holds an episode left out. Pick Release on
/// the season then lists the pack as not Best, and pickable (4.8).
#[tokio::test(start_paused = true)]
async fn a_pack_holding_a_left_out_episode_is_not_taken_and_stays_pickable() {
    let h = Harness::of(Some(60), 3);
    h.tracker.find(vec![release(PACK_UHD)]);
    let got = h.wanted(&[1, 2]).await;
    assert!(h.taken().is_empty(), "searched: {got:#?}");
    let missed = &got["want"]["missed"][0];
    assert_eq!(missed["outcome"], "none_fit", "searched: {missed:#?}");
    assert_eq!(
        missed["causes"],
        json!([{"ruled_out": "left_out", "rule": null, "releases": 1}]),
        "searched: {missed:#?}"
    );
    assert_eq!(
        missed["lead"], "1 season pack holds episodes left out",
        "searched: {missed:#?}"
    );

    let rows = h.season_list(&got["want"]["title"]["id"]).await;
    let pack = row(&rows, PACK_UHD);
    assert_eq!(pack["best"], false, "listed: {rows:#?}");
    assert_eq!(pack["ruled_out"], "Left out", "listed: {rows:#?}");
    assert_eq!(pack["pickable"], true, "listed: {rows:#?}");
}

/// A pack that holds only the Want's Parts is still Best.
#[tokio::test(start_paused = true)]
async fn a_pack_holding_only_the_wants_parts_is_best() {
    let h = Harness::new();
    let title_id = h.wanted(&[1, 2]).await["want"]["title"]["id"].clone();
    h.tracker.find(vec![release(PACK_UHD)]);
    let rows = h.season_list(&title_id).await;
    assert_eq!(row(&rows, PACK_UHD)["best"], true, "{rows:#?}");
}
