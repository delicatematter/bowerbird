//! BEHAVIORS.md 3.10 and 4.10 (#1660): a Job chooses only a Release whose Tracker is on and
//! used for the Title at the moment it chooses, whichever way the Release reached it.
#![allow(clippy::unwrap_used, reason = "tests")]

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, ReleaseId, UserId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFigures, DownloadState, IndexerProtocol};
use bowerbird_core::{CallContext, Caller, ErrorKind, OperationError, PartState, Release, Span};
use bowerbird_engine::{Engine, Indexers, Plugins};
use common::{World, now};
use serde_json::json;

const GB: u64 = 1_000_000_000;
const HOUR: i64 = 3_600;

fn offer(indexer: &str, name: &str, gb: u64) -> Release {
    let indexer_id = IndexerId::new(indexer);
    Release {
        id: ReleaseId::of(&indexer_id, name),
        indexer_id,
        bytes: Some(gb * GB),
        seeders: Some(50),
        published_at: Some(bowerbird_core::date::timestamp(now())),
        ..common::release_from(indexer, name)
    }
}

/// The one Tracker, left out of Config while `off` is set, as `Indexers::build` does.
fn switchable(tracker: &Arc<FakeFeed>, off: &Arc<AtomicBool>) -> Arc<Indexers> {
    let (tracker, off) = (Arc::clone(tracker), Arc::clone(off));
    Arc::new(move || {
        if off.load(Ordering::SeqCst) {
            return BTreeMap::new();
        }
        let tracker: Arc<dyn IndexerProtocol> = tracker.clone();
        BTreeMap::from([(IndexerId::new("tracker"), tracker)])
    })
}

/// A Feed's Release waits an hour for better.
fn waiting(world: &World, plugins: Plugins) -> Engine {
    world.engine_waiting(
        Span::hours(1),
        world.mode,
        world.settings(),
        plugins,
        world.library_config.clone(),
    )
}

/// A Feed's Release collected while its Tracker is on, then the Tracker switched off before
/// the Job chooses: switched on again, the same Release is still taken.
#[tokio::test]
async fn a_release_chosen_while_its_tracker_is_off_is_still_taken_once_it_is_on() {
    let world = World::new();
    let tracker = Arc::new(FakeFeed {
        has_feed: true,
        ..FakeFeed::default()
    });
    let off = Arc::new(AtomicBool::new(false));
    let plugins = Plugins {
        indexers: switchable(&tracker, &off),
        profiles: common::profiles(json!({"p": {
            "levels": [{"resolution": "2160p"}],
        }})),
        ..world.plugins()
    };
    let engine = waiting(&world, plugins);
    let start = now();
    engine.follow(start).await;
    let (want, _) = world
        .matched_film("Glass Orchard", 2019, "p", PartState::Missing, Some(120))
        .await;
    let name = "Glass.Orchard.2019.2160p.WEB-DL.x265-A";
    tracker.publish([offer("tracker", name, 20)]);
    engine.follow(start + 60).await;
    engine.tick_at(start + 60).await.unwrap();
    assert!(world.client.added().is_empty(), "collecting");

    off.store(true, Ordering::SeqCst);
    for at in [start + 2 * HOUR, start + 2 * HOUR + 1] {
        engine.tick_at(at).await.unwrap();
    }
    assert!(world.client.added().is_empty(), "nothing fetched while off");
    assert!(refusals(&world).await.is_empty(), "refused while off");

    off.store(false, Ordering::SeqCst);
    tracker.find(vec![offer("tracker", name, 20)]);
    let later = start + 3 * HOUR;
    engine.search_title(want.title.id.clone()).await.unwrap();
    for at in [later, later + 1, later + 2] {
        engine.tick_at(at).await.unwrap();
    }
    let taken: Vec<String> = world.client.added().into_iter().map(|r| r.name).collect();
    assert_eq!(taken, [name], "switched on, its Release is taken");
}

/// The one Tracker, used for every Title, then for shows only once `narrowed`.
fn narrowing(
    all: &Arc<FakeFeed>,
    shows: &Arc<FakeFeed>,
    narrowed: &Arc<AtomicBool>,
) -> Arc<Indexers> {
    let (all, shows, narrowed) = (Arc::clone(all), Arc::clone(shows), Arc::clone(narrowed));
    Arc::new(move || {
        let tracker: Arc<dyn IndexerProtocol> = if narrowed.load(Ordering::SeqCst) {
            shows.clone()
        } else {
            all.clone()
        };
        BTreeMap::from([(IndexerId::new("tracker"), tracker)])
    })
}

