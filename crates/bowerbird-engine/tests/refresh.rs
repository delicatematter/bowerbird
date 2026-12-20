//! BEHAVIORS.md 6.3: `title_refresh` runs look a show with more to come up about weekly, an
//! ended one only by age, and a refresh brings new episodes and changed air dates.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::{MetadataSource, ShowStatus, TitleMetadata, TitleQuery};

use bowerbird_core::{
    CallContext, Caller, ErrorKind, ExternalIds, Kind, Limit, Offset, OperationError, PartState,
    Registry, Scope, WantState,
};
use bowerbird_engine::{Engine, Plugins, TaskState};
use bowerbird_wants::want;
use common::{ChangingSource, WEEK, World, now, show};
use futures::FutureExt as _;
use futures::future::{self, BoxFuture};
use serde_json::json;

const DAY: i64 = 86_400;

/// Each episode's `(season, number, air date)`.
async fn episodes(world: &World, title_id: &TitleId) -> Vec<(u32, u32, String)> {
    let title_id = title_id.clone();
    let parts = world.store.call(move |c| want::parts(c, &title_id));
    let mut episodes: Vec<_> = (parts.await.unwrap().into_iter())
        .map(|p| {
            let air = p.release_dates.air.unwrap_or_default();
            (p.season.unwrap(), p.number.unwrap(), air)
        })
        .collect();
    episodes.sort();
    episodes
}

/// The `title_refresh` run started at `at`, and the worker's pace at `at`.
async fn run(engine: &Engine, at: i64) {
    engine.refresh_titles_since(at, false).await.unwrap();
    engine.pace_at(at).await;
}

/// #2245: a running show with more to come is looked up once a week, and takes the
/// source's new episode and changed air date. An ended one, every episode out, is looked
/// up only by age.
#[tokio::test(start_paused = true)]
async fn each_run_refreshes_a_show_with_more_to_come_weekly_and_an_ended_one_by_age() {
    let world = World::new();
    let source = Arc::new(ChangingSource::default());
    let running = show(
        "Paper Lanterns",
        900_101,
        ShowStatus::Continuing,
        &[(1, 1, "2025-03-01"), (1, 2, "2099-05-01")],
    );
    let ended = show(
        "Copper Street",
        900_102,
        ShowStatus::Ended,
        &[(1, 1, "2019-01-01")],
    );
    source.set(running.clone());
    source.set(ended.clone());
    let running_id = world.wanted_show(&running, "any").await;
    world.wanted_show(&ended, "any").await;
    let plugins = Plugins {
        metadata_source: source.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);

    let start = now() + WEEK;
    run(&engine, start).await;
    assert_eq!(
        (source.lookups(&running), source.lookups(&ended)),
        (1, 0),
        "the first run a week after the match looks up the running show"
    );
    engine.pace_at(start + 3600).await;
    assert_eq!(source.lookups(&running), 1, "once per run");

    // The source moves S01E02 earlier and announces S01E03.
    let changed = show(
        "Paper Lanterns",
        900_101,
        ShowStatus::Continuing,
        &[
            (1, 1, "2025-03-01"),
            (1, 2, "2099-04-01"),
            (1, 3, "2099-04-08"),
        ],
    );
    source.set(changed);
    for day in 1..7 {
        run(&engine, start + day * DAY).await;
    }
    assert_eq!(
        (source.lookups(&running), source.lookups(&ended)),
        (1, 0),
        "it rests a week"
    );

    run(&engine, start + 7 * DAY).await;
    assert_eq!(
        (source.lookups(&running), source.lookups(&ended)),
        (2, 0),
        "a week on"
    );
    assert_eq!(
        episodes(&world, &running_id).await,
        [
            (1, 1, "2025-03-01".to_owned()),
            (1, 2, "2099-04-01".to_owned()),
            (1, 3, "2099-04-08".to_owned()),
        ]
    );
}

/// #2260: a match is a lookup, and its stored time outlives the process. Neither a run right
/// after the match nor a restart looks the show up before its week's rest is over.
#[tokio::test(start_paused = true)]
async fn a_match_starts_the_rest_and_a_restart_keeps_it() {
    let world = World::new();
    let source = Arc::new(ChangingSource::default());
    let running = show(
        "Paper Lanterns",
        900_103,
        ShowStatus::Continuing,
        &[(1, 1, "2025-03-01"), (1, 2, "2099-05-01")],
    );
    source.set(running.clone());
    world.wanted_show(&running, "any").await;
    let start = now();
    let plugins = || Plugins {
        metadata_source: source.clone(),
        ..world.plugins()
    };

    let before = world.engine(world.settings(), plugins());
    run(&before, start).await;
    assert_eq!(source.lookups(&running), 0, "just matched");

    let after = world.engine(world.settings(), plugins());
    run(&after, start + DAY).await;
    assert_eq!(source.lookups(&running), 0, "a restart owes no lookup");

    run(&after, start + WEEK).await;
    assert_eq!(source.lookups(&running), 1, "a week after the match");
}

