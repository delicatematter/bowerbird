//! A Tracker that has not answered for an hour raises one `tracker_unavailable`, closed at
//! its first answer; its Feed reads `unanswered_since` meanwhile, with a Feed or without
//! (#1642). One that asks every call to wait raises it after a day. On a clock the tests move.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::IndexerId;
use bowerbird_core::{Event, LoggedEvent, PartState, WarningKind};
use bowerbird_engine::{Engine, Feed, Plugins};
use common::{World, now};
use serde_json::json;
use tokio::sync::broadcast;

const MINUTE: i64 = 60;
const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;

struct Harness {
    world: World,
    tracker: Arc<FakeFeed>,
    engine: Engine,
    events: broadcast::Receiver<LoggedEvent>,
}

impl Harness {
    /// The one Tracker, `has_feed` or not, down.
    fn down(has_feed: bool) -> Self {
        let world = World::new();
        let tracker = FakeFeed::new(has_feed);
        *tracker.down.lock().unwrap() = true;
        let plugins = Plugins {
            indexers: common::indexers(vec![("tracker", tracker.clone())]),
            profiles: common::profiles(json!({"hd": {
                "levels": [{ "resolution": "any" }],
            }})),
            ..world.plugins()
        };
        let engine = world.engine(world.settings(), plugins);
        let events = world.bus.subscribe();
        Self {
            world,
            tracker,
            engine,
            events,
        }
    }

    fn answer(&self) {
        *self.tracker.down.lock().unwrap() = false;
    }

    async fn feed(&self) -> Feed {
        let feeds = self.engine.feeds().await.unwrap();
        let tracker = IndexerId::new("tracker");
        feeds.into_iter().find(|f| f.indexer_id == tracker).unwrap()
    }

    /// The open `tracker_unavailable`s' Trackers.
    async fn open(&self) -> Vec<Option<IndexerId>> {
        let open = self.world.open_warnings(WarningKind::TrackerUnavailable);
        open.await.into_iter().map(|open| open.indexer_id).collect()
    }

    /// The `tracker_unavailable`s raised and closed since last asked.
    fn raised_and_closed(&mut self) -> (usize, usize) {
        let (mut raised, mut closed) = (0, 0);
        while let Ok(logged) = self.events.try_recv() {
            match logged.event {
                Event::WarningRaised { warning }
                    if warning.kind == WarningKind::TrackerUnavailable =>
                {
                    raised += 1;
                }
                Event::WarningClosed { warning }
                    if warning.kind == WarningKind::TrackerUnavailable =>
                {
                    closed += 1;
                }
                _ => {}
            }
        }
        (raised, closed)
    }

    async fn run(&self, now: i64) {
        self.engine.pace_at(now).await;
        self.engine.tick_at(now).await.unwrap();
    }
}

/// Fifty-nine minutes of failed polls raise nothing, an hour raises one, a second hour no
/// second, and the first answer closes it.
#[tokio::test]
async fn a_tracker_unanswered_for_an_hour_raises_one_warning_its_first_answer_closes() {
    let mut h = Harness::down(true);
    let start = now();
    h.engine.follow(start).await;
    let since = bowerbird_core::date::timestamp(start);
    assert_eq!(h.feed().await.unanswered_since, Some(since.clone()));
    h.engine.follow(start + 59 * MINUTE).await;
    assert_eq!(h.raised_and_closed(), (0, 0), "under an hour");
    assert!(h.open().await.is_empty());

    h.engine.follow(start + HOUR).await;
    assert_eq!(h.raised_and_closed(), (1, 0), "an hour");
    assert_eq!(h.open().await, [Some(IndexerId::new("tracker"))]);
    for minutes in [75, 90, 120] {
        h.engine.follow(start + minutes * MINUTE).await;
    }
    assert_eq!(
        h.raised_and_closed(),
        (0, 0),
        "a second hour raises no second"
    );
    assert_eq!(h.feed().await.unanswered_since, Some(since));

    h.answer();
    h.engine.follow(start + 2 * HOUR + MINUTE).await;
    assert_eq!(h.raised_and_closed(), (0, 1), "the first answer closes it");
    assert!(h.open().await.is_empty());
    assert_eq!(h.feed().await.unanswered_since, None);
}

/// A Tracker with no Feed reads unanswered from its failed searches, and they raise its
/// Warning as a Feed's polls do.
#[tokio::test]
async fn a_tracker_with_no_feed_whose_searches_fail_reads_unanswered() {
    let mut h = Harness::down(false);
    h.world
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    let start = now();
    h.run(start).await;
    assert_eq!(h.tracker.searches(), 1, "searched once when wanted");
    let feed = h.feed().await;
    assert!(!feed.has_feed);
    assert_eq!(
        feed.unanswered_since,
        Some(bowerbird_core::date::timestamp(start))
    );
    assert_eq!(h.raised_and_closed(), (0, 0));

    h.run(start + DAY + MINUTE).await;
    assert_eq!(h.tracker.searches(), 2, "searched again after a day");
    assert_eq!(h.raised_and_closed(), (1, 0));

    h.answer();
    h.run(start + 2 * DAY + 2 * MINUTE).await;
    assert_eq!(h.tracker.searches(), 3);
    assert_eq!(h.raised_and_closed(), (0, 1));
    assert_eq!(h.feed().await.unanswered_since, None);
}