/// A Feed's Release collected for a film, then the Tracker's Used for narrowed to shows
/// before the Job chooses: the Release is left out.
#[tokio::test]
async fn a_release_collected_before_used_for_narrowed_is_left_out() {
    let world = World::new();
    let all = Arc::new(FakeFeed {
        has_feed: true,
        ..FakeFeed::default()
    });
    let shows = Arc::new(FakeFeed {
        has_feed: true,
        used_for: vec![bowerbird_core::PlacementRule {
            kind: bowerbird_core::Kind::Show,
            tags: Vec::new(),
        }],
        ..FakeFeed::default()
    });
    let narrowed = Arc::new(AtomicBool::new(false));
    let plugins = Plugins {
        indexers: narrowing(&all, &shows, &narrowed),
        profiles: common::profiles(json!({"p": {
            "levels": [{"resolution": "2160p"}],
        }})),
        ..world.plugins()
    };
    let engine = waiting(&world, plugins);
    let start = now();
    engine.follow(start).await;
    world
        .matched_film("Glass Orchard", 2019, "p", PartState::Missing, Some(120))
        .await;
    let name = "Glass.Orchard.2019.2160p.WEB-DL.x265-A";
    all.publish([offer("tracker", name, 20)]);
    engine.follow(start + 60).await;
    engine.tick_at(start + 60).await.unwrap();
    assert!(world.client.added().is_empty(), "collecting");

    narrowed.store(true, Ordering::SeqCst);
    for at in [start + 2 * HOUR, start + 2 * HOUR + 1] {
        engine.tick_at(at).await.unwrap();
    }
    let taken: Vec<String> = world.client.added().into_iter().map(|r| r.name).collect();
    assert!(
        taken.is_empty(),
        "taken from a Tracker not used for films: {taken:?}"
    );
}

const BEST: &str = "Glass.Orchard.2019.2160p.WEB-DL.x265-A";
const NEXT: &str = "Glass.Orchard.2019.1080p.WEB-DL.x265-B";

/// `p` takes 2160p, else 1080p, at once.
fn at_once() -> bowerbird_rules::Profiles {
    common::profiles(json!({"p": {
        "levels": [{"resolution": "2160p"}, {"resolution": "1080p"}],
    }}))
}

/// Tracker `a`, and `b` left out of Config while `off` is set.
fn b_switchable(a: &Arc<FakeFeed>, b: &Arc<FakeFeed>, off: &Arc<AtomicBool>) -> Arc<Indexers> {
    let (a, b, off) = (Arc::clone(a), Arc::clone(b), Arc::clone(off));
    Arc::new(move || {
        let a: Arc<dyn IndexerProtocol> = a.clone();
        let mut on = BTreeMap::from([(IndexerId::new("a"), a)]);
        if !off.load(Ordering::SeqCst) {
            let b: Arc<dyn IndexerProtocol> = b.clone();
            on.insert(IndexerId::new("b"), b);
        }
        on
    })
}

async fn refusals(world: &World) -> Vec<String> {
    world
        .store
        .call(|c| {
            let mut statement = c.prepare("SELECT body FROM refusal")?;
            let rows = statement.query_map([], |r| r.get(0))?;
            Ok(rows.collect::<Result<Vec<String>, _>>()?)
        })
        .await
        .unwrap()
}

