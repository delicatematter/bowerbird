//! A queued Profile change searches inside its Task: the Task ends once no search of
//! its Title runs, so searches leave one Title at a time through the Tracker's real Rate
//! limit, and a move or removal asked meanwhile runs next. The paused tokio clock is the
//! limiter's clock and the Tasks'.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(clippy::disallowed_methods, reason = "tests set up their own files")]

use crate::common;

use std::ops::Deref;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, TitleId, TokenId, UserId};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, ExternalIds, Frequency, Kind, Nudge, OperationError, PartState,
    Registry, Span,
};
use bowerbird_engine::{Engine, OWN};
use bowerbird_files::placer::FilePlacer;
use bowerbird_http::{HttpClient, RateLimit, RateLimitKey};
use bowerbird_wants::want;
use common::{Answering, Rig, World, levels};
use futures::FutureExt;
use serde_json::{Value, json};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::Instant;

fn tracker_key() -> RateLimitKey {
    RateLimitKey::Indexer(IndexerId::new("tracker"))
}

fn agent() -> CallContext {
    CallContext {
        caller: Caller::Token {
            user: UserId::generate(),
            token: TokenId::generate(),
        },
    }
}

/// When each call went, and for which Title.
type Calls = Arc<Mutex<Vec<(Instant, String)>>>;

/// A Tracker that asks by IMDb id, then by name, and finds nothing: two calls a Title. Each
/// call first takes its turn at the real limiter, at the default 10 a minute, burst 5.
struct Limited {
    indexer: Arc<Answering>,
    http: HttpClient,
    calls: Calls,
    refused: Arc<Mutex<Vec<String>>>,
    /// A search waits here, before its turn, while the gate is shut.
    gate: watch::Sender<bool>,
}

