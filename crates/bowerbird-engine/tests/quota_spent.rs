//! A search no Tracker can take for spent daily quota is no search: none starts, the Want
//! reads `quota_spent` until the first reset, and a Job that met spent quotas counts as no
//! search.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::ops::Deref;
use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::{PartState, Want, date};
use bowerbird_engine::JobState;
use bowerbird_titles::want;
use common::{Rig, World, levels, now};
use serde_json::{Value, json};

const HOUR: i64 = 3600;

struct Harness {
    rig: Rig,
    trackers: Vec<Arc<FakeFeed>>,
}

impl Deref for Harness {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Harness {
    /// Two Trackers with no Feed, `tracker-0` and `tracker-1`, and a film to search.
    async fn new() -> (Self, Want) {
        let trackers = vec![FakeFeed::new(false), FakeFeed::new(false)];
        let rig = Rig::with(World::new(), json!({ "hd": levels(&["any"]) }), |plugins| {
            plugins.indexers = common::indexers(vec![
                ("tracker-0", trackers[0].clone()),
                ("tracker-1", trackers[1].clone()),
            ]);
        });
        let (want, _) = rig
            .matched_film("Dune", 2021, "hd", PartState::Missing, None)
            .await;
        (Self { rig, trackers }, want)
    }

    /// The Want, as `title_read` gives it.
    async fn got(&self, want: &Want) -> Value {
        self.call("title_read", json!({"want_id": want.id})).await["want"].clone()
    }

