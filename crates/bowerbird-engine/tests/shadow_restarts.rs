//! What Shadow recorded survives a restart (#1292): each restart stops the whole app, Engine
//! and store, and starts it again on the same state folder, as a new build would.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::sync::Arc;
use std::task::Poll;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::WantId;
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, EventBus, Mode, OperationError, PartState, Registry, Release,
    Span,
};
use bowerbird_engine::{Engine, EngineSettings, Plugins};
use common::{World, now};
use serde_json::{Value, json};
use tokio::sync::broadcast::error::TryRecvError;

const MINUTE: i64 = 60;
const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;

struct Harness {
    world: World,
    tracker: Arc<FakeFeed>,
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
    fn started(mode: Mode) -> Self {
        let world = World::new();
        let tracker = FakeFeed::new(true);
        let choose_after = Span::from_seconds(0);
        let engine = Self::engine(&world, &tracker, mode, choose_after);
        Self {
            world,
            tracker,
            choose_after,
            engine,
        }
    }

    /// Always with a download client: Shadow never asks it to add anything.
    fn engine(world: &World, tracker: &Arc<FakeFeed>, mode: Mode, choose_after: Span) -> Engine {
        let plugins = Plugins {
            indexers: common::indexers(vec![("tracker", tracker.clone())]),
            profiles: common::profiles(profiles()),
            ..world.plugins()
        };
        let library = world.library_config.clone();
        let settings = EngineSettings {
            choose_after,
            ..world.settings()
        };
        world.engine_as(mode, settings, plugins, library)
    }

