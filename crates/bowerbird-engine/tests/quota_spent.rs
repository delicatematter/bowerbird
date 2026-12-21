//! A search no Tracker can take for spent daily quota is no search: none starts, the Want
//! reads `quota_spent` until the first reset, and a Job that met spent quotas counts as no
//! search (#3113).
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::{CallContext, Caller, PartState, Registry, date};
use bowerbird_engine::{Engine, JobState, MissingSearch, Plugins};
use common::{World, now};
use serde_json::{Value, json};

const HOUR: i64 = 3600;

struct Harness {
    world: World,
    trackers: Vec<Arc<FakeFeed>>,
    engine: Engine,
    registry: Registry,
}

impl Harness {
    /// Trackers with no Feed, named `tracker-0` and on.
    fn new(trackers: usize) -> Self {
        let world = World::new();
        let trackers: Vec<Arc<FakeFeed>> = (0..trackers).map(|_| FakeFeed::new(false)).collect();
        let named: Vec<String> = (0..trackers.len())
            .map(|n| format!("tracker-{n}"))
            .collect();
        let plugins = Plugins {
            indexers: common::indexers(
                (named.iter().map(String::as_str))
                    .zip(trackers.iter().map(|t| t.clone() as _))
                    .collect(),
            ),
            profiles: common::profiles(json!({"hd": {
                "levels": [{ "resolution": "any" }],
                "choose_after": "0s",
            }})),
            ..world.plugins()
        };
        let engine = world.engine(world.settings(), plugins.clone());
        let registry = world.registry_with(&plugins.profiles, &engine);
        Self {
            world,
            trackers,
            engine,
            registry,
        }
    }

    fn spend(&self, tracker: usize, until: Option<i64>) {
        *self.trackers[tracker].quota_spent_until.lock().unwrap() = until;
    }

    async fn run(&self, at: i64) {
        self.engine.pace_at(at).await;
        self.engine.tick_at(at).await.unwrap();
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        let caller = Caller::User(bowerbird_core::id::UserId::generate());
        self.registry
            .call(CallContext { caller }, name, input)
            .await
            .unwrap()
    }

    async fn jobs(&self) -> i64 {
        (self.world.store)
            .call(|c| Ok(c.query_row("SELECT count(*) FROM job", [], |row| row.get(0))?))
            .await
            .unwrap()
    }
}

/// Every Tracker spent: nothing is asked, no Job starts, a person's search answers
/// `quota_spent`, and the Want reads it with the first reset as its next search. Once a
/// quota resets, it is searched.
#[tokio::test]
async fn a_spent_quota_starts_no_search_and_the_want_reads_it_until_the_reset() {
    let h = Harness::new(2);
    let (want, _) = (h.world)
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    let start = now();
    h.spend(0, Some(start + 5 * HOUR));
    h.spend(1, Some(start + 3 * HOUR));
    h.run(start).await;
    assert_eq!(h.jobs().await, 0, "no Job");
    assert!(h.trackers.iter().all(|t| t.searches() == 0));

    let asked = h.call("want_search", json!({"want_id": want.id})).await;
    assert_eq!(asked["not_searched"], "quota_spent");
    assert_eq!(asked["jobs"], json!([]));
    assert_eq!(h.jobs().await, 0, "a person's search starts none either");

    let got = h.call("want_get", json!({"want_id": want.id})).await["want"].clone();
    assert_eq!(got["not_searched"], "quota_spent");
    assert_eq!(got["search_at"], date::timestamp(start + 3 * HOUR));
    assert_eq!(got["state"], "missing");
    assert_eq!(got["last_attempt"], Value::Null);

    h.spend(1, None);
    h.run(start + 3 * HOUR + 60).await;
    assert_eq!(h.trackers[1].searches(), 1, "searched once a quota reset");
    let got = h.call("want_get", json!({"want_id": want.id})).await["want"].clone();
    assert_eq!(got["not_searched"], Value::Null);
}

