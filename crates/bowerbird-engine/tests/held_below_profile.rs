//! #2437: a held film whose file meets no Level of its Profile. Its Want is `available` (1.6), its
//! file wants better (2.6, 3.3), and asking for it again searches at once (2.8, 2.11).
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out their own Library files"
)]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{PartId, TitleId, UserId};
use bowerbird_core::{CallContext, Caller, PartState, Registry};
use bowerbird_engine::{Engine, EngineSettings, Plugins};
use bowerbird_rules::Profiles;
use bowerbird_wants::want;
use common::{World, now};
use serde_json::{Value, json};

const GB: u64 = 1_000_000_000;
const NAME: &str = "Mirror Hall Live";
const YEAR: u16 = 2007;
const PATH: &str = "Mirror Hall Live (2007)/Mirror Hall Live (2007).mkv";

/// `wide` wants 2160p or 1080p, `full` 1080p alone: a 480p file meets neither.
fn profiles() -> Profiles {
    common::profiles(json!({
        "wide": { "levels": [{ "resolution": "2160p" }, { "resolution": "1080p" }],
                  "choose_after": "0s" },
        "full": { "levels": [{ "resolution": "1080p" }], "choose_after": "0s" },
    }))
}

struct Harness {
    _world: World,
    tracker: Arc<FakeFeed>,
    engine: Engine,
    registry: Registry,
    title_id: TitleId,
}

impl Harness {
    /// The film under `wide`, held as a 480p file, its Want done.
    async fn done_at_480p() -> Self {
        let world = World::new();
        let tracker = FakeFeed::new(true);
        let plugins = Plugins {
            indexers: common::indexers(vec![("tracker", tracker.clone())]),
            profiles: profiles(),
            ..world.plugins()
        };
        let settings = EngineSettings {
            delete_files_of_removed_titles: false,
            ..world.settings()
        };
        let engine = world.engine(settings, plugins);
        let registry = world.registry_with(&profiles(), &engine);
        let (want, part_id) = world
            .matched_film(NAME, YEAR, "wide", PartState::Missing, Some(90))
            .await;
        let film = world.path("films").join(PATH);
        std::fs::create_dir_all(film.parent().unwrap()).unwrap();
        std::fs::write(&film, b"video").unwrap();
        let title_id = want.title.id.clone();
        let id = title_id.clone();
        world
            .store
            .call(move |c| {
                hold(c, &part_id)?;
                want::fulfill(c, &id)?;
                Ok(())
            })
            .await
            .unwrap();
        let h = Self {
            _world: world,
            tracker,
            engine,
            registry,
            title_id,
        };
        assert_eq!(h.state().await, "available", "done");
        h
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        self.registry.call(context, name, input).await.unwrap()
    }

    async fn title(&self) -> Value {
        let input = json!({ "title_id": self.title_id });
        self.call("title_get", input).await
    }

    async fn state(&self) -> Value {
        self.title().await["want"]["state"].clone()
    }

    async fn run(&self) {
        let at = now();
        for at in [at, at + 60] {
            self.engine.pace_at(at).await;
            self.engine.tick_at(at).await.unwrap();
        }
    }

    async fn ask_again(&self, profile: &str) -> Value {
        let ask = json!({ "kind": "film", "name": NAME, "year": YEAR, "profile_id": profile });
        self.call("want_add", ask).await
    }
}

/// A 480p file's record, as a placement leaves it.
fn hold(
    c: &rusqlite::Connection,
    part_id: &PartId,
) -> Result<(), bowerbird_core::store::StoreError> {
    let quality = r#"{"source": "web_dl", "resolution": "480p"}"#;
    common::hold(c, part_id, "films", PATH, 2 * GB, quality)?;
    want::set_part_state(c, part_id, PartState::Available)?;
    Ok(())
}

/// The one reading: Done, and its file wants better, on `title_get` and in `title_list`'s
/// Wants better filter.
#[tokio::test(start_paused = true)]
async fn a_done_film_whose_file_meets_no_level_reads_done_and_wants_better() {
    let h = Harness::done_at_480p().await;
    let got = h.title().await;
    assert_eq!(got["want"]["state"], "available", "{got}");
    let file = &got["media_files"][0];
    assert_eq!(file["wants_better"], true, "{file}");
    assert_eq!(file["level"], Value::Null, "{file}");

    let listed = h.call("title_list", json!({ "wants_better": true })).await;
    let ids: Vec<&Value> = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| &item["title"]["id"])
        .collect();
    assert_eq!(ids, [&json!(h.title_id)], "{listed}");
}

/// #2794: the Library filters in the page, so the plain list's row says what the Wants better
/// filter keeps. Mutation: `wants_better: false` in `title_list`: the row reads false.
#[tokio::test(start_paused = true)]
async fn the_plain_list_says_the_film_wants_better() {
    let h = Harness::done_at_480p().await;
    let listed = h.call("title_list", json!({})).await;
    let rows: Vec<(&Value, &Value)> = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| (&item["title"]["id"], &item["wants_better"]))
        .collect();
    assert_eq!(rows, [(&json!(h.title_id), &json!(true))], "{listed}");
}

/// Removed with its file kept, then asked for again under the same
/// Profile. The kept file is its at once, the Want is `available`, and what the Profile wants
/// better is searched at once.
#[tokio::test(start_paused = true)]
async fn a_removed_film_asked_again_searches_its_kept_file_at_once() {
    let h = Harness::done_at_480p().await;
    h.call("title_remove", json!({ "title_id": h.title_id }))
        .await;

    let again = h.ask_again("wide").await;
    assert_eq!(again["existed"], true, "{again}");
    h.run().await;
    assert_eq!(h.tracker.searches(), 1, "searched at once");
    assert_eq!(h.state().await, "available");
}

/// A done film's Profile changed to another its file meets no Level of: searched at once.
#[tokio::test(start_paused = true)]
async fn a_new_profile_a_done_films_file_meets_no_level_of_searches_at_once() {
    let h = Harness::done_at_480p().await;
    let set = json!({ "title_id": h.title_id, "profile_id": "full" });
    h.call("title_set", set).await;
    h.run().await;
    assert_eq!(h.tracker.searches(), 1, "searched at once");
}