impl Limited {
    fn new() -> Self {
        let feed = Arc::new(FakeFeed {
            by_id: Some(Vec::new()),
            ..FakeFeed::default()
        });
        let http = HttpClient::new().unwrap();
        let gate = watch::channel(true).0;
        let (calls, refused) = (Calls::default(), Arc::<Mutex<Vec<String>>>::default());
        let (limiter, opens) = (http.clone(), gate.clone());
        let (called, turned_away) = (Arc::clone(&calls), Arc::clone(&refused));
        let indexer = Answering::over(feed, move |query| {
            let (http, mut open, name) = (limiter.clone(), opens.subscribe(), query.name.clone());
            let (called, turned_away) = (Arc::clone(&called), Arc::clone(&turned_away));
            async move {
                let _ = open.wait_for(|open| *open).await;
                if let Err(error) = http.turn(&tracker_key()).await {
                    turned_away.lock().unwrap().push(error.to_string());
                    let kind = ErrorKind::Unavailable;
                    return Err(OperationError::new(kind, error.to_string()));
                }
                called.lock().unwrap().push((Instant::now(), name));
                Ok(Vec::new())
            }
            .boxed()
        });
        Self {
            indexer,
            http,
            calls,
            refused,
            gate,
        }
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

struct Lib {
    rig: Rig,
    tracker: Limited,
    registry: Registry,
}

impl Deref for Lib {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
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
        let profiles = json!({ "hd": levels(&["1080p"]), "uhd": levels(&["2160p"]) });
        let rig = Rig::with(world, profiles, |plugins| {
            plugins.placer = Arc::new(FilePlacer);
            plugins.indexers = common::indexers(vec![("tracker", tracker.indexer.clone())]);
        });
        let registry = rig.registry();
        Self {
            rig,
            tracker,
            registry,
        }
    }

    /// A missing film under `hd`, with IMDb id `n`.
    async fn film(&self, name: &str, n: usize) -> TitleId {
        let missing = PartState::Missing;
        let (want, _) = self.matched_film(name, 2019, "hd", missing, None).await;
        let (title_id, imdb) = (want.title.id.clone(), format!("tt{n:07}"));
        self.store
            .call(move |c| {
                c.execute(
                    "UPDATE title SET body = json_set(body, '$.ids.imdb_id', ?2) WHERE id = ?1",
                    (&title_id, imdb),
                )?;
                Ok(())
            })
            .await
            .unwrap();
        want.title.id
    }

    /// A film with IMDb id `n`, held in `films` at 1080p, which meets `hd`: so `uhd` searches it.
    async fn held(&self, name: &str, n: usize) -> TitleId {
        self.held_at(name, n, "1080p").await
    }

    /// A film with IMDb id `n` under `hd`, held in `films` at `resolution`.
    async fn held_at(&self, name: &str, n: usize, resolution: &'static str) -> TitleId {
        let title_id = self.film(name, n).await;
        let file = format!("{name} (2019)/{name} (2019).mkv");
        let path = self.path(format!("films/{file}"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, name.as_bytes()).unwrap();
        let id = title_id.clone();
        (self.store)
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
        common::call(&self.registry, name, input).await
    }

    /// The newest run's Tasks' states, in the order queued.
    async fn states(&self) -> Vec<String> {
        let listed = self.call("task_list", json!({})).await;
        (common::queue_order(&listed).iter())
            .map(|task| task["state"].as_str().unwrap().to_owned())
            .collect()
    }
}

/// The worker's rounds, one each `seconds`; `Engine::start` runs one a second.
fn work(engine: &Engine, seconds: u64) -> JoinHandle<()> {
    let engine = engine.clone();
    tokio::spawn(async move {
        let mut every = tokio::time::interval(Duration::from_secs(seconds));
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            engine.tick().await.unwrap();
        }
    })
}

impl Lib {
    /// Runs every queued Task to its end, the worker beside it.
    async fn run_queue(&self) {
        let worker = work(&self.engine, 1);
        self.engine.run_tasks().await;
        worker.abort();
    }
}

fn set_uhd(titles: &[TitleId]) -> Value {
    (titles.iter())
        .map(|title_id| json!({"kind": "title.set_profile", "title_id": title_id, "profile_id": "uhd"}))
        .collect()
}

/// A Profile change over 30 Titles plans 30 searches and starts 30. Every Task
/// is Done only once its Title's search has ended: when the queue is empty, all 60 calls
/// went, two per Title, and no 60 seconds hold more than the 14 calls 10 a minute with a
/// burst of 5 lets go.
#[tokio::test(start_paused = true)]
async fn a_profile_change_over_many_titles_searches_each_within_the_rate_limit() {
    let lib = Lib::new();
    let mut titles = Vec::new();
    let names: Vec<String> = (0..30).map(|n| format!("Film {n:03}")).collect();
    for (n, name) in names.iter().enumerate() {
        titles.push(lib.film(name, n).await);
    }
    let changes = set_uhd(&titles);
    assert_eq!(lib.planned(&changes).await, vec![1; 30]);
    assert!(lib.states().await.is_empty(), "a plan queues nothing");

    lib.call("task_add", json!({"changes": changes, "search": true}))
        .await;
    lib.run_queue().await;

    assert_eq!(lib.states().await, vec!["done"; 30]);
    assert_eq!(lib.jobs_made().await, 30, "the searches the plan counted");
    assert!(lib.tracker.refused.lock().unwrap().is_empty());
    let calls = lib.tracker.calls();
    assert_eq!(calls.len(), 60, "{calls:?}");
    for name in &names {
        assert_eq!(lib.tracker.calls_for(name), 2, "{name}");
    }
    for (n, (at, _)) in calls.iter().enumerate() {
        let minute = *at + Duration::from_secs(60);
        let within = calls[n..].iter().take_while(|(then, _)| *then < minute);
        assert!(within.count() <= 14, "{calls:?}");
    }
}

/// A Task that waits for its search reads Searching at the nudge it sends then, not at
/// the once-a-minute alive mark. A restart while it waits queues it again; its run
/// again starts no second search and waits for the first. Each Title is searched once.
#[tokio::test(start_paused = true)]
async fn a_restart_mid_search_runs_the_task_again_and_loses_no_search() {
    let mut lib = Lib::new();
    let names = ["Amber Field", "Birch Lane", "Cedar Point"];
    let mut titles = Vec::new();
    for (n, name) in names.iter().enumerate() {
        titles.push(lib.film(name, n).await);
    }
    lib.call(
        "task_add",
        json!({"changes": set_uhd(&titles), "search": true}),
    )
    .await;
    let mut nudges = lib.bus.subscribe_nudges();
    let first = lib.engine.clone();
    // No worker runs, so the search does not end.
    let running = tokio::spawn(async move { first.run_tasks().await });
    let searching = async {
        loop {
            if nudges.recv().await.unwrap() == Nudge::Task
                && let Some(task) = lib.searching_now().await
            {
                return task["name"].clone();
            }
        }
    };
    let read = tokio::time::timeout(Duration::from_secs(59), searching).await;
    running.abort();
    // The three search at once, so any may be first.
    let read = read.expect("before the alive mark");
    assert!(names.iter().any(|name| read == *name), "{read}");

    lib.rig.restart();
    lib.engine.requeue_cut_short_tasks().await;
    lib.run_queue().await;
    assert_eq!(lib.states().await, ["done"; 3], "after the restart");
    assert_eq!(lib.jobs_made().await, 3, "after the restart");
    for name in names {
        assert_eq!(lib.tracker.calls_for(name), 2, "{name}");
    }
}

/// `title_set_profile` for one Title is no Task: it starts its search at once and answers
/// before it runs.
#[tokio::test(start_paused = true)]
async fn title_set_profile_searches_at_once_outside_the_queue() {
    let lib = Lib::new();
    let title_id = lib.film("Amber Field", 0).await;

    let set = lib
        .call(
            "title_set_profile",
            json!({"title_id": title_id, "profile_id": "uhd"}),
        )
        .await;

    assert_eq!(set["searching"], true, "{set}");
    assert!(lib.states().await.is_empty());
    lib.engine.tick().await.unwrap();
    assert_eq!(lib.tracker.calls_for("Amber Field"), 2);
}

/// A move and a removal asked while the first of 20 Profile changes search run next,
/// in the place searches leave free, before the other 17.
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
    let mut events = lib.bus.subscribe();
    lib.call(
        "task_add",
        json!({"changes": set_uhd(&titles), "search": true}),
    )
    .await;
    let worker = work(&lib.engine, 1);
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
        if ["title.profile_updated", "title.moved", "title.removed"].contains(&name) {
            changes.push(name);
        }
    }
    let mut expected = vec!["title.profile_updated"; 3];
    expected.extend(["title.moved", "title.removed"]);
    expected.extend(["title.profile_updated"; 17]);
    assert_eq!(changes, expected);
    assert_eq!(lib.states().await, vec!["done"; 22]);
    for n in 0..20 {
        assert_eq!(lib.tracker.calls_for(&format!("Film {n:02}")), 2);
    }
}

