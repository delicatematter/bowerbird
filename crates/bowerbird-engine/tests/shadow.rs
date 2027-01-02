//! Shadow's one stop point (invariant 7): a Shadow choice is recorded, nothing is added, at
//! most a torrent's file list is read, and a restart in Active decides afresh. A waiting Shadow
//! choice takes a better Release, and ends when a file appears on disk.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out the files Sonarr or Radarr would place"
)]

use crate::common;

use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{TitleId, WantId};
use bowerbird_core::{Mode, PartState, Span};
use bowerbird_titles::warning;
use common::{GB, Rig, levels, now, release_from};
use serde_json::{Value, json};

const MINUTE: i64 = 60;
const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;
const NOTHING: [String; 0] = [];

struct Harness {
    rig: Rig,
    tracker: Arc<FakeFeed>,
    wait_for_better: Span,
}

impl std::ops::Deref for Harness {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

/// `hd` takes any resolution; `uhd` wants 2160p, else 1080p.
fn profiles() -> Value {
    json!({ "hd": levels(&["any"]), "uhd": levels(&["2160p", "1080p"]) })
}

impl Harness {
    /// Shadow, with a download client only when `client`. Chooses at once.
    fn shadow(client: bool) -> Self {
        Self::shadow_after(client, Span::from_seconds(0))
    }

    /// [`Harness::shadow`] with `scoring.wait_for_better` set.
    fn shadow_after(client: bool, wait_for_better: Span) -> Self {
        let tracker = FakeFeed::new(true);
        let mut h = Self {
            rig: Rig::new(profiles(), &tracker),
            tracker,
            wait_for_better,
        };
        h.restart(Mode::Shadow, client);
        h
    }

    /// A fresh Engine over the same store, as after a saved `server.mode`.
    fn restart(&mut self, mode: Mode, client: bool) {
        let mut plugins = self.rig.plugins.clone();
        if !client {
            plugins.download_client = Arc::new(|| None);
        }
        self.rig.engine = self.rig.world.engine_waiting(
            self.wait_for_better,
            mode,
            self.rig.settings.clone(),
            plugins,
            self.rig.world.live_library.clone(),
        );
    }

    fn publish(&self, names: &[&str]) {
        let releases = names.iter().map(|name| release_from("tracker", name));
        let releases: Vec<_> = releases.collect();
        self.tracker.publish(releases.clone());
        self.tracker.find(releases);
    }

    /// The Feed brings `names`; two rounds, so the Job it starts also chooses.
    async fn feed(&self, names: &[&str], at: i64) {
        self.publish(names);
        self.run(at).await;
        self.run(at + MINUTE).await;
    }

    fn fetched(&self) -> Vec<String> {
        self.tracker.fetched.lock().unwrap().clone()
    }

