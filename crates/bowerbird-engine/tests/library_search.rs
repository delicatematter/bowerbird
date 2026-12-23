//! Every search's answer is kept with its Title: under 12 hours old it may be acted on, older
//! it only estimates, its links gone. The search of the Library a tuning save offers runs on
//! those answers, starts no Job, and Apply downloads what it found with no second search. The
//! paused tokio clock is the Tasks'; the store's is the real one.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::collections::BTreeSet;
use std::ops::Deref;
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::TitleId;
use bowerbird_core::{ErrorKind, PartState, Registry, Release};
use common::{GB, Rig, World, levels, now, release_from};
use serde_json::{Value, json};

const HOUR: i64 = 3600;
const QUALITY: &str = r#"{"resolution":"1080p","source":"web_dl"}"#;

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
        let trackers: Vec<_> = (0..trackers).map(|_| FakeFeed::new(false)).collect();
        let named: Vec<String> = (0..trackers.len())
            .map(|n| format!("tracker-{n}"))
            .collect();
        let rig = Rig::with(
            World::new(),
            json!({ "hd": levels(&["2160p", "1080p"]) }),
            |plugins| {
                plugins.indexers = common::indexers(
                    (named.iter().map(String::as_str))
                        .zip(trackers.iter().map(|tracker| tracker.clone() as _))
                        .collect(),
                );
            },
        );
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

    /// A film with a 1080p file of 8 GB.
    async fn held(&self, name: &str) -> TitleId {
        let film = self.matched_film(name, 2021, "hd", PartState::Available, None);
        let (want, part_id) = film.await;
        let path = format!("{name} (2021)/{name}.mkv");
        (self.store)
            .call(move |c| {
                common::hold(c, &part_id, "films", &path, 8 * GB, QUALITY)?;
                Ok(())
            })
            .await
            .unwrap();
        want.title.id
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        common::call(&self.registry, name, input).await
    }

    /// What a save of `profile.hd` offers.
    async fn offer(&self, title_ids: &[&TitleId]) {
        let title_ids = title_ids.iter().map(|id| (*id).clone()).collect();
        let changed = BTreeSet::from(["profile.hd".to_owned()]);
        self.engine
            .offer_library_search(changed, title_ids)
            .await
            .unwrap();
    }

    async fn act(&self, action: &str) -> Value {
        self.call("library_search", json!({"action": action})).await["started"].clone()
    }

    async fn search(&self) -> Value {
        self.call("library_search_get", json!({"rows": true})).await
    }

    /// Makes every kept answer `seconds` older.
    async fn age(&self, seconds: i64) {
        (self.store)
            .call(move |c| {
                c.execute(
                    "UPDATE last_search_result SET searched_at = searched_at - ?1",
                    [seconds],
                )?;
                Ok(())
            })
            .await
            .unwrap();
    }

    fn asks(&self) -> Vec<usize> {
        self.trackers
            .iter()
            .map(|tracker| tracker.searches())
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
}

fn better(tracker: &str) -> Release {
    release_from(tracker, "Dune.2021.2160p.WEB-DL.H.265-FLUX")
}

/// A search is offered. Cancel drops the searches not made and offers it again; a second start
/// is refused while one runs. The run lists what betters the held file and starts no Job;
/// Apply downloads that Release with no second search, and starts nothing for the film nothing
/// was found for.
#[tokio::test(start_paused = true)]
async fn apply_downloads_what_was_found_and_searches_nothing_again() {
    let h = Harness::new(1);
    let (dune, arrival) = (h.held("Dune").await, h.held("Arrival").await);
    h.trackers[0].find(vec![better("tracker-0")]);
    h.offer(&[&dune, &arrival]).await;
    assert_eq!(h.search().await["state"], "offered");

    assert_eq!(h.act("start").await, 2);
    let start = json!({"action": "start"});
    let again = common::try_call(&h.registry, "library_search", start).await;
    assert_eq!(again.unwrap_err().kind, ErrorKind::Conflict, "a second");
    assert!(h.engine.library_search_lets_tune().await.is_err(), "runs");
    h.act("cancel").await;
    h.work(60).await;
    assert_eq!(h.search().await["state"], "offered", "canceled");
    assert_eq!(h.asks(), [0], "canceled");
    assert!(h.engine.library_search_lets_tune().await.is_ok());

    assert_eq!(h.act("start").await, 2, "started again");
    h.work(120).await;
    let search = h.search().await;
    assert_eq!(search["state"], "searched", "{search:#}");
    let titles = (&search["titles"], &search["searched"]);
    assert_eq!(titles, (&json!(2), &json!(2)), "searched");
    assert_eq!(search["replacements"], 1, "{search:#}");
    let found = &search["found"][0];
    assert_eq!(found["title"], "Dune (2021)", "searched");
    assert_eq!(found["reason"], "level_up", "searched");
    assert_eq!(found["held"]["bytes"], 8 * GB, "searched");
    let name = "Dune.2021.2160p.WEB-DL.H.265-FLUX";
    assert_eq!(found["release"]["name"], name, "searched");
    assert_eq!((h.jobs_made().await, h.asks()), (0, vec![2]), "searched");

    assert_eq!(h.act("apply").await, 1);
    h.work(60).await;
    assert_eq!((h.jobs_made().await, h.asks()), (1, vec![2]), "applied");
    assert_eq!(h.taken(), [name], "applied");
    assert_eq!(h.search().await["state"], "none", "applied");

    h.offer(&[&arrival]).await;
    h.act("dismiss").await;
    assert_eq!(h.search().await["state"], "none", "dismissed");
}