/// [`ChangingSource`]'s shows, each lookup held until the test lets it go. A show the source no
/// longer has is not found.
struct Gated {
    source: Arc<ChangingSource>,
    looking: tokio::sync::Notify,
    gate: tokio::sync::Semaphore,
}

impl MetadataSource for Gated {
    fn search<'a>(
        &'a self,
        _query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        future::ready(Ok(Vec::new())).boxed()
    }

    fn lookup<'a>(
        &'a self,
        _kind: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        async move {
            self.looking.notify_one();
            let _open = self.gate.acquire().await;
            let id = ids.tmdb_id.unwrap();
            *self.source.lookups.lock().unwrap().entry(id).or_default() += 1;
            let found = self.source.titles.lock().unwrap().get(&id).cloned();
            found.ok_or_else(|| OperationError::new(ErrorKind::NotFound, "no such show"))
        }
        .boxed()
    }

    fn requests_sent(&self) -> u64 {
        0
    }
}

/// The engine's Tasks, each with its state, kind, Title name and reason.
async fn tasks(engine: &Engine) -> Vec<(TaskState, String, String, Option<String>)> {
    let listed = engine.list_tasks(Offset::default(), Limit::default(), false);
    (listed.await.unwrap().page.items.into_iter())
        .map(|task| (task.state, task.change.kind, task.name, task.reason))
        .collect()
}

/// `title_refresh` with the engine's Task queue behind it.
fn refreshing(world: &World, source: Arc<dyn MetadataSource>, engine: &Engine) -> Registry {
    let mut registry = Registry::default();
    bowerbird_metadata::register(
        &mut registry,
        &source,
        &world.store,
        &world.bus,
        &world.library_config,
        &bowerbird_http::cache::Caches::new(world.dir.path().join("cache")),
        &bowerbird_wants::testing::served(),
        bowerbird_core::Mode::Active,
        &engine.refresh_queue_of(),
    )
    .unwrap();
    registry
}

/// #1537, #2690: `title_refresh` with no `title_id` queues a `title.refresh` Task per show
/// and answers before any runs. A second call while they wait queues none twice. Each Task
/// ends Done, or Failed with why. Mutation: `queue` without `kind_has_task`: the second call
/// queues 2 more.
#[tokio::test(start_paused = true)]
async fn refreshing_every_show_queues_a_task_per_show_and_each_says_how_it_went() {
    let world = World::new();
    let source = Arc::new(ChangingSource::default());
    let running = show(
        "Paper Lanterns",
        900_101,
        ShowStatus::Continuing,
        &[(1, 1, "2025-03-01")],
    );
    let dropped = show(
        "Copper Street",
        900_102,
        ShowStatus::Ended,
        &[(1, 1, "2019-01-01")],
    );
    source.set(running.clone());
    source.set(dropped.clone());
    let running_id = world.wanted_show(&running, "any").await;
    world.wanted_show(&dropped, "any").await;
    source.titles.lock().unwrap().remove(&900_102);
    source.set(show(
        "Paper Lanterns",
        900_101,
        ShowStatus::Continuing,
        &[(1, 1, "2025-03-01"), (1, 2, "2099-05-01")],
    ));
    let gated = Arc::new(Gated {
        source: source.clone(),
        looking: tokio::sync::Notify::new(),
        gate: tokio::sync::Semaphore::new(0),
    });
    let plugins = Plugins {
        metadata_source: gated.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let registry = refreshing(&world, gated.clone(), &engine);
    let context = || CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };

    let started = registry.call(context(), "title_refresh", json!({})).await;
    assert_eq!(started.unwrap(), json!({"refreshed": [], "refreshing": 2}));
    let again = registry.call(context(), "title_refresh", json!({})).await;
    assert_eq!(again.unwrap(), json!({"refreshed": [], "refreshing": 0}));
    assert_eq!(
        source.lookups(&running),
        0,
        "nothing looked up before a Task runs"
    );

    gated.gate.add_permits(2);
    engine.run_tasks().await;

    let refresh = || "title.refresh".to_owned();
    let mut ended = tasks(&engine).await;
    ended.sort_by(|a, b| a.2.cmp(&b.2));
    assert_eq!(
        ended,
        [
            (
                TaskState::Failed,
                refresh(),
                "Copper Street".into(),
                Some("no such show".into())
            ),
            (TaskState::Done, refresh(), "Paper Lanterns".into(), None),
        ]
    );
    assert_eq!((source.lookups(&running), source.lookups(&dropped)), (1, 1));
    assert_eq!(
        episodes(&world, &running_id).await,
        [
            (1, 1, "2025-03-01".to_owned()),
            (1, 2, "2099-05-01".to_owned()),
        ]
    );
}

