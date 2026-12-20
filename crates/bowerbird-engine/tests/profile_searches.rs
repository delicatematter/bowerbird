//! A queued Profile change searches inside its Task (#2736): the Task ends once no search of
//! its Title runs, so searches leave one Title at a time through the Tracker's real Rate
//! limit, and a move or removal asked meanwhile runs next. The paused tokio clock is the
//! limiter's clock and the Tasks'.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(clippy::disallowed_methods, reason = "tests set up their own files")]

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, ProfileId, TitleId, UserId};
use bowerbird_core::plugin::{FeedPage, FetchedLink, IndexerProtocol, PageToken, SearchQuery};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, ExternalIds, Frequency, Kind, Nudge, OperationError, PartState,
    Registry, Release, Scope, Span, Title,
};
use bowerbird_engine::{Engine, OWN, Plugins};
use bowerbird_http::{HttpClient, RateLimit, RateLimitKey};
use bowerbird_placer::FilePlacer;
use bowerbird_rules::Profiles;
use bowerbird_wants::want::{self, NewWant};
use common::World;
use futures::FutureExt;
use futures::future::BoxFuture;
use serde_json::{Value, json};
use tokio::task::JoinHandle;
use tokio::time::Instant;

fn profiles() -> Profiles {
    common::profiles(json!({
        "hd": {"levels": [{"resolution": "1080p"}]},
        "uhd": {"levels": [{"resolution": "2160p"}]},
    }))
}

/// A Tracker that asks by IMDb id, then by name, and finds nothing: two calls a Title. Each
/// call first takes its turn at the real limiter, at the default 10 a minute, burst 5.
struct Limited {
    feed: Arc<FakeFeed>,
    http: HttpClient,
    /// When each call went, and for which Title.
    calls: Mutex<Vec<(Instant, String)>>,
    refused: Mutex<Vec<String>>,
    /// A search waits here, before its turn, while the gate is shut.
    gate: tokio::sync::watch::Sender<bool>,
}

impl Limited {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            feed: Arc::new(FakeFeed {
                by_id: Some(Vec::new()),
                ..FakeFeed::default()
            }),
            http: HttpClient::new().unwrap(),
            calls: Mutex::default(),
            refused: Mutex::default(),
            gate: tokio::sync::watch::channel(true).0,
        })
    }

    /// Holds every search at the gate until [`Limited::open`].
    fn shut(&self) {
        self.gate.send_replace(false);
    }

    fn open(&self) {
        self.gate.send_replace(true);
    }

    fn calls(&self) -> Vec<(Instant, String)> {
        self.calls.lock().unwrap().clone()
    }

    /// How many calls asked for `name`.
    fn calls_for(&self, name: &str) -> usize {
        self.calls().iter().filter(|(_, of)| of == name).count()
    }
}

impl IndexerProtocol for Limited {
    fn search<'a>(
        &'a self,
        query: &'a SearchQuery,
    ) -> BoxFuture<'a, Result<Vec<Release>, OperationError>> {
        async move {
            let _ = self.gate.subscribe().wait_for(|open| *open).await;
            let key = RateLimitKey::Indexer(IndexerId::new("tracker"));
            if let Err(error) = self.http.turn(&key).await {
                self.refused.lock().unwrap().push(error.to_string());
                return Err(OperationError::new(
                    ErrorKind::Unavailable,
                    error.to_string(),
                ));
            }
            (self.calls.lock().unwrap()).push((Instant::now(), query.name.clone()));
            self.feed.search(query).await
        }
        .boxed()
    }

    fn search_terms<'a>(&'a self, query: &'a SearchQuery) -> BoxFuture<'a, Option<String>> {
        self.feed.search_terms(query)
    }

    fn has_feed(&self) -> bool {
        false
    }

    fn priority(&self) -> Option<u32> {
        None
    }

    fn used_for(&self, title: &Title) -> bool {
        self.feed.used_for(title)
    }

    fn points(&self, kind: Kind) -> i64 {
        self.feed.points(kind)
    }

    fn feed_page<'a>(
        &'a self,
        next: Option<&'a PageToken>,
    ) -> BoxFuture<'a, Result<FeedPage, OperationError>> {
        self.feed.feed_page(next)
    }

    fn fetch_link<'a>(
        &'a self,
        release: &'a Release,
    ) -> BoxFuture<'a, Result<FetchedLink, OperationError>> {
        self.feed.fetch_link(release)
    }
}

