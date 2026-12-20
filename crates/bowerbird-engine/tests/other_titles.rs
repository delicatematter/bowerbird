//! #2021: a Release of another show reads as another title at every size, and is never
//! a Want's closest (BEHAVIORS.md 4.51).
#![allow(clippy::unwrap_used, reason = "tests")]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::UserId;
use bowerbird_core::plugin::{PartMetadata, ReleaseDates, TitleMetadata};
use bowerbird_core::{CallContext, Caller, ExternalIds, Kind, Mode, Release};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_rules::Profiles;
use common::{World, now};
use serde_json::{Value, json};

const MINUTE: i64 = 60;
const SHOW: u64 = 700_221;
/// Another show whose name holds the wanted show's one word: one fits a Level, one none.
const OTHER: &str = "Lantern.Hill.S01E01.1080p.WEB-DL-GROUP";
const OTHER_UHD: &str = "Lantern.Hill.S01E01.2160p.WEB-DL-GROUP";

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

fn lantern() -> TitleMetadata {
    TitleMetadata {
        kind: Kind::Show,
        status: None,
        name: "Lantern".into(),
        year: Some(2021),
        ids: ExternalIds {
            tmdb_id: Some(SHOW),
            ..ExternalIds::default()
        },
        parts: vec![PartMetadata {
            absolute: None,
            tvdb_id: None,
            running_minutes: None,
            season: Some(1),
            number: Some(1),
            name: None,
            release_dates: ReleaseDates {
                air: Some("2021-03-01".into()),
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

struct Harness {
    world: World,
    engine: Engine,
}

impl Harness {
    fn new(found: Vec<Release>) -> Self {
        let world = World::new();
        let plugins = Plugins {
            metadata_source: Arc::new(FakeMetadataSource {
                titles: vec![lantern()],
            }),
            indexers: common::indexers(vec![("tracker", FakeFeed::finding(found))]),
            profiles: profiles(),
            ..world.plugins()
        };
        let engine = world.engine_as(
            Mode::default(),
            world.settings(),
            plugins,
            world.library_config.clone(),
        );
        Self { world, engine }
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        let registry = self.world.registry_with(&profiles(), &self.engine);
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        registry.call(context, name, input).await.unwrap()
    }

    /// Lantern wanted for S01E01 and searched: its `want_get` answer.
    async fn wanted(&self) -> Value {
        let input = json!({
            "kind": "show", "name": "Lantern", "year": 2021, "ids": {"tmdb_id": SHOW},
            "profile_id": "hd",
            "scope": {"selection": {"parts": [{"season": 1, "number": 1}]}, "future": false},
        });
        let added = self.call("want_add", input).await;
        let start = now();
        for minute in 0..3 {
            let at = start + minute * MINUTE;
            self.engine.follow(at).await;
            self.engine.pace_at(at).await;
            self.engine.tick_at(at).await.unwrap();
        }
        self.call("want_get", json!({"want_id": added["id"]})).await
    }
}

/// With only another show's Releases seen, the Want's miss counts both as another title,
/// the one of no Level too, and names no closest.
#[tokio::test(start_paused = true)]
async fn another_shows_releases_are_never_the_closest() {
    let h = Harness::new(vec![release(OTHER), release(OTHER_UHD)]);
    let got = h.wanted().await;
    let missed = &got["want"]["missed"][0];
    assert_eq!(
        missed["causes"],
        json!([{ "ruled_out": "rules", "rule": "title_match", "releases": 2 }]),
        "{missed:#}"
    );
    assert_eq!(missed["best"], Value::Null, "{missed:#}");
    assert_eq!(missed["lead"], "2 for another Title", "{missed:#}");
    assert_eq!(got["want"]["best_seen"], json!([]), "{got:#}");
}

/// The pick list labels every Release of another show Other Title, whatever its size.
#[tokio::test(start_paused = true)]
async fn the_pick_list_labels_every_other_shows_release_other_title() {
    let h = Harness::new(vec![release(OTHER), release(OTHER_UHD)]);
    let got = h.wanted().await;
    let input = json!({"title_id": got["want"]["title"]["id"], "season": 1});
    let listed = h.call("release_list", input).await;
    let rows = listed["releases"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{rows:#?}");
    for row in rows {
        assert_eq!(row["ruled_out"], "Other Title", "{row:#}");
        assert_eq!(row["pickable"], false, "{row:#}");
        assert_eq!(row["best"], false, "{row:#}");
    }
}