/// A Tracker with no Feed that asks every search to wait: twenty-three hours raise nothing, a
/// day raises one Warning and reads unanswered, a later refusal no second, and the first answer
/// closes it. A daily quota spent as long raises none.
/// Mutations: `search_on` not recording a refusal; the day read as an hour; a spent quota
/// recorded too; `feed::answered` leaving `refused_since`.
#[tokio::test]
async fn a_tracker_that_refuses_every_search_for_a_day_raises_one_warning() {
    let mut h = Harness::down(false);
    h.answer();
    let (want, _) = h
        .world
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    let start = now();
    let search = async |h: &Harness, at: i64| {
        h.engine.search(want.id.clone()).await.unwrap();
        h.engine.tick_at(at).await.unwrap();
    };

    *h.tracker.quota_spent_until.lock().unwrap() = Some(start + 2 * DAY);
    search(&h, start - 2 * DAY).await;
    search(&h, start - HOUR).await;
    *h.tracker.quota_spent_until.lock().unwrap() = None;
    assert_eq!(h.raised_and_closed(), (0, 0), "a spent quota");

    *h.tracker.paused_until.lock().unwrap() = Some(start + 2 * DAY);
    search(&h, start).await;
    search(&h, start + 23 * HOUR).await;
    assert_eq!(h.raised_and_closed(), (0, 0), "under a day");
    assert_eq!(h.feed().await.unanswered_since, None);
    search(&h, start + DAY).await;
    assert_eq!(h.raised_and_closed(), (1, 0), "a day");
    let since = Some(bowerbird_core::date::timestamp(start));
    assert_eq!(h.feed().await.unanswered_since, since);
    search(&h, start + DAY + HOUR).await;
    assert_eq!(h.raised_and_closed(), (0, 0), "no second");

    *h.tracker.paused_until.lock().unwrap() = None;
    search(&h, start + DAY + 2 * HOUR).await;
    assert_eq!(h.tracker.searches(), 1, "answered");
    assert_eq!(h.raised_and_closed(), (0, 1), "the first answer closes it");
    assert_eq!(h.feed().await.unanswered_since, None);

    *h.tracker.paused_until.lock().unwrap() = Some(start + 4 * DAY);
    search(&h, start + 3 * DAY).await;
    assert_eq!(h.raised_and_closed(), (0, 0), "its day starts again");
}

/// A Feed poll that meets a pause waits: no error, not failed, until when. A day of them
/// raises the Warning. Read after it, the Feed waits no more.
/// Mutations: `poll_feed` keeping the pause's error; not recording the refusal.
#[tokio::test]
async fn a_feed_whose_site_asks_for_a_pause_waits_and_warns_after_a_day() {
    let mut h = Harness::down(true);
    h.answer();
    let start = now();
    *h.tracker.paused_until.lock().unwrap() = Some(start + 2 * DAY);
    let polls = h.engine.follow(start).await;
    assert_eq!((polls.read, polls.failed, polls.waiting), (0, 0, 1));
    assert_eq!(polls.quota_resets_at, None);
    let feed = h.feed().await;
    assert_eq!((&feed.error, &feed.unanswered_since), (&None, &None));
    assert!(feed.waits_until.is_some(), "{feed:#?}");
    assert_eq!(h.raised_and_closed(), (0, 0));

    h.engine.follow(start + DAY).await;
    assert_eq!(h.raised_and_closed(), (1, 0), "a day");

    *h.tracker.paused_until.lock().unwrap() = None;
    let polls = h.engine.follow(start + DAY + HOUR).await;
    assert_eq!((polls.read, polls.waiting), (1, 0));
    assert_eq!(h.feed().await.waits_until, None);
    assert_eq!(h.raised_and_closed(), (0, 1));
}

/// A Tracker with no Feed has no poll to show it works: its search that worked is served as
/// `worked_at`, a failed one is not, a restart keeps it and removing the Tracker clears it
/// (#2237).
#[tokio::test]
async fn a_tracker_with_no_feed_reads_worked_from_its_search_until_removed() {
    let h = Harness::down(false);
    h.world
        .matched_film("Quiet Harbor", 2021, "hd", PartState::Missing, None)
        .await;
    let start = now();
    h.run(start).await;
    assert_eq!(h.tracker.searches(), 1);
    assert_eq!(
        h.feed().await.worked_at,
        None,
        "a failed search did not work"
    );

    h.answer();
    h.run(start + DAY + MINUTE).await;
    assert_eq!(h.tracker.searches(), 2);
    let worked = Some(bowerbird_core::date::timestamp(start + DAY + MINUTE));
    assert_eq!(h.feed().await.worked_at, worked);

    let with_tracker = || Plugins {
        indexers: common::indexers(vec![("tracker", h.tracker.clone())]),
        ..h.world.plugins()
    };
    let tracker_feed = |feeds: Vec<Feed>| {
        feeds
            .into_iter()
            .find(|f| f.indexer_id.as_str() == "tracker")
            .expect("tracker's feed")
    };
    let restarted = h.world.engine(h.world.settings(), with_tracker());
    let feed = tracker_feed(restarted.feeds().await.unwrap());
    assert_eq!(feed.worked_at, worked, "a restart keeps it");

    let without = Plugins {
        indexers: common::indexers(vec![]),
        ..h.world.plugins()
    };
    let removed = h.world.engine(h.world.settings(), without);
    removed.tick_at(start + 2 * DAY).await.unwrap();
    let added_again = h.world.engine(h.world.settings(), with_tracker());
    let feed = tracker_feed(added_again.feeds().await.unwrap());
    assert_eq!(feed.worked_at, None, "removing it clears it");
}
