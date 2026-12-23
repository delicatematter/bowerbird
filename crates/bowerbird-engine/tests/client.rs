//! The download client's `client_unavailable`: raised by the engine's own calls to the
//! client and at start, never by a read.
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{EventId, IndexerId};
use bowerbird_core::plugin::ClientState;
use bowerbird_core::store::event_log;
use bowerbird_core::{ErrorKind, Event, OperationError, PartState, Warning, WarningKind};
use bowerbird_engine::Engine;
use bowerbird_wants::warning;
use common::{Rig, World, hd, release_from};
use serde_json::json;
use tokio::time::Instant;

/// One 1080p Release of `Dune` to find.
fn rig() -> Rig {
    let release = release_from("fake", "Dune.2021.1080p.WEB-DL.x264-GRP");
    Rig::with(World::new(), hd(), |plugins| {
        plugins.indexers = common::indexers(vec![("fake", FakeFeed::finding(vec![release]))]);
    })
}

/// `Dune` wanted and searched.
async fn search(rig: &Rig) {
    let (want, _) = rig
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    rig.engine.search(want.id).await.unwrap();
}

/// The open `client_unavailable`s.
async fn open(world: &World) -> Vec<Warning> {
    world.open_warnings(WarningKind::ClientUnavailable).await
}

fn no_answer() -> OperationError {
    OperationError::new(ErrorKind::Unavailable, "connection refused")
}

fn wrong_password() -> OperationError {
    OperationError::new(ErrorKind::Unavailable, "wrong password").client_state(ClientState::Refused)
}

/// No client configured, then one that does not answer, then one that refuses the login: one
/// Warning, reworded at each change of state, until an answer closes it. Start alone decides
/// nothing.
#[tokio::test]
async fn one_warning_follows_the_client_from_off_to_down_to_refused_until_it_answers() {
    let mut rig = rig();
    let configured = rig.plugins.download_client.clone();
    rig.plugins.download_client = Arc::new(|| None);
    for _ in 0..2 {
        rig.restart();
        rig.engine.check_client_configured().await;
    }
    let off = open(&rig).await;
    assert_eq!(off.len(), 1, "off: one across restarts");
    assert!(off[0].answers.is_empty(), "off");
    assert_eq!(off[0].client, Some(ClientState::Off), "nothing was asked");

    rig.plugins.download_client = configured;
    rig.restart();
    rig.engine.check_client_configured().await;
    assert_eq!(open(&rig).await, off, "configured: start decides nothing");

    // A down client fails the round's list of its category as it fails the add.
    rig.client.fail_adds(Some(no_answer()));
    rig.client.fail_lists(Some(no_answer()));
    search(&rig).await;
    rig.engine.tick().await.unwrap();
    rig.engine.tick().await.unwrap();
    let down = open(&rig).await;
    assert_eq!(down.len(), 1, "down: one however often it fails");
    assert_eq!(down[0].id, off[0].id, "down: reworded, it never answered");
    assert_eq!(down[0].reason.as_deref(), Some("connection refused"));
    assert_eq!(down[0].client, Some(ClientState::Down), "down");

    rig.client.fail_adds(Some(wrong_password()));
    rig.client.fail_lists(Some(wrong_password()));
    rig.engine.tick().await.unwrap();
    rig.engine.tick().await.unwrap();
    let refused = open(&rig).await;
    assert_eq!(refused.len(), 1, "login refused");
    assert_eq!(refused[0].id, off[0].id, "login refused: the same Warning");
    assert_eq!(refused[0].client, Some(ClientState::Refused));
    assert_eq!(refused[0].reason.as_deref(), Some("wrong password"));

    rig.client.fail_adds(None);
    rig.client.fail_lists(None);
    rig.engine.tick().await.unwrap();
    assert_eq!(open(&rig).await, [], "answered");
}

