//! A search its Trackers' limits hold back waits in the queue and is made once they take one
//! again: a pause the site asked for, no free turn soon, or a spent daily quota. It is
//! no failure and raises no Warning, and a restart keeps it. The paused tokio clock is the
//! Tasks'.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::ops::Deref;
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::{PartState, Registry, Release, Want, date};
use bowerbird_engine::{JobState, OWN};
use bowerbird_titles::want;
use common::{Rig, World, levels, now, release_from};
use serde_json::{Value, json};

const HOUR: i64 = 3600;
const RELEASE: &str = "Dune.2021.1080p.WEB-DL.H.264-FLUX";

#[derive(Clone, Copy, Debug)]
enum Limit {
    Pause,
    Quota,
}

impl Limit {
    fn why(self) -> &'static str {
        match self {
            Self::Pause => "rate_limited",
            Self::Quota => "quota_spent",
        }
    }
}

struct Harness {
    rig: Rig,
    trackers: Vec<Arc<FakeFeed>>,
    registry: Registry,
}

impl Deref for Harness {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Harness {
    /// Trackers with no Feed, named `tracker-0` and on.
    fn new(trackers: usize) -> Self {
        Self::of((0..trackers).map(|_| FakeFeed::new(false)).collect())
    }

    fn of(trackers: Vec<Arc<FakeFeed>>) -> Self {
        let named: Vec<String> = (0..trackers.len())
            .map(|n| format!("tracker-{n}"))
            .collect();
        let rig = Rig::with(World::new(), json!({ "hd": levels(&["any"]) }), |plugins| {
            plugins.trackers = common::trackers(
                (named.iter().map(String::as_str))
                    .zip(trackers.iter().map(|tracker| tracker.clone() as _))
                    .collect(),
            );
        });
        let registry = rig.registry();
        Self {
            rig,
            trackers,
            registry,
        }
    }

    /// Another Engine over the same store.
    async fn restart(&mut self) {
        self.rig.restart();
        self.registry = self.rig.registry();
        self.engine.requeue_cut_short_tasks().await;
    }

    fn hold(&self, limit: Limit, tracker: usize, until: Option<i64>) {
        let tracker = &self.trackers[tracker];
        let held = match limit {
            Limit::Pause => &tracker.paused_until,
            Limit::Quota => &tracker.quota_spent_until,
        };
        *held.lock().unwrap() = until;
    }

    async fn film(&self, name: &str) -> Want {
        let missing = PartState::Missing;
        self.matched_film(name, 2021, "hd", missing, None).await.0
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        common::call(&self.registry, name, input).await
    }

    async fn want(&self, want: &Want) -> Value {
        self.call("title_read", json!({"want_id": want.id})).await["want"].clone()
    }

    async fn tasks(&self) -> Vec<Value> {
        common::queue_order(&self.call("task_list", json!({})).await)
    }

    async fn states(&self) -> Vec<String> {
        (self.tasks().await.iter())
            .map(|task| task["state"].as_str().unwrap().to_owned())
            .collect()
    }

    /// The Job and Task workers' rounds, once a second, for `seconds`.
    async fn work(&self, seconds: u64) {
        let engine = &self.engine;
        let working = async {
            let mut every = tokio::time::interval(Duration::from_secs(1));
            loop {
                tokio::join!(
                    async {
                        while tokio::time::timeout(Duration::from_secs(5), engine.run_tasks())
                            .await
                            .is_err()
                        {}
                    },
                    async {
                        for _ in 0..5 {
                            engine.tick().await.unwrap();
                            every.tick().await;
                        }
                    }
                );
            }
        };
        let _: Result<(), _> = tokio::time::timeout(Duration::from_secs(seconds), working).await;
    }

    /// The newest Job sent its Release to the download client.
    async fn downloads(&self) -> bool {
        let listed = self.call("job_list", json!({"limit": 1})).await;
        listed["items"][0]["last_step"]["step"] == "download client"
    }

