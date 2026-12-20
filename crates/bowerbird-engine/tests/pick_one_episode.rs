//! Pick Release on the whole season of a Want for one episode (BEHAVIORS.md 1.13, 4.8).
#![allow(clippy::unwrap_used, reason = "tests")]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::UserId;
use bowerbird_core::plugin::{PartMetadata, ReleaseDates, TitleMetadata};
use bowerbird_core::{CallContext, Caller, ExternalIds, Kind, Mode, OperationError, Release};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_rules::Profiles;
use common::{World, now};
use serde_json::{Value, json};

const MINUTE: i64 = 60;
const SHOW: u64 = 700_104;
const E1: &str = "Fernhollow.S01E01.1080p.WEB-DL-GROUP";
const E1_UHD: &str = "Fernhollow.S01E01.2160p.WEB-DL-OTHER";
const E2_UHD: &str = "Fernhollow.S01E02.2160p.WEB-DL-GROUP";

fn profiles() -> Profiles {
    common::profiles(json!({"uhd": {
        "levels": [{ "resolution": "2160p" }, { "resolution": "1080p" }],
        "choose_after": "0s",
    }}))
}

fn release(name: &str) -> Release {
    Release {
        bytes: None,
        ..common::release_from("tracker", name)
    }
}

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
        kind: Kind::Show,
        status: None,
        name: "Fernhollow".into(),
        year: Some(2021),
        ids: ExternalIds {
            tmdb_id: Some(SHOW),
            ..ExternalIds::default()
        },
        parts: (1..=episodes).map(episode).collect(),
        poster: None,
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        facts: Default::default(),
        orders: Vec::new(),
        language_names: Vec::new(),
    }
}

struct Harness {
    world: World,
    tracker: Arc<FakeFeed>,
    engine: Engine,
}

impl Harness {
    fn new() -> Self {
        Self::running(Some(60))
    }

    fn running(running_minutes: Option<u32>) -> Self {
        Self::of(running_minutes, 2)
    }

    fn of(running_minutes: Option<u32>, episodes: u32) -> Self {
        let world = World::new();
        let tracker = FakeFeed::new(true);
        let plugins = Plugins {
            metadata_source: Arc::new(FakeMetadataSource {
                titles: vec![fernhollow(running_minutes, episodes)],
            }),
            indexers: common::indexers(vec![("tracker", tracker.clone())]),
            profiles: profiles(),
            ..world.plugins()
        };
        let engine = world.engine_as(
            Mode::default(),
            world.settings(),
            plugins,
            world.library_config.clone(),
        );
        Self {
            world,
            tracker,
            engine,
        }
    }

    async fn call(&self, name: &str, input: Value) -> Result<Value, OperationError> {
        let registry = self.world.registry_with(&profiles(), &self.engine);
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        registry.call(context, name, input).await
    }

    async fn run(&self, at: i64) {
        self.engine.follow(at).await;
        self.engine.pace_at(at).await;
        self.engine.tick_at(at).await.unwrap();
    }

    /// Fernhollow wanted for S01E01 alone, searched; its Title's id.
    async fn wanted_first_episode(&self) -> Value {
        self.wanted(&[1]).await["want"]["title"]["id"].clone()
    }

    /// Fernhollow wanted for these episodes of season 1, the rest left out by hand,
    /// searched; its `want_get` answer.
    async fn wanted(&self, episodes: &[u32]) -> Value {
        let parts: Vec<Value> = (episodes.iter())
            .map(|number| json!({"season": 1, "number": number}))
            .collect();
        let input = json!({
            "kind": "show", "name": "Fernhollow", "year": 2021, "ids": {"tmdb_id": SHOW},
            "profile_id": "uhd",
            "scope": {"selection": {"parts": parts}, "future": false},
        });
        let added = self.call("want_add", input).await.unwrap();
        let start = now();
        for minute in 0..3 {
            self.run(start + minute * MINUTE).await;
        }
        self.call("want_get", json!({"want_id": added["id"]}))
            .await
            .unwrap()
    }

    async fn season_list(&self, title_id: &Value) -> Vec<Value> {
        let input = json!({"title_id": title_id, "season": 1});
        let listed = self.call("release_list", input).await.unwrap();
        listed["releases"].as_array().unwrap().clone()
    }
}

fn row<'a>(rows: &'a [Value], name: &str) -> &'a Value {
    rows.iter().find(|row| row["name"] == name).unwrap()
}

