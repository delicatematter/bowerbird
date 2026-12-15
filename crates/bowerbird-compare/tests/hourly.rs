//! The poller's own loop, on the paused clock.
#![allow(clippy::unwrap_used, reason = "a failure should be loud")]

mod common;

use std::time::{Duration, Instant};

use bowerbird_compare::POLL_EVERY;
use bowerbird_core::{Nudge, date};
use bowerbird_secrets::{Plaintext, SecretName};
use common::{KEY, StandIn, World, at};
use serde_json::Value;
use tokio::sync::broadcast::Receiver;

/// #1701: a read that fails is a Warning naming the source and the cause, not only a log line.
#[tokio::test(start_paused = true)]
async fn a_failed_read_at_start_is_a_warning_and_the_poller_reads_every_poll_after() {
    hold_clock();
    let stand_in = StandIn::default();
    let url = stand_in.serve().await;
    let world = World::new();
    let mut nudges = world.bus.subscribe_nudges();
    let sonarr = Some(format!("{url}/sonarr"));
    let name = SecretName::try_new("compare.sonarr.api_key").unwrap();
    let refused = Plaintext::new("refused".to_owned());
    world.secrets.set(name.clone(), refused).await.unwrap();
    stand_in.set(1);
    world.poller(sonarr.clone(), None).start();
    poll_ends(&mut nudges).await;

    let warnings = world.warnings().await;
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(warnings[0]["kind"], "history_unreadable");
    let message = warnings[0]["message"].as_str().unwrap();
    assert!(
        message.contains("Sonarr") && message.contains("refused"),
        "{message}"
    );
    assert!(!message.contains(&url[7..]), "no address: {message}");

    let key = Plaintext::new(KEY.to_owned());
    world.secrets.set(name, key).await.unwrap();
    let started = date::now_seconds();
    for _ in 0..8 {
        tokio::time::advance(POLL_EVERY).await;
        poll_ends(&mut nudges).await;
    }
    assert_eq!(stand_in.asked().len(), 8, "one read a poll for two hours");
    let list = world.compare_list(sonarr, None).await;
    let read = &list["reads"]["sonarr"];
    assert!(at(read["read_at"].as_str().unwrap()) >= started, "{list}");
    assert_eq!(read["late"], false, "{list}");
    assert_eq!(
        world.warnings().await,
        Vec::<Value>::new(),
        "a read closes it"
    );
}

/// #1737: at a host's start the network comes up a moment after Bowerbird.
#[tokio::test(start_paused = true)]
async fn a_source_that_answers_a_moment_after_a_start_raises_no_warning() {
    hold_clock();
    let stand_in = StandIn::default();
    let url = stand_in.serve().await;
    let world = World::new();
    let mut nudges = world.bus.subscribe_nudges();
    let sonarr = Some(format!("{url}/sonarr"));
    stand_in.set(1);
    stand_in.down_for(Duration::from_secs(20));
    let started = tokio::time::Instant::now();
    world.poller(sonarr.clone(), None).start();
    until_tried(&stand_in, 4).await;
    poll_ends(&mut nudges).await;

    let tried = stand_in.tried();
    assert_eq!(tried.len(), 4, "the fourth try answers");
    assert!(tried[3] - started < Duration::from_secs(60));
    assert_eq!(world.warnings().await, Vec::<Value>::new());
    let list = world.compare_list(sonarr, None).await;
    assert!(list["reads"]["sonarr"]["read_at"].is_string(), "{list}");
}

#[tokio::test(start_paused = true)]
async fn a_source_that_never_answers_after_a_start_is_one_warning_after_the_tries() {
    hold_clock();
    let stand_in = StandIn::default();
    let url = stand_in.serve().await;
    let world = World::new();
    let mut nudges = world.bus.subscribe_nudges();
    stand_in.set(1);
    stand_in.down_for(POLL_EVERY * 2);
    world.poller(Some(format!("{url}/sonarr")), None).start();
    until_tried(&stand_in, 4).await;
    assert_eq!(world.warnings().await, Vec::<Value>::new(), "not yet");

    until_tried(&stand_in, 5).await;
    poll_ends(&mut nudges).await;
    let warnings = world.warnings().await;
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(warnings[0]["kind"], "history_unreadable");
    assert_eq!(stand_in.tried().len(), 5);
}

/// Moves the clock a second at a time until the stand-in has had `tries` history calls.
async fn until_tried(stand_in: &StandIn, tries: usize) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while stand_in.tried().len() < tries {
        assert!(
            Instant::now() < deadline,
            "{} tries",
            stand_in.tried().len()
        );
        // Room for the last call's answer to come back before the clock moves on.
        for _ in 0..1000 {
            tokio::task::yield_now().await;
        }
        tokio::time::advance(Duration::from_secs(1)).await;
    }
}

/// An idle runtime moves the paused clock to its next timer, which fires the HTTP client's
/// timeouts while a real socket answers. A task that never parks keeps it for `advance`.
fn hold_clock() {
    tokio::spawn(async {
        loop {
            tokio::task::yield_now().await;
        }
    });
}

/// Waits, in real time, until a poll and any Import it ran have ended.
async fn poll_ends(nudges: &mut Receiver<Nudge>) {
    let deadline = Instant::now() + Duration::from_secs(60);
    let (mut polled, mut importing) = (false, false);
    while !polled || importing {
        match nudges.try_recv() {
            Ok(Nudge::Compare) => polled = true,
            Ok(Nudge::Import { running }) => importing = running,
            Ok(_) => {}
            Err(_) => {
                assert!(Instant::now() < deadline, "no poll ended");
                tokio::task::yield_now().await;
            }
        }
    }
}

#[tokio::test]
async fn an_answer_none_of_whose_records_reads_is_a_warning() {
    let stand_in = StandIn::default();
    let url = stand_in.serve().await;
    let world = World::new();
    let mut poller = world.poller(Some(format!("{url}/sonarr")), None);
    stand_in.set(3);
    poller.round(1).await;
    let warnings = world.warnings().await;
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    let message = warnings[0]["message"].as_str().unwrap();
    assert!(message.contains("cannot read"), "{message}");

    stand_in.set(1);
    poller.round(2).await;
    assert_eq!(world.warnings().await, Vec::<Value>::new());
}
