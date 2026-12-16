//! BEHAVIORS.md 6.3: each `title_refresh` run looks every show up once, an ended one at most
//! once a week, and a refresh brings new episodes and changed air dates.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::{MetadataSource, ShowStatus, TitleMetadata, TitleQuery};
use std::time::Duration;

use bowerbird_core::{
    CallContext, Caller, ErrorKind, Event, ExternalIds, Kind, OperationError, PartState, Registry,
    Scope, WantState,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_wants::want;
use common::{ChangingSource, World, now, show};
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
    engine.refresh_titles_since(at).await.unwrap();
    engine.pace_at(at).await;
}

/// A running show is looked up once a run, every run, and takes the source's new episode
/// and changed air date. An ended one rests a week between lookups.
#[tokio::test(start_paused = true)]
async fn each_run_refreshes_a_running_show_and_an_ended_one_weekly() {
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

    let start = now();
    run(&engine, start).await;
    assert_eq!(
        (source.lookups(&running), source.lookups(&ended)),
        (1, 1),
        "the first run looks up both"
    );
    engine.pace_at(start + 3600).await;
    assert_eq!(
        (source.lookups(&running), source.lookups(&ended)),
        (1, 1),
        "once per run"
    );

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
        (7, 1),
        "the ended show rests a week"
    );
    assert_eq!(
        episodes(&world, &running_id).await,
        [
            (1, 1, "2025-03-01".to_owned()),
            (1, 2, "2099-04-01".to_owned()),
            (1, 3, "2099-04-08".to_owned()),
        ]
    );

    run(&engine, start + 7 * DAY).await;
    assert_eq!(
        (source.lookups(&running), source.lookups(&ended)),
        (8, 2),
        "a week on, the ended show too"
    );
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

/// #1537: `title_refresh` with no `title_id` answers as its refresh starts. A second call
/// while it runs is refused and starts nothing. Its `shows_refreshed` Event says how it went.
#[tokio::test(start_paused = true)]
async fn refreshing_every_show_answers_at_once_and_its_event_says_how_it_went() {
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
    let mut registry = Registry::default();
    bowerbird_metadata::register(
        &mut registry,
        &(gated.clone() as Arc<dyn MetadataSource>),
        &world.store,
        &world.bus,
        &world.library_config,
        &bowerbird_cache::Caches::new(world.dir.path().join("cache")),
        &bowerbird_wants::testing::served(),
        bowerbird_core::Mode::Active,
    )
    .unwrap();
    let context = || CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let mut events = world.bus.subscribe();

    let call = registry.call(context(), "title_refresh", json!({}));
    let started = tokio::time::timeout(Duration::from_secs(1), call)
        .await
        .expect("answers within a second, the refresh still going")
        .unwrap();
    assert_eq!(started, json!({"refreshed": [], "refreshing": 2}));

    gated.looking.notified().await;
    let again = registry.call(context(), "title_refresh", json!({}));
    let refused = again.await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict, "{refused:?}");

    gated.gate.add_permits(2);
    let ended = loop {
        let logged = events.recv().await.unwrap();
        if let Event::ShowsRefreshed { .. } = logged.event {
            break logged.event;
        }
    };
    let Event::ShowsRefreshed {
        refreshed,
        added,
        redated,
        failed,
        ..
    } = ended
    else {
        unreachable!()
    };
    assert_eq!((refreshed, added, redated), (1, 1, 0));
    let failed: Vec<&str> = failed.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(failed, ["Copper Street"]);
    assert_eq!(
        (source.lookups(&running), source.lookups(&dropped)),
        (1, 1),
        "the refused call looked nothing up"
    );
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
    run(&engine, now()).await;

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
    run(&engine, now() + DAY).await;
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
    let mut registry = Registry::default();
    bowerbird_metadata::register(
        &mut registry,
        &(source.clone() as Arc<dyn MetadataSource>),
        &world.store,
        &world.bus,
        &world.library_config,
        &bowerbird_cache::Caches::new(world.dir.path().join("cache")),
        &bowerbird_wants::testing::served(),
        bowerbird_core::Mode::Active,
    )
    .unwrap();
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

    let mut events = world.bus.subscribe();
    let every = registry.call(context(), "title_refresh", json!({}));
    every.await.unwrap();
    while !matches!(
        events.recv().await.unwrap().event,
        Event::ShowsRefreshed { .. }
    ) {}
    let plugins = Plugins {
        metadata_source: source.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    run(&engine, now()).await;
    assert_eq!(
        (source.lookups(&lanterns) - before, past()),
        (3, 1),
        "every show and the worker read the cache"
    );
}
