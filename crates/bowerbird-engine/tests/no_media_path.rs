//! A Title no Media path's placement rules take: refused when added, never searched or placed,
//! and one `no_media_path` Warning for films and one for shows until a rule takes them (#955).
//! With both defaults set, it goes to its Kind's default instead (#2127).
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::fake::{FakeContainerReader, FakeFeed};
use bowerbird_core::id::{LibraryId, MediaPathId, UserId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile, IndexerProtocol};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, Event, Kind, Library, PartState, PlacementRule, Registry,
    Release, Tag, Want, WarningKind,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_library::LibraryConfig;
use common::World;
use serde_json::{Value, json};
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

fn hd() -> bowerbird_profiles::Profiles {
    common::profiles(json!({"hd": {
        "levels": [{"resolution": "1080p"}],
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
        "no Media path takes this film: add a placement rule in Settings > Storage, or give \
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

/// With no Library, then a Library of no Media path, want_add is refused (#2496).
#[tokio::test(start_paused = true)]
async fn want_add_is_refused_while_no_media_path_exists_and_taken_with_one() {
    let mut world = World::new();
    let (config, receiver) = watch::channel(Arc::new(BTreeMap::new()));
    world.library_config = LibraryConfig::new(receiver);
    let registry = world.registry(&hd());
    let context = || CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let add = || {
        registry.call(
            context(),
            "want_add",
            json!({"kind": "show", "name": "Severance"}),
        )
    };

    for library in [Arc::new(BTreeMap::new()), common::library(&[])] {
        config.send_replace(library);
        let refused = add().await.unwrap_err();
        assert_eq!(
            (refused.kind, refused.message.as_str()),
            (
                ErrorKind::Conflict,
                "the Library has no Media path: add one in Settings > Storage"
            )
        );
    }

    config.send_replace(common::library(&[("films", world.path("films"))]));
    add().await.unwrap();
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

/// A finished Download for a film whose rule went since.
async fn finished_with_no_media_path() -> (World, LibrarySender, Engine, Want) {
    let (world, config) = world_taking(&[Kind::Film]);
    let feed = FakeFeed::finding(vec![release("Dune.2021.1080p.WEB-DL.x264-GRP")]);
    let engine = engine(&world, &feed);
    let (want, _) = world
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    engine.search(want.id.clone()).await.unwrap();
    engine.tick().await.unwrap();
    assert_eq!(world.client.added().len(), 1, "grabbed");

    config.send_replace(taking(&world, &[Kind::Show]));
    let download = ClientDownloadId::new("fake-1");
    let path = PathBuf::from("/downloads/Dune.2021.1080p.WEB-DL.x264-GRP.mkv");
    world
        .client
        .complete(&download, vec![DownloadFile { path, bytes: 1 }]);
    engine.tick().await.unwrap();
    engine.tick().await.unwrap();
    assert!(world.placer.destinations().is_empty(), "nothing placed");
    assert_eq!(jobs(&world).await, 1, "still its one Job");
    (world, config, engine, want)
}

#[tokio::test(start_paused = true)]
async fn a_download_finished_after_its_rule_went_waits_before_place() {
    let (world, config, engine, _) = finished_with_no_media_path().await;
    config.send_replace(taking(&world, &[Kind::Film]));
    engine.tick().await.unwrap();
    assert_eq!(world.placer.destinations().len(), 1, "placed once taken");
}

/// BEHAVIORS.md 5.15: it moves nowhere, so it reads why and can be canceled.
#[tokio::test(start_paused = true)]
async fn a_finished_download_no_media_path_takes_reads_no_place_and_can_be_canceled() {
    let (world, _config, engine, want) = finished_with_no_media_path().await;
    let registry = world.registry_with(&hd(), &engine);
    let call = |name: &'static str, input: Value| {
        let caller = Caller::User(UserId::generate());
        registry.call(CallContext { caller }, name, input)
    };
    let got = call("want_get", json!({ "want_id": want.id })).await;
    assert_eq!(got.unwrap()["want"]["state"], "no_place");
    let running = call("job_list", json!({ "state": "running" })).await;
    let job_id = running.unwrap()["items"][0]["id"].clone();
    call("download_cancel", json!({ "job_id": job_id }))
        .await
        .unwrap();
    engine.tick().await.unwrap();
    assert_eq!(world.client.removed(), [ClientDownloadId::new("fake-1")]);
}

/// #2127: Media paths with their rules, and the two defaults. Each folder is made under the
/// World's temp folder.
fn defaulting(
    world: &World,
    media_paths: &[(&str, &[PlacementRule])],
    films: &str,
    shows: &str,
) -> Arc<BTreeMap<LibraryId, Library>> {
    let paths: Vec<(&str, PathBuf)> = media_paths
        .iter()
        .map(|(id, _)| {
            let path = world.path(id);
            std::fs::create_dir_all(&path).unwrap();
            (*id, path)
        })
        .collect();
    let mut items = (*common::library(&paths)).clone();
    for library in items.values_mut() {
        for (media_path, (_, rules)) in library.media_paths.iter_mut().zip(media_paths) {
            media_path.placement = rules.to_vec();
        }
        library.default_for_films = Some(MediaPathId::new(films));
        library.default_for_shows = Some(MediaPathId::new(shows));
    }
    Arc::new(items)
}

fn every(kind: Kind) -> PlacementRule {
    PlacementRule {
        kind,
        tags: Vec::new(),
    }
}

/// The store's and the Library's operations over `world`.
fn library_registry(world: &World) -> Registry {
    let mut registry = world.registry(&hd());
    bowerbird_library::register(
        &mut registry,
        &world.store,
        &world.bus,
        &world.library_config,
        &bowerbird_library::LibraryScan::new(
            world.store.clone(),
            world.bus.clone(),
            world.library_config.clone(),
            Arc::new(FakeContainerReader),
        ),
        &Default::default(),
        &bowerbird_wants::testing::no_remove_refused(),
        &(std::sync::Arc::new(|_: &_, _: &_, _: &_| Ok(None))
            as bowerbird_library::doctor::FactsOf),
    )
    .unwrap();
    registry
}

async fn call(registry: &Registry, name: &str, input: Value) -> Value {
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    registry.call(context, name, input).await.unwrap()
}

/// `(media_path_id, reason, rule)` of placement_explain's choice for the Title of a Want.
async fn explained(registry: &Registry, added: &Value) -> (Value, Value, Value) {
    let title_id = &added["title"]["id"];
    let explained = call(registry, "placement_explain", json!({"title_id": title_id})).await;
    let choice = &explained["choice"];
    (
        choice["media_path_id"].clone(),
        choice["reason"].clone(),
        choice["rule"].clone(),
    )
}

#[tokio::test(start_paused = true)]
async fn a_film_no_rule_takes_goes_to_the_films_default() {
    let mut world = World::new();
    let library = defaulting(
        &world,
        &[("shows", &[every(Kind::Show)]), ("films", &[])],
        "films",
        "shows",
    );
    world.library_config = LibraryConfig::new(watch::channel(library).1);
    let registry = library_registry(&world);

    let added = call(
        &registry,
        "want_add",
        json!({"kind": "film", "name": "Paper Lanterns"}),
    )
    .await;
    let title_id = &added["title"]["id"];
    call(
        &registry,
        "tag_add",
        json!({"title_id": title_id, "tag": "stand-up"}),
    )
    .await;
    assert_eq!(
        explained(&registry, &added).await,
        (json!("films"), json!("default"), Value::Null)
    );
}

#[tokio::test(start_paused = true)]
async fn one_media_path_as_both_defaults_takes_a_film_and_a_show_no_rule_takes() {
    let mut world = World::new();
    let anime = PlacementRule {
        kind: Kind::Show,
        tags: vec![Tag::new("anime").unwrap()],
    };
    let library = defaulting(
        &world,
        &[("anime", &[anime]), ("media", &[])],
        "media",
        "media",
    );
    world.library_config = LibraryConfig::new(watch::channel(library).1);
    let registry = library_registry(&world);

    for kind in ["film", "show"] {
        let added = call(
            &registry,
            "want_add",
            json!({"kind": kind, "name": "Copper Fields"}),
        )
        .await;
        assert_eq!(
            explained(&registry, &added).await,
            (json!("media"), json!("default"), Value::Null),
            "{kind}"
        );
    }
}

/// A Library written before the defaults places as before and warns. Once both are set, the
/// next pass closes the Warning and searches.
#[tokio::test(start_paused = true)]
async fn once_both_defaults_are_set_a_film_no_rule_takes_is_searched_and_its_warning_closes() {
    let (world, config) = world_taking(&[Kind::Show]);
    let feed = FakeFeed::new(false);
    let engine = engine(&world, &feed);
    world
        .matched_film("Paper Lanterns", 2019, "hd", PartState::Missing, None)
        .await;
    engine.pace_at(common::now()).await;
    engine.tick().await.unwrap();
    assert_eq!(feed.searches(), 0);
    assert_eq!(world.open_warnings(WarningKind::NoMediaPath).await.len(), 1);

    // One default alone changes nothing.
    let mut one =
        (*defaulting(&world, &[("films", &[every(Kind::Show)])], "films", "films")).clone();
    for library in one.values_mut() {
        library.default_for_shows = None;
    }
    config.send_replace(Arc::new(one));
    engine.pace_at(common::now()).await;
    engine.tick().await.unwrap();
    assert_eq!(feed.searches(), 0);
    assert_eq!(world.open_warnings(WarningKind::NoMediaPath).await.len(), 1);

    config.send_replace(defaulting(
        &world,
        &[("films", &[every(Kind::Show)])],
        "films",
        "films",
    ));
    engine.pace_at(common::now()).await;
    assert!(
        world
            .open_warnings(WarningKind::NoMediaPath)
            .await
            .is_empty()
    );
    engine.tick().await.unwrap();
    assert!(feed.searches() > 0, "searched once the default takes it");
}

/// Unfinished Onboarding (no Media path, not skipped) has not reached the Media paths: a matched
/// Want raises no `no_media_path` until a Media path ends it (#2213).
#[tokio::test(start_paused = true)]
async fn no_media_path_waits_for_onboarding_to_end() {
    let (world, config) = world_taking(&[Kind::Show]);
    config.send_replace(common::library(&[]));
    let feed = FakeFeed::new(false);
    let engine = engine(&world, &feed);
    world
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    engine.pace_at(common::now()).await;
    assert_eq!(world.open_warnings(WarningKind::NoMediaPath).await, []);

    config.send_replace(taking(&world, &[Kind::Show]));
    engine.pace_at(common::now()).await;
    assert_eq!(world.open_warnings(WarningKind::NoMediaPath).await.len(), 1);
}

/// #2520: By rules' Media paths for films, each asking for one Tag, then the default `films`.
fn tagged_columns(world: &World) -> Arc<BTreeMap<LibraryId, Library>> {
    let asking = |tag: &str| PlacementRule {
        kind: Kind::Film,
        tags: vec![Tag::new(tag).unwrap()],
    };
    defaulting(
        world,
        &[
            ("stand-up", &[asking("stand-up")]),
            ("documentaries", &[asking("documentary")]),
            ("films-4k", &[asking("4k")]),
            ("films", &[]),
            ("shows", &[every(Kind::Show)]),
        ],
        "films",
        "shows",
    )
}

/// A held film tagged `tag`, its file in Media path `held_in`; `placement_explain`'s answer.
async fn explained_held(held_in: &'static str, tag: &str) -> (World, Value) {
    let mut world = World::new();
    world.library_config = LibraryConfig::new(watch::channel(tagged_columns(&world)).1);
    let registry = library_registry(&world);
    let (want, part) = world
        .matched_film("Paper Lanterns", 2019, "hd", PartState::Available, None)
        .await;
    world
        .store
        .call(move |c| common::hold(c, &part, held_in, "Paper Lanterns (2019)/a.mkv", 40, "{}"))
        .await
        .unwrap();
    let title_id = json!(want.title.id);
    call(
        &registry,
        "tag_add",
        json!({"title_id": title_id, "tag": tag}),
    )
    .await;
    let explained = call(
        &registry,
        "placement_explain",
        json!({"title_id": title_id}),
    )
    .await;
    (world, explained)
}

/// Each step as `(media_path_id, verdict, tags)`.
fn steps(by_rules: &Value) -> Vec<(String, String, Value)> {
    by_rules["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| {
            (
                step["media_path_id"].as_str().unwrap().to_owned(),
                step["verdict"].as_str().unwrap().to_owned(),
                step["tags"].clone(),
            )
        })
        .collect()
}

/// #2520: a stand-up film is taken by the first card of the films column, and nothing below it
/// is tried. Its files in `documentaries` are set aside: that is where it already is.
#[tokio::test(start_paused = true)]
async fn explain_traces_a_stand_up_film_to_the_stand_up_media_path() {
    let (world, explained) = explained_held("documentaries", "stand-up").await;
    assert_eq!(explained["choice"]["reason"], "already_there");
    let by_rules = &explained["by_rules"];
    let step = |id: &str, verdict: &str, tags: Value| (id.to_owned(), verdict.to_owned(), tags);
    assert_eq!(
        steps(by_rules),
        [
            step("stand-up", "takes", json!(["stand-up"])),
            step("documentaries", "not_reached", json!([])),
            step("films-4k", "not_reached", json!([])),
        ]
    );
    assert_eq!(
        by_rules["default"],
        json!({"media_path_id": "films", "verdict": "not_reached", "tags": []})
    );
    assert_eq!(
        by_rules["lands"],
        json!({"media_path_id": "stand-up", "by": "tag"})
    );
    let folder = world.path("stand-up").join("Paper Lanterns (2019)");
    assert_eq!(by_rules["folder"], json!(folder));
}

/// #2520: a film with none of the Tags asked for misses every card, and the default takes it.
#[tokio::test(start_paused = true)]
async fn explain_traces_a_film_no_card_takes_to_the_default() {
    let (world, explained) = explained_held("stand-up", "space").await;
    assert_eq!(explained["choice"]["media_path_id"], "stand-up");
    let by_rules = &explained["by_rules"];
    let step = |id: &str, tag: &str| (id.to_owned(), "lacks".to_owned(), json!([tag]));
    assert_eq!(
        steps(by_rules),
        [
            step("stand-up", "stand-up"),
            step("documentaries", "documentary"),
            step("films-4k", "4k"),
        ]
    );
    assert_eq!(by_rules["default"]["verdict"], "takes");
    assert_eq!(
        by_rules["lands"],
        json!({"media_path_id": "films", "by": "default"})
    );
    let folder = world.path("films").join("Paper Lanterns (2019)");
    assert_eq!(by_rules["folder"], json!(folder));
}