/// A Job started before its Trackers' quotas ran out asks nobody: it ends canceled with the
/// reset, dates no search and leaves no attempt, so the Want is searched at the reset rather
/// than a day on.
#[tokio::test]
async fn a_job_that_meets_spent_quotas_ends_canceled_and_counts_as_no_search() {
    let h = Harness::new(2);
    let (want, _) = (h.world)
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    let jobs = h.engine.search(want.id.clone()).await.unwrap();
    let start = now();
    h.spend(0, Some(start + 2 * HOUR));
    h.spend(1, Some(start + 4 * HOUR));
    h.engine.tick().await.unwrap();

    let (job, steps) = h.world.job(&h.engine, &jobs[0]).await;
    assert_eq!(job.state, JobState::Canceled, "{steps:#?}");
    assert_eq!(job.searches, 1);
    let last = steps.last().unwrap();
    assert_eq!(
        (last.step.as_str(), last.reason.as_str()),
        ("quota", "quota spent")
    );
    let output = h.world.job_output(&h.engine, &jobs[0]).await;
    let steps = output["steps"].as_array().unwrap();
    assert_eq!(
        steps.last().unwrap()["detail"],
        json!({"name": "quota_spent", "resets_at": date::timestamp(start + 2 * HOUR)})
    );

    let got = h.call("want_get", json!({"want_id": want.id})).await["want"].clone();
    assert_eq!(got["searched_at"], Value::Null, "no search dated");
    assert_eq!(got["last_attempt"], Value::Null, "no attempt");
    assert_eq!(got["missed"], json!([]));
    assert_eq!(got["state"], "missing");
    assert_eq!(got["not_searched"], "quota_spent");

    h.spend(0, None);
    h.run(start + 2 * HOUR + 60).await;
    assert_eq!(h.trackers[0].searches(), 1, "searched at the reset");
}

/// One Tracker spent beside one that answers is the usual search: Nothing found, the spent
/// one not searched.
#[tokio::test]
async fn one_spent_tracker_beside_one_that_answers_is_the_usual_search() {
    let h = Harness::new(2);
    let (want, _) = (h.world)
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    h.spend(0, Some(now() + HOUR));
    let jobs = h.engine.search(want.id.clone()).await.unwrap();
    h.engine.tick().await.unwrap();

    let (job, steps) = h.world.job(&h.engine, &jobs[0]).await;
    assert_eq!(job.state, JobState::Failed, "{steps:#?}");
    let got = h.call("want_get", json!({"want_id": want.id})).await["want"].clone();
    assert_eq!(got["last_attempt"]["outcome"], "nothing_found_yet");
    assert_eq!(got["missed"][0]["unsearched"], json!(["tracker-0"]));
    assert_eq!(got["not_searched"], Value::Null);
}

/// A Feed refused for its spent quota waits: no error, not failing, and `missing_search` still
/// leaves it to its Feed. A Feed that is down beside it failed. Read after the reset, it waits
/// no more (#3145).
#[tokio::test]
async fn a_feed_with_its_quota_spent_waits_and_one_that_is_down_failed() {
    let world = World::new();
    let feeds = [FakeFeed::new(true), FakeFeed::new(true)];
    let plugins = Plugins {
        indexers: common::indexers(vec![
            ("down", feeds[0].clone()),
            ("spent", feeds[1].clone()),
        ]),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let start = now();
    let resets_at = start + 4 * HOUR;
    *feeds[0].quota_spent_until.lock().unwrap() = Some(resets_at + HOUR);
    *feeds[1].quota_spent_until.lock().unwrap() = Some(resets_at);

    let polls = engine.follow(start).await;
    assert_eq!((polls.read, polls.failed, polls.waiting), (0, 0, 2));
    assert_eq!(polls.quota_resets_at, Some(resets_at), "the first reset");
    let searched = engine.search_missing(start, false).await.unwrap();
    assert_eq!(searched, MissingSearch::Fed);

    // Down on the call that spent the last of the quota: the site failed, not the quota.
    *feeds[0].quota_spent_until.lock().unwrap() = None;
    *feeds[0].down.lock().unwrap() = true;
    let polls = engine.follow(start + 900).await;
    assert_eq!((polls.read, polls.failed, polls.waiting), (0, 1, 1));
    let listed = engine.feeds().await.unwrap();
    assert!(listed[0].error.is_some() && listed[0].quota_resets_at.is_none());
    assert_eq!((&listed[1].error, &listed[1].failing), (&None, &None));
    assert_eq!(listed[1].unanswered_since, None);
    assert_eq!(
        listed[1].quota_resets_at,
        Some(date::timestamp(resets_at)),
        "{listed:#?}"
    );

    *feeds[1].quota_spent_until.lock().unwrap() = None;
    let polls = engine.follow(resets_at + 60).await;
    assert_eq!((polls.read, polls.failed, polls.waiting), (1, 1, 0));
    assert_eq!(engine.feeds().await.unwrap()[1].quota_resets_at, None);
}
