//! Shadow's one stop point (invariant 7, #1236): a Shadow choice is recorded, nothing is
//! fetched or added, and a restart in Active decides afresh. A waiting Shadow choice takes a
//! better Release, and ends when a file appears on disk (#1237).
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out the files Sonarr or Radarr would place"
)]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{TitleId, WantId};
use bowerbird_core::{CallContext, Caller, Mode, PartState, Registry, Release, Span};
use bowerbird_engine::{Engine, EngineSettings, Plugins};
use bowerbird_wants::warning;
use common::{World, now};
use serde_json::{Value, json};

const MINUTE: i64 = 60;
const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;

struct Harness {
    world: World,
    tracker: Arc<FakeFeed>,
    profiles: Value,
    choose_after: Span,
    engine: Engine,
}

impl std::ops::Deref for Harness {
    type Target = World;

    fn deref(&self) -> &World {
        &self.world
    }
}

/// `hd` takes any resolution; `uhd` wants 2160p, else 1080p.
fn profiles() -> Value {
    json!({
        "hd": {"levels": [{"resolution": "any"}]},
        "uhd": {"levels": [{"resolution": "2160p"}, {"resolution": "1080p"}]},
    })
}

impl Harness {
    /// Shadow, with a download client only when `client`. Chooses at once.
    fn shadow(client: bool) -> Self {
        Self::shadow_after(client, Span::from_seconds(0))
    }

    /// [`Harness::shadow`] with `engine.choose_after` set.
    fn shadow_after(client: bool, choose_after: Span) -> Self {
        let world = World::new();
        let tracker = FakeFeed::new(true);
        let profiles = profiles();
        let mut h = Self {
            engine: world.engine(world.settings(), world.plugins()),
            world,
            tracker,
            profiles,
            choose_after,
        };
        h.restart(Mode::Shadow, client);
        h
    }

    /// A fresh Engine over the same store, as after a saved `serve.mode`.
    fn restart(&mut self, mode: Mode, client: bool) {
        let plugins = Plugins {
            indexers: common::indexers(vec![("tracker", self.tracker.clone())]),
            profiles: common::profiles(self.profiles.clone()),
            download_client: if client {
                common::always(self.world.client.clone())
            } else {
                Arc::new(|| None)
            },
            ..self.world.plugins()
        };
        let library = self.world.library_config.clone();
        let settings = EngineSettings {
            choose_after: self.choose_after,
            ..self.world.settings()
        };
        self.engine = self.world.engine_as(mode, settings, plugins, library);
    }

    fn publish(&self, names: &[&str]) {
        let releases: Vec<Release> = names
            .iter()
            .map(|name| common::release_from("tracker", name))
            .collect();
        self.tracker.publish(releases.clone());
        self.tracker.find(releases);
    }

    /// The Feed polled, then every Job as far as it goes.
    async fn run(&self, now: i64) {
        self.engine.follow(now).await;
        self.engine.pace_at(now).await;
        self.engine.tick_at(now).await.unwrap();
    }

    fn fetched(&self) -> Vec<String> {
        self.tracker.fetched.lock().unwrap().clone()
    }

    fn added(&self) -> Vec<String> {
        self.client.added().into_iter().map(|r| r.name).collect()
    }

    async fn count(&self, sql: &'static str) -> i64 {
        self.store
            .call(move |c| Ok(c.query_row(sql, [], |r| r.get(0))?))
            .await
            .unwrap()
    }

