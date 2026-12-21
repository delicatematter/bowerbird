//! The download client's `client_unavailable`: raised by the engine's own calls to the
//! client and at start, never by a read.
#![allow(clippy::unwrap_used, reason = "tests")]

mod common;

use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{EventId, IndexerId, UserId};
use bowerbird_core::plugin::{ClientState, IndexerProtocol};
use bowerbird_core::store::event_log;
use bowerbird_core::{
    CallContext, Caller, ErrorKind, Event, OperationError, PartState, Release, WarningKind,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_wants::warning;
use common::World;
use serde_json::json;
use tokio::time::Instant;

fn engine(world: &World, feed: &Arc<FakeFeed>, client: bool) -> Engine {
    let indexer: Arc<dyn IndexerProtocol> = feed.clone();
    let mut plugins = Plugins {
        indexers: common::indexers(vec![("fake", indexer)]),
        profiles: common::profiles(json!({"hd": {
            "levels": [{"resolution": "1080p"}],
            "choose_after": "0s",
        }})),
        ..world.plugins()
    };
    if !client {
        plugins.download_client = Arc::new(|| None);
    }
    world.engine(world.settings(), plugins)
}

fn release(name: &str) -> Release {
    common::release_from("fake", name)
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
        .call(move |c| warning::dismiss(c, &bus, Some(&dismissed_id), false, "root@root.local"))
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

/// The ids `warning_list` serves with `dismissed: false`, as the Warnings count asks.
async fn shown(world: &World) -> Vec<String> {
    let input = json!({ "dismissed": false, "newest_first": true });
    let listed = call(world, "warning_list", input).await;
    let items = listed["items"].as_array().unwrap().iter();
    items
        .map(|w| w["id"].as_str().unwrap().to_owned())
        .collect()
}

async fn call(world: &World, operation: &str, input: serde_json::Value) -> serde_json::Value {
    let registry = world.registry(&common::profiles(json!({})));
    let context = CallContext {
        caller: Caller::User(UserId::generate()),
    };
    registry.call(context, operation, input).await.unwrap()
}

/// BEHAVIORS.md 7.6: a dismissed Warning leaves the Warnings count but stays open. The same
/// problem again keeps it dismissed; a changed one shows it again; once closed, the problem
/// coming back shows a new one.
#[tokio::test]
async fn a_dismissed_warning_shows_again_when_its_problem_changes_or_comes_back() {
    let world = World::new();
    let feed = FakeFeed::new(false);
    let engine = engine(&world, &feed, true);
    let down = OperationError::new(ErrorKind::Unavailable, "connection refused");
    world.client.fail_lists(Some(down.clone()));
    engine.tick().await.unwrap();
    let raised = world.open_warnings(WarningKind::ClientUnavailable).await;
    let id = raised[0].id.to_string();
    assert_eq!(shown(&world).await, std::slice::from_ref(&id));

    let dismiss = || call(&world, "warning_dismiss", json!({ "warning_id": id }));
    dismiss().await;
    assert_eq!(shown(&world).await, Vec::<String>::new(), "dismissed");
    let open = world.open_warnings(WarningKind::ClientUnavailable).await;
    assert_eq!(open[0].id.to_string(), id, "still open, not answered");
    engine.tick().await.unwrap();
    assert_eq!(
        shown(&world).await,
        Vec::<String>::new(),
        "the same problem"
    );

    let refused = OperationError::new(ErrorKind::Unavailable, "wrong password")
        .client_state(ClientState::Refused);
    world.client.fail_lists(Some(refused));
    engine.tick().await.unwrap();
    assert_eq!(
        shown(&world).await,
        std::slice::from_ref(&id),
        "a changed problem"
    );

    dismiss().await;
    world.client.fail_lists(None);
    engine.tick().await.unwrap();
    assert!(
        world
            .open_warnings(WarningKind::ClientUnavailable)
            .await
            .is_empty()
    );
    world.client.fail_lists(Some(down));
    engine.tick().await.unwrap();
    let back = world.open_warnings(WarningKind::ClientUnavailable).await;
    assert_ne!(back[0].id.to_string(), id);
    assert_eq!(shown(&world).await, [back[0].id.to_string()], "back again");
}

/// BEHAVIORS.md 7.8: a call naming no Warning dismisses every open one, each logged; one is restored.
#[tokio::test]
async fn all_open_warnings_are_dismissed_at_once_and_one_is_restored() {
    let world = World::new();
    let feed = FakeFeed::new(false);
    let engine = engine(&world, &feed, true);
    world.client.fail_lists(Some(no_answer()));
    engine.tick().await.unwrap();
    world
        .store
        .call(|c| {
            warning::raise(
                c,
                &warning::NewWarning {
                    kind: WarningKind::IndexerFailing,
                    subject: warning::Subject::Indexer(IndexerId::new("fake")),
                    want_id: None,
                    part_ids: Vec::new(),
                    paths: Vec::new(),
                    reason: Some("refused key".to_owned()),
                    client: None,
                    release_id: None,
                    release_name: None,
                    message: "fake: refused key".to_owned(),
                },
            )
        })
        .await
        .unwrap();
    let open = shown(&world).await;
    assert_eq!(open.len(), 2);
    let before = world.store.call(|c| event_log::last_id(c)).await.unwrap();

    let all = call(&world, "warning_dismiss", json!({})).await;
    assert_eq!(all["change"], "2 dismissed");
    assert!(shown(&world).await.is_empty());
    let again = call(&world, "warning_dismiss", json!({})).await;
    assert_eq!(
        again["change"],
        serde_json::Value::Null,
        "none left to dismiss"
    );

    let restore = json!({ "warning_id": open[1], "undo": true });
    let restored = call(&world, "warning_dismiss", restore).await;
    assert_eq!(restored["change"], "1 restored");
    assert_eq!(shown(&world).await, [open[1].clone()]);
    let dismissed = json!({ "dismissed": true });
    let aside = call(&world, "warning_list", dismissed).await;
    assert_eq!(aside["items"][0]["id"], open[0]);

    let logged = world
        .store
        .call(move |c| event_log::after(c, before.as_ref(), 1000))
        .await
        .unwrap();
    let names: Vec<_> = logged.iter().map(|logged| logged.event.name()).collect();
    assert_eq!(
        names,
        ["warning_dismissed", "warning_dismissed", "warning_restored"]
    );

    let undo_all = call(&world, "warning_dismiss", json!({ "undo": true })).await;
    assert_eq!(undo_all["change"], "1 restored");
    assert_eq!(shown(&world).await.len(), 2);
}

fn no_answer() -> OperationError {
    OperationError::new(ErrorKind::Unavailable, "connection refused")
}

/// Starts the wait for the client that `Engine::start` makes before its first round.
fn wait_for_client(engine: &Engine) -> tokio::task::JoinHandle<()> {
    let engine = engine.clone();
    tokio::spawn(async move { engine.wait_for_client().await })
}

/// Whether the wait still runs `seconds` from now.
async fn waits_past(waiting: &mut tokio::task::JoinHandle<()>, seconds: u64) -> bool {
    tokio::time::timeout(Duration::from_secs(seconds), waiting)
        .await
        .is_err()
}

#[tokio::test(start_paused = true)]
async fn a_client_that_answers_a_moment_after_a_start_raises_no_warning() {
    let world = World::new();
    let feed = FakeFeed::new(false);
    let engine = engine(&world, &feed, true);
    world.client.set_down(Some(no_answer()));
    let started = Instant::now();
    let mut waiting = wait_for_client(&engine);
    assert!(waits_past(&mut waiting, 20).await);
    world.client.set_down(None);
    waiting.await.unwrap();
    // At 0, 5, 15 and 35 s: the fourth answers.
    assert_eq!(world.client.list_calls(), 4);
    assert!(started.elapsed() < Duration::from_secs(60));
    engine.tick().await.unwrap();
    assert!(
        world
            .open_warnings(WarningKind::ClientUnavailable)
            .await
            .is_empty()
    );
}

#[tokio::test(start_paused = true)]
async fn a_client_that_never_answers_after_a_start_is_one_warning_after_the_tries() {
    let world = World::new();
    let feed = FakeFeed::new(false);
    let engine = engine(&world, &feed, true);
    world.client.set_down(Some(no_answer()));
    let mut waiting = wait_for_client(&engine);
    assert!(
        waits_past(&mut waiting, 74).await,
        "the last wait ends at 75 s"
    );
    waiting.await.unwrap();
    assert_eq!(world.client.list_calls(), 5, "one try and four more");
    assert!(
        world
            .open_warnings(WarningKind::ClientUnavailable)
            .await
            .is_empty(),
        "the wait records nothing"
    );
    engine.tick().await.unwrap();
    engine.tick().await.unwrap();
    let open = world.open_warnings(WarningKind::ClientUnavailable).await;
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].client, Some(ClientState::Down));
}

#[tokio::test(start_paused = true)]
async fn a_refused_login_at_start_is_a_warning_without_the_tries() {
    let world = World::new();
    let feed = FakeFeed::new(false);
    let engine = engine(&world, &feed, true);
    let refused = OperationError::new(ErrorKind::Unavailable, "login refused")
        .client_state(ClientState::Refused);
    world.client.set_down(Some(refused));
    let started = Instant::now();
    engine.wait_for_client().await;
    assert_eq!(started.elapsed(), Duration::ZERO);
    assert_eq!(world.client.list_calls(), 1);
    engine.tick().await.unwrap();
    let open = world.open_warnings(WarningKind::ClientUnavailable).await;
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].client, Some(ClientState::Refused));
}
