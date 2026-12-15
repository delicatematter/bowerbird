//! BEHAVIORS.md 1 and 4, Pick release (#1499): a person lists what the Trackers have and
//! takes one Release, even one the Profile rules out. The pick reuses the list's answers,
//! is kept until the person asks again, and a failed one waits at needs help.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::UserId;
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile, ReleaseDates, TitleMetadata};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, ExternalIds, Kind, Mode, OperationError, Release,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_rules::Profiles;
use bowerbird_wants::want;
use common::{World, now};
use serde_json::{Value, json};

const MINUTE: i64 = 60;
const DAY: i64 = 24 * 60 * MINUTE;
const TMDB: u64 = 700_001;
const BEST: &str = "Larkspur.2020.1080p.WEB-DL-GROUP";
/// Meets no Level of `hd`.
const LOW: &str = "Larkspur.2020.720p.WEB-DL-GROUP";
const OTHER: &str = "Brightwater.2020.1080p.WEB-DL-GROUP";

/// `hd` takes 1080p only, at once.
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

fn larkspur() -> Arc<FakeMetadataSource> {
    Arc::new(FakeMetadataSource {
        titles: vec![TitleMetadata {
            kind: Kind::Film,
            status: None,
            name: "Larkspur".into(),
            year: Some(2020),
            ids: ExternalIds {
                tmdb_id: Some(TMDB),
                ..ExternalIds::default()
            },
            parts: vec![bowerbird_core::plugin::PartMetadata {
                absolute: None,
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
        }],
    })
}

struct Harness {
    world: World,
    tracker: Arc<FakeFeed>,
    engine: Engine,
}

impl Harness {
    fn new(mode: Mode) -> Self {
        let world = World::new();
        let tracker = FakeFeed::new(true);
        tracker.find(vec![release(BEST), release(LOW), release(OTHER)]);
        let plugins = Plugins {
            metadata_source: larkspur(),
            indexers: common::indexers(vec![("tracker", tracker.clone())]),
            profiles: profiles(),
            ..world.plugins()
        };
        let engine = world.engine_as(
            mode,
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

    async fn list(&self) -> Value {
        let input = json!({"kind": "film", "ids": {"tmdb_id": TMDB}, "profile_id": "hd"});
        self.call("release_list", input).await.unwrap()
    }

    async fn add(&self, release_name: &str) -> Result<Value, OperationError> {
        let input = json!({
            "kind": "film", "name": "Larkspur", "year": 2020, "ids": {"tmdb_id": TMDB},
            "profile_id": "hd", "release_name": release_name,
        });
        self.call("want_add", input).await
    }

    async fn run(&self, at: i64) {
        self.engine.follow(at).await;
        self.engine.pace_at(at).await;
        self.engine.tick_at(at).await.unwrap();
    }

    /// Download `n` (from 1) completes with one video named for its Release.
    async fn finish(&self, n: usize, at: i64) {
        let name = &self.world.client.added()[n - 1].name;
        let file = DownloadFile {
            path: PathBuf::from(format!("/downloads/{name}/{name}.mkv")),
            bytes: 1000,
        };
        let id = ClientDownloadId::new(format!("fake-{n}"));
        self.world.client.complete(&id, vec![file]);
        for _ in 0..3 {
            self.engine.tick_at(at).await.unwrap();
        }
    }

    fn added(&self) -> Vec<String> {
        self.world
            .client
            .added()
            .into_iter()
            .map(|r| r.name)
            .collect()
    }

    async fn want(&self, want_id: &Value) -> Value {
        self.call("want_get", json!({ "want_id": want_id }))
            .await
            .unwrap()
    }
}

/// Mutation: list `best` on the second row; and `pickable` true for every row.
#[tokio::test(start_paused = true)]
async fn the_list_puts_best_first_and_says_why_others_are_ruled_out() {
    let h = Harness::new(Mode::default());
    let listed = h.list().await;
    let rows = listed["releases"].as_array().unwrap();
    let row = |name: &str| rows.iter().find(|row| row["name"] == name).unwrap();
    assert_eq!(rows[0]["name"], BEST, "{listed:#}");
    assert_eq!(rows[0]["best"], true);
    assert_eq!(rows[0]["ruled_out"], Value::Null);
    assert_eq!(rows[0]["indexer_id"], "tracker");
    assert_eq!(rows[0]["seeders"], 5);
    assert_eq!(
        (&row(LOW)["ruled_out"], &row(LOW)["pickable"]),
        (&json!("No level"), &json!(true))
    );
    assert_eq!(row(LOW)["best"], false);
    assert_eq!(
        (&row(OTHER)["ruled_out"], &row(OTHER)["pickable"]),
        (&json!("Other title"), &json!(false)),
        "a Release for another film is never taken"
    );
    assert_eq!(h.tracker.searches(), 1);
    assert!(h.added().is_empty(), "a list starts nothing");
}

/// Mutation: pick.rs `listed` and `pick` ignore the kept list and search again: two searches.
/// Mutation: engine.rs passes the Profile to Verify for a picked Job: the 720p file is refused.
#[tokio::test(start_paused = true)]
async fn a_ruled_out_release_picked_on_add_is_fetched_from_the_list_and_placed() {
    let h = Harness::new(Mode::default());
    h.list().await;
    let added = h.add(LOW).await.unwrap();
    h.run(now()).await;
    assert_eq!(
        h.tracker.searches(),
        1,
        "the list's answers, no second search"
    );
    assert_eq!(h.added(), [LOW]);

    h.finish(1, now()).await;
    let got = h.want(&added["id"]).await;
    assert_eq!(got["want"]["progress"]["available"], 1, "{got:#}");
    assert_eq!(
        got["want"]["picked"].as_array().unwrap().len(),
        1,
        "kept as the person's choice"
    );
}

/// Mutation: the `picked` filters off in want::available and available_done, and Decide's
/// picked guard off: the Feed's 1080p replaces it (either alone holds). Search now keeps
/// the picks: it takes nothing.
#[tokio::test(start_paused = true)]
async fn a_picked_file_is_kept_until_search_now() {
    let h = Harness::new(Mode::default());
    let start = now();
    let added = h.add(LOW).await.unwrap();
    h.run(start).await;
    h.finish(1, start).await;

    h.tracker.publish(vec![release(BEST)]);
    let searches = h.tracker.searches();
    for at in (MINUTE..DAY).step_by(15 * 60) {
        h.run(start + at).await;
    }
    assert_eq!(h.added(), [LOW], "a better Release does not replace a pick");
    assert_eq!(h.tracker.searches(), searches, "no search for a done Want");

    let want_id = &added["id"];
    h.call("want_search", json!({ "want_id": want_id }))
        .await
        .unwrap();
    h.run(start + DAY).await;
    assert_eq!(h.added(), [LOW, BEST], "Search now forgets the pick");
    assert_eq!(h.want(want_id).await["want"]["picked"], json!([]));
}

/// Mutation: Engine::refuse leaves a picked Part missing: the next search takes 1080p.
#[tokio::test(start_paused = true)]
async fn a_pick_the_client_refuses_waits_at_needs_help_and_takes_nothing_else() {
    let h = Harness::new(Mode::default());
    let start = now();
    h.world.client.fail_adds_of(
        LOW,
        OperationError::new(ErrorKind::InvalidInput, "not a torrent"),
    );
    let added = h.add(LOW).await.unwrap();
    for minute in 1..=30 {
        h.run(start + minute * 60).await;
    }
    let got = h.want(&added["id"]).await;
    let part = &got["seasons"][0]["parts"][0];
    assert_eq!(part["state"], "needs_help", "{got:#}");
    assert_eq!(
        h.added(),
        [LOW],
        "the refused add, and no fallback to Best release"
    );
}

/// Mutation: want_add drops the blank check: the Want is added with nothing picked.
#[tokio::test(start_paused = true)]
async fn pick_release_with_no_release_or_one_not_listed_is_refused_before_adding() {
    let h = Harness::new(Mode::default());
    let blank = h.add(" ").await.unwrap_err();
    assert_eq!(blank.kind, ErrorKind::InvalidInput, "{blank:?}");
    let unlisted = h
        .add("Larkspur.2020.2160p.WEB-DL-NOBODY")
        .await
        .unwrap_err();
    assert_eq!(unlisted.kind, ErrorKind::NotFound, "{unlisted:?}");
    let listed = h.call("want_list", json!({})).await.unwrap();
    assert_eq!(listed["total"], 0, "nothing written: {listed}");
}

/// Mutation: not_pickable allows title_match: the other film is fetched.
/// Mutation: `listed` judges nothing: the Want is written and Best release fetches BEST.
#[tokio::test(start_paused = true)]
async fn a_release_for_another_film_cannot_be_picked() {
    let h = Harness::new(Mode::default());
    let refused = h.add(OTHER).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict, "{refused:?}");
    assert!(refused.message.contains("Other title"), "{refused:?}");
    let listed = h.call("want_list", json!({})).await.unwrap();
    assert_eq!(listed["total"], 0, "nothing written: {listed}");
    h.run(now() + MINUTE).await;
    assert!(h.added().is_empty(), "no fallback to Best release");
}

/// The worker, woken by the new Want, matches it and starts its search before the pick.
/// Mutation: `stored` counts an unchosen holder as elsewhere: the pick is refused as running.
/// Mutation: start_picked refuses a held Part rather than `take_from`: a Conflict.
#[tokio::test(start_paused = true)]
async fn a_pick_wins_over_the_search_its_add_started() {
    let h = Harness::new(Mode::default());
    let real = h.engine.pick_of();
    let (engine, take) = (h.engine.clone(), real.take.clone());
    let pick_of = want::PickOf {
        listed: real.listed.clone(),
        take: Arc::new(move |want_id, name, caller| {
            let (engine, take) = (engine.clone(), take.clone());
            Box::pin(async move {
                engine.pace_at(now()).await;
                take(want_id, name, caller).await
            })
        }),
    };
    let registry = h.world.registry_picking(&profiles(), &h.engine, &pick_of);
    let context = CallContext {
        caller: Caller::User(UserId::generate()),
    };
    let input = json!({
        "kind": "film", "name": "Larkspur", "year": 2020, "ids": {"tmdb_id": TMDB},
        "profile_id": "hd", "release_name": LOW,
    });
    registry.call(context, "want_add", input).await.unwrap();
    let canceled = h
        .world
        .store
        .call(|c| {
            Ok(c.query_row(
                "SELECT count(*) FROM job WHERE json_extract(body, '$.state') = 'canceled'",
                [],
                |r| r.get::<_, i64>(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(canceled, 1, "the worker's search started, then gave way");
    h.run(now()).await;
    assert_eq!(h.added(), [LOW]);
}

/// Mutation: Shadow's stop at Fetch off: the pick is added.
#[tokio::test(start_paused = true)]
async fn in_shadow_a_picked_release_is_recorded_and_nothing_is_added() {
    let h = Harness::new(Mode::Shadow);
    h.add(LOW).await.unwrap();
    h.run(now() + 60).await;
    assert!(h.added().is_empty());
    let shadowed = h
        .world
        .store
        .call(|c| {
            Ok(c.query_row(
                "SELECT json_extract(payload, '$.release_name') FROM event
                 WHERE name = 'release_shadowed'",
                [],
                |r| r.get::<_, String>(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(shadowed, LOW);
}
