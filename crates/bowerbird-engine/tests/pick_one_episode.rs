//! Pick release on the whole season of a Want for one episode (BEHAVIORS.md 1.13, 4.8).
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

/// One season of two episodes, both out.
fn fernhollow() -> TitleMetadata {
    let episode = |number| PartMetadata {
        absolute: None,
        tvdb_id: None,
        running_minutes: None,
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
        parts: vec![episode(1), episode(2)],
        poster: None,
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        facts: Default::default(),
        orders: Vec::new(),
    }
}

struct Harness {
    world: World,
    tracker: Arc<FakeFeed>,
    engine: Engine,
}

impl Harness {
    fn new() -> Self {
        let world = World::new();
        let tracker = FakeFeed::new(true);
        let plugins = Plugins {
            metadata_source: Arc::new(FakeMetadataSource {
                titles: vec![fernhollow()],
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
        let input = json!({
            "kind": "show", "name": "Fernhollow", "year": 2021, "ids": {"tmdb_id": SHOW},
            "profile_id": "uhd",
            "scope": {"selection": {"parts": [{"season": 1, "number": 1}]}, "future": false},
        });
        let added = self.call("want_add", input).await.unwrap();
        let start = now();
        for minute in 0..3 {
            self.run(start + minute * MINUTE).await;
        }
        let got = self
            .call("want_get", json!({"want_id": added["id"]}))
            .await
            .unwrap();
        got["want"]["title"]["id"].clone()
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