/// A stuck Download's kept alternative from a Tracker switched off since does not replace
/// it and is not refused: switched on again, it does.
/// Mutation: `decide::decide` judges every Release: the alternative replaces it while off.
#[tokio::test]
async fn a_kept_alternative_replaces_a_stuck_download_only_while_its_tracker_is_on() {
    let world = World::new();
    let a = FakeFeed::finding(vec![offer("a", BEST, 20)]);
    let b = FakeFeed::finding(vec![offer("b", NEXT, 8)]);
    let off = Arc::new(AtomicBool::new(false));
    let plugins = Plugins {
        indexers: b_switchable(&a, &b, &off),
        profiles: at_once(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, _) = world
        .matched_film("Glass Orchard", 2019, "p", PartState::Missing, Some(120))
        .await;
    engine.search_title(want.title.id.clone()).await.unwrap();
    tokio::time::pause();
    engine.tick().await.unwrap();
    let added = || -> Vec<String> { world.client.added().into_iter().map(|r| r.name).collect() };
    assert_eq!(added(), [BEST]);

    off.store(true, Ordering::SeqCst);
    let figures = DownloadFigures {
        bytes: Some(20 * GB),
        bytes_done: Some(0),
        ..DownloadFigures::default()
    };
    let first = ClientDownloadId::new("fake-1");
    (world.client).set_status(&first, DownloadState::Downloading, 0.0, figures);
    engine.tick().await.unwrap();
    tokio::time::advance(std::time::Duration::from_secs(25 * HOUR.unsigned_abs())).await;
    engine.tick().await.unwrap();
    assert_eq!(added(), [BEST], "nothing taken from an off Tracker");
    assert!(world.client.removed().is_empty(), "the stuck one stays");
    assert!(refusals(&world).await.is_empty(), "nothing refused");

    off.store(false, Ordering::SeqCst);
    engine.tick().await.unwrap();
    assert_eq!(
        added(),
        [BEST, NEXT],
        "switched on, it replaces the stuck one"
    );
    tokio::time::resume();
}

/// A pick from the kept list whose Tracker was switched off since finds no copy, and
/// nothing is refused: switched on again, the same pick is taken from the kept list. The
/// other Tracker stays on, so the ask reaches the pick.
/// Mutation: `chosen` skips its empty check after judging: the pick answers a Conflict.
#[tokio::test(start_paused = true)]
async fn a_pick_from_the_kept_list_waits_for_its_tracker_to_be_on() {
    let world = World::new();
    let a = FakeFeed::finding(vec![offer("a", NEXT, 8)]);
    let b = FakeFeed::finding(vec![offer("b", BEST, 20)]);
    let off = Arc::new(AtomicBool::new(false));
    let plugins = Plugins {
        indexers: b_switchable(&a, &b, &off),
        profiles: at_once(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, _) = world
        .matched_film("Glass Orchard", 2019, "p", PartState::Missing, Some(120))
        .await;
    let registry = world.registry_with(&at_once(), &engine);
    let call = |name: &'static str, input: serde_json::Value| {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        registry.call(context, name, input)
    };
    let title = want.title.id.clone();
    call("release_list", json!({ "title_id": title }))
        .await
        .unwrap();

    off.store(true, Ordering::SeqCst);
    let pick = json!({ "title_id": title, "release_name": BEST });
    let error = call("want_search", pick.clone()).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::NotFound, "{error:?}");
    engine.tick_at(now()).await.unwrap();
    assert!(world.client.added().is_empty(), "nothing fetched while off");
    assert!(refusals(&world).await.is_empty(), "nothing refused");

    off.store(false, Ordering::SeqCst);
    call("want_search", pick).await.unwrap();
    for at in [now(), now() + 1] {
        engine.tick_at(at).await.unwrap();
    }
    let taken: Vec<String> = world.client.added().into_iter().map(|r| r.name).collect();
    assert_eq!(taken, [BEST], "switched on, the pick is taken");
    assert_eq!(b.searches(), 1, "from the kept list");
}

/// A Job whose add the down client holds back, its Tracker switched off before the add runs
/// again: the Job ends with nothing refused, and switched on again the Release is taken.
/// Mutation: `fetch` refuses the Release when its Tracker is off: the refusal table fills.
#[tokio::test]
async fn a_tracker_switched_off_while_an_add_is_held_back_refuses_nothing() {
    let world = World::new();
    let tracker = FakeFeed::finding(vec![offer("tracker", BEST, 20)]);
    let off = Arc::new(AtomicBool::new(false));
    let plugins = Plugins {
        indexers: switchable(&tracker, &off),
        profiles: at_once(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, _) = world
        .matched_film("Glass Orchard", 2019, "p", PartState::Missing, Some(120))
        .await;
    let down = OperationError::new(ErrorKind::Unavailable, "connection refused");
    world.client.fail_adds(Some(down));
    engine.search_title(want.title.id.clone()).await.unwrap();
    let start = now();
    engine.tick_at(start).await.unwrap();
    assert_eq!(world.client.added().len(), 1, "the add was tried");

    off.store(true, Ordering::SeqCst);
    world.client.fail_adds(None);
    for at in [start + 1, start + 2] {
        engine.tick_at(at).await.unwrap();
    }
    assert_eq!(world.client.added().len(), 1, "nothing fetched while off");
    assert!(refusals(&world).await.is_empty(), "refused while off");

    off.store(false, Ordering::SeqCst);
    engine.search_title(want.title.id.clone()).await.unwrap();
    for at in [start + 3, start + 4] {
        engine.tick_at(at).await.unwrap();
    }
    let taken: Vec<String> = world.client.added().into_iter().map(|r| r.name).collect();
    assert_eq!(taken, [BEST, BEST], "switched on, its Release is taken");
}