/// The season list for a one-episode Want marks that episode's Release Best, not a better
/// one of an episode the Want leaves out, which reads Not wanted and stays pickable.
#[tokio::test(start_paused = true)]
async fn a_one_episode_wants_season_list_marks_no_other_episode_best() {
    let h = Harness::new();
    let title_id = h.wanted_first_episode().await;
    h.tracker.find(vec![release(E1), release(E2_UHD)]);
    let rows = h.season_list(&title_id).await;
    let (first, second) = (row(&rows, E1), row(&rows, E2_UHD));
    assert_eq!(first["best"], true, "{rows:#?}");
    assert_eq!(second["best"], false, "{rows:#?}");
    assert_eq!(second["ruled_out"], "Not wanted", "{rows:#?}");
    assert_eq!(second["pickable"], true, "{rows:#?}");
}

/// Each row reads its size per hour of the episodes it holds, as the Profile judges it: a
/// season pack of two hour-long episodes at 6GB reads as one episode at 3GB does.
#[tokio::test(start_paused = true)]
async fn a_season_list_reads_each_size_per_hour_of_what_it_holds() {
    let h = Harness::new();
    let title_id = h.wanted_first_episode().await;
    let sized = |name: &str, bytes: u64| Release {
        bytes: Some(bytes),
        ..common::release_from("tracker", name)
    };
    const PACK: &str = "Fernhollow.S01.1080p.WEB-DL-GROUP";
    h.tracker
        .find(vec![sized(E1, 3_000_000_000), sized(PACK, 6_000_000_000)]);
    let rows = h.season_list(&title_id).await;
    assert_eq!(row(&rows, E1)["per_hour"], "3GB/h", "{rows:#?}");
    assert_eq!(row(&rows, PACK)["per_hour"], "3GB/h", "{rows:#?}");
}

/// With no running time from the metadata source, no row reads a size per hour: an assumed
/// length would make up a rate.
#[tokio::test(start_paused = true)]
async fn a_season_list_reads_no_size_per_hour_over_an_assumed_running_time() {
    let h = Harness::running(None);
    let title_id = h.wanted_first_episode().await;
    h.tracker.find(vec![Release {
        bytes: Some(3_000_000_000),
        ..common::release_from("tracker", E1)
    }]);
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
    let added: Vec<String> = (h.world.client.added().into_iter())
        .map(|r| r.name)
        .collect();
    assert_eq!(added, [E1]);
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

/// Taking a season pack for a one-episode Want answers the episodes it widened the Want by;
/// taking that episode alone answers none (#2220). Mutation: `ask_pick` answering no
/// episodes fails the pack.
#[tokio::test(start_paused = true)]
async fn a_pack_taken_for_one_episode_answers_the_episodes_it_widened_by() {
    const PACK: &str = "Fernhollow.S01.2160p.WEB-DL-GROUP";
    for (name, widened) in [
        (E1_UHD, json!([])),
        (PACK, json!([{"season": 1, "number": 2}])),
    ] {
        let h = Harness::new();
        let title_id = h.wanted_first_episode().await;
        h.tracker.find(vec![release(E1_UHD), release(PACK)]);
        h.season_list(&title_id).await;
        let input = json!({"title_id": title_id, "release_name": name});
        let taken = h.call("want_search", input).await.unwrap();
        assert_eq!(taken["widened"], widened, "{name}: {taken:#?}");
    }
}

const PACK_UHD: &str = "Fernhollow.S01.2160p.WEB-DL-GROUP";

/// #2747: a Want for two of three episodes whose search finds only a season pack takes
/// nothing (4.4), and its miss names the cause: the pack holds an episode left out.
#[tokio::test(start_paused = true)]
async fn a_want_that_found_only_a_pack_holding_a_left_out_episode_says_so() {
    let h = Harness::of(Some(60), 3);
    h.tracker.find(vec![release(PACK_UHD)]);
    let got = h.wanted(&[1, 2]).await;
    assert!(h.world.client.added().is_empty(), "{got:#?}");
    let missed = &got["want"]["missed"][0];
    assert_eq!(missed["outcome"], "none_fit", "{missed:#?}");
    assert_eq!(
        missed["causes"],
        json!([{"ruled_out": "left_out", "rule": null, "releases": 1}]),
        "{missed:#?}"
    );
    assert_eq!(
        missed["lead"], "1 season pack holds episodes left out",
        "{missed:#?}"
    );
}

/// #2748: Pick Release on the season of that Want marks the pack, ruled out for the
/// Want's own Parts, not Best, and leaves it pickable (4.8).
#[tokio::test(start_paused = true)]
async fn a_pack_holding_a_left_out_episode_is_not_best_and_stays_pickable() {
    let h = Harness::of(Some(60), 3);
    h.tracker.find(vec![release(PACK_UHD)]);
    let title_id = h.wanted(&[1, 2]).await["want"]["title"]["id"].clone();
    let rows = h.season_list(&title_id).await;
    let pack = row(&rows, PACK_UHD);
    assert_eq!(pack["best"], false, "{rows:#?}");
    assert_eq!(pack["ruled_out"], "Left out", "{rows:#?}");
    assert_eq!(pack["pickable"], true, "{rows:#?}");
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