/// The plan counts the searches Apply starts for a film with a Want and a held file
/// the new Profile wants better.
#[tokio::test(start_paused = true)]
async fn the_plan_counts_the_search_apply_starts_for_a_held_film() {
    let lib = Lib::new();
    let title_id = lib.held("Amber Field", 0).await;
    let changes = set_uhd(&[title_id]);
    assert_eq!(lib.planned(&changes).await, [1]);

    lib.call("task_add", json!({"changes": changes, "search": true}))
        .await;
    lib.run_queue().await;

    assert_eq!(lib.states().await, ["done"]);
    assert_eq!(lib.jobs_made().await, 1);
    assert_eq!(lib.tracker.calls_for("Amber Field"), 2);
}

/// BEHAVIORS 8.40: the switch off, a Profile change and an unlock of many films change them and
/// search nothing, then or in the day after.
#[tokio::test(start_paused = true)]
async fn a_change_of_many_titles_with_its_searches_off_searches_nothing() {
    let lib = Lib::new();
    let profiled = lib.held("Amber Field", 0).await;
    let unlocked = lib.held_at("Birch Lane", 1, "720p").await;
    let lock = json!({"title_id": unlocked, "locked": true});
    lib.call("title_update", lock).await;
    let changes = json!([
        {"kind": "title.set_profile", "title_id": profiled, "profile_id": "uhd"},
        {"kind": "title.set_locked", "title_id": unlocked, "locked": false},
    ]);
    assert_eq!(lib.planned(&changes).await, [1, 1]);

    let off = json!({"changes": changes, "search": false});
    lib.call("task_add", off).await;
    lib.run_queue().await;

    assert_eq!(lib.states().await, ["done"; 2]);
    let title = |title_id: TitleId| {
        let lib = &lib;
        async move { lib.call("title_read", json!({"title_id": title_id})).await["title"].clone() }
    };
    assert_eq!(title(profiled).await["profile_id"], "uhd");
    assert_eq!(title(unlocked).await["locked"], false);
    let start = common::now();
    for at in (0..common::DAY).step_by(common::LOOK) {
        lib.pace(start + at).await;
    }
    assert_eq!(lib.jobs_made().await, 0);
    assert_eq!(lib.tracker.calls().len(), 0);
}