/// BEHAVIORS.md 6.12: a whole-show Want with `future` off, matched while the source listed no
/// episode, takes the episodes it lists later.
#[tokio::test(start_paused = true)]
async fn a_whole_show_matched_before_any_episode_takes_the_first_ones_listed() {
    let world = World::new();
    let source = Arc::new(ChangingSource::default());
    let empty = show("Tin Harbor", 900_131, ShowStatus::Continuing, &[]);
    source.set(empty.clone());
    let whole_only = Scope {
        future: false,
        ..Scope::default()
    };
    let title_id = world.wanted_show_scoped(&empty, "any", whole_only).await;
    let plugins = Plugins {
        metadata_source: source.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);

    source.set(show(
        "Tin Harbor",
        900_131,
        ShowStatus::Continuing,
        &[
            (0, 1, "2025-02-01"),
            (1, 1, "2025-03-01"),
            (1, 2, "2099-05-01"),
        ],
    ));
    run(&engine, now() + WEEK).await;

    let id = title_id.clone();
    let (want, parts) = (world.store)
        .call(move |c| Ok((want::of_title(c, &id)?, want::parts(c, &id)?)))
        .await
        .unwrap();
    let mut states: Vec<_> = (parts.iter())
        .map(|p| (p.season.unwrap(), p.number.unwrap(), p.state))
        .collect();
    states.sort_by_key(|&(season, number, _)| (season, number));
    assert_eq!(
        states,
        [
            (0, 1, PartState::Skipped),
            (1, 1, PartState::Missing),
            (1, 2, PartState::Unreleased),
        ],
        "the first episodes join; a special stays out"
    );
    assert_ne!(want.unwrap().state, WantState::Available, "not done");

    // Once it lists episodes, `future` decides again.
    source.set(show(
        "Tin Harbor",
        900_131,
        ShowStatus::Continuing,
        &[
            (0, 1, "2025-02-01"),
            (1, 1, "2025-03-01"),
            (1, 2, "2099-05-01"),
            (1, 3, "2099-05-08"),
        ],
    ));
    run(&engine, now() + 2 * WEEK).await;
    let id = title_id.clone();
    let parts = world
        .store
        .call(move |c| want::parts(c, &id))
        .await
        .unwrap();
    let third = parts.iter().find(|p| p.number == Some(3)).unwrap();
    assert_eq!(third.state, PartState::Skipped, "announced later");
}

/// #1776: a person's `title_refresh` of one Title asks the source past its File cache, once.
/// A refresh of every show and a worker run with no feed release the show does not list
/// still read the cache.
#[tokio::test(start_paused = true)]
async fn refreshing_one_title_asks_past_the_cache_once_and_every_show_does_not() {
    let world = World::new();
    let source = Arc::new(ChangingSource::default());
    let lanterns = show(
        "Paper Lanterns",
        900_141,
        ShowStatus::Continuing,
        &[(1, 1, "2025-03-01")],
    );
    source.set(lanterns.clone());
    let title_id = world.wanted_show(&lanterns, "any").await;
    source.set(show(
        "Paper Lanterns",
        900_141,
        ShowStatus::Continuing,
        &[(1, 1, "2025-03-01"), (2, 1, "2099-05-01")],
    ));
    let plugins = Plugins {
        metadata_source: source.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let registry = refreshing(&world, source.clone(), &engine);
    let context = || CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let past = || source.past_the_cache.load(Ordering::Relaxed);
    let before = source.lookups(&lanterns);

    let input = json!({"title_id": title_id});
    registry
        .call(context(), "title_refresh", input)
        .await
        .unwrap();
    assert_eq!(
        (source.lookups(&lanterns) - before, past()),
        (1, 1),
        "one lookup, past the cache"
    );
    assert_eq!(
        episodes(&world, &title_id).await,
        [
            (1, 1, "2025-03-01".to_owned()),
            (2, 1, "2099-05-01".to_owned()),
        ]
    );

    let every = registry.call(context(), "title_refresh", json!({}));
    every.await.unwrap();
    engine.run_tasks().await;
    run(&engine, now() + WEEK).await;
    assert_eq!(
        (source.lookups(&lanterns) - before, past()),
        (3, 1),
        "every show and the worker read the cache"
    );
}