    fn spend(&self, tracker: usize, until: Option<i64>) {
        *self.trackers[tracker].quota_spent_until.lock().unwrap() = until;
    }
}

/// Every Tracker spent: nothing is asked, no Job starts, a person's search answers
/// `quota_spent`, and the Want reads it with the first reset as its next search. Once a
/// quota resets, it is searched.
#[tokio::test]
async fn a_spent_quota_starts_no_search_and_the_want_reads_it_until_the_reset() {
    let (h, want) = Harness::new().await;
    let start = now();
    h.spend(0, Some(start + 5 * HOUR));
    h.spend(1, Some(start + 3 * HOUR));
    h.pace(start).await;
    assert_eq!(h.jobs_made().await, 0, "no job");
    assert!(h.trackers.iter().all(|t| t.searches() == 0));

    let asked = h
        .call("title_search", json!({"title_id": want.title.id}))
        .await;
    assert_eq!(asked["not_searched"], "quota_spent");
    assert_eq!(asked["jobs"], json!([]));
    assert_eq!(
        h.jobs_made().await,
        0,
        "a person's search starts none either"
    );

    let got = h.got(&want).await;
    assert_eq!(got["not_searched"], "quota_spent");
    assert_eq!(got["search_at"], date::timestamp(start + 3 * HOUR));
    assert_eq!(got["state"], "missing");
    assert_eq!(got["last_attempt"], Value::Null);

    h.spend(1, None);
    h.pace(start + 3 * HOUR + 60).await;
    assert_eq!(h.trackers[1].searches(), 1, "searched once a quota reset");
    let got = h.got(&want).await;
    assert_eq!(got["not_searched"], Value::Null);
}

/// Unlocking while every quota is spent owes a search for better files alone: none for a missing
/// film, and a picked file stays picked.
#[tokio::test]
async fn unlocking_under_a_spent_quota_owes_nothing_for_a_missing_film_and_keeps_a_pick() {
    let (h, missing) = Harness::new().await;
    let film = h.matched_film("Heat", 1995, "hd", PartState::Available, None);
    let (held, part_id) = film.await;
    (h.store)
        .call(move |c| {
            common::hold(
                c,
                &part_id,
                "films",
                "Heat.mkv",
                4,
                r#"{"resolution":"720p","three_d":false,"interlaced":false}"#,
            )?;
            want::set_picked(c, &[part_id], true)
        })
        .await
        .unwrap();
    h.spend(0, Some(now() + HOUR));
    h.spend(1, Some(now() + HOUR));
    for title_id in [&missing.title.id, &held.title.id] {
        for locked in [true, false] {
            let set = json!({"title_id": title_id, "locked": locked});
            h.call("title_update", set).await;
        }
    }
    assert_eq!(h.count("SELECT count(*) FROM task").await, 0);
    let id = held.title.id;
    let picked = h.store.call(move |c| want::picked(c, &id)).await.unwrap();
    assert_eq!(picked.len(), 1);
}

/// A Job started before its Trackers' quotas ran out asks nobody: it ends canceled with the
/// reset, dates no search and leaves no attempt, so the Want is searched at the reset rather
/// than a day on.
#[tokio::test]
async fn a_job_that_meets_spent_quotas_ends_canceled_and_counts_as_no_search() {
    let (h, want) = Harness::new().await;
    let jobs = h.engine.search(want.id.clone()).await.unwrap();
    let start = now();
    h.spend(0, Some(start + 2 * HOUR));
    h.spend(1, Some(start + 4 * HOUR));
    h.engine.tick().await.unwrap();

    let (job, steps) = h.job(&h.engine, &jobs[0]).await;
    assert_eq!(job.state, JobState::Canceled, "{steps:#?}");
    assert_eq!(job.searches, 1);
    let last = steps.last().unwrap();
    assert_eq!(
        (last.step.as_str(), last.reason.as_str()),
        ("quota", "quota spent")
    );
    let output = h.job_output(&h.engine, &jobs[0]).await;
    let steps = output["steps"].as_array().unwrap();
    assert_eq!(
        steps.last().unwrap()["detail"],
        json!({"name": "quota_spent", "resets_at": date::timestamp(start + 2 * HOUR)})
    );

    let got = h.got(&want).await;
    assert_eq!(got["searched_at"], Value::Null, "no search dated");
    assert_eq!(got["last_attempt"], Value::Null, "no attempt");
    assert_eq!(got["missed"], json!([]));
    assert_eq!(got["state"], "missing");
    assert_eq!(got["not_searched"], "quota_spent");

    h.spend(0, None);
    h.pace(start + 2 * HOUR + 60).await;
    assert_eq!(h.trackers[0].searches(), 1, "searched at the reset");
}

/// One Tracker spent beside one that answers is the usual search: Nothing found, the spent
/// one not searched.
#[tokio::test]
async fn one_spent_tracker_beside_one_that_answers_is_the_usual_search() {
    let (h, want) = Harness::new().await;
    h.spend(0, Some(now() + HOUR));
    let jobs = h.engine.search(want.id.clone()).await.unwrap();
    h.engine.tick().await.unwrap();

    let (job, steps) = h.job(&h.engine, &jobs[0]).await;
    assert_eq!(job.state, JobState::Failed, "{steps:#?}");
    let got = h.got(&want).await;
    assert_eq!(got["last_attempt"]["outcome"], "nothing_found_yet");
    assert_eq!(got["missed"][0]["unsearched"], json!(["tracker-0"]));
    assert_eq!(got["not_searched"], Value::Null);
}

/// A Feed refused for its spent quota waits: no error, not failing. A Feed that is down beside it failed. Read after the reset, it waits
/// no more.
#[tokio::test]
async fn a_feed_with_its_quota_spent_waits_and_one_that_is_down_failed() {
    let feeds = [FakeFeed::new(true), FakeFeed::new(true)];
    let rig = Rig::with(World::new(), json!({}), |plugins| {
        plugins.indexers = common::indexers(vec![
            ("down", feeds[0].clone()),
            ("spent", feeds[1].clone()),
        ]);
    });
    let engine = &rig.engine;
    let start = now();
    let resets_at = start + 4 * HOUR;
    *feeds[0].quota_spent_until.lock().unwrap() = Some(resets_at + HOUR);
    *feeds[1].quota_spent_until.lock().unwrap() = Some(resets_at);

    let polls = engine.follow(start).await;
    assert_eq!((polls.read, polls.failed, polls.waiting), (0, 0, 2));
    assert_eq!(polls.quota_resets_at, Some(resets_at), "the first reset");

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