/// An agent's change of many films starts no search: it may not ask for one, and without it the
/// change is made and nothing is searched.
#[tokio::test(start_paused = true)]
async fn an_agents_change_of_many_titles_starts_no_search() {
    let lib = Lib::new();
    let title_id = lib.held("Amber Field", 0).await;
    let ask = |search: bool| {
        let changes = set_uhd(std::slice::from_ref(&title_id));
        let input = json!({"changes": changes, "search": search});
        lib.registry.call(agent(), "task_add", input)
    };
    let refused = ask(true).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Forbidden);
    assert!(lib.states().await.is_empty(), "nothing queued");

    ask(false).await.unwrap();
    lib.run_queue().await;
    assert_eq!(lib.states().await, ["done"]);
    assert_eq!(lib.jobs_made().await, 0);
}

/// Organize's Search: each film that is missing, or whose file a better Release may replace, is
/// searched once. A Locked one with its file is refused, and so is one waiting already. A plan queues nothing, and neither does a list
/// without `search` or an agent's.
#[tokio::test(start_paused = true)]
async fn a_search_of_many_titles_searches_each_once_and_only_for_a_person() {
    let lib = Lib::new();
    let met = lib.held("Amber Field", 0).await;
    let below = lib.held_at("Birch Lane", 1, "720p").await;
    let locked = lib.held_at("Cedar Point", 2, "720p").await;
    lib.call("title_update", json!({"title_id": locked, "locked": true}))
        .await;
    let missing = lib.film("Dune Road", 3).await;
    lib.call("title_update", json!({"title_id": missing, "locked": true}))
        .await;
    let changes: Vec<Value> = [met, below, locked, missing]
        .map(|title_id| json!({"kind": "title.search", "title_id": title_id}))
        .into();
    let refusals = |answer: &Value| -> Vec<Value> {
        let items = answer["items"].as_array().unwrap().iter();
        items.map(|item| item["refused"].clone()).collect()
    };
    let left_out = [Value::Null, Value::Null, json!("Locked"), Value::Null];

    let plan = json!({"changes": changes, "plan": true});
    let planned = lib.call("task_add", plan).await;
    assert_eq!(refusals(&planned), left_out, "{planned}");
    assert_eq!(planned["items"][0]["searches"], 1, "{planned}");

    for (search, why) in [
        (true, ErrorKind::Forbidden),
        (false, ErrorKind::InvalidInput),
    ] {
        let input = json!({"changes": changes, "search": search});
        let refused = lib.registry.call(agent(), "task_add", input).await;
        assert_eq!(refused.unwrap_err().kind, why, "search {search}");
    }
    assert!(lib.states().await.is_empty(), "nothing queued so far");

    let ask = json!({"changes": changes, "search": true});
    let added = lib.call("task_add", ask.clone()).await;
    assert_eq!(refusals(&added), left_out, "{added}");
    let again = lib.call("task_add", ask).await;
    let queued = json!("queued already");
    let refused = [queued.clone(), queued.clone(), json!("Locked"), queued];
    assert_eq!(refusals(&again), refused);

    lib.run_queue().await;
    assert_eq!(lib.states().await, ["done"; 3]);
    assert_eq!(lib.tracker.calls().len(), 6, "two calls a film");
    assert_eq!(lib.tracker.calls_for("Cedar Point"), 0);
}