    /// The app stops and starts again in `mode` on the same folder: a new store, bus and
    /// Engine. The client and the Tracker are outside the app and keep what they hold.
    async fn restart(&mut self, mode: Mode) {
        // A store call the killed round left running ends before the new store opens.
        self.world.store.call(|_| Ok(())).await.unwrap();
        self.world.store = bowerbird_wants::testing::store(self.world.dir.path());
        self.world.bus = EventBus::default();
        self.engine = Self::engine(&self.world, &self.tracker, mode, self.choose_after);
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

    /// [`Harness::run`], the app killed as soon as an Event named `name` is logged: the
    /// round stops at its next store call and writes nothing more.
    async fn run_until_logged(&self, now: i64, name: &str) {
        self.engine.follow(now).await;
        self.engine.pace_at(now).await;
        let mut events = self.bus.subscribe();
        let mut tick = std::pin::pin!(self.engine.tick_at(now));
        loop {
            // A store call can finish before its first poll, so an unheld round may run past
            // `name` within one poll. The store has one connection, so while this call holds it
            // one poll reaches the round's next store call at most.
            let (locked, held) = tokio::sync::oneshot::channel();
            let (release, released) = tokio::sync::oneshot::channel::<()>();
            let holder = tokio::spawn(self.store.call(move |_| {
                let _ = locked.send(());
                let _ = released.blocking_recv();
                Ok(())
            }));
            held.await.unwrap();
            let ticked = std::future::poll_fn(|cx| Poll::Ready(tick.as_mut().poll(cx))).await;
            let mut logged = false;
            loop {
                match events.try_recv() {
                    Ok(event) => logged |= event.event.name() == name,
                    Err(TryRecvError::Empty) => break,
                    Err(error) => panic!("{error}"),
                }
            }
            release.send(()).unwrap();
            holder.await.unwrap().unwrap();
            if logged {
                return;
            }
            if let Poll::Ready(ticked) = ticked {
                panic!("the round ended before {name}: {ticked:?}");
            }
        }
    }

    /// Ten rounds an hour on, then an hour of rounds a day on, when the backlog search runs.
    async fn many_rounds(&self, start: i64) {
        for round in 0..10 {
            self.run(start + HOUR + round * MINUTE).await;
        }
        for offset in (0..HOUR).step_by(60) {
            self.run(start + DAY + offset).await;
        }
    }

    fn fetched(&self) -> Vec<String> {
        self.tracker.fetched.lock().unwrap().clone()
    }

    /// Every add the client was asked for, refused ones too.
    fn added(&self) -> Vec<String> {
        self.client.added().into_iter().map(|r| r.name).collect()
    }

    /// Every `release_shadowed`, oldest first: its id and payload.
    async fn shadowed(&self) -> Vec<(String, Value)> {
        self.store
            .call(|c| {
                let mut statement = c.prepare(
                    "SELECT id, payload FROM event WHERE name = 'release_shadowed' ORDER BY seq",
                )?;
                let rows = statement.query_map([], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)));
                Ok(rows?.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap()
            .into_iter()
            .map(|(id, payload)| (id, serde_json::from_str(&payload).unwrap()))
            .collect()
    }

    /// Each Shadow choice's Release name, oldest first.
    async fn choices(&self) -> Vec<String> {
        let shadowed = self.shadowed().await;
        (shadowed.iter())
            .map(|(_, choice)| choice["release_name"].as_str().unwrap().to_owned())
            .collect()
    }

    /// Each running Job: id, stage, state, its Release's name and `shadowed_at`, by id.
    async fn jobs(&self) -> Vec<Value> {
        self.store
            .call(|c| {
                let mut statement = c.prepare(
                    "SELECT json_array(id, json_extract(body, '$.stage'),
                         json_extract(body, '$.state'), json_extract(body, '$.release.name'),
                         json_extract(body, '$.shadowed_at'))
                     FROM job WHERE json_extract(body, '$.state') = 'running' ORDER BY id",
                )?;
                let rows = statement.query_map([], |r| r.get::<_, String>(0))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap()
            .iter()
            .map(|row| serde_json::from_str(row).unwrap())
            .collect()
    }

    /// Every step of every Job, as written.
    async fn steps(&self) -> Vec<String> {
        self.store
            .call(|c| {
                let mut statement = c.prepare("SELECT body FROM step_result ORDER BY rowid")?;
                let rows = statement.query_map([], |r| r.get::<_, String>(0))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap()
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        let profiles = common::profiles(profiles());
        let registry: Registry = self.registry_with(&profiles, &self.engine);
        let caller = Caller::User(bowerbird_core::id::UserId::generate());
        registry
            .call(CallContext { caller }, name, input)
            .await
            .unwrap()
    }

    async fn state(&self, want_id: &WantId) -> Value {
        let got = self.call("want_get", json!({ "want_id": want_id })).await;
        got["want"]["state"].clone()
    }

    /// A missing film's Want under `profile`, searched at `start` and finding nothing.
    async fn wanted(&self, name: &str, year: u16, profile: &str, start: i64) -> WantId {
        let (want, _) = self
            .matched_film(name, year, profile, PartState::Missing, None)
            .await;
        self.run(start).await;
        want.id
    }
}

const DUNE_HD: &str = "Dune.2021.1080p.WEB-DL-GROUP";
const DUNE_UHD: &str = "Dune.2021.2160p.WEB-DL-GROUP";
const ARRIVAL_HD: &str = "Arrival.2016.1080p.WEB-DL-GROUP";
const TENET_HD: &str = "Tenet.2020.1080p.WEB-DL-GROUP";

#[tokio::test(start_paused = true)]
async fn waiting_choices_survive_a_restart_once_each_and_a_better_one_is_still_a_choice() {
    let mut h = Harness::started(Mode::Shadow);
    let start = now();
    let mut wants = Vec::new();
    for (name, year) in [("Dune", 2021), ("Arrival", 2016), ("Tenet", 2020)] {
        wants.push(h.wanted(name, year, "uhd", start).await);
    }
    h.publish(&[DUNE_HD, ARRIVAL_HD, TENET_HD]);
    h.run(start + 15 * MINUTE).await;
    h.run(start + 16 * MINUTE).await;
    let (shadowed, jobs) = (h.shadowed().await, h.jobs().await);
    assert_eq!(h.choices().await.len(), 3, "{shadowed:?}");
    for job in &jobs {
        assert_eq!((&job[1], &job[2]), (&json!("fetch"), &json!("running")));
        assert!(job[4].is_string(), "{job}");
    }

    h.restart(Mode::Shadow).await;
    h.many_rounds(start).await;
    assert_eq!(h.shadowed().await, shadowed, "no choice recorded again");
    assert_eq!(h.jobs().await, jobs, "every choice still waits");
    for want_id in &wants {
        assert_eq!(h.state(want_id).await, "missing");
    }

    let later = start + 2 * DAY;
    h.publish(&[DUNE_UHD]);
    h.run(later).await;
    h.run(later + MINUTE).await;
    let after = h.shadowed().await;
    let [.., (_, better)] = after.as_slice() else {
        panic!("{after:?}");
    };
    assert_eq!(after.len(), 4, "{after:?}");
    assert_eq!(
        (&better["release_name"], &better["replaces"]),
        (&json!(DUNE_UHD), &json!(DUNE_HD))
    );
    assert_eq!(h.fetched(), Vec::<String>::new());
    assert_eq!(h.added(), Vec::<String>::new());
}

/// Killed after Decide chose, its choice not yet recorded; or just after the choice and its Job
/// were written, which is one transaction.
#[tokio::test(start_paused = true)]
async fn a_restart_mid_round_records_the_choice_exactly_once() {
    for killed_after in ["release_chosen", "release_shadowed"] {
        let mut h = Harness::started(Mode::Shadow);
        let start = now();
        let want_id = h.wanted("Dune", 2021, "uhd", start).await;
        h.publish(&[DUNE_HD]);
        h.engine.follow(start + 15 * MINUTE).await;
        h.run_until_logged(start + 16 * MINUTE, killed_after).await;
        let jobs = h.jobs().await;
        let [job] = jobs.as_slice() else {
            panic!("{killed_after}: {jobs:?}");
        };
        assert_eq!((&job[1], &job[3]), (&json!("fetch"), &json!(DUNE_HD)));
        let recorded = killed_after == "release_shadowed";
        assert_eq!(
            h.choices().await.len(),
            usize::from(recorded),
            "{killed_after}"
        );
        assert_eq!(job[4].is_string(), recorded, "{killed_after}: {job}");

        h.restart(Mode::Shadow).await;
        h.many_rounds(start).await;
        assert_eq!(h.choices().await, [DUNE_HD], "{killed_after}");
        assert_eq!(h.state(&want_id).await, "missing", "{killed_after}");
        assert_eq!(h.fetched(), Vec::<String>::new());
    }
}

/// Design #1234's switch table, Shadow to Active to Shadow: a waiting Shadow choice is
/// decided afresh in Active; back in Shadow, a download added in Active finishes as in
/// Active, a Job that chose but could not add has its choice recorded, and one collecting
/// chooses on time and is recorded. Every Event and step written before stays.
#[tokio::test(start_paused = true)]
async fn shadow_then_active_then_shadow_leaves_what_the_switch_table_says() {
    let mut h = Harness::started(Mode::Shadow);
    let start = now();
    let dune = h.wanted("Dune", 2021, "uhd", start).await;
    h.publish(&[DUNE_HD]);
    h.run(start + 15 * MINUTE).await;
    h.run(start + 16 * MINUTE).await;
    let first = h.shadowed().await;
    assert_eq!(first.len(), 1);

    h.restart(Mode::Active).await;
    let active = start + HOUR;
    for round in 0..=4 {
        h.run(active + round * HOUR).await;
    }
    assert_eq!(h.added(), [DUNE_HD], "decided afresh and added");
    // Arrival chose, and the client refuses its add: it waits at Fetch with its Release.
    let arrival = h.wanted("Arrival", 2016, "uhd", active + 5 * HOUR).await;
    h.client.fail_adds(Some(OperationError::new(
        ErrorKind::Unavailable,
        "connection refused",
    )));
    h.publish(&[ARRIVAL_HD]);
    h.run(active + 5 * HOUR + 15 * MINUTE).await;
    h.run(active + 5 * HOUR + 16 * MINUTE).await;
    let collecting = active + 6 * HOUR;
    // Tenet waits for better.
    h.choose_after = Span::hours(1);
    h.restart(Mode::Active).await;
    let tenet = h.wanted("Tenet", 2020, "hd", collecting).await;
    h.publish(&[TENET_HD]);
    h.run(collecting + 15 * MINUTE).await;
    let (tried, fetched) = (h.added(), h.fetched());
    assert!(tried.contains(&ARRIVAL_HD.to_owned()), "{tried:?}");
    let steps = h.steps().await;

    h.restart(Mode::Shadow).await;
    h.client.fail_adds(None);
    let back = collecting + 16 * MINUTE;
    h.run(back).await;
    h.client.complete(
        &ClientDownloadId::new("fake-1"),
        vec![DownloadFile {
            path: "/downloads/Dune/dune.mkv".into(),
            bytes: 1000,
        }],
    );
    for round in 1..=90 {
        h.run(back + round * MINUTE).await;
    }
    assert_eq!(h.added(), tried, "nothing added in Shadow");
    assert_eq!(h.fetched(), fetched, "nothing fetched in Shadow");
    let got = h.call("want_get", json!({ "want_id": dune })).await;
    assert_eq!(
        got["want"]["progress"]["available"], 1,
        "Dune placed: {got}"
    );
    assert_eq!(h.choices().await, [DUNE_HD, ARRIVAL_HD, TENET_HD]);
    assert_eq!(
        h.shadowed().await[0],
        first[0],
        "the first Shadow's choice is kept"
    );
    for want_id in [&arrival, &tenet] {
        assert_eq!(h.state(want_id).await, "missing");
    }
    let kept = h.steps().await;
    assert_eq!(kept[..steps.len()], steps[..], "every earlier step is kept");
}
