//! A Title no Media path's placement rules take: refused when added, never searched or placed,
//! and one `no_media_path` Warning for films and one for shows until a rule takes them (#955).
#![allow(clippy::unwrap_used, reason = "tests")]

mod common;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::LibraryId;
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile, IndexerProtocol};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, Event, Kind, Library, PartState, PlacementRule, Release,
    WarningKind,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_library::LibraryConfig;
use common::World;
use serde_json::json;
use tokio::sync::watch;

type LibrarySender = watch::Sender<Arc<BTreeMap<LibraryId, Library>>>;

/// One Media path, `films`, whose rules take `kinds`; the sender changes them.
fn world_taking(kinds: &[Kind]) -> (World, LibrarySender) {
    let mut world = World::new();
    let (config, receiver) = watch::channel(taking(&world, kinds));
    world.library_config = LibraryConfig::new(receiver);
    (world, config)
}

fn taking(world: &World, kinds: &[Kind]) -> Arc<BTreeMap<LibraryId, Library>> {
    let mut items = (*common::library(&[("films", world.path("films"))])).clone();
    for library in items.values_mut() {
        library.media_paths[0].placement = kinds
            .iter()
            .map(|&kind| PlacementRule {
                kind,
                tags: Vec::new(),
            })
            .collect();
    }
    Arc::new(items)
}

fn release(name: &str) -> Release {
    common::release_from("fake", name)
}

fn engine(world: &World, feed: &Arc<FakeFeed>) -> Engine {
    let indexer: Arc<dyn IndexerProtocol> = feed.clone();
    let plugins = Plugins {
        indexers: common::indexers(vec![("fake", indexer)]),
        profiles: hd(),
        ..world.plugins()
    };
    world.engine(world.settings(), plugins)
}

fn hd() -> bowerbird_rules::Profiles {
    common::profiles(json!({"hd": {
        "levels": [{"resolution": "1080p"}],
        "choose_after": "0s",
    }}))
}

async fn jobs(world: &World) -> i64 {
    world
        .store
        .call(|c| Ok(c.query_row("SELECT count(*) FROM job", [], |r| r.get(0))?))
        .await
        .unwrap()
}

#[tokio::test(start_paused = true)]
async fn want_add_refuses_a_film_no_rule_takes_unless_a_media_path_is_picked() {
    let (world, _config) = world_taking(&[Kind::Show]);
    let registry = world.registry(&hd());
    let context = || CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };

    let refused = registry
        .call(
            context(),
            "want_add",
            json!({"kind": "film", "name": "Dune"}),
        )
        .await
        .unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict);
    assert_eq!(
        refused.message,
        "no Media path takes this film: add a placement rule in Settings > Library, or give \
         want_add a media_path_id"
    );

    registry
        .call(
            context(),
            "want_add",
            json!({"kind": "film", "name": "Dune", "media_path_id": "films"}),
        )
        .await
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_film_whose_rule_is_removed_is_not_searched_and_warned_once_until_the_rule_is_back() {
    let (world, config) = world_taking(&[Kind::Film, Kind::Show]);
    let feed = FakeFeed::new(false);
    let engine = engine(&world, &feed);
    world
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    world
        .matched_film("Arrival", 2016, "hd", PartState::Missing, None)
        .await;
    config.send_replace(taking(&world, &[Kind::Show]));

    let mut events = world.bus.subscribe();
    engine.pace_at(common::now()).await;
    engine.tick().await.unwrap();
    assert_eq!(feed.searches(), 0, "nothing searched");
    assert_eq!(jobs(&world).await, 0, "no Job");
    let raised = world.open_warnings(WarningKind::NoMediaPath).await;
    assert_eq!(raised.len(), 1, "one per cause, not per Title: {raised:?}");
    assert_eq!(
        raised[0].message,
        "no Media path takes these films: Dune, Arrival"
    );
    assert!(raised[0].answers.is_empty());
    let names: Vec<&str> = raised[0].titles.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Dune", "Arrival"]);

    // A second pass raises no second one and logs nothing.
    while events.try_recv().is_ok() {}
    engine.pace_at(common::now()).await;
    assert_eq!(world.open_warnings(WarningKind::NoMediaPath).await.len(), 1);
    assert!(events.try_recv().is_err(), "nothing logged again");

    config.send_replace(taking(&world, &[Kind::Film, Kind::Show]));
    engine.pace_at(common::now()).await;
    assert!(
        world
            .open_warnings(WarningKind::NoMediaPath)
            .await
            .is_empty()
    );
    let closed = std::iter::from_fn(|| events.try_recv().ok())
        .filter(|logged| {
            matches!(&logged.event, Event::WarningClosed { warning } if warning.kind == WarningKind::NoMediaPath)
        })
        .count();
    assert_eq!(closed, 1);
    engine.tick().await.unwrap();
    assert!(feed.searches() > 0, "searched once a rule takes it");
}