/// A Profile change `title_set_profile` refuses, here for a Title with no Want and no file. The
/// plan refuses it in the same words and counts no search. An older build planned no search
/// and queued a Task that failed at its run. Asked for, it is answered refused, no Task is
/// stored and no search starts (BEHAVIORS 8.39).
#[tokio::test(start_paused = true)]
async fn the_plan_and_the_queue_refuse_what_title_set_profile_refuses_in_its_words() {
    let lib = Lib::new();
    let heat = lib.store.call(|c| {
        let heat = want::title_for(c, Kind::Film, "Heat", Some(1995), &ExternalIds::default());
        Ok(heat?.unwrap().0)
    });
    let title_id = heat.await.unwrap();
    let input = json!({"title_id": title_id, "profile_id": "uhd"});
    let refusal = common::try_call(&lib.registry, "title_set_profile", input).await;
    let refusal = refusal.unwrap_err().message;
    assert!(
        refusal.contains("title_create"),
        "title_set_profile: {refusal}"
    );

    let changes = set_uhd(&[title_id]);
    let planned = (lib.call("task_add", json!({"changes": changes, "plan": true}))).await;
    let item = &planned["items"][0];
    assert_eq!(item["refused"], refusal, "planned: {planned}");
    assert_eq!(item["searches"], Value::Null, "planned: {planned}");

    let added = lib
        .call("task_add", json!({"changes": changes, "search": true}))
        .await;
    lib.engine.run_tasks().await;
    let item = &added["items"][0];
    assert_eq!(item["refused"], refusal, "asked: {added}");
    assert_eq!(item["task_ids"], json!([]), "asked: {added}");
    assert!(lib.states().await.is_empty(), "asked: no Task");
    assert_eq!(lib.jobs_made().await, 0, "asked: no search");
}

/// Turning Locked off for 3 held films whose 720p files meet no Level of `hd` plans
/// 3 searches and, through the queue, ends with 3, each Task Done once its search ended.
/// Locking them plans none.
#[tokio::test(start_paused = true)]
async fn unlocking_3_titles_through_the_queue_ends_with_the_3_searches_planned() {
    let lib = Lib::new();
    let mut titles = Vec::new();
    for n in 0..3 {
        let title_id = lib.held_at(&format!("Film {n}"), n, "720p").await;
        lib.call(
            "title_update",
            json!({"title_id": title_id, "locked": true}),
        )
        .await;
        titles.push(title_id);
    }
    assert_eq!(lib.jobs_made().await, 0, "Locked searches nothing");
    let set = |locked: bool| -> Value {
        (titles.iter())
            .map(|title_id| json!({"kind": "title.set_locked", "title_id": title_id, "locked": locked}))
            .collect()
    };
    assert_eq!(lib.planned(&set(true)).await, vec![0; 3]);
    let unlock = set(false);
    assert_eq!(lib.planned(&unlock).await, vec![1; 3]);

    lib.call("task_add", json!({"changes": unlock, "search": true}))
        .await;
    lib.run_queue().await;

    assert_eq!(lib.states().await, vec!["done"; 3]);
    assert_eq!(lib.jobs_made().await, 3, "the searches the plan counted");
    assert_eq!(lib.tracker.calls().len(), 6, "two calls a Title, all gone");
    for title_id in &titles {
        let got = lib.call("title_read", json!({"title_id": title_id})).await;
        assert_eq!(got["title"]["locked"], false);
    }
}

