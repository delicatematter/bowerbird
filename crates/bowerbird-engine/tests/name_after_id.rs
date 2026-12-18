//! BEHAVIORS.md 3.32 (#2636): a film asked by id and not found is asked once more by name.
#![allow(clippy::unwrap_used, reason = "tests")]

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, ProfileId, TitleId, UserId};
use bowerbird_core::plugin::IndexerProtocol;
use bowerbird_core::{CallContext, Caller, ExternalIds, Kind, PartState, Release, Scope};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_rules::Profiles;
use bowerbird_wants::want::{self, NewWant};
use common::{World, now};
use serde_json::json;

const NAME: &str = "Hollow Lantern";
const IMDB: &str = "tt0000042";
const FOUND: &str = "Hollow.Lantern.2022.1080p.WEB.h264-GRP";

/// A Tracker that answers `by_id` when asked by id and the film by name.
fn tracker(by_id: Vec<Release>) -> Arc<FakeFeed> {
    Arc::new(FakeFeed {
        found: std::sync::Mutex::new(vec![common::release_from("tracker", FOUND)]),
        by_id: Some(by_id),
        ..FakeFeed::default()
    })
}

fn profiles() -> Profiles {
    common::profiles(json!({"p": {
        "levels": [{"resolution": "1080p"}],
        "choose_after": "0s",
    }}))
}

fn engine(world: &World, tracker: &Arc<FakeFeed>) -> Engine {
    let tracker: Arc<dyn IndexerProtocol> = tracker.clone();
    let plugins = Plugins {
        indexers: Arc::new(move || BTreeMap::from([(IndexerId::new("tracker"), tracker.clone())])),
        profiles: profiles(),
        ..world.plugins()
    };
    world.engine(world.settings(), plugins)
}

/// The film wanted and matched with its IMDb id.
async fn wanted(world: &World) -> TitleId {
    let bus = world.bus.clone();
    world
        .store
        .call(move |c| {
            let new = NewWant {
                kind: Kind::Film,
                name: NAME.into(),
                year: Some(2022),
                ids: ExternalIds {
                    imdb_id: Some(IMDB.into()),
                    ..ExternalIds::default()
                },
                scope: Scope::default(),
                profile_id: ProfileId::new("p"),
            };
            let want = want::add(c, &bus, new, "local")?;
            c.execute(
                "UPDATE want SET body = json_set(body, '$.matched_at', '2026-12-11T00:00:00Z')
                 WHERE id = ?1",
                [&want.id],
            )?;
            let part_id = want::film_part(c, &want.title.id)?;
            want::set_part_state(c, &part_id, PartState::Missing)?;
            Ok(want.title.id)
        })
        .await
        .unwrap()
}

/// The film wanted and searched until its Job ends.
async fn search(world: &World, engine: &Engine) {
    let title_id = wanted(world).await;
    engine.search_title(title_id).await.unwrap();
    let start = now();
    for at in [start, start + 1, start + 2] {
        engine.tick_at(at).await.unwrap();
    }
}

fn taken(world: &World) -> Vec<String> {
    world.client.added().into_iter().map(|r| r.name).collect()
}

/// An id search that answers nothing is asked again by name and year, and the film found
/// by name is taken: two requests.
#[tokio::test]
async fn a_film_not_found_by_id_is_found_by_name() {
    let world = World::new();
    let tracker = tracker(Vec::new());
    let engine = engine(&world, &tracker);
    search(&world, &engine).await;
    let asked: Vec<_> = (tracker.queries().into_iter())
        .map(|query| query.ids.imdb_id)
        .collect();
    assert_eq!(asked, [Some(IMDB.to_owned()), None]);
    assert_eq!(taken(&world), [FOUND]);
}

/// An id search that answers a Release of the film asks nothing more: one request.
#[tokio::test]
async fn a_film_found_by_id_is_asked_once() {
    let world = World::new();
    let by_id = "Hollow.Lantern.2022.1080p.BluRay.x264-OTHER";
    let tracker = tracker(vec![common::release_from("tracker", by_id)]);
    let engine = engine(&world, &tracker);
    search(&world, &engine).await;
    assert_eq!(tracker.searches(), 1);
    assert_eq!(taken(&world), [by_id]);
}

/// The pick list says each query it asked and how many Releases each brought.
#[tokio::test]
async fn the_pick_list_serves_each_query_with_its_releases() {
    let world = World::new();
    let tracker = tracker(Vec::new());
    let engine = engine(&world, &tracker);
    let title_id = wanted(&world).await;
    let registry = world.registry_with(&profiles(), &engine);
    let context = CallContext {
        caller: Caller::User(UserId::generate()),
    };
    let input = json!({"title_id": title_id});
    let listed = registry.call(context, "release_list", input).await.unwrap();
    assert_eq!(
        listed["terms"],
        json!([
            {"indexer_id": "tracker", "terms": IMDB, "releases": 0},
            {"indexer_id": "tracker", "terms": "Hollow Lantern 2022", "releases": 1},
        ])
    );
}

/// A Tracker whose Adapter sends the same words with or without the id is not asked twice.
#[tokio::test]
async fn a_tracker_that_asks_by_name_already_is_asked_once() {
    let world = World::new();
    let tracker = Arc::new(FakeFeed {
        terms: Some(NAME.into()),
        ..FakeFeed::default()
    });
    let engine = engine(&world, &tracker);
    search(&world, &engine).await;
    assert_eq!(tracker.searches(), 1);
}

/// A Tracker whose Adapter names no words is not asked twice: nothing says the name search
/// differs.
#[tokio::test]
async fn a_tracker_naming_no_words_is_asked_once() {
    let world = World::new();
    let tracker = Arc::new(FakeFeed::default());
    let engine = engine(&world, &tracker);
    search(&world, &engine).await;
    assert_eq!(tracker.searches(), 1);
}