#[tokio::test]
async fn a_client_that_refuses_a_release_is_not_unavailable() {
    let rig = rig();
    rig.client.fail_adds(Some(OperationError::new(
        ErrorKind::InvalidInput,
        "not a torrent",
    )));
    search(&rig).await;
    rig.engine.tick().await.unwrap();
    assert_eq!(rig.taken().len(), 1, "asked");
    assert_eq!(open(&rig).await, []);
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

/// The ids `warning_list` serves with `dismissed: false`, as the Warnings count asks.
async fn shown(rig: &Rig) -> Vec<String> {
    let input = json!({ "dismissed": false, "newest_first": true });
    let listed = rig.call("warning_list", input).await;
    let items = listed["items"].as_array().unwrap().iter();
    items
        .map(|w| w["id"].as_str().unwrap().to_owned())
        .collect()
}

/// BEHAVIORS.md 7.6: a dismissed Warning leaves the Warnings count but stays open. The same
/// problem again, after a restart too, keeps it dismissed and logs nothing; a changed one
/// shows it again; once closed, the problem coming back shows a new one.
#[tokio::test]
async fn a_dismissed_warning_shows_again_when_its_problem_changes_or_comes_back() {
    let mut rig = rig();
    rig.client.fail_lists(Some(no_answer()));
    rig.engine.tick().await.unwrap();
    let id = open(&rig).await[0].id.to_string();
    let one = [id.clone()];
    let none: [String; 0] = [];
    assert_eq!(shown(&rig).await, one, "raised");

    let dismiss = json!({ "warning_id": id });
    rig.call("warning_dismiss", dismiss.clone()).await;
    assert_eq!(shown(&rig).await, none, "dismissed");
    assert_eq!(open(&rig).await[0].id.to_string(), id, "dismissed: open");
    let before = rig.store.call(|c| event_log::last_id(c)).await.unwrap();
    rig.engine.tick().await.unwrap();
    assert_eq!(shown(&rig).await, none, "the same problem");

    rig.restart();
    rig.engine.check_client_configured().await;
    rig.engine.tick().await.unwrap();
    let kept = open(&rig).await;
    assert_eq!(kept.len(), 1, "restarted");
    assert_eq!(kept[0].id.to_string(), id, "restarted: the same Warning");
    assert!(kept[0].dismissed.is_some(), "restarted: still dismissed");
    assert_eq!(shown(&rig).await, none, "restarted");
    let events = warning_events(&rig, before).await;
    assert!(events.is_empty(), "restarted: {events:?}");

    rig.client.fail_lists(Some(wrong_password()));
    rig.engine.tick().await.unwrap();
    assert_eq!(shown(&rig).await, one, "a changed problem");

    rig.call("warning_dismiss", dismiss).await;
    let before = rig.store.call(|c| event_log::last_id(c)).await.unwrap();
    rig.client.fail_lists(None);
    rig.engine.tick().await.unwrap();
    rig.engine.tick().await.unwrap();
    assert_eq!(open(&rig).await, [], "answered");
    let events = warning_events(&rig, before).await;
    assert_eq!(events, ["warning_closed"], "answered: closed once");

    rig.client.fail_lists(Some(no_answer()));
    rig.engine.tick().await.unwrap();
    let back = open(&rig).await[0].id.to_string();
    assert_ne!(back, id, "back again");
    assert_eq!(shown(&rig).await, [back], "back again");
}

/// BEHAVIORS.md 7.8: a call naming no Warning dismisses every open one, each logged; one is restored.
#[tokio::test]
async fn all_open_warnings_are_dismissed_at_once_and_one_is_restored() {
    let rig = rig();
    rig.client.fail_lists(Some(no_answer()));
    rig.engine.tick().await.unwrap();
    rig.store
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
    let open = shown(&rig).await;
    assert_eq!(open.len(), 2);
    let before = rig.store.call(|c| event_log::last_id(c)).await.unwrap();

    let all = rig.call("warning_dismiss", json!({})).await;
    assert_eq!(all["change"], "2 dismissed");
    assert!(shown(&rig).await.is_empty());
    let again = rig.call("warning_dismiss", json!({})).await;
    assert_eq!(again["change"], json!(null), "none left to dismiss");

    let restore = json!({ "warning_id": open[1], "undo": true });
    let restored = rig.call("warning_dismiss", restore).await;
    assert_eq!(restored["change"], "1 restored");
    assert_eq!(shown(&rig).await, [open[1].clone()]);
    let dismissed = json!({ "dismissed": true });
    let aside = rig.call("warning_list", dismissed).await;
    assert_eq!(aside["items"][0]["id"], open[0]);

    let logged = rig
        .store
        .call(move |c| event_log::after(c, before.as_ref(), 1000))
        .await
        .unwrap();
    let names: Vec<_> = logged.iter().map(|logged| logged.event.name()).collect();
    assert_eq!(
        names,
        ["warning_dismissed", "warning_dismissed", "warning_restored"]
    );

    let undo_all = rig.call("warning_dismiss", json!({ "undo": true })).await;
    assert_eq!(undo_all["change"], "1 restored");
    assert_eq!(shown(&rig).await.len(), 2);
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
    let rig = rig();
    rig.client.set_down(Some(no_answer()));
    let started = Instant::now();
    let mut waiting = wait_for_client(&rig.engine);
    assert!(waits_past(&mut waiting, 20).await);
    rig.client.set_down(None);
    waiting.await.unwrap();
    // At 0, 5, 15 and 35 s: the fourth answers.
    assert_eq!(rig.client.list_calls(), 4);
    assert!(started.elapsed() < Duration::from_secs(60));
    rig.engine.tick().await.unwrap();
    assert_eq!(open(&rig).await, []);
}

#[tokio::test(start_paused = true)]
async fn a_client_that_never_answers_after_a_start_is_one_warning_after_the_tries() {
    let rig = rig();
    rig.client.set_down(Some(no_answer()));
    let mut waiting = wait_for_client(&rig.engine);
    assert!(
        waits_past(&mut waiting, 74).await,
        "the last wait ends at 75 s"
    );
    waiting.await.unwrap();
    assert_eq!(rig.client.list_calls(), 5, "one try and four more");
    assert_eq!(open(&rig).await, [], "the wait records nothing");
    rig.engine.tick().await.unwrap();
    rig.engine.tick().await.unwrap();
    let open = open(&rig).await;
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].client, Some(ClientState::Down));
}

#[tokio::test(start_paused = true)]
async fn a_refused_login_at_start_is_a_warning_without_the_tries() {
    let rig = rig();
    let refused = OperationError::new(ErrorKind::Unavailable, "login refused")
        .client_state(ClientState::Refused);
    rig.client.set_down(Some(refused));
    let started = Instant::now();
    rig.engine.wait_for_client().await;
    assert_eq!(started.elapsed(), Duration::ZERO);
    assert_eq!(rig.client.list_calls(), 1);
    rig.engine.tick().await.unwrap();
    let open = open(&rig).await;
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].client, Some(ClientState::Refused));
}
