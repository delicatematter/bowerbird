//! The download client's `client_unavailable`: raised by the engine's own calls to the
//! client and at start, never by a read.
#![allow(clippy::unwrap_used, reason = "tests")]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{EventId, IndexerId, ReleaseId};
use bowerbird_core::plugin::{ClientState, IndexerProtocol};
use bowerbird_core::{
    DownloadLink, ErrorKind, Event, ExternalIds, OperationError, PartState, Release, WarningKind,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_store::{event_log, warning};
use common::World;
use serde_json::json;

fn engine(world: &World, feed: &Arc<FakeFeed>, client: bool) -> Engine {
    let indexer: Arc<dyn IndexerProtocol> = feed.clone();
    let mut plugins = Plugins {
        indexers: common::indexers(vec![("fake", indexer)]),
        profiles: common::profiles(json!({"hd": {
            "levels": [{"resolution": "1080p"}],
            "choose_after_hours": 0,
        }})),
        ..world.plugins()
    };
    if !client {
        plugins.download_client = None;
    }
    world.engine(world.settings(), plugins)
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
        seed_rule: None,
    }
}

#[tokio::test]
async fn an_unavailable_client_raises_one_warning_its_next_answer_closes() {
    let world = World::new();
    let feed = FakeFeed::new(false);
    feed.find(vec![release("Dune.2021.1080p.WEB-DL.x264-GRP")]);
    let engine = engine(&world, &feed, true);
    let (want, _) = world
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    let refused = OperationError::new(ErrorKind::Unavailable, "connection refused");
    // A down client fails the round's list of its category too.
    world.client.fail_adds(Some(refused.clone()));
    world.client.fail_lists(Some(refused));
    engine.search(want.id.clone()).await.unwrap();
    engine.tick().await.unwrap();
    engine.tick().await.unwrap();
    let open = world.open_warnings(WarningKind::ClientUnavailable).await;
    assert_eq!(open.len(), 1, "one however often it fails");
    assert_eq!(open[0].reason.as_deref(), Some("connection refused"));
    assert_eq!(open[0].client, Some(ClientState::Down));

    world.client.fail_adds(None);
    world.client.fail_lists(None);
    engine.tick().await.unwrap();
    assert!(
        world
            .open_warnings(WarningKind::ClientUnavailable)
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn a_client_that_refuses_a_release_is_not_unavailable() {
    let world = World::new();
    let feed = FakeFeed::new(false);
    feed.find(vec![release("Dune.2021.1080p.WEB-DL.x264-GRP")]);
    let engine = engine(&world, &feed, true);
    let (want, _) = world
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    world.client.fail_adds(Some(OperationError::new(
        ErrorKind::InvalidInput,
        "not a torrent",
    )));
    engine.search(want.id.clone()).await.unwrap();
    engine.tick().await.unwrap();
    assert!(
        world
            .open_warnings(WarningKind::ClientUnavailable)
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn no_client_configured_is_a_warning_at_start_until_one_answers() {
    let world = World::new();
    let feed = FakeFeed::new(false);
    engine(&world, &feed, false).check_client_configured().await;
    engine(&world, &feed, false).check_client_configured().await;
    let open = world.open_warnings(WarningKind::ClientUnavailable).await;
    assert_eq!(open.len(), 1, "one across restarts");
    assert!(open[0].answers.is_empty());
    assert_eq!(open[0].client, Some(ClientState::Off), "nothing was asked");

    // Configured but down: the first round's call rewords the same Warning.
    let engine = engine(&world, &feed, true);
    engine.check_client_configured().await;
    assert_eq!(
        world.open_warnings(WarningKind::ClientUnavailable).await,
        open,
        "start alone decides nothing"
    );
    world.client.fail_lists(Some(OperationError::new(
        ErrorKind::Unavailable,
        "connection refused",
    )));
    engine.tick().await.unwrap();
    let down = world.open_warnings(WarningKind::ClientUnavailable).await;
    assert_eq!(down.len(), 1);
    assert_eq!(
        down[0].id, open[0].id,
        "reworded, not closed: it never answered"
    );
    assert_eq!(down[0].reason.as_deref(), Some("connection refused"));
    assert_eq!(down[0].client, Some(ClientState::Down));

    world.client.fail_lists(None);
    engine.tick().await.unwrap();
    assert!(
        world
            .open_warnings(WarningKind::ClientUnavailable)
            .await
            .is_empty()
    );
}

/// The Warning Events logged after `from`, by name.
async fn warning_events(world: &World, from: Option<EventId>) -> Vec<&'static str> {
    let logged = world
        .store
        .call(move |c| event_log::after(c, from.as_ref(), 1000))
        .await
        .unwrap();
    logged
        .into_iter()
        .filter_map(|logged| match logged.event {
            Event::WarningRaised { .. } => Some("warning_raised"),
            Event::WarningClosed { .. } => Some("warning_closed"),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_restart_keeps_the_open_warning_until_the_client_answers() {
    let world = World::new();
    let feed = FakeFeed::new(false);
    let refused = OperationError::new(ErrorKind::Unavailable, "connection refused");
    world.client.fail_lists(Some(refused));
    let first = engine(&world, &feed, true);
    first.check_client_configured().await;
    first.tick().await.unwrap();
    let raised = world.open_warnings(WarningKind::ClientUnavailable).await;
    assert_eq!(raised.len(), 1);
    let id = raised[0].id.clone();
    let dismissed_id = id.clone();
    let bus = world.bus.clone();
    world
        .store
        .call(move |c| warning::dismiss(c, &bus, &dismissed_id, "root@root.local"))
        .await
        .unwrap();
    let before = world.store.call(|c| event_log::last_id(c)).await.unwrap();

    let restarted = engine(&world, &feed, true);
    restarted.check_client_configured().await;
    restarted.tick().await.unwrap();
    let open = world.open_warnings(WarningKind::ClientUnavailable).await;
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].id, id, "the same Warning");
    assert!(open[0].dismissed.is_some(), "still dismissed");
    assert!(warning_events(&world, before.clone()).await.is_empty());

    world.client.fail_lists(None);
    restarted.tick().await.unwrap();
    restarted.tick().await.unwrap();
    assert!(
        world
            .open_warnings(WarningKind::ClientUnavailable)
            .await
            .is_empty()
    );
    assert_eq!(warning_events(&world, before).await, ["warning_closed"]);
}

/// A refused login is its own state, and a change of state rewords the one open Warning.
#[tokio::test]
async fn a_refused_login_rewords_the_open_warning() {
    let world = World::new();
    let feed = FakeFeed::new(false);
    let engine = engine(&world, &feed, true);
    let down = OperationError::new(ErrorKind::Unavailable, "connection refused");
    world.client.fail_lists(Some(down));
    engine.tick().await.unwrap();
    let raised = world.open_warnings(WarningKind::ClientUnavailable).await;
    assert_eq!(raised[0].client, Some(ClientState::Down));

    let refused = OperationError::new(ErrorKind::Unavailable, "wrong password")
        .client_state(ClientState::Refused);
    world.client.fail_lists(Some(refused));
    engine.tick().await.unwrap();
    engine.tick().await.unwrap();
    let open = world.open_warnings(WarningKind::ClientUnavailable).await;
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].id, raised[0].id, "the same Warning");
    assert_eq!(open[0].client, Some(ClientState::Refused));
    assert_eq!(open[0].reason.as_deref(), Some("wrong password"));
}