struct Lib {
    world: World,
    tracker: Arc<Limited>,
    engine: Engine,
    registry: Registry,
}

impl Lib {
    fn new() -> Self {
        let world = World::with_media_paths(|dir| {
            vec![
                ("films", dir.join("films")),
                ("archive", dir.join("archive")),
            ]
        });
        let tracker = Limited::new();
        let engine = engine(&world, &tracker);
        let registry = world.registry_with(&profiles(), &engine);
        Self {
            world,
            tracker,
            engine,
            registry,
        }
    }

    /// A missing film under `hd`, with IMDb id `n`.
    async fn film(&self, name: &str, n: usize) -> TitleId {
        let (bus, name) = (self.world.bus.clone(), name.to_owned());
        let imdb = format!("tt{n:07}");
        self.world
            .store
            .call(move |c| {
                let new = NewWant {
                    kind: Kind::Film,
                    name,
                    year: Some(2019),
                    ids: ExternalIds {
                        imdb_id: Some(imdb),
                        ..ExternalIds::default()
                    },
                    scope: Scope::default(),
                    profile_id: ProfileId::new("hd"),
                };
                let want = want::add(c, &bus, new, "local")?;
                c.execute(
                    "UPDATE want SET body = json_set(body, '$.matched_at', '2026-12-11T00:00:00Z')
                     WHERE id = ?1",
                    [&want.id],
                )?;
                let part_id = want::film_part(c, &want.title.id)?;
                want::set_part_state(c, &part_id, PartState::Missing)?;
                Ok(want.title.id)
            })
            .await
            .unwrap()
    }

    /// A film with IMDb id `n`, held in `films` at 1080p, which meets `hd`: so `uhd` searches it.
    async fn held(&self, name: &str, n: usize) -> TitleId {
        self.held_at(name, n, "1080p").await
    }