    /// Every `release_shadowed` payload, oldest first.
    async fn shadowed(&self) -> Vec<Value> {
        self.store
            .call(|c| {
                let mut statement = c.prepare(
                    "SELECT payload FROM event WHERE name = 'release_shadowed' ORDER BY seq",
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

    async fn call(&self, name: &str, input: Value) -> Value {
        let profiles = common::profiles(self.profiles.clone());
        let registry: Registry = self.registry_with(&profiles, &self.engine);
        let caller = Caller::User(bowerbird_core::id::UserId::generate());
        registry
            .call(CallContext { caller }, name, input)
            .await
            .unwrap()
    }

    async fn only_job(&self) -> Value {
        let job_id: String = self
            .store
            .call(|c| Ok(c.query_row("SELECT id FROM job ORDER BY id DESC", [], |r| r.get(0))?))
            .await
            .unwrap();
        self.call("job_get", json!({ "job_id": job_id })).await
    }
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

#[tokio::test(start_paused = true)]
async fn a_feed_choice_is_recorded_once_and_nothing_is_fetched_or_added() {
    for client in [false, true] {
        let h = Harness::shadow_after(client, Span::hours(1));
        let start = now();
        let (want_id, _) = wanted(&h, start).await;
        h.publish(&[CHOSEN, "Dune.2021.1080p.WEB-DL-OTHER"]);
        h.run(start + 15 * MINUTE).await;
        assert!(h.shadowed().await.is_empty(), "still choosing");

        h.run(start + 15 * MINUTE + HOUR + MINUTE).await;
        let shadowed = h.shadowed().await;
        let [choice] = shadowed.as_slice() else {
            panic!("client {client}: {shadowed:?}");
        };
        assert_eq!(choice["release_name"], CHOSEN);
        assert_eq!(choice["indexer_id"], "tracker");
        assert_eq!(choice["level_name"], "Level 1, any");
        assert_eq!(choice["quality"]["resolution"], "2160p");
        assert_eq!(choice["replaces"], Value::Null);
        assert_eq!(h.fetched(), Vec::<String>::new(), "client {client}");
        assert_eq!(h.added(), Vec::<String>::new(), "client {client}");
        let got = h.call("want_get", json!({ "want_id": want_id })).await;
        // A Shadow choice reads as its Part would without it (#3079).
        assert_eq!(got["want"]["state"], "missing", "client {client}: {got}");
        assert_eq!(got["want"]["progress"]["missing"], 1);
        assert_eq!(got["want"]["progress"]["queued"], 0);
        assert_eq!(got["seasons"][0]["parts"][0]["state"], "missing");
        assert_eq!(got["seasons"][0]["parts"][0]["queued"], false);

        let job = h.only_job().await;
        assert_eq!(job["job"]["stage"], "fetch");
        assert!(job["job"]["shadowed_at"].is_string(), "{job}");
        let steps = job["steps"].as_array().unwrap();
        let judged: Vec<&Value> = steps
            .iter()
            .filter(|step| step["step"] == "rule chain")
            .map(|step| &step["release_name"])
            .collect();
        assert_eq!(judged.len(), 2, "one per judged Release: {steps:?}");
        assert!(steps.iter().any(|step| step["step"] == "choose"));

        // Ten more rounds, then a backlog search pass a day on: nothing new, nothing fetched.
        let jobs = h.count("SELECT count(*) FROM job").await;
        let later = start + 2 * HOUR;
        for round in 0..10 {
            h.run(later + round * MINUTE).await;
        }
        let day = start + DAY + HOUR;
        for offset in (0..HOUR).step_by(60) {
            h.run(day + offset).await;
        }
        assert_eq!(h.shadowed().await.len(), 1, "client {client}");
        assert_eq!(h.count("SELECT count(*) FROM job").await, jobs);
        assert_eq!(h.fetched(), Vec::<String>::new());
        assert_eq!(h.added(), Vec::<String>::new());
    }
}

/// A held 1080p film whose Profile wants 2160p: the 2160p Release is the Shadow choice, and the
/// file stays.
#[tokio::test(start_paused = true)]
async fn an_upgrade_choice_is_recorded_and_the_held_file_stays() {
    let h = Harness::shadow(false);
    let (want, part_id) = h
        .matched_film("Dune", 2021, "uhd", PartState::Available, None)
        .await;
    h.store
        .call(move |c| {
            let quality = r#"{"source": "web_dl", "resolution": "1080p"}"#;
            common::hold(
                c,
                &part_id,
                "films",
                "Dune (2021)/Dune (2021).mkv",
                5,
                quality,
            )
        })
        .await
        .unwrap();
    let start = now();
    h.run(start).await;
    let held = h.live().await;

    h.publish(&[CHOSEN]);
    h.run(start + 15 * MINUTE).await;
    h.run(start + 16 * MINUTE).await;
    let shadowed = h.shadowed().await;
    let [choice] = shadowed.as_slice() else {
        panic!("{shadowed:?}");
    };
    assert_eq!(choice["release_name"], CHOSEN);
    assert_eq!(choice["level_name"], "Level 1, 2160p");
    assert_eq!(h.live().await, held, "the file stays");
    assert_eq!(h.fetched(), Vec::<String>::new());
    let got = h.call("want_get", json!({ "want_id": want.id })).await;
    assert_eq!(got["want"]["progress"]["available"], 1, "{got}");
}

/// A Shadow choice is found: no `still_wanted` asks about it, however long it waits.
#[tokio::test(start_paused = true)]
async fn a_shadow_choice_is_not_asked_about_as_still_wanted() {
    let h = Harness::shadow_after(false, Span::hours(1));
    let start = now();
    wanted(&h, start).await;
    h.publish(&[CHOSEN]);
    h.run(start + 15 * MINUTE).await;
    h.run(start + 15 * MINUTE + HOUR + MINUTE).await;
    assert_eq!(h.shadowed().await.len(), 1);
    let bus = h.bus.clone();
    let asked = h
        .store
        .call(move |c| {
            c.execute(
                "UPDATE part SET body = json_set(body, '$.release_dates.digital', '2026-01-01')",
                [],
            )?;
            warning::ask_still_wanted(c, &bus, "2027-06-01", 30)
        })
        .await
        .unwrap();
    assert_eq!(asked, 0);
}

/// After a restart in Active, a Shadow choice goes back to Search and is decided afresh:
/// the next rounds add a download.
#[tokio::test(start_paused = true)]
async fn a_restart_in_active_decides_afresh_and_adds() {
    let mut h = Harness::shadow_after(false, Span::hours(1));
    let start = now();
    wanted(&h, start).await;
    h.publish(&[CHOSEN]);
    h.run(start + 15 * MINUTE).await;
    h.run(start + 15 * MINUTE + HOUR + MINUTE).await;
    assert_eq!(h.shadowed().await.len(), 1);

    h.restart(Mode::Active, true);
    let after = start + 3 * HOUR;
    h.run(after).await;
    let job = h.only_job().await;
    let steps = job["steps"].as_array().unwrap();
    assert!(
        steps
            .iter()
            .any(|step| step["step"] == "shadow" && step["reason"] == "Shadow pick dropped"),
        "{steps:?}"
    );
    for round in 1..=4 {
        h.run(after + round * HOUR).await;
    }
    assert_eq!(h.added(), [CHOSEN], "{}", h.only_job().await);
    let job = h.only_job().await;
    assert_eq!(job["job"]["shadowed_at"], Value::Null, "{job}");
}

const HD: &str = "Dune.2021.1080p.WEB-DL-GROUP";

impl Harness {
    /// Files as Sonarr or Radarr places them under `films`, `gb` each, then a Library scan.
    async fn placed_by_arr(&self, paths: &[String], gb: u64) {
        for path in paths {
            let path = self.path("films").join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let file = std::fs::File::create(&path).unwrap();
            file.set_len(gb * 1_000_000_000).unwrap();
        }
        self.engine.scan_library().await.unwrap().unwrap();
    }

    /// The Feed brings `names`; two rounds, so the Job it starts also chooses.
    async fn feed(&self, names: &[&str], at: i64) {
        self.publish(names);
        self.run(at).await;
        self.run(at + MINUTE).await;
    }
}

/// A missing film under `uhd`, chosen from the Feed's [`HD`].
async fn chosen_hd(h: &Harness, start: i64) -> WantId {
    let (want, _) = h
        .matched_film("Dune", 2021, "uhd", PartState::Missing, None)
        .await;
    h.run(start).await;
    h.feed(&[HD], start + 15 * MINUTE).await;
    let shadowed = h.shadowed().await;
    assert_eq!(shadowed.len(), 1, "{shadowed:?}");
    assert_eq!(shadowed[0]["release_name"], HD, "the first choice");
    want.id
}

const FILM_HD: &str = "Dune (2021)/Dune (2021) [WEBDL-1080p].mkv";

#[tokio::test(start_paused = true)]
async fn a_better_release_is_a_new_choice_and_a_worse_one_is_not() {
    let h = Harness::shadow(false);
    let start = now();
    chosen_hd(&h, start).await;
    let first = h.shadowed().await[0]["job_id"].clone();

    h.feed(&[CHOSEN], start + 30 * MINUTE).await;
    let shadowed = h.shadowed().await;
    let [_, better] = shadowed.as_slice() else {
        panic!("{shadowed:?}");
    };
    assert_eq!(better["release_name"], CHOSEN);
    assert_eq!(better["replaces"], HD);
    assert_eq!(better["job_id"], first, "the same Job");
    assert_eq!(better["level_name"], "Level 1, 2160p");
    assert_eq!(better["quality"]["resolution"], "2160p");
    let job = h.only_job().await;
    assert_eq!(job["job"]["release_name"], CHOSEN, "{job}");
    assert_eq!(job["job"]["stage"], "fetch");

    h.feed(&["Dune.2021.1080p.WEB-DL-OTHER"], start + 45 * MINUTE)
        .await;
    for round in 0..5 {
        h.run(start + HOUR + round * MINUTE).await;
    }
    assert_eq!(h.shadowed().await.len(), 2, "a worse one is not recorded");
    assert_eq!(h.only_job().await["job"]["release_name"], CHOSEN);
    assert_eq!(h.fetched(), Vec::<String>::new());
    assert_eq!(h.added(), Vec::<String>::new());
}

#[tokio::test(start_paused = true)]
async fn a_file_on_disk_ends_the_wait_and_a_later_upgrade_is_a_choice() {
    let h = Harness::shadow(false);
    let start = now();
    let want_id = chosen_hd(&h, start).await;
    let first = h.shadowed().await[0]["job_id"].clone();

    h.placed_by_arr(&[FILM_HD.into()], 2).await;
    h.run(start + 20 * MINUTE).await;
    let job = h.only_job().await;
    assert_eq!(job["job"]["state"], "canceled", "{job}");
    let steps = job["steps"].as_array().unwrap();
    assert!(
        steps
            .iter()
            .any(|step| step["step"] == "shadow" && step["reason"] == "on disk"),
        "{steps:?}"
    );
    let got = h.call("want_get", json!({ "want_id": want_id })).await;
    assert_eq!(got["want"]["progress"]["missing"], 0, "{got}");
    assert_eq!(got["want"]["progress"]["available"], 1);

    h.feed(&[CHOSEN], start + 30 * MINUTE).await;
    let shadowed = h.shadowed().await;
    let [_, upgrade] = shadowed.as_slice() else {
        panic!("{shadowed:?}");
    };
    assert_eq!(upgrade["release_name"], CHOSEN);
    assert_ne!(upgrade["job_id"], first, "a Job of its own");
    assert_eq!(upgrade["replaces"], Value::Null);
    assert_eq!(h.fetched(), Vec::<String>::new());
}

/// The file was there at the choice: only one that appears since ends the wait.
#[tokio::test(start_paused = true)]
async fn an_upgrade_choice_waits_beside_the_file_it_would_replace() {
    let h = Harness::shadow(false);
    h.matched_film("Dune", 2021, "uhd", PartState::Missing, None)
        .await;
    h.placed_by_arr(&[FILM_HD.into()], 2).await;
    let start = now();
    h.run(start).await;
    h.feed(&[CHOSEN], start + 15 * MINUTE).await;
    assert_eq!(h.shadowed().await.len(), 1);
    for round in 0..5 {
        h.run(start + HOUR + round * MINUTE).await;
    }
    let job = h.only_job().await;
    assert_eq!(job["job"]["state"], "running", "{job}");

    // Radarr upgrades by deleting the old file: a video beside a held one is not the
    // film's (#1480).
    std::fs::remove_file(h.path("films").join(FILM_HD)).unwrap();
    h.placed_by_arr(&["Dune (2021)/Dune (2021) [WEBDL-2160p].mkv".into()], 3)
        .await;
    h.run(start + 2 * HOUR).await;
    assert_eq!(h.only_job().await["job"]["state"], "canceled");
}

/// #1313: Sonarr or Radarr replacing the file at its own path is a new file too.
#[tokio::test(start_paused = true)]
async fn a_file_replaced_at_the_same_path_ends_the_wait() {
    let h = Harness::shadow(false);
    h.matched_film("Dune", 2021, "uhd", PartState::Missing, None)
        .await;
    h.placed_by_arr(&[FILM_HD.into()], 2).await;
    let start = now();
    h.run(start).await;
    h.feed(&[CHOSEN], start + 15 * MINUTE).await;
    assert_eq!(h.shadowed().await.len(), 1);

    h.placed_by_arr(&[FILM_HD.into()], 3).await;
    h.run(start + HOUR).await;
    let job = h.only_job().await;
    assert_eq!(job["job"]["state"], "canceled", "{job}");
    assert_eq!(h.fetched(), Vec::<String>::new());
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
    let job = h.only_job().await;
    assert_eq!(job["job"]["state"], "running", "{job}");
    assert_eq!(job["job"]["stage"], "fetch");
    let got = h.call("want_get", json!({ "want_id": want.id })).await;
    assert_eq!(got["want"]["progress"]["missing"], 6, "{got}");
    assert_eq!(got["want"]["progress"]["available"], 4);

    h.placed_by_arr(&(5..=10).map(file).collect::<Vec<_>>(), 2)
        .await;
    h.run(start + 30 * MINUTE).await;
    assert_eq!(h.only_job().await["job"]["state"], "canceled");
    assert_eq!(h.fetched(), Vec::<String>::new());
}

/// #1315: a file adopted between Decide and the first Shadow round was not there at the choice,
/// so it ends the wait. A new Profile decides outside the worker's round.
#[tokio::test(start_paused = true)]
async fn a_file_adopted_between_decide_and_the_shadow_round_ends_the_wait() {
    let h = Harness::shadow_after(false, Span::hours(1));
    let (_, title_id) = wanted(&h, now()).await;
    let start = now();
    h.feed(&[HD], start).await;
    let job = h.only_job().await;
    assert_ne!(job["job"]["choose_at"], Value::Null, "choosing: {job}");
    let set = json!({ "title_id": title_id, "profile_id": "uhd" });
    h.call("title_set", set).await;
    let job = h.only_job().await;
    assert_eq!(job["job"]["release_name"], HD, "decided: {job}");
    assert_eq!(job["job"]["shadowed_at"], Value::Null, "not yet recorded");

    h.placed_by_arr(&[FILM_HD.into()], 2).await;
    h.run(start + MINUTE).await;
    assert_eq!(h.shadowed().await.len(), 1);
    h.run(start + 2 * MINUTE).await;
    let job = h.only_job().await;
    assert_eq!(job["job"]["state"], "canceled", "{job}");
    assert_eq!(h.fetched(), Vec::<String>::new());
}

/// #2865: S01E09 waits on a Shadow choice, the season's other eight
/// held. `title_get` counts it missing on its season and the Title, as with no choice (#3079),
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
    assert_eq!(h.shadowed().await.len(), 1, "{}", h.only_job().await);

    let got = h
        .call("title_get", json!({ "title_id": want.title.id }))
        .await;
    let counts = |of: &Value| {
        ["parts_out_all", "parts_available", "parts_missing"]
            .map(|field| of[field].as_u64().unwrap())
    };
    assert_eq!(counts(&got["seasons"][0]), [9, 8, 1], "{got}");
    assert_eq!(counts(&got["seasons"][1]), [1, 0, 1]);
    assert_eq!(counts(&got), [10, 8, 2], "the seasons add up");
}