/// A Locked film that is missing is found and Apply downloads it. A Locked one with its file is
/// searched for nothing.
#[tokio::test(start_paused = true)]
async fn a_locked_title_is_searched_only_for_what_is_missing() {
    let h = Harness::new(1);
    let (dune, _) = h
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    let (dune, arrival) = (dune.title.id, h.held("Arrival").await);
    for title_id in [&dune, &arrival] {
        h.call("title_set", json!({"title_id": title_id, "locked": true}))
            .await;
    }
    h.trackers[0].find(vec![better("tracker-0")]);
    h.offer(&[&dune, &arrival]).await;
    h.act("start").await;
    h.work(120).await;
    let search = h.search().await;
    let found = (&search["added"], &search["replacements"]);
    assert_eq!(found, (&json!(1), &json!(0)), "{search:#}");
    assert_eq!(h.asks(), [1], "Arrival is not asked for");
    assert_eq!(h.act("apply").await, 1);
    h.work(60).await;
    assert_eq!(h.taken(), ["Dune.2021.2160p.WEB-DL.H.265-FLUX"]);
}

/// A Title answered under 12 hours ago is not asked again, over a second run and a restart;
/// past 12 hours it is. Found, then left over 12 hours: Apply starts nothing and asks no one.
#[tokio::test(start_paused = true)]
async fn an_answer_under_12_hours_old_spares_the_search() {
    let mut h = Harness::new(1);
    let dune = h.held("Dune").await;
    h.trackers[0].find(vec![better("tracker-0")]);
    for (age, asks) in [(0, 1), (11 * HOUR, 1), (2 * HOUR, 2)] {
        h.age(age).await;
        h.restart().await;
        h.offer(&[&dune]).await;
        h.act("start").await;
        h.work(60).await;
        let search = h.search().await;
        let read = (&search["replacements"], h.asks());
        assert_eq!(read, (&json!(1), vec![asks]), "{age}s more: {search:#}");
        if asks == 1 {
            h.act("cancel").await;
        }
    }

    h.age(12 * HOUR).await;
    assert_eq!(h.act("apply").await, 0, "found over 12 hours ago");
    h.work(60).await;
    let made = (h.jobs_made().await, h.asks());
    assert_eq!(made, (0, vec![2]), "found over 12 hours ago");
}

/// Any search is kept, a Want's here, and past 12 hours its links are gone while its Releases
/// still rank. What was found on them is then not applied.
#[tokio::test(start_paused = true)]
async fn an_old_answer_keeps_its_releases_and_no_link() {
    const LINKED: &str = "SELECT count(links) FROM last_search_result";
    let h = Harness::new(1);
    let (want, _) = h
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    let dune = want.title.id.clone();
    // One no Profile takes, so the film stays missing.
    h.trackers[0].find(vec![release_from(
        "tracker-0",
        "Dune.2021.720p.WEB-DL.H.264-FLUX",
    )]);
    h.engine.search(want.id.clone()).await.unwrap();
    h.work(30).await;
    assert_eq!((h.count(LINKED).await, h.asks()), (1, vec![1]));
    let body =
        "SELECT count(*) FROM last_search_result WHERE body LIKE '%magnet:%' OR body LIKE '%http%'";
    assert_eq!(h.count(body).await, 0, "the links are apart");

    h.age(12 * HOUR).await;
    h.work(30).await;
    assert_eq!(h.count(LINKED).await, 0);
    let ranked = h.call("release_rank", json!({"title_id": dune})).await;
    assert_eq!(
        ranked["releases"][0]["name"],
        "Dune.2021.720p.WEB-DL.H.264-FLUX"
    );
}