    async fn no_failure(&self) {
        let warnings = self.call("warning_list", json!({})).await;
        assert_eq!(warnings["items"], json!([]), "{warnings:#}");
        let states = self.states().await;
        assert!(!states.contains(&"failed".to_owned()), "{states:?}");
    }
}

fn dune(tracker: &str) -> Release {
    release_from(tracker, RELEASE)
}

/// Five queued searches, their one Tracker paused or out of its quota: every Task stays
/// queued with why and until when, no Job starts, and a restart keeps them. Once the Tracker
/// takes a search again, each Title is searched once.
#[tokio::test(start_paused = true)]
async fn the_queue_waits_for_a_held_tracker_and_goes_on() {
    for limit in [Limit::Pause, Limit::Quota] {
        let mut h = Harness::new(1);
        let mut films = Vec::new();
        for n in 0..5 {
            films.push(h.film(&format!("Film {n}")).await);
        }
        // The worker's look at start finds nothing held: the Tasks meet it as they run.
        h.work(10).await;
        let until = now() + 2 * HOUR;
        h.hold(limit, 0, Some(until));
        let titles: Vec<_> = films.iter().map(|want| want.title.id.clone()).collect();
        assert_eq!(h.engine.queue_searches(titles, OWN).await.unwrap(), 5);
        h.work(60).await;
        h.restart().await;
        h.work(60).await;

        let waits = json!({"why": limit.why(), "until": date::timestamp(until)});
        for task in h.tasks().await {
            assert_eq!((&task["state"], &task["waits"]), (&json!("queued"), &waits));
        }
        assert_eq!(h.jobs_made().await, 0, "{limit:?}: no job");
        let want = h.want(&films[0]).await;
        assert_eq!(want["not_searched"], limit.why());
        assert_eq!(want["search_at"], date::timestamp(until));
        h.no_failure().await;

        h.hold(limit, 0, None);
        h.work(60).await;
        assert_eq!(h.states().await, vec!["done"; 5], "{limit:?}");
        assert_eq!(h.trackers[0].searches(), 5, "{limit:?}: each once");
        h.no_failure().await;
    }
}

/// A Job already started when the Tracker asked for a pause: it ends canceled, no search and
/// no attempt, and its Parts are searched after the pause, over a restart.
#[tokio::test(start_paused = true)]
async fn a_job_that_meets_a_pause_is_searched_again_after_it() {
    let mut h = Harness::new(1);
    let want = h.film("Dune").await;
    let jobs = h.engine.search(want.id.clone()).await.unwrap();
    let until = now() + HOUR;
    h.hold(Limit::Pause, 0, Some(until));
    h.engine.tick().await.unwrap();

    let (job, steps) = h.job(&h.engine, &jobs[0]).await;
    assert_eq!(job.state, JobState::Canceled, "{steps:#?}");
    let last = steps.last().unwrap();
    assert_eq!(
        (last.step.as_str(), last.reason.as_str()),
        ("rate limit", "rate limited")
    );
    let got = h.want(&want).await;
    assert_eq!(got["last_attempt"], Value::Null);
    assert_eq!(got["searched_at"], Value::Null);
    assert_eq!(h.states().await, ["queued"]);

    h.restart().await;
    h.work(120).await;
    assert_eq!(
        (h.states().await, h.jobs_made().await),
        (vec!["queued".into()], 1)
    );
    h.no_failure().await;

    h.hold(Limit::Pause, 0, None);
    h.work(120).await;
    assert_eq!(h.states().await, ["done"]);
    assert_eq!(h.trackers[0].searches(), 1);
}

/// A staggered search held back waits as any other, for the Tracker it was queued for alone:
/// one with its Feed off, free all along, is not asked.
#[tokio::test(start_paused = true)]
async fn a_staggered_search_held_back_waits_and_asks_only_its_tracker() {
    let mut h = Harness::of(vec![FakeFeed::new(true), FakeFeed::new(false)]);
    let want = h.film("Dune").await;
    let id = want.title.id.clone();
    let parts = h.store.call(move |c| {
        let part = want::film_part(c, &id)?;
        want::found_missing(c, [&part])
    });
    parts.await.unwrap();
    h.engine.follow(now()).await;
    h.hold(Limit::Pause, 0, Some(now() + HOUR));
    h.work(60).await;
    h.restart().await;
    h.work(60).await;
    assert_eq!(h.states().await, ["queued"]);

    h.hold(Limit::Pause, 0, None);
    h.work(120).await;
    assert_eq!(h.states().await, ["done"]);
    let asked: Vec<usize> = h.trackers.iter().map(|t| t.searches()).collect();
    assert_eq!(asked, [1, 0]);
}

/// One Tracker answers, one is held: the answers are judged now, and only the held one is
/// asked later. Nothing there: its name leaves the Want's miss. A Release there: it is
/// downloaded.
#[tokio::test(start_paused = true)]
async fn a_search_with_one_tracker_held_asks_only_that_one_later() {
    for finds in [false, true] {
        let mut h = Harness::new(2);
        let want = h.film("Dune").await;
        h.hold(Limit::Pause, 1, Some(now() + HOUR));
        let jobs = h.engine.search(want.id.clone()).await.unwrap();
        h.engine.tick().await.unwrap();
        let (job, steps) = h.job(&h.engine, &jobs[0]).await;
        assert_eq!(job.state, JobState::Failed, "{steps:#?}");
        let got = h.want(&want).await;
        assert_eq!(got["missed"][0]["unsearched"], json!(["tracker-1"]));
        let held = json!({"tracker_id": "tracker-1", "terms": null, "releases": 0, "failed": "rate_limited"});
        assert_eq!(got["missed"][0]["terms"][1], held);
        h.restart().await;
        h.work(120).await;
        assert_eq!(h.states().await, ["queued"]);
        h.no_failure().await;

        if finds {
            *h.trackers[1].found.lock().unwrap() = vec![dune("tracker-1")];
        }
        h.hold(Limit::Pause, 1, None);
        h.work(120).await;
        assert_eq!(h.states().await, ["done"]);
        let asked: Vec<usize> = h.trackers.iter().map(|t| t.searches()).collect();
        assert_eq!(asked, [1, 1], "each asked once");
        let got = h.want(&want).await;
        if finds {
            assert_eq!(h.jobs_made().await, 2);
            assert!(h.downloads().await);
        } else {
            assert_eq!(h.jobs_made().await, 1, "nothing to judge");
            assert_eq!(got["missed"][0]["unsearched"], json!([]));
            assert_eq!(got["missed"][0]["terms"].as_array().unwrap().len(), 1);
        }
    }
}

/// The Tracker that answered brought a Release that downloads; the held one's better one,
/// found later, joins it as an alternative and starts no second Job.
#[tokio::test(start_paused = true)]
async fn a_late_answer_joins_the_job_that_downloads() {
    let h = Harness::new(2);
    let want = h.film("Dune").await;
    *h.trackers[0].found.lock().unwrap() = vec![dune("tracker-0")];
    let late = release_from("tracker-1", "Dune.2021.2160p.WEB-DL.H.265-NTb");
    *h.trackers[1].found.lock().unwrap() = vec![late.clone()];
    h.hold(Limit::Quota, 1, Some(now() + HOUR));
    h.engine.search(want.id.clone()).await.unwrap();
    h.work(60).await;
    assert!(h.downloads().await);
    assert_eq!(h.states().await, ["queued"]);

    h.hold(Limit::Quota, 1, None);
    h.work(120).await;
    assert_eq!(
        (h.states().await, h.jobs_made().await),
        (vec!["done".into()], 1)
    );
    let kept: String = (h.store)
        .call(|c| {
            Ok(c.query_row(
                "SELECT json_extract(body, '$.alternatives') FROM job",
                [],
                |row| row.get(0),
            )?)
        })
        .await
        .unwrap();
    assert!(kept.contains(&late.name), "{kept}");
}

/// A person's search while the Tracker is held starts no Job and is made once it takes one;
/// asked twice, it is searched once.
#[tokio::test(start_paused = true)]
async fn a_persons_search_waits_for_a_held_tracker() {
    let h = Harness::new(1);
    let want = h.film("Dune").await;
    h.hold(Limit::Pause, 0, Some(now() + HOUR));
    for _ in 0..2 {
        let asked = h
            .call("title_search", json!({"title_id": want.title.id}))
            .await;
        assert_eq!(asked["not_searched"], "rate_limited");
        assert_eq!(asked["jobs"], json!([]));
    }
    h.work(60).await;
    assert_eq!(
        (h.states().await, h.jobs_made().await),
        (vec!["queued".into()], 0)
    );
    h.hold(Limit::Pause, 0, None);
    h.work(120).await;
    assert_eq!(
        (h.states().await, h.jobs_made().await),
        (vec!["done".into()], 1)
    );
    assert_eq!(h.trackers[0].searches(), 1);
}

/// A Schedule searched the Title at the same reset: the waiting Task searches it no second
/// time.
#[tokio::test(start_paused = true)]
async fn a_search_made_meanwhile_answers_for_the_waiting_one() {
    let h = Harness::new(1);
    let want = h.film("Dune").await;
    h.hold(Limit::Quota, 0, Some(now() + HOUR));
    h.call("title_search", json!({"title_id": want.title.id}))
        .await;
    // The store's clock is the real one, which does not move here.
    (h.store)
        .call(|c| {
            c.execute(
                "UPDATE task SET body = json_set(body, '$.owed[0].since', ?1)",
                [now() - 60],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    h.hold(Limit::Quota, 0, None);
    h.engine.pace_at(now()).await;
    h.engine.tick().await.unwrap();
    assert_eq!(h.trackers[0].searches(), 1, "the schedule's");
    h.work(120).await;
    assert_eq!(h.states().await, ["done"]);
    assert_eq!(h.trackers[0].searches(), 1);
}

/// No Tracker answers a search: its Job fails, and the Title is searched again by itself, over
/// a restart. A Tracker that stays silent is asked every ten minutes by the searches that run at
/// once, three, and not by every Title that waits for it. Once it answers, each Title is searched
/// once, and what it has is downloaded.
#[tokio::test(start_paused = true)]
async fn a_search_no_tracker_answers_is_made_once_one_does() {
    let mut h = Harness::new(1);
    *h.trackers[0].down.lock().unwrap() = true;
    *h.trackers[0].found.lock().unwrap() = vec![dune("tracker-0")];
    let want = h.film("Dune").await;
    for n in 1..5 {
        let other = h.film(&format!("Film {n}")).await;
        h.engine.search(other.id).await.unwrap();
    }
    let jobs = h.engine.search(want.id.clone()).await.unwrap();
    h.engine.tick().await.unwrap();
    let (job, steps) = h.job(&h.engine, &jobs[0]).await;
    assert_eq!(job.state, JobState::Failed, "{steps:#?}");
    let got = h.want(&want).await;
    assert_eq!(got["missed"][0]["unsearched"], json!(["tracker-0"]));
    assert_eq!(got["missed"][0]["terms"][0]["failed"], "unanswered");

    h.restart().await;
    h.work(300).await;
    let waiting = h.tasks().await;
    assert_eq!(waiting.len(), 5);
    for task in &waiting {
        assert_eq!(
            (&task["state"], &task["waits"]["why"]),
            (&json!("queued"), &json!("unanswered"))
        );
    }
    let next = h.want(&want).await["search_at"].clone();
    assert!(
        (waiting.iter()).any(|task| task["waits"]["until"] == next),
        "{next}: {waiting:#?}"
    );
    let asked = h.trackers[0].searches();
    h.work(3600).await;
    let more = h.trackers[0].searches() - asked;
    assert!((6..=18).contains(&more), "{more} calls in an hour");

    *h.trackers[0].down.lock().unwrap() = false;
    let asked = h.trackers[0].searches();
    h.work(720).await;
    assert!(h.states().await.iter().all(|state| state == "done"));
    assert_eq!(h.trackers[0].searches() - asked, 5, "each title once");
    let of_want = json!({"title_id": want.title.id});
    let found = h.call("job_list", of_want).await["items"][0].clone();
    assert_eq!(found["last_step"]["step"], "download client", "{found:#}");
    h.no_failure().await;
}

/// One Tracker answers, one gives no answer: what the first has is judged now, and the silent
/// one alone is asked later, as soon as another call to it is answered.
#[tokio::test(start_paused = true)]
async fn a_search_with_one_tracker_silent_asks_only_that_one_later() {
    let h = Harness::of(vec![FakeFeed::new(false), FakeFeed::new(true)]);
    let want = h.film("Dune").await;
    h.engine.follow(now()).await;
    let fed = h.trackers[1].searches();
    *h.trackers[1].down.lock().unwrap() = true;
    h.engine.search(want.id.clone()).await.unwrap();
    h.work(60).await;
    assert_eq!(h.trackers[0].searches(), 1);
    let waiting = h.tasks().await;
    assert!(
        (waiting.iter()).any(|task| task["waits"]["why"] == "unanswered"),
        "{waiting:#?}"
    );

    *h.trackers[1].down.lock().unwrap() = false;
    *h.trackers[1].found.lock().unwrap() = vec![dune("tracker-1")];
    h.engine.follow(now() + HOUR).await;
    h.work(120).await;
    assert_eq!(h.trackers[0].searches(), 1, "answered already");
    assert_eq!(h.trackers[1].searches() - fed, 2, "silent, then answered");
    assert!(h.downloads().await);
}