    /// Every `title.shadow_matched` payload, oldest first.
    async fn shadowed(&self) -> Vec<Value> {
        self.store
            .call(|c| {
                let mut statement = c.prepare(
                    "SELECT payload FROM event WHERE name = 'title.shadow_matched' ORDER BY seq",
                )?;
                let rows = statement.query_map([], |r| r.get::<_, String>(0))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap()
            .iter()
            .map(|payload| serde_json::from_str(payload).unwrap())
            .collect()
    }

    /// The newest Job, through `job_get`.
    async fn newest_job(&self) -> Value {
        let job_id: String = self
            .store
            .call(|c| Ok(c.query_row("SELECT id FROM job ORDER BY id DESC", [], |r| r.get(0))?))
            .await
            .unwrap();
        self.call("job_get", json!({ "job_id": job_id })).await
    }

    /// Files as Sonarr or Radarr places them under `films`, `gb` each, then a Library scan.
    async fn placed_by_arr(&self, paths: &[String], gb: u64) {
        for path in paths {
            let path = self.path("films").join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let file = std::fs::File::create(&path).unwrap();
            file.set_len(gb * GB).unwrap();
        }
        self.engine.scan_library().await.unwrap().unwrap();
    }
}

/// `job`'s Shadow step has this reason.
fn shadow_step(job: &Value, reason: &str) -> bool {
    let steps = job["steps"].as_array().unwrap();
    (steps.iter()).any(|step| step["step"] == "shadow" && step["reason"] == reason)
}

/// A missing film's Want: searched at once, finding nothing.
async fn wanted(h: &Harness, start: i64) -> (WantId, TitleId) {
    let (want, _) = h
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    h.run(start).await;
    (want.id, want.title.id)
}

const CHOSEN: &str = "Dune.2021.2160p.WEB-DL-GROUP";
const HD: &str = "Dune.2021.1080p.WEB-DL-GROUP";
const FILM_HD: &str = "Dune (2021)/Dune (2021) [WEBDL-1080p].mkv";

/// A choice is recorded once and nothing is fetched, however many rounds pass. No
/// `still_wanted` asks about it. After a restart in Active it goes back to Search, is decided
/// afresh, and a download is added.
#[tokio::test(start_paused = true)]
async fn a_feed_choice_is_recorded_once_and_added_only_after_a_restart_in_active() {
    for client in [false, true] {
        let mut h = Harness::shadow_after(client, Span::hours(1));
        let start = now();
        let (want_id, _) = wanted(&h, start).await;
        h.publish(&[CHOSEN, "Dune.2021.1080p.WEB-DL-OTHER"]);
        h.run(start + 15 * MINUTE).await;
        assert!(h.shadowed().await.is_empty(), "still choosing");

        h.run(start + 15 * MINUTE + HOUR + MINUTE).await;
        let shadowed = h.shadowed().await;
        let [choice] = shadowed.as_slice() else {
            panic!("client {client}: chosen: {shadowed:?}");
        };
        assert_eq!(choice["release_name"], CHOSEN, "chosen");
        assert_eq!(choice["indexer_id"], "tracker", "chosen");
        assert_eq!(choice["level_name"], "Level 1, any", "chosen");
        assert_eq!(choice["quality"]["resolution"], "2160p", "chosen");
        assert_eq!(choice["replaces"], Value::Null, "chosen");
        assert_eq!(h.fetched(), NOTHING, "client {client}: chosen");
        assert_eq!(h.taken(), NOTHING, "client {client}: chosen");
        let got = h.call("title_read", json!({ "want_id": want_id })).await;
        // A Shadow choice reads as its Part would without it.
        assert_eq!(got["want"]["state"], "missing", "client {client}: {got}");
        assert_eq!(got["want"]["progress"]["missing"], 1);
        assert_eq!(got["want"]["progress"]["queued"], 0);
        assert_eq!(got["seasons"][0]["parts"][0]["state"], "missing");
        assert_eq!(got["seasons"][0]["parts"][0]["queued"], false);

        let job = h.newest_job().await;
        assert_eq!(job["job"]["stage"], "fetch");
        assert!(job["job"]["shadowed_at"].is_string(), "{job}");
        let steps = job["steps"].as_array().unwrap();
        let judged = (steps.iter()).filter(|step| step["step"] == "rule chain");
        assert_eq!(judged.count(), 2, "one per judged release: {steps:?}");
        assert!(steps.iter().any(|step| step["step"] == "choose"));

        // Ten more rounds, then another a day on.
        let jobs = h.jobs_made().await;
        for round in 0..10 {
            h.run(start + 2 * HOUR + round * MINUTE).await;
        }
        for offset in (0..HOUR).step_by(60) {
            h.run(start + DAY + HOUR + offset).await;
        }
        assert_eq!(h.shadowed().await.len(), 1, "client {client}: a day on");
        assert_eq!(h.jobs_made().await, jobs, "client {client}: a day on");
        assert_eq!(h.fetched(), NOTHING, "client {client}: a day on");
        assert_eq!(h.taken(), NOTHING, "client {client}: a day on");

        let bus = h.bus.clone();
        let asked = h.store.call(move |c| {
            c.execute(
                "UPDATE part SET body = json_set(body, '$.release_dates.digital', '2026-01-01')",
                [],
            )?;
            warning::ask_still_wanted(c, &bus, "2027-06-01", 30)
        });
        assert_eq!(asked.await.unwrap(), 0, "client {client}: still_wanted");

        h.restart(Mode::Active, true);
        let after = start + DAY + 3 * HOUR;
        h.run(after).await;
        h.engine.run_tasks().await;
        h.run(after + MINUTE).await;
        let job = h.newest_job().await;
        assert!(
            shadow_step(&job, "Shadow pick dropped"),
            "client {client}: restarted in active: {job}"
        );
        for round in 1..=4 {
            h.run(after + round * HOUR).await;
        }
        let job = h.newest_job().await;
        assert_eq!(h.taken(), [CHOSEN], "client {client}: in active: {job}");
        assert_eq!(job["job"]["shadowed_at"], Value::Null, "in active: {job}");
    }
}

/// A held 1080p film whose Profile wants 2160p: the 2160p Release is the Shadow choice. It waits
/// beside the file, there at the choice, until one appears: at another path once Radarr deleted
/// the old one (a video beside a held one is not the film's), or at the same path.
#[tokio::test(start_paused = true)]
async fn an_upgrade_choice_waits_beside_the_held_file_until_a_new_one_appears() {
    for same_path in [false, true] {
        let h = Harness::shadow(false);
        let (want, _) = h
            .matched_film("Dune", 2021, "uhd", PartState::Missing, None)
            .await;
        h.placed_by_arr(&[FILM_HD.into()], 2).await;
        let start = now();
        h.run(start).await;
        let held = h.live().await;
        assert_eq!(held, [format!("films:{FILM_HD}")]);

        h.feed(&[CHOSEN], start + 15 * MINUTE).await;
        let shadowed = h.shadowed().await;
        let [choice] = shadowed.as_slice() else {
            panic!("chosen: {shadowed:?}");
        };
        assert_eq!(choice["release_name"], CHOSEN);
        assert_eq!(choice["level_name"], "Level 1, 2160p");
        for round in 0..5 {
            h.run(start + HOUR + round * MINUTE).await;
        }
        let job = h.newest_job().await;
        assert_eq!(job["job"]["state"], "running", "waiting: {job}");
        assert_eq!(h.live().await, held, "waiting: the file stays");
        let got = h.call("title_read", json!({ "want_id": want.id })).await;
        assert_eq!(got["want"]["progress"]["available"], 1, "waiting: {got}");

        let new = if same_path {
            FILM_HD
        } else {
            std::fs::remove_file(h.path("films").join(FILM_HD)).unwrap();
            "Dune (2021)/Dune (2021) [WEBDL-2160p].mkv"
        };
        h.placed_by_arr(&[new.into()], 3).await;
        h.run(start + 2 * HOUR).await;
        let job = h.newest_job().await;
        assert_eq!(
            job["job"]["state"], "canceled",
            "replaced, same path {same_path}: {job}"
        );
        let read = h.fetched();
        assert_eq!(
            read,
            ["Dune.2021.2160p.WEB-DL-GROUP"],
            "replaced: its file list, read once"
        );
        assert_eq!(h.taken(), NOTHING, "replaced");
    }
}

/// A missing film's choice gives way to a better Release and to no worse one. A file on disk
/// then ends the wait, and a later upgrade is a choice of its own.
#[tokio::test(start_paused = true)]
async fn a_better_release_is_a_new_choice_and_a_file_on_disk_ends_the_wait() {
    let h = Harness::shadow(false);
    let start = now();
    let (want, _) = h
        .matched_film("Dune", 2021, "uhd", PartState::Missing, None)
        .await;
    h.run(start).await;
    h.feed(&[HD], start + 15 * MINUTE).await;
    let shadowed = h.shadowed().await;
    assert_eq!(shadowed.len(), 1, "the first choice: {shadowed:?}");
    assert_eq!(shadowed[0]["release_name"], HD, "the first choice");
    let first = &shadowed[0]["job_id"];

    h.feed(&[CHOSEN], start + 30 * MINUTE).await;
    let shadowed = h.shadowed().await;
    let [_, better] = shadowed.as_slice() else {
        panic!("a better one: {shadowed:?}");
    };
    assert_eq!(better["release_name"], CHOSEN);
    assert_eq!(better["replaces"], HD);
    assert_eq!(&better["job_id"], first, "a better one: the same job");
    assert_eq!(better["level_name"], "Level 1, 2160p");
    assert_eq!(better["quality"]["resolution"], "2160p");
    let job = h.newest_job().await;
    assert_eq!(job["job"]["release_name"], CHOSEN, "a better one: {job}");
    assert_eq!(job["job"]["stage"], "fetch");

    h.feed(&["Dune.2021.1080p.WEB-DL-OTHER"], start + 45 * MINUTE)
        .await;
    for round in 0..5 {
        h.run(start + HOUR + round * MINUTE).await;
    }
    assert_eq!(h.shadowed().await.len(), 2, "a worse one is not recorded");
    let job = h.newest_job().await;
    assert_eq!(job["job"]["release_name"], CHOSEN, "a worse one: {job}");

    h.placed_by_arr(&[FILM_HD.into()], 2).await;
    h.run(start + 2 * HOUR).await;
    let job = h.newest_job().await;
    assert_eq!(job["job"]["state"], "canceled", "on disk: {job}");
    assert!(shadow_step(&job, "on disk"), "on disk: {job}");
    let got = h.call("title_read", json!({ "want_id": want.id })).await;
    assert_eq!(got["want"]["progress"]["missing"], 0, "on disk: {got}");
    assert_eq!(got["want"]["progress"]["available"], 1, "on disk: {got}");

    let later = "Dune.2021.2160p.WEB-DL-LATER";
    h.feed(&[later], start + 3 * HOUR).await;
    let shadowed = h.shadowed().await;
    let [_, _, upgrade] = shadowed.as_slice() else {
        panic!("a later upgrade: {shadowed:?}");
    };
    assert_eq!(upgrade["release_name"], later, "a later upgrade");
    assert_ne!(&upgrade["job_id"], first, "an upgrade has a job of its own");
    assert_eq!(upgrade["replaces"], Value::Null, "a later upgrade");
    assert_eq!(h.fetched(), [later], "only its file list is read");
    assert_eq!(h.taken(), NOTHING, "a later upgrade");
}

/// BEHAVIORS.md 4.9: a recorded pick is the person's. A better Release a Feed brings waits
/// beside it until they search now or change the Profile, and then takes its place.
#[tokio::test(start_paused = true)]
async fn a_better_release_replaces_a_pick_in_shadow_only_once_asked_for() {
    for asked in ["search now", "a profile change"] {
        let h = Harness::shadow(false);
        let start = now();
        let (want, _) = h
            .matched_film("Dune", 2021, "uhd", PartState::Missing, None)
            .await;
        h.run(start).await;
        h.publish(&[HD]);
        let pick = json!({ "title_id": want.title.id, "release_name": HD });
        h.call("title_set_pick", pick).await;
        h.run(start + MINUTE).await;
        let chosen = async || -> Vec<String> {
            (h.shadowed().await.iter())
                .map(|choice| choice["release_name"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(chosen().await, [HD], "picked");

        h.feed(&[CHOSEN], start + 15 * MINUTE).await;
        for round in 0..3 {
            h.run(start + DAY + round * HOUR).await;
        }
        assert_eq!(chosen().await, [HD], "{asked}: not yet");
        let job = h.newest_job().await;
        assert_eq!(job["job"]["picked"], true, "{asked}: {job}");

        if asked == "search now" {
            h.call("title_search", json!({ "title_id": want.title.id }))
                .await;
        } else {
            let set = json!({ "title_id": want.title.id, "profile_id": "hd" });
            h.call("title_update", set).await;
            let back = json!({ "title_id": want.title.id, "profile_id": "uhd" });
            h.call("title_update", back).await;
        }
        for round in 0..3 {
            h.run(start + 2 * DAY + round * MINUTE).await;
        }
        assert_eq!(chosen().await, [HD, CHOSEN], "{asked}");
        assert_eq!(h.taken(), NOTHING, "{asked}");
    }
}

/// BEHAVIORS.md 5.10: Search now asks the Trackers while a choice waits, picked or not. Only a
/// better answer takes the choice's place, which waits until then, a spent quota included.
#[tokio::test(start_paused = true)]
async fn search_now_asks_the_trackers_while_a_shadow_choice_waits() {
    const WORSE: &str = "Dune.2021.720p.WEB-DL-GROUP";
    for picked in [false, true] {
        let h = Harness::shadow(false);
        let start = now();
        let (want, _) = h
            .matched_film("Dune", 2021, "uhd", PartState::Missing, None)
            .await;
        h.run(start).await;
        if picked {
            h.publish(&[HD]);
            let pick = json!({ "title_id": want.title.id, "release_name": HD });
            h.call("title_set_pick", pick).await;
            h.run(start + MINUTE).await;
        } else {
            h.feed(&[HD], start + MINUTE).await;
        }
        let find = |name: &str| h.tracker.find(vec![release_from("tracker", name)]);
        let ask = async |spent: Option<i64>| {
            *h.tracker.quota_spent_until.lock().unwrap() = spent;
            let before = h.tracker.searches();
            let search = json!({ "title_id": want.title.id });
            if spent.is_none() {
                let plan = json!({ "title_id": want.title.id, "plan": true });
                let plan = h.call("title_search", plan).await;
                let asked = h.call("title_search", search).await;
                assert_eq!(plan["part_ids"], asked["part_ids"], "{asked}");
                assert_eq!(asked["part_ids"].as_array().unwrap().len(), 1, "{asked}");
            } else {
                h.call("title_search", search).await;
            }
            h.work(30).await;
            h.tracker.searches() - before
        };
        let chosen = async || -> Vec<String> {
            (h.shadowed().await.iter())
                .map(|choice| choice["release_name"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(chosen().await, [HD], "picked {picked}");

        find(WORSE);
        assert_eq!(ask(None).await, 1, "picked {picked}: asked");
        assert_eq!(chosen().await, [HD], "picked {picked}: a worse one");
        let job = h.newest_job().await;
        assert_eq!(job["job"]["release_name"], HD, "{job}");
        assert_eq!(job["job"]["state"], "running", "{job}");

        find(CHOSEN);
        assert_eq!(ask(Some(now() + HOUR)).await, 0, "a spent quota");
        assert_eq!(chosen().await, [HD], "picked {picked}: still waits");
        *h.tracker.quota_spent_until.lock().unwrap() = None;
        h.work(2 * 3600).await;
        assert_eq!(
            h.tracker.searches(),
            3 + usize::from(picked),
            "asked once it resets"
        );
        assert_eq!(
            chosen().await,
            [HD, CHOSEN],
            "picked {picked}: a better one"
        );
        assert_eq!(h.taken(), NOTHING);
    }
}

/// BEHAVIORS.md 5.10: the episodes with a waiting choice are searched beside those with none.
#[tokio::test(start_paused = true)]
async fn search_now_on_a_show_in_shadow_covers_the_episodes_with_a_choice() {
    let h = Harness::shadow(false);
    let start = now();
    let want = h
        .matched_show("Quiet Harbour", 2025, "uhd", &[(1, 1), (2, 1)], Some(60))
        .await;
    h.run(start).await;
    let name =
        |season: u32, height: &str| format!("Quiet.Harbour.S{season:02}E01.{height}.WEB-DL-GROUP");
    h.feed(&[&name(1, "1080p")], start + 15 * MINUTE).await;
    let better: Vec<String> = [1, 2].map(|season| name(season, "2160p")).into();
    let found = better.iter().map(|name| release_from("tracker", name));
    h.tracker.find(found.collect());
    let before = h.tracker.searches();
    let asked = h
        .call("title_search", json!({ "title_id": want.title.id }))
        .await;
    assert_eq!(asked["part_ids"].as_array().unwrap().len(), 2, "{asked}");
    h.work(30).await;
    assert!(h.tracker.searches() > before + 1, "each season is searched");
    let input = json!({ "title_id": want.title.id, "state": "running" });
    let jobs = h.call("job_list", input).await;
    let mut running: Vec<&str> = (jobs["items"].as_array().unwrap().iter())
        .filter_map(|job| job["release_name"].as_str())
        .collect();
    running.sort_unstable();
    assert_eq!(running, better, "{jobs}");
}

/// BEHAVIORS.md 5.10: Search in Organize Library asks the Trackers for a choice too, in the Task it
/// queues, and leaves a pick alone.
#[tokio::test(start_paused = true)]
async fn a_search_of_many_titles_covers_a_waiting_shadow_choice_but_no_pick() {
    for picked in [false, true] {
        let h = Harness::shadow(false);
        let start = now();
        let (want, _) = h
            .matched_film("Dune", 2021, "uhd", PartState::Missing, None)
            .await;
        h.run(start).await;
        if picked {
            h.publish(&[HD]);
            let pick = json!({ "title_id": want.title.id, "release_name": HD });
            h.call("title_set_pick", pick).await;
            h.run(start + MINUTE).await;
        } else {
            h.feed(&[HD], start + MINUTE).await;
        }
        h.tracker.find(vec![release_from("tracker", CHOSEN)]);
        let before = h.tracker.searches();
        let title_ids = vec![want.title.id.clone()];
        let searching = h.engine.searching_titles(title_ids.clone()).await.unwrap();
        let covered = if picked { Vec::new() } else { title_ids };
        assert_eq!(searching, covered, "picked {picked}: listed");

        // As one queued before the pick would run.
        let queued = vec![want.title.id.clone()];
        let queued = h.engine.queue_searches(queued, bowerbird_engine::OWN);
        assert_eq!(queued.await.unwrap(), 1);
        h.work(30).await;
        assert_eq!(h.tracker.searches() - before, covered.len());
        let tasks = h.call("task_list", json!({})).await;
        assert_eq!(tasks["total"], 1, "one task a title: {tasks}");
        assert_eq!(tasks["items"][0]["state"], "done", "{tasks}");
        let job = h.newest_job().await;
        let holds = if picked { HD } else { CHOSEN };
        assert_eq!(job["job"]["release_name"], holds, "{job}");
        assert_eq!(h.taken(), NOTHING);
    }
}

/// BEHAVIORS.md 4.9: a pick holds its own episodes alone. The rest of the season still gives
/// way to better Releases.
#[tokio::test(start_paused = true)]
async fn an_episode_picked_in_shadow_leaves_the_others_to_better_releases() {
    let name =
        |number: u32, height: &str| format!("Quiet.Harbour.S01E{number:02}.{height}.WEB-DL-GROUP");
    let h = Harness::shadow(false);
    let start = now();
    let want = h
        .matched_show("Quiet Harbour", 2025, "uhd", &[(1, 1), (1, 2)], Some(60))
        .await;
    h.run(start).await;
    let (one, two) = (name(1, "1080p"), name(2, "1080p"));
    h.feed(&[&one, &two], start + 15 * MINUTE).await;
    let pick = json!({ "title_id": want.title.id, "release_name": one });
    h.call("title_set_pick", pick).await;
    h.run(start + 20 * MINUTE).await;
    let (better_one, better_two) = (name(1, "2160p"), name(2, "2160p"));
    h.feed(&[&better_one, &better_two], start + 30 * MINUTE)
        .await;
    let input = json!({ "title_id": want.title.id, "state": "running" });
    let jobs = h.call("job_list", input).await;
    let mut running: Vec<&str> = (jobs["items"].as_array().unwrap().iter())
        .filter_map(|job| job["release_name"].as_str())
        .collect();
    running.sort_unstable();
    assert_eq!(running, [one.as_str(), better_two.as_str()], "{jobs}");
}

#[tokio::test(start_paused = true)]
async fn a_season_choice_waits_for_the_episodes_still_without_a_file() {
    let h = Harness::shadow(false);
    let episodes: Vec<(u32, u32)> = (1..=10).map(|number| (1, number)).collect();
    let want = h
        .matched_show("Quiet Harbour", 2025, "uhd", &episodes, Some(60))
        .await;
    let start = now();
    h.run(start).await;
    h.feed(
        &["Quiet.Harbour.S01.1080p.WEB-DL-GROUP"],
        start + 15 * MINUTE,
    )
    .await;
    let shadowed = h.shadowed().await;
    let [choice] = shadowed.as_slice() else {
        panic!("{shadowed:?}");
    };
    assert_eq!(choice["parts"].as_array().unwrap().len(), 10);

    let file = |number: u32| {
        format!("Quiet Harbour (2025)/Season 01/Quiet Harbour - S01E{number:02} [WEBDL-1080p].mkv")
    };
    h.placed_by_arr(&(1..=4).map(file).collect::<Vec<_>>(), 2)
        .await;
    h.run(start + 20 * MINUTE).await;
    let job = h.newest_job().await;
    assert_eq!(job["job"]["state"], "running", "{job}");
    assert_eq!(job["job"]["stage"], "fetch");
    let got = h.call("title_read", json!({ "want_id": want.id })).await;
    assert_eq!(got["want"]["progress"]["missing"], 6, "{got}");
    assert_eq!(got["want"]["progress"]["available"], 4);

    h.placed_by_arr(&(5..=10).map(file).collect::<Vec<_>>(), 2)
        .await;
    h.run(start + 30 * MINUTE).await;
    assert_eq!(h.newest_job().await["job"]["state"], "canceled");
    assert_eq!(h.fetched(), NOTHING);
}

/// A file adopted between Decide and the first Shadow round was not there at the choice,
/// so it ends the wait. A new Profile decides outside the worker's round.
#[tokio::test(start_paused = true)]
async fn a_file_adopted_between_decide_and_the_shadow_round_ends_the_wait() {
    let h = Harness::shadow_after(false, Span::hours(1));
    let (_, title_id) = wanted(&h, now()).await;
    let start = now();
    h.feed(&[HD], start).await;
    let job = h.newest_job().await;
    assert_ne!(job["job"]["choose_at"], Value::Null, "choosing: {job}");
    let set = json!({ "title_id": title_id, "profile_id": "uhd" });
    h.call("title_update", set).await;
    let job = h.newest_job().await;
    assert_eq!(job["job"]["release_name"], HD, "decided: {job}");
    assert_eq!(job["job"]["shadowed_at"], Value::Null, "not yet recorded");

    h.placed_by_arr(&[FILM_HD.into()], 2).await;
    h.run(start + MINUTE).await;
    assert_eq!(h.shadowed().await.len(), 1);
    h.run(start + 2 * MINUTE).await;
    let job = h.newest_job().await;
    assert_eq!(job["job"]["state"], "canceled", "{job}");
    assert_eq!(h.fetched(), [HD], "only its file list is read");
    assert_eq!(h.taken(), NOTHING);
}

/// S01E09 waits on a Shadow choice, the season's other eight
/// held. `title_read` counts it missing on its season and the Title, as with no choice,
/// so held and missing add up to the episodes out.
#[tokio::test(start_paused = true)]
async fn an_episode_held_by_a_shadow_choice_counts_missing_on_its_season_and_title() {
    let h = Harness::shadow_after(false, Span::hours(1));
    let mut episodes: Vec<(u32, u32)> = (1..=9).map(|number| (1, number)).collect();
    episodes.push((2, 1));
    let want = h
        .matched_show("Who Hid the Lantern?", 2011, "hd", &episodes, Some(30))
        .await;
    let file = |(season, number): (u32, u32)| {
        format!(
            "Who Hid the Lantern (2011)/Season {season:02}/Who Hid the Lantern - S{season:02}E{number:02} [WEBDL-1080p].mkv"
        )
    };
    h.placed_by_arr(
        &episodes[..8].iter().copied().map(file).collect::<Vec<_>>(),
        1,
    )
    .await;
    let start = now();
    h.run(start).await;
    h.feed(
        &["Who.Hid.the.Lantern.S01E09.1080p.WEB-DL-GROUP"],
        start + 15 * MINUTE,
    )
    .await;
    h.run(start + 15 * MINUTE + HOUR + MINUTE).await;
    assert_eq!(h.shadowed().await.len(), 1, "{}", h.newest_job().await);

    let got = h
        .call("title_read", json!({ "title_id": want.title.id }))
        .await;
    let counts = |of: &Value| {
        ["parts_out_all", "parts_available", "parts_missing"]
            .map(|field| of[field].as_u64().unwrap())
    };
    assert_eq!(counts(&got["seasons"][0]), [9, 8, 1], "{got}");
    assert_eq!(counts(&got["seasons"][1]), [1, 0, 1]);
    assert_eq!(counts(&got), [10, 8, 2], "the seasons add up");
}