/// A Tracker out of its quota: its Titles wait, those the other answered in full are done, and
/// Apply takes them, dropping the waiting ones.
#[tokio::test(start_paused = true)]
async fn apply_during_a_quota_wait_takes_what_was_found() {
    let h = Harness::new(1);
    let (dune, arrival) = (h.held("Dune").await, h.held("Arrival").await);
    h.trackers[0].find(vec![better("tracker-0")]);
    h.offer(&[&dune]).await;
    h.act("start").await;
    h.work(60).await;
    h.act("cancel").await;
    let until = now() + 2 * HOUR;
    *h.trackers[0].quota_spent_until.lock().unwrap() = Some(until);
    h.offer(&[&arrival]).await;
    assert_eq!(h.act("start").await, 2);
    h.work(60).await;
    let search = h.search().await;
    assert_eq!(
        (
            &search["state"],
            &search["searched"],
            &search["replacements"]
        ),
        (&json!("searching"), &json!(1), &json!(1)),
        "{search:#}"
    );
    assert_eq!(search["waits"]["why"], "quota_spent", "{search:#}");
    assert_eq!(search["waits_for"], json!(["tracker-0"]), "{search:#}");

    assert_eq!(h.act("apply").await, 1);
    h.work(60).await;
    assert_eq!((h.jobs_made().await, h.asks()), (1, vec![1]));
    let queued = "SELECT count(*) FROM task WHERE json_extract(body, '$.state') = 'queued'";
    assert_eq!(h.count(queued).await, 0);
}

/// Of two Trackers one is held: only that one is asked later, and the Title waits for it.
#[tokio::test(start_paused = true)]
async fn a_held_tracker_alone_is_asked_later() {
    let h = Harness::new(2);
    let dune = h.held("Dune").await;
    h.trackers[1].find(vec![better("tracker-1")]);
    *h.trackers[1].paused_until.lock().unwrap() = Some(now() + HOUR);
    h.offer(&[&dune]).await;
    h.act("start").await;
    h.work(60).await;
    assert_eq!(
        (h.search().await["searched"].clone(), h.asks()),
        (json!(0), vec![1, 0])
    );
    *h.trackers[1].paused_until.lock().unwrap() = None;
    h.work(120).await;
    let search = h.search().await;
    assert_eq!(
        (&search["state"], &search["replacements"]),
        (&json!("searched"), &json!(1))
    );
    assert_eq!(h.asks(), [1, 1]);
}

/// A Tracker that fails is no answer: its Title is listed not searched, with its name.
#[tokio::test(start_paused = true)]
async fn a_title_no_tracker_answers_reads_not_searched() {
    let h = Harness::new(1);
    let dune = h.held("Dune").await;
    *h.trackers[0].down.lock().unwrap() = true;
    h.offer(&[&dune]).await;
    h.act("start").await;
    h.work(600).await;
    let search = h.search().await;
    assert_eq!(search["state"], "searched", "{search:#}");
    assert_eq!(
        search["not_searched"][0]["reason"], "tracker-0 did not answer",
        "{search:#}"
    );
    assert_eq!(h.act("apply").await, 0);
}

/// A later Job no Tracker answered leaves the Tuner card what the search before it found.
#[tokio::test(start_paused = true)]
async fn a_job_no_tracker_answered_hides_no_kept_answer() {
    let h = Harness::new(1);
    let dune = h.held("Dune").await;
    h.trackers[0].find(vec![better("tracker-0")]);
    h.offer(&[&dune]).await;
    h.act("start").await;
    h.work(60).await;
    h.age(HOUR).await;
    *h.trackers[0].down.lock().unwrap() = true;
    h.call("want_search", json!({"title_id": dune})).await;
    h.work(60).await;
    assert_eq!(h.jobs_made().await, 1);
    let ranked = h.call("release_rank", json!({"title_id": dune})).await;
    let names: Vec<_> = (ranked["releases"].as_array().unwrap().iter())
        .map(|row| &row["name"])
        .collect();
    assert!(
        names.contains(&&json!("Dune.2021.2160p.WEB-DL.H.265-FLUX")),
        "{ranked:#}"
    );
}