/// Eight `title.search` Tasks under a Tracker's cap of 12 calls an hour, burst 1, the
/// most a call waits for at 5 minutes apart: each Task is done only once its search has, all
/// 16 calls went, two a Title, and no hour holds more than 12.
#[tokio::test(start_paused = true)]
async fn title_searches_keep_a_trackers_hourly_cap() {
    let lib = Lib::new();
    let hourly = RateLimit {
        calls: Frequency::new(12, Span::hours(1)),
        at_once: 1,
        daily: None,
    };
    lib.tracker
        .http
        .set_rate_limit(&tracker_key(), Some(hourly));
    let names: Vec<String> = (0..8).map(|n| format!("Film {n}")).collect();
    let mut titles = Vec::new();
    for (n, name) in names.iter().enumerate() {
        titles.push(lib.held(name, n).await);
    }
    assert_eq!(lib.engine.queue_searches(titles, OWN).await.unwrap(), 8);

    // The limiter sets the pace, not the rounds.
    let worker = work(&lib.engine, 15);
    lib.engine.run_tasks().await;
    worker.abort();

    assert_eq!(lib.states().await, vec!["done"; 8]);
    assert_eq!(*lib.tracker.refused.lock().unwrap(), Vec::<String>::new());
    let calls = lib.tracker.calls();
    assert_eq!(calls.len(), 16);
    for name in &names {
        assert_eq!(lib.tracker.calls_for(name), 2, "{calls:?}");
    }
    for (n, (at, _)) in calls.iter().enumerate() {
        let hour = *at + Duration::from_secs(60 * 60);
        let within = calls[n..].iter().take_while(|(then, _)| *then < hour);
        assert!(within.count() <= 12, "{calls:?}");
    }
}

/// A held Locked film and a held one a person picked get no `title.search`; a third
/// gets one, and asking again while it waits queues no second.
#[tokio::test(start_paused = true)]
async fn a_held_locked_and_a_picked_film_get_no_title_search_and_a_waiting_one_no_second() {
    let lib = Lib::new();
    let locked = lib.held("Amber Field", 0).await;
    lib.call("title_update", json!({"title_id": locked, "locked": true}))
        .await;
    let picked = lib.held("Birch Lane", 1).await;
    let id = picked.clone();
    (lib.store)
        .call(move |c| want::set_picked(c, &[want::film_part(c, &id)?], true))
        .await
        .unwrap();
    let plain = lib.held("Dune Road", 2).await;
    let all = vec![locked, picked, plain.clone()];

    let searching = lib.engine.searching_titles(all.clone()).await.unwrap();
    assert_eq!(searching, [plain]);
    assert_eq!(lib.engine.queue_searches(searching, OWN).await.unwrap(), 1);
    assert_eq!(lib.engine.searching_titles(all).await.unwrap(), []);

    lib.run_queue().await;
    assert_eq!(lib.states().await, ["done"]);
    let names = ["Amber Field", "Birch Lane", "Dune Road"];
    assert_eq!(names.map(|name| lib.tracker.calls_for(name)), [0, 0, 2]);
}

/// "Tinker Comet"'s new Profile waits on a Tracker held shut.
/// The Tasks queued behind it for other Titles that start no search finish meanwhile: a
/// move, a removal and a lock. A second Profile change that searches runs beside it,
/// and both end once the Tracker answers.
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
    lib.call("task_add", json!({"changes": changes, "search": true}))
        .await;
    let worker = work(&lib.engine, 1);
    let engine = lib.engine.clone();
    let running = tokio::spawn(async move { engine.run_tasks().await });

    assert_eq!(lib.searching().await, "Tinker Comet");
    let behind = ["running", "done", "done", "done", "running"];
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
