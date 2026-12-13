//! A Root the probe found read-only: nothing is added or searched for a Title placed there,
//! until a probe finds it writable again (#523). CI runs as root, where a directory's mode
//! does not stop writes, so each test records the probe's result rather than running it.
#![allow(clippy::unwrap_used, reason = "tests")]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::FakeContainerReader;
use bowerbird_core::id::{IndexerId, ReleaseId, RootId};
use bowerbird_core::plugin::{IndexerProtocol, PlacementMethod, StorageProbe};
use bowerbird_core::{
    CallContext, Caller, DownloadLink, ErrorKind, Event, ExternalIds, PartState, Registry, Release,
    Want, Warning, WarningKind,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_library::root_storage;
use bowerbird_store::warning;
use common::{FakeFeed, World};
use serde_json::{Value, json};

fn probe(read_only: bool) -> StorageProbe {
    StorageProbe {
        filesystem: "zfs".into(),
        methods: if read_only {
            Vec::new()
        } else {
            vec![PlacementMethod::Copy]
        },
        fell_back: Vec::new(),
        read_only,
    }
}

/// Records what a probe of `root` at `path` found, as the worker does; returns the Events.
async fn probed(world: &World, root: &str, read_only: bool) -> Vec<Event> {
    let (id, path) = (RootId::new(root), world.path(root));
    world
        .store
        .call(move |c| root_storage::record(c, &id, &path, &Ok(probe(read_only))))
        .await
        .unwrap()
        .into_iter()
        .map(|logged| logged.event)
        .collect()
}

async fn read_only_warnings(world: &World) -> Vec<Warning> {
    let open = world.store.call(|c| warning::list(c)).await.unwrap();
    open.into_iter()
        .filter(|w| w.kind == WarningKind::ReadOnly)
        .collect()
}

fn hd() -> bowerbird_rules::Profiles {
    common::profiles(json!({"hd": {
        "levels": [{"resolution": "1080p"}],
        "choose_after_hours": 0,
    }}))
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

fn registry(world: &World) -> Registry {
    let mut registry = Registry::default();
    bowerbird_store::register(
        &mut registry,
        &world.store,
        &world.bus,
        &hd(),
        world.placement.config(),
        &root_storage::read_only_root_of(world.placement.clone()),
        &(Arc::new(Default::default) as bowerbird_store::want::IndexerPrioritiesOf),
        bowerbird_auth::NEW_WANT_PROFILES,
    )
    .unwrap();
    registry
}

async fn want_add(
    registry: &Registry,
    input: Value,
) -> Result<Value, bowerbird_core::OperationError> {
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    registry.call(context, "want_add", input).await
}

#[tokio::test]
async fn a_want_for_a_read_only_root_is_refused_with_its_name() {
    let world =
        World::with_roots(|dir| vec![("films", dir.join("films")), ("more", dir.join("more"))]);
    let registry = registry(&world);
    probed(&world, "films", true).await;

    let refused = want_add(&registry, json!({"kind": "film", "name": "Dune"}))
        .await
        .unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict);
    let films = world.path("films");
    assert!(
        refused.message.contains("root films")
            && refused.message.contains(&*films.to_string_lossy()),
        "{refused:?}"
    );
    let wants = world
        .store
        .call(|c| bowerbird_store::want::list(c, None, 0, 10))
        .await
        .unwrap();
    assert_eq!(wants.1, 0, "nothing was added");

    // Picked into a writable Root it is added; moved by a later pick to the read-only one,
    // refused.
    want_add(
        &registry,
        json!({"kind": "film", "name": "Dune", "root_id": "more"}),
    )
    .await
    .unwrap();
    let moved = want_add(
        &registry,
        json!({"kind": "film", "name": "Dune", "root_id": "films"}),
    )
    .await
    .unwrap_err();
    assert!(moved.message.contains("root films"), "{moved:?}");

    probed(&world, "films", false).await;
    want_add(
        &registry,
        json!({"kind": "film", "name": "Arrival", "year": 2016}),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn a_read_only_root_holds_back_jobs_until_a_probe_can_write() {
    let world = World::new();
    let feed = FakeFeed::new(false);
    let engine = engine(&world, &feed);
    let (want, _) = world
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    probed(&world, "films", true).await;

    let refused = engine.search(want.id.clone()).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict);
    assert!(refused.message.contains("root films"), "{refused:?}");
    engine.pace_at(common::now()).await;
    engine.tick().await.unwrap();
    assert_eq!(feed.searches(), 0, "nothing was searched");
    let jobs: i64 = world
        .store
        .call(|c| Ok(c.query_row("SELECT count(*) FROM job", [], |r| r.get(0))?))
        .await
        .unwrap();
    assert_eq!(jobs, 0);
    let raised = read_only_warnings(&world).await;
    assert_eq!(raised.len(), 1, "one per Root, however often unplaceable");
    assert_eq!(raised[0].root_id, Some(RootId::new("films")));

    // Still read-only at the next probe: the Warning stays as it is.
    assert!(probed(&world, "films", true).await.is_empty());
    assert_eq!(read_only_warnings(&world).await.len(), 1);

    let closed = probed(&world, "films", false).await;
    assert!(
        matches!(&closed[..], [Event::WarningClosed { warning }] if warning.kind == WarningKind::ReadOnly),
        "{closed:?}"
    );
    assert!(read_only_warnings(&world).await.is_empty());
    engine.pace_at(common::now()).await;
    engine.tick().await.unwrap();
    assert_eq!(feed.searches(), 1, "it searches once writable");
}

/// `(state, read_only_root)` as `want_list`, `want_get`, `title_get` and `title_list` give
/// them; `title_list` serves no Root.
async fn want_words(registry: &Registry, want: &Want) -> Vec<(Value, Value)> {
    let call = |name: &'static str, input: Value| async move {
        let context = CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        registry.call(context, name, input).await.unwrap()
    };
    let listed = call("want_list", json!({})).await;
    let got = call("want_get", json!({"want_id": want.id})).await;
    let title = call("title_get", json!({"title_id": want.title.id})).await;
    let titles = call("title_list", json!({"held": null})).await;
    vec![
        (
            listed["items"][0]["state"].clone(),
            listed["items"][0]["read_only_root"].clone(),
        ),
        (
            got["want"]["state"].clone(),
            got["want"]["read_only_root"].clone(),
        ),
        (
            title["want"]["state"].clone(),
            title["read_only_root"].clone(),
        ),
        (titles["items"][0]["want_state"].clone(), Value::Null),
    ]
}

#[tokio::test]
async fn a_want_whose_root_turned_read_only_reads_read_only_until_it_can_write() {
    let world = World::new();
    let feed = FakeFeed::new(false);
    let engine = engine(&world, &feed);
    let mut registry = registry(&world);
    bowerbird_library::register(
        &mut registry,
        &world.store,
        &world.bus,
        &world.placement,
        Arc::new(FakeContainerReader),
    )
    .unwrap();
    bowerbird_engine::register(&mut registry, &engine, &world.store).unwrap();
    let (want, _) = world
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    probed(&world, "films", false).await;
    let missing = (json!("missing"), Value::Null);
    assert_eq!(want_words(&registry, &want).await, vec![missing.clone(); 4]);

    probed(&world, "films", true).await;
    let read_only = (json!("read_only"), json!("films"));
    let mut expected = vec![read_only.clone(); 3];
    expected.push((json!("read_only"), Value::Null));
    assert_eq!(want_words(&registry, &want).await, expected);
    engine.pace_at(common::now()).await;
    engine.tick().await.unwrap();
    assert_eq!(feed.searches(), 0, "no Job for it");

    probed(&world, "films", false).await;
    assert_eq!(want_words(&registry, &want).await, vec![missing; 4]);
}

fn release(name: &str) -> Release {
    let indexer = IndexerId::new("fake");
    Release {
        id: ReleaseId::of(&indexer, name),
        indexer_id: indexer,
        name: name.into(),
        link: DownloadLink::marked(
            "magnet:?xt=urn:btih:abc",
            &bowerbird_core::Access::default(),
        ),
        bytes: Some(1),
        seeders: Some(5),
        peers: None,
        published_at: None,
        ids: ExternalIds::default(),
        info_url: None,
        info_hash: None,
    }
}

#[tokio::test]
async fn a_job_started_before_its_root_turned_read_only_downloads_nothing() {
    let world = World::new();
    let feed = FakeFeed::new(false);
    feed.find(vec![release("Dune.2021.1080p.WEB-DL.x264-GRP")]);
    let engine = engine(&world, &feed);
    let (want, _) = world
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    probed(&world, "films", false).await;
    engine.search(want.id.clone()).await.unwrap();

    probed(&world, "films", true).await;
    engine.tick().await.unwrap();
    assert_eq!(feed.searches(), 1);
    assert!(world.client.added().is_empty(), "no download started");

    probed(&world, "films", false).await;
    engine.tick().await.unwrap();
    assert_eq!(world.client.added().len(), 1);
}