    /// A film with IMDb id `n` under `hd`, held in `films` at `resolution`.
    async fn held_at(&self, name: &str, n: usize, resolution: &'static str) -> TitleId {
        let title_id = self.film(name, n).await;
        let file = format!("{name} (2019)/{name} (2019).mkv");
        let path = self.world.path(format!("films/{file}"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, name.as_bytes()).unwrap();
        let id = title_id.clone();
        (self.world.store)
            .call(move |c| {
                let part_id = want::film_part(c, &id)?;
                want::set_part_state(c, &part_id, PartState::Available)?;
                common::hold(
                    c,
                    &part_id,
                    "films",
                    &file,
                    4,
                    &format!(r#"{{"resolution":"{resolution}"}}"#),
                )?;
                Ok(())
            })
            .await
            .unwrap();
        title_id
    }

    /// The searches the plan of `changes` counts, one per change.
    async fn planned(&self, changes: &Value) -> Vec<u64> {
        let planned = (self.call("task_add", json!({"changes": changes, "plan": true}))).await;
        (planned["items"].as_array().unwrap().iter())
            .map(|item| item["searches"].as_u64().unwrap())
            .collect()
    }

    /// Waits until a running Task says Searching, and answers its name.
    async fn searching(&self) -> Value {
        let searching = async {
            let mut every = tokio::time::interval(Duration::from_secs(1));
            loop {
                every.tick().await;
                if let Some(task) = self.searching_now().await {
                    return task["name"].clone();
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(60), searching)
            .await
            .expect("a Task says Searching")
    }

    /// The running Task that says Searching now.
    async fn searching_now(&self) -> Option<Value> {
        let listed = self.call("task_list", json!({})).await;
        (listed["running"].as_array().unwrap().iter())
            .find(|task| task["searching"] == true)
            .cloned()
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        self.registry.call(context, name, input).await.unwrap()
    }

    /// The newest run's Tasks' states, in the order queued.
    async fn states(&self) -> Vec<String> {
        let listed = self.call("task_list", json!({})).await;
        (listed["items"].as_array().unwrap().iter())
            .map(|task| task["state"].as_str().unwrap().to_owned())
            .collect()
    }

    async fn jobs(&self) -> i64 {
        (self.world.store)
            .call(|c| Ok(c.query_row("SELECT count(*) FROM job", [], |row| row.get(0))?))
            .await
            .unwrap()
    }
}

fn engine(world: &World, tracker: &Arc<Limited>) -> Engine {
    let plugins = Plugins {
        placer: Arc::new(FilePlacer),
        profiles: profiles(),
        indexers: common::indexers(vec![("tracker", tracker.clone())]),
        ..world.plugins()
    };
    world.engine(world.settings(), plugins)
}

/// The worker's rounds, once a second, as `Engine::start` runs them.
fn work(engine: &Engine) -> JoinHandle<()> {
    let engine = engine.clone();
    tokio::spawn(async move {
        let mut every = tokio::time::interval(Duration::from_secs(1));
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            engine.tick().await.unwrap();
        }
    })
}

fn set_uhd(titles: &[TitleId]) -> Value {
    (titles.iter())
        .map(|title_id| json!({"kind": "title.set_profile", "title_id": title_id, "profile_id": "uhd"}))
        .collect()
}

/// #2736: a Profile change over 100 Titles plans 100 searches and starts 100. Every Task
/// is Done only once its Title's search has ended: when the queue is empty, all 200 calls
/// went, two per Title, one Title after another in the order queued, and no 60 seconds hold
/// more than the 14 calls 10 a minute with a burst of 5 lets go.
/// Mutation: the run not waiting for its search: the queue empties with calls left.
#[tokio::test(start_paused = true)]
async fn a_profile_change_over_100_titles_searches_in_queue_order_within_the_rate_limit() {
    let lib = Lib::new();
    let mut titles = Vec::new();
    let names: Vec<String> = (0..100).map(|n| format!("Film {n:03}")).collect();
    for (n, name) in names.iter().enumerate() {
        titles.push(lib.film(name, n).await);
    }
    let changes = set_uhd(&titles);
    assert_eq!(lib.planned(&changes).await, vec![1; 100]);
    assert!(lib.states().await.is_empty(), "a plan queues nothing");

    lib.call("task_add", json!({"changes": changes})).await;
    let worker = work(&lib.engine);
    lib.engine.run_tasks().await;
    worker.abort();

    assert_eq!(lib.states().await, vec!["done"; 100]);
    assert_eq!(lib.jobs().await, 100, "the searches the plan counted");
    assert!(lib.tracker.refused.lock().unwrap().is_empty());
    let calls = lib.tracker.calls();
    let order: Vec<&str> = (calls.chunks(2))
        .map(|pair| {
            assert_eq!(pair[0].1, pair[1].1, "{calls:?}");
            pair[0].1.as_str()
        })
        .collect();
    assert_eq!(order, names);
    for (n, (at, _)) in calls.iter().enumerate() {
        let minute = *at + Duration::from_secs(60);
        let within = calls[n..].iter().take_while(|(then, _)| *then < minute);
        assert!(within.count() <= 14, "{calls:?}");
    }
}

/// #2736: a restart while a Task waits for its search queues it again; its run again starts
/// no second search and waits for the first. Each Title is searched once, and the Task says
/// Searching while it waits. Mutation: `searching` served false: the wait below never ends.
#[tokio::test(start_paused = true)]
async fn a_restart_mid_search_runs_the_task_again_and_loses_no_search() {
    let lib = Lib::new();
    let mut titles = Vec::new();
    for (n, name) in ["Amber Field", "Birch Lane", "Cedar Point"]
        .iter()
        .enumerate()
    {
        titles.push(lib.film(name, n).await);
    }
    lib.tracker.shut();
    lib.call("task_add", json!({"changes": set_uhd(&titles)}))
        .await;
    let first = lib.engine.clone();
    let running = tokio::spawn(async move { first.run_tasks().await });
    assert_eq!(lib.searching().await, "Amber Field");
    running.abort();
    lib.tracker.open();

    let restarted = engine(&lib.world, &lib.tracker);
    restarted.requeue_cut_short_tasks().await;
    let worker = work(&restarted);
    restarted.run_tasks().await;
    worker.abort();

    assert_eq!(lib.states().await, ["done", "done", "done"]);
    assert_eq!(lib.jobs().await, 3);
    for name in ["Amber Field", "Birch Lane", "Cedar Point"] {
        assert_eq!(lib.tracker.calls_for(name), 2, "{name}");
    }
}

/// #2736: `title_set` for one Title is no Task: it starts its search at once and answers
/// before it runs. Mutation: `set_title` starting no search: `searching` is false.
#[tokio::test(start_paused = true)]
async fn title_set_searches_at_once_outside_the_queue() {
    let lib = Lib::new();
    let title_id = lib.film("Amber Field", 0).await;

    let set = lib
        .call(
            "title_set",
            json!({"title_id": title_id, "profile_id": "uhd"}),
        )
        .await;

    assert_eq!(set["searching"], true, "{set}");
    assert!(lib.states().await.is_empty());
    lib.engine.tick().await.unwrap();
    assert_eq!(lib.tracker.calls_for("Amber Field"), 2);
}

/// #2736: a move and a removal asked while the first of 20 Profile changes searches run
/// next, after that one search and before the other 19. Mutation: `next_queued` taking the
/// oldest of every kind that is not bulk: both run after the 20th search.
#[tokio::test(start_paused = true)]
async fn a_move_asked_behind_20_profile_changes_waits_only_for_the_search_running() {
    let lib = Lib::new();
    let mut titles = Vec::new();
    for n in 0..20 {
        titles.push(lib.film(&format!("Film {n:02}"), n).await);
    }
    let moved = lib.held("Amber Field", 100).await;
    let removed = lib.held("Birch Lane", 101).await;
    lib.tracker.shut();
    let mut events = lib.world.bus.subscribe();
    lib.call("task_add", json!({"changes": set_uhd(&titles)}))
        .await;
    let worker = work(&lib.engine);
    let engine = lib.engine.clone();
    let running = tokio::spawn(async move { engine.run_tasks().await });
    assert_eq!(lib.searching().await, "Film 00");

    let asked = json!([
        {"kind": "file.move", "title_id": moved, "media_path_id": "archive"},
        {"kind": "title.remove", "title_id": removed},
    ]);
    lib.call("task_add", json!({"changes": asked})).await;
    lib.tracker.open();
    running.await.unwrap();
    worker.abort();

    let mut changes = Vec::new();
    while let Ok(logged) = events.try_recv() {
        let name = logged.event.name();
        if ["want_changed", "title_moved", "title_removed"].contains(&name) {
            changes.push(name);
        }
    }
    let mut expected = vec!["want_changed", "title_moved", "title_removed"];
    expected.extend(["want_changed"; 19]);
    assert_eq!(changes, expected);
    assert_eq!(lib.states().await, vec!["done"; 22]);
    for n in 0..20 {
        assert_eq!(lib.tracker.calls_for(&format!("Film {n:02}")), 2);
    }
}

/// #2736: the plan counts the searches Apply starts for a film with a Want and a held file
/// the new Profile wants better. Mutation: `profile_searches` judging under the old
/// Profile (no `set_title_in`): it plans 0.
#[tokio::test(start_paused = true)]
async fn the_plan_counts_the_search_apply_starts_for_a_held_film() {
    let lib = Lib::new();
    let title_id = lib.held("Amber Field", 0).await;
    let changes = set_uhd(&[title_id]);
    assert_eq!(lib.planned(&changes).await, [1]);

    lib.call("task_add", json!({"changes": changes})).await;
    let worker = work(&lib.engine);
    lib.engine.run_tasks().await;
    worker.abort();

    assert_eq!(lib.states().await, ["done"]);
    assert_eq!(lib.jobs().await, 1);
    assert_eq!(lib.tracker.calls_for("Amber Field"), 2);
}

/// A Title with no Want and no file: `title_set` refuses it.
async fn unasked(lib: &Lib) -> TitleId {
    (lib.world.store)
        .call(|c| {
            let heat = want::title_for(c, Kind::Film, "Heat", Some(1995), &ExternalIds::default());
            Ok(heat?.unwrap().0)
        })
        .await
        .unwrap()
}

/// #2744: the plan refuses a Profile change `title_set` refuses, in its words, and counts no
/// search. Under #2736 it planned no search and queued a Task that failed at its run.
/// Mutation: `profile_searches` answering 0 where `set_title` refuses: nothing is refused.
#[tokio::test(start_paused = true)]
async fn the_plan_refuses_what_title_set_refuses_in_its_words() {
    let lib = Lib::new();
    let title_id = unasked(&lib).await;
    let context = CallContext {
        caller: Caller::User(UserId::generate()),
    };
    let input = json!({"title_id": title_id, "profile_id": "uhd"});
    let refusal = lib
        .registry
        .call(context, "title_set", input)
        .await
        .unwrap_err();

    let changes = set_uhd(&[title_id]);
    let planned = (lib.call("task_add", json!({"changes": changes, "plan": true}))).await;

    let item = &planned["items"][0];
    assert_eq!(item["refused"], json!(refusal.message), "{planned}");
    assert_eq!(item["searches"], Value::Null, "{planned}");
}

/// #2744: such a change is not queued: `task_add` answers it refused and stores no Task, and
/// no search starts (BEHAVIORS 8.39). Mutation: as above: its Task is queued and fails.
#[tokio::test(start_paused = true)]
async fn a_profile_change_title_set_refuses_is_not_queued() {
    let lib = Lib::new();
    let title_id = unasked(&lib).await;

    let added = (lib.call("task_add", json!({"changes": set_uhd(&[title_id])}))).await;
    lib.engine.run_tasks().await;

    let item = &added["items"][0];
    assert!(
        item["refused"].as_str().unwrap().contains("want_add"),
        "{added}"
    );
    assert_eq!(item["task_ids"], json!([]), "{added}");
    assert!(lib.states().await.is_empty());
    assert_eq!(lib.jobs().await, 0);
}

/// #2744: a Task that starts to wait on its search reads Searching at the nudge it sends
/// then, not at the once-a-minute alive mark. No worker runs, so the search never ends.
/// Mutation: no nudge after `set_title`: Searching is first read at the alive mark.
#[tokio::test(start_paused = true)]
async fn a_task_waiting_on_its_search_reads_searching_before_its_alive_mark() {
    let lib = Lib::new();
    let title_id = lib.film("Amber Field", 0).await;
    lib.call("task_add", json!({"changes": set_uhd(&[title_id])}))
        .await;
    let mut nudges = lib.world.bus.subscribe_nudges();
    let engine = lib.engine.clone();
    let running = tokio::spawn(async move { engine.run_tasks().await });

    let searching = async {
        loop {
            if nudges.recv().await.unwrap() == Nudge::Task && lib.searching_now().await.is_some() {
                return;
            }
        }
    };
    let read = tokio::time::timeout(Duration::from_secs(59), searching).await;
    running.abort();
    assert!(
        read.is_ok(),
        "no nudge read Searching before the alive mark"
    );
}

/// #2757: turning Locked off for 3 held films whose 720p files meet no Level of `hd` plans
/// 3 searches and, through the queue, ends with 3, each Task Done once its search ended.
/// Locking them plans none.
/// Mutation: `locked_searches` answering 0: the plan says 0; the Locked change not waiting
/// for its search: the queue empties before every search went.
#[tokio::test(start_paused = true)]
async fn unlocking_3_titles_through_the_queue_ends_with_the_3_searches_planned() {
    let lib = Lib::new();
    let mut titles = Vec::new();
    for n in 0..3 {
        let title_id = lib.held_at(&format!("Film {n}"), n, "720p").await;
        lib.call("title_set", json!({"title_id": title_id, "locked": true}))
            .await;
        titles.push(title_id);
    }
    assert_eq!(lib.jobs().await, 0, "Locked searches nothing");
    let set = |locked: bool| -> Value {
        (titles.iter())
            .map(|title_id| json!({"kind": "title.set_locked", "title_id": title_id, "locked": locked}))
            .collect()
    };
    assert_eq!(lib.planned(&set(true)).await, vec![0; 3]);
    let unlock = set(false);
    assert_eq!(lib.planned(&unlock).await, vec![1; 3]);

    lib.call("task_add", json!({"changes": unlock})).await;
    let worker = work(&lib.engine);
    lib.engine.run_tasks().await;
    worker.abort();

    assert_eq!(lib.states().await, vec!["done"; 3]);
    assert_eq!(lib.jobs().await, 3, "the searches the plan counted");
    assert_eq!(lib.tracker.calls().len(), 6, "two calls a Title, all gone");
    for title_id in &titles {
        let got = lib.call("title_get", json!({"title_id": title_id})).await;
        assert_eq!(got["title"]["locked"], false);
    }
}

/// #2792: eight `title.search` Tasks under a Tracker's cap of 12 calls an hour, burst 1, the
/// most a call waits for at 5 minutes apart: each Task is done only once its search has, all
/// 16 calls went, one Title after another, and no hour holds more than 12. Mutations: the run
/// not waiting for its search: the queue empties with calls left; the cap not set: 16 calls
/// in the first hour.
#[tokio::test(start_paused = true)]
async fn title_searches_keep_a_trackers_hourly_cap() {
    let lib = Lib::new();
    let hourly = RateLimit {
        calls: Frequency::new(12, Span::hours(1)),
        burst: 1,
        quota: None,
    };
    let key = RateLimitKey::Indexer(IndexerId::new("tracker"));
    lib.tracker.http.set_rate_limit(&key, Some(hourly));
    let names: Vec<String> = (0..8).map(|n| format!("Film {n}")).collect();
    let mut titles = Vec::new();
    for (n, name) in names.iter().enumerate() {
        titles.push(lib.held(name, n).await);
    }
    assert_eq!(lib.engine.queue_searches(titles, OWN).await.unwrap(), 8);

    let worker = work(&lib.engine);
    lib.engine.run_tasks().await;
    worker.abort();

    assert_eq!(lib.states().await, vec!["done"; 8]);
    assert_eq!(*lib.tracker.refused.lock().unwrap(), Vec::<String>::new());
    let calls = lib.tracker.calls();
    assert_eq!(calls.len(), 16);
    let order: Vec<&str> = (calls.chunks(2))
        .map(|pair| {
            assert_eq!(pair[0].1, pair[1].1, "{calls:?}");
            pair[0].1.as_str()
        })
        .collect();
    assert_eq!(order, names);
    for (n, (at, _)) in calls.iter().enumerate() {
        let hour = *at + Duration::from_secs(60 * 60);
        let within = calls[n..].iter().take_while(|(then, _)| *then < hour);
        assert!(within.count() <= 12, "{calls:?}");
    }
}

/// #2792: a missing Locked film, a held one a person picked and a held one whose upgrade they
/// stopped get no `title.search`; a fourth gets one, and asking again while it waits queues no
/// second. Mutations: `search_once` without its Locked check: the Locked film is queued;
/// without `is_kept_as_is`: the picked and stopped ones are.
#[tokio::test(start_paused = true)]
async fn a_locked_a_picked_and_a_stopped_film_get_no_title_search_and_a_waiting_one_no_second() {
    let lib = Lib::new();
    let locked = lib.film("Amber Field", 0).await;
    lib.call("title_set", json!({"title_id": locked, "locked": true}))
        .await;
    let picked = lib.held("Birch Lane", 1).await;
    let stopped = lib.held("Cedar Point", 2).await;
    let ids = (picked.clone(), stopped.clone());
    (lib.world.store)
        .call(move |c| {
            want::set_picked(c, &[want::film_part(c, &ids.0)?], true)?;
            want::set_stopped(c, &[want::film_part(c, &ids.1)?], true)
        })
        .await
        .unwrap();
    let plain = lib.held("Dune Road", 3).await;
    let all = vec![locked, picked, stopped, plain.clone()];

    let searching = lib.engine.searching_titles(all.clone()).await.unwrap();
    assert_eq!(searching, [plain]);
    assert_eq!(lib.engine.queue_searches(searching, OWN).await.unwrap(), 1);
    assert_eq!(lib.engine.searching_titles(all).await.unwrap(), []);

    let worker = work(&lib.engine);
    lib.engine.run_tasks().await;
    worker.abort();
    assert_eq!(lib.states().await, ["done"]);
    let names = ["Amber Field", "Birch Lane", "Cedar Point", "Dune Road"];
    assert_eq!(names.map(|name| lib.tracker.calls_for(name)), [0, 0, 0, 2]);
}

/// #2933: "Tinker Comet"'s new Profile waits on a Tracker held shut.
/// The Tasks queued behind it for other Titles that start no search finish meanwhile: a
/// move, a removal and a lock. A second Profile change that searches waits for the search
/// lane, then both end once the Tracker answers. Mutation: `PLACES` 1: nothing behind
/// Tinker Comet finishes while it waits.
#[tokio::test(start_paused = true)]
async fn with_tinker_comet_waiting_on_a_paced_tracker_the_tasks_behind_it_finish() {
    let lib = Lib::new();
    let tinker_comet = lib.film("Tinker Comet", 0).await;
    let moved = lib.held("Amber Field", 1).await;
    let removed = lib.held("Birch Lane", 2).await;
    let locked = lib.held("Cedar Point", 3).await;
    let searched = lib.film("Dune Road", 4).await;
    lib.tracker.shut();
    let changes = json!([
        {"kind": "title.set_profile", "title_id": tinker_comet, "profile_id": "uhd"},
        {"kind": "file.move", "title_id": moved, "media_path_id": "archive"},
        {"kind": "title.remove", "title_id": removed},
        {"kind": "title.set_locked", "title_id": locked, "locked": true},
        {"kind": "title.set_profile", "title_id": searched, "profile_id": "uhd"},
    ]);
    lib.call("task_add", json!({"changes": changes})).await;
    let worker = work(&lib.engine);
    let engine = lib.engine.clone();
    let running = tokio::spawn(async move { engine.run_tasks().await });

    assert_eq!(lib.searching().await, "Tinker Comet");
    let behind = ["running", "done", "done", "done", "queued"];
    let finished = async {
        let mut every = tokio::time::interval(Duration::from_secs(1));
        while lib.states().await != behind {
            every.tick().await;
        }
    };
    let finished = tokio::time::timeout(Duration::from_secs(60), finished).await;
    assert!(finished.is_ok(), "{:?}", lib.states().await);
    assert_eq!(lib.tracker.calls(), [], "the Tracker is still shut");

    lib.tracker.open();
    running.await.unwrap();
    worker.abort();
    assert_eq!(lib.states().await, vec!["done"; 5]);
    for name in ["Tinker Comet", "Dune Road"] {
        assert_eq!(lib.tracker.calls_for(name), 2, "{name}");
    }
}
