//! A pick reopens the Title's one request (BEHAVIORS.md 4.8), through want_add too.
#![allow(clippy::unwrap_used, reason = "tests")]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::UserId;
use bowerbird_core::plugin::{PartMetadata, ReleaseDates, TitleMetadata};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, ExternalIds, Kind, Mode, OperationError, Release,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_rules::Profiles;
use common::{World, now};
use serde_json::{Value, json};

const MINUTE: i64 = 60;
const SHOW: u64 = 700_102;
const S1: &str = "Fernhollow.S01.1080p.WEB-DL-GROUP";
const S2: &str = "Fernhollow.S02.1080p.WEB-DL-GROUP";

fn profiles() -> Profiles {
    common::profiles(json!({"hd": {
        "levels": [{ "resolution": "1080p" }],
        "choose_after": "0s",
    }}))
}

fn release(name: &str) -> Release {
    Release {
        bytes: None,
        ..common::release_from("tracker", name)
    }
}

/// Two seasons of two episodes, all out.
fn fernhollow() -> TitleMetadata {
    let episode = |season, number| PartMetadata {
        absolute: None,
        tvdb_id: None,
        running_minutes: None,
        season: Some(season),
        number: Some(number),
        name: None,
        release_dates: ReleaseDates {
            air: Some(format!("202{season}-03-0{number}")),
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
        parts: vec![episode(1, 1), episode(1, 2), episode(2, 1), episode(2, 2)],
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
    fn new(found: Vec<Release>) -> Self {
        let world = World::new();
        let tracker = FakeFeed::new(true);
        tracker.find(found);
        let plugins = Plugins {
            metadata_source: Arc::new(FakeMetadataSource {
                titles: vec![fernhollow(), saltmarsh()],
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

    fn added(&self) -> Vec<String> {
        self.world
            .client
            .added()
            .into_iter()
            .map(|r| r.name)
            .collect()
    }
}

const FILM: u64 = 700_103;
const LOW: &str = "Saltmarsh.2020.720p.WEB-DL-GROUP";
const BEST: &str = "Saltmarsh.2020.1080p.WEB-DL-GROUP";

fn saltmarsh() -> TitleMetadata {
    TitleMetadata {
        kind: Kind::Film,
        status: None,
        name: "Saltmarsh".into(),
        year: Some(2020),
        ids: ExternalIds {
            tmdb_id: Some(FILM),
            ..ExternalIds::default()
        },
        parts: vec![PartMetadata {
            absolute: None,
            tvdb_id: None,
            running_minutes: None,
            season: None,
            number: None,
            name: None,
            release_dates: ReleaseDates {
                digital: Some("2020-05-01".into()),
                ..ReleaseDates::default()
            },
        }],
        poster: None,
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        facts: Default::default(),
        orders: Vec::new(),
        language_names: Vec::new(),
    }
}

/// BEHAVIORS.md 4.8: a pick reopens the Title's one request. An agent asks again, with a
/// release_name, for a film whose request was canceled.
#[tokio::test(start_paused = true)]
async fn want_add_with_a_release_reopens_a_canceled_film_and_takes_it() {
    let h = Harness::new(vec![]);
    let start = now();
    let input = json!({
        "kind": "film", "name": "Saltmarsh", "year": 2020, "ids": {"tmdb_id": FILM},
        "profile_id": "hd",
    });
    let added = h.call("want_add", input).await.unwrap();
    for minute in 0..3 {
        h.run(start + minute * MINUTE).await;
    }
    h.call("want_cancel", json!({"want_id": added["id"]}))
        .await
        .unwrap();
    h.tracker.find(vec![release(BEST), release(LOW)]);
    let input = json!({
        "kind": "film", "name": "Saltmarsh", "year": 2020, "ids": {"tmdb_id": FILM},
        "release_name": LOW,
    });
    let again = h.call("want_add", input).await.unwrap();
    assert_eq!(again["picked"], true, "{again:#}");
    h.run(start + 4 * MINUTE).await;
    assert_eq!(h.added(), [LOW]);
}

/// #1902: a canceled Want's search answers `canceled`, but a pick still reopens it.
#[tokio::test(start_paused = true)]
async fn want_search_with_a_release_reopens_a_canceled_film_and_takes_it() {
    let h = Harness::new(vec![]);
    let start = now();
    let input = json!({
        "kind": "film", "name": "Saltmarsh", "year": 2020, "ids": {"tmdb_id": FILM},
        "profile_id": "hd",
    });
    let added = h.call("want_add", input).await.unwrap();
    for minute in 0..3 {
        h.run(start + minute * MINUTE).await;
    }
    h.call("want_cancel", json!({"want_id": added["id"]}))
        .await
        .unwrap();
    h.tracker.find(vec![release(BEST), release(LOW)]);
    let picked = json!({"want_id": added["id"], "release_name": LOW});
    let answer = h.call("want_search", picked).await.unwrap();
    assert_eq!(answer["not_searched"], Value::Null, "{answer:#}");
    h.run(start + 4 * MINUTE).await;
    assert_eq!(h.added(), [LOW]);
}

/// An agent asks again for a show it has, naming a pack for the season the Want leaves out.
#[tokio::test(start_paused = true)]
async fn want_add_naming_a_season_the_want_leaves_out_takes_that_pack() {
    let h = Harness::new(vec![release(S1), release(S2)]);
    let start = now();
    let input = json!({
        "kind": "show", "name": "Fernhollow", "year": 2021, "ids": {"tmdb_id": SHOW},
        "profile_id": "hd",
        "scope": {"selection": {"seasons": [1], "parts": []}, "future": false},
    });
    h.call("want_add", input).await.unwrap();
    for minute in 0..3 {
        h.run(start + minute * MINUTE).await;
    }
    assert_eq!(h.added(), [S1]);
    let input = json!({
        "kind": "show", "name": "Fernhollow", "year": 2021, "ids": {"tmdb_id": SHOW},
        "release_name": S2,
    });
    let again = h.call("want_add", input).await;
    for minute in 3..6 {
        h.run(start + minute * MINUTE).await;
    }
    let again = again.unwrap();
    assert_eq!(again["picked"], true, "{again:#}");
    assert_eq!(h.added(), [S1, S2]);
}

/// The words "a download is already running" come only when one is.
#[tokio::test(start_paused = true)]
async fn want_add_naming_a_season_a_download_holds_says_it_is_running() {
    let h = Harness::new(vec![release(S1), release(S2)]);
    let start = now();
    let input = json!({
        "kind": "show", "name": "Fernhollow", "year": 2021, "ids": {"tmdb_id": SHOW},
        "profile_id": "hd",
        "scope": {"selection": {"seasons": [1], "parts": []}, "future": false},
    });
    h.call("want_add", input).await.unwrap();
    for minute in 0..3 {
        h.run(start + minute * MINUTE).await;
    }
    assert_eq!(h.added(), [S1]);
    let input = json!({
        "kind": "show", "name": "Fernhollow", "year": 2021, "ids": {"tmdb_id": SHOW},
        "release_name": S1,
    });
    let error = h.call("want_add", input).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Conflict, "{error:?}");
    assert!(
        error
            .message
            .ends_with("a download is already running for it"),
        "{error:?}"
    );
}

/// Reopened, a canceled film is judged like any other: a name no Tracker lists, while
/// another Release is listed, is refused.
#[tokio::test(start_paused = true)]
async fn want_add_naming_what_no_tracker_lists_for_a_canceled_film_is_refused() {
    let h = Harness::new(vec![]);
    let start = now();
    let input = json!({
        "kind": "film", "name": "Saltmarsh", "year": 2020, "ids": {"tmdb_id": FILM},
        "profile_id": "hd",
    });
    let added = h.call("want_add", input).await.unwrap();
    for minute in 0..3 {
        h.run(start + minute * MINUTE).await;
    }
    h.call("want_cancel", json!({"want_id": added["id"]}))
        .await
        .unwrap();
    h.tracker.find(vec![release(BEST)]);
    let input = json!({
        "kind": "film", "name": "Saltmarsh", "year": 2020, "ids": {"tmdb_id": FILM},
        "release_name": LOW,
    });
    let error = h.call("want_add", input).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::NotFound, "{error:?}");
    h.run(start + 4 * MINUTE).await;
    assert!(h.added().is_empty());
}