/// #1653: a page shows `not_searched` as the Want state, so it names no place, never read-only.
#[tokio::test(start_paused = true)]
async fn a_search_for_a_film_no_rule_takes_answers_no_place() {
    let (world, config) = world_taking(&[Kind::Film]);
    let feed = FakeFeed::new(false);
    let engine = engine(&world, &feed);
    let registry = world.registry_with(&hd(), &engine);
    let (want, _) = world
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    config.send_replace(taking(&world, &[Kind::Show]));
    let call = |name: &'static str, input: serde_json::Value| {
        let context = CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let registry = &registry;
        async move { registry.call(context, name, input).await.unwrap() }
    };

    let searched = call("want_search", json!({"title_id": want.title.id})).await;
    assert_eq!(searched["not_searched"], "no_place", "{searched}");
    let got = call("want_get", json!({"want_id": want.id})).await;
    assert_eq!(got["want"]["not_searched"], "no_place", "{got}");
    assert_eq!(got["want"]["state"], "no_place", "{got}");
    assert_eq!(jobs(&world).await, 0);
}

#[tokio::test(start_paused = true)]
async fn a_film_with_files_in_a_media_path_raises_no_warning_whatever_the_rules_say() {
    let (world, config) = world_taking(&[Kind::Film]);
    let feed = FakeFeed::new(false);
    let engine = engine(&world, &feed);
    let (_, part_id) = world
        .matched_film("Dune", 2021, "hd", PartState::Available, None)
        .await;
    world
        .store
        .call(move |c| {
            common::hold(
                c,
                &part_id,
                "films",
                "Dune (2021)/Dune.mkv",
                1,
                r#"{"resolution": "720p"}"#,
            )
        })
        .await
        .unwrap();
    config.send_replace(taking(&world, &[]));

    engine.pace_at(common::now()).await;
    assert!(
        world
            .open_warnings(WarningKind::NoMediaPath)
            .await
            .is_empty()
    );
}

#[tokio::test(start_paused = true)]
async fn a_download_finished_after_its_rule_went_waits_before_place() {
    let (world, config) = world_taking(&[Kind::Film]);
    let feed = FakeFeed::finding(vec![release("Dune.2021.1080p.WEB-DL.x264-GRP")]);
    let engine = engine(&world, &feed);
    let (want, _) = world
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    engine.search(want.id.clone()).await.unwrap();
    engine.tick().await.unwrap();
    assert_eq!(world.client.added().len(), 1);

    config.send_replace(taking(&world, &[Kind::Show]));
    let download = ClientDownloadId::new("fake-1");
    let path = PathBuf::from("/downloads/Dune.2021.1080p.WEB-DL.x264-GRP.mkv");
    world
        .client
        .complete(&download, vec![DownloadFile { path, bytes: 1 }]);
    engine.tick().await.unwrap();
    engine.tick().await.unwrap();
    assert!(world.placer.destinations().is_empty(), "nothing placed");
    assert_eq!(jobs(&world).await, 1);

    config.send_replace(taking(&world, &[Kind::Film]));
    engine.tick().await.unwrap();
    assert_eq!(world.placer.destinations().len(), 1, "placed once taken");
}
