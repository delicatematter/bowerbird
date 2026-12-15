//! A Tracker's Used for and Preferred for (#1526), through searches and Feeds.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, ReleaseId, TitleId};
use bowerbird_core::plugin::IndexerProtocol;
use bowerbird_core::{CallContext, Kind, PartState, PlacementRule, Release, Tag, TagOrigin};
use bowerbird_engine::{Engine, EngineSettings, Indexers, Plugins};
use bowerbird_store::feed_reject;
use bowerbird_wants::tag;
use common::{World, now};
use serde_json::json;

const GB: u64 = 1_000_000_000;

fn rule(kind: Kind, tags: &[&str]) -> PlacementRule {
    PlacementRule {
        kind,
        tags: tags.iter().filter_map(|tag| Tag::new(tag)).collect(),
    }
}

/// A Tracker with a Feed, and `used_for` and `preferred_for` as given.
fn tracker(used_for: Vec<PlacementRule>, preferred_for: Vec<PlacementRule>) -> Arc<FakeFeed> {
    Arc::new(FakeFeed {
        has_feed: true,
        used_for,
        preferred_for,
        ..FakeFeed::default()
    })
}

/// `name` from the Tracker `indexer`: `gb` GB with `seeders` seeders.
fn offer(indexer: &str, name: &str, gb: u64, seeders: u32) -> Release {
    let indexer_id = IndexerId::new(indexer);
    Release {
        id: ReleaseId::of(&indexer_id, name),
        indexer_id,
        bytes: Some(gb * GB),
        seeders: Some(seeders),
        published_at: Some(bowerbird_core::date::timestamp(now())),
        ..common::release_from(indexer, name)
    }
}

/// Two Levels, 2160p first, chosen at once; no size range, so the larger wins in a Level.
fn profiles() -> bowerbird_rules::Profiles {
    common::profiles(serde_json::json!({"p": {
        "levels": [{"resolution": "2160p"}, {"resolution": "1080p"}],
        "choose_after": "0s",
    }}))
}

fn engine(world: &World, trackers: &[(&str, &Arc<FakeFeed>)]) -> Engine {
    let indexers = trackers
        .iter()
        .map(|(id, tracker)| (*id, Arc::clone(tracker) as _))
        .collect();
    let plugins = Plugins {
        indexers: common::indexers(indexers),
        profiles: profiles(),
        ..world.plugins()
    };
    world.engine(world.settings(), plugins)
}

async fn film(world: &World, name: &str) -> TitleId {
    let (want, _) = world
        .matched_film(name, 2019, "p", PartState::Missing, Some(120))
        .await;
    want.title.id
}

async fn add_tag(world: &World, title_id: &TitleId, tag: &str) {
    let (id, tag) = (title_id.clone(), Tag::new(tag).unwrap());
    world
        .store
        .call(move |c| tag::set(c, &id, &tag, TagOrigin::Added))
        .await
        .unwrap();
}

/// A search for the Title, then the worker until it chose; the names sent to the client.
async fn search(world: &World, engine: &Engine, title_id: &TitleId) -> Vec<String> {
    engine.search_title(title_id.clone()).await.unwrap();
    let at = now();
    engine.tick_at(at).await.unwrap();
    engine.tick_at(at).await.unwrap();
    world.client.added().into_iter().map(|r| r.name).collect()
}

/// Done when: a Tracker used for shows only makes no call for a film. The general one is
/// used for everything, as before.
#[tokio::test]
async fn a_tracker_used_for_shows_only_is_never_searched_for_a_film() {
    let world = World::new();
    let shows = tracker(vec![rule(Kind::Show, &[])], Vec::new());
    let general = tracker(Vec::new(), Vec::new());
    let engine = engine(&world, &[("shows", &shows), ("general", &general)]);
    let title_id = film(&world, "Glass Orchard").await;
    let name = "Glass.Orchard.2019.2160p.WEB-DL.x265-A";
    shows.find(vec![offer("shows", name, 20, 50)]);
    general.find(vec![offer("general", name, 10, 50)]);

    search(&world, &engine, &title_id).await;
    assert_eq!(shows.searches(), 0, "no call spent");
    assert_eq!(general.searches(), 1);
    let taken = world.client.added();
    assert_eq!(taken.len(), 1);
    assert_eq!(taken[0].indexer_id, IndexerId::new("general"));
}

/// With no Tracker used for the Title, a person's search lists nothing and says why.
#[tokio::test]
async fn a_pick_with_no_tracker_used_for_the_title_is_refused() {
    let world = World::new();
    let shows = tracker(vec![rule(Kind::Show, &[])], Vec::new());
    let engine = engine(&world, &[("shows", &shows)]);
    let (want, part_id) = world
        .matched_film("Glass Orchard", 2019, "p", PartState::Missing, Some(120))
        .await;
    // Out, or release_list asks no Tracker and never reaches the Used for check.
    world
        .store
        .call(move |c| {
            c.execute(
                "UPDATE part SET body = json_set(body, '$.release_dates.digital', '2019-06-01')
                 WHERE id = ?1",
                [&part_id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let registry = world.registry_with(&profiles(), &engine);
    let context = bowerbird_core::CallContext {
        caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let input = serde_json::json!({ "title_id": want.title.id });
    let refused = registry.call(context, "release_list", input).await;
    let error = refused.unwrap_err();
    assert!(error.message.contains("Used for"), "{}", error.message);
    assert_eq!(shows.searches(), 0);
}

/// A Feed's Release from a Tracker not used for the Title is passed over: no Job, and it is
/// kept as a Feed reject that says so, which Compare reads.
#[tokio::test]
async fn a_feed_release_from_a_tracker_not_used_for_the_title_is_passed_over() {
    let world = World::new();
    let shows = tracker(vec![rule(Kind::Show, &[])], Vec::new());
    let engine = engine(&world, &[("shows", &shows)]);
    let start = now();
    engine.follow(start).await;
    let title_id = film(&world, "Glass Orchard").await;
    shows.publish([offer(
        "shows",
        "Glass.Orchard.2019.2160p.WEB-DL.x265-A",
        20,
        50,
    )]);

    engine.follow(start + 60).await;
    engine.tick_at(start + 60).await.unwrap();
    assert!(world.client.added().is_empty(), "passed over");
    let id = title_id.clone();
    let rejects = world
        .store
        .call(move |c| feed_reject::for_title(c, &id))
        .await
        .unwrap();
    assert_eq!(rejects.len(), 1);
    assert!(rejects[0].passed_over);
}

/// The same Tracker's Feed counts for a Title it is used for.
#[tokio::test]
async fn a_feed_release_counts_for_a_title_the_tracker_is_used_for() {
    let world = World::new();
    let films = tracker(vec![rule(Kind::Film, &[])], Vec::new());
    let engine = engine(&world, &[("films", &films)]);
    let start = now();
    engine.follow(start).await;
    film(&world, "Glass Orchard").await;
    let name = "Glass.Orchard.2019.2160p.WEB-DL.x265-A";
    films.publish([offer("films", name, 20, 50)]);

    engine.follow(start + 60).await;
    engine.tick_at(start + 60).await.unwrap();
    let taken: Vec<String> = world.client.added().into_iter().map(|r| r.name).collect();
    assert_eq!(taken, [name]);
}

/// Done when: of two Releases in one Level, the one from a Tracker preferred for the Title is
/// taken, however small and however few its seeders.
#[tokio::test]
async fn a_preferred_trackers_release_wins_inside_a_level() {
    let world = World::new();
    let liked = tracker(Vec::new(), vec![rule(Kind::Film, &[])]);
    let general = tracker(Vec::new(), Vec::new());
    let engine = engine(&world, &[("liked", &liked), ("general", &general)]);
    let title_id = film(&world, "Glass Orchard").await;
    let small = "Glass.Orchard.2019.2160p.WEB-DL.x265-A";
    liked.find(vec![offer("liked", small, 10, 2)]);
    general.find(vec![offer(
        "general",
        "Glass.Orchard.2019.2160p.WEB-DL.x265-B",
        40,
        5000,
    )]);

    assert_eq!(search(&world, &engine, &title_id).await, [small]);
}

/// Done when: a higher Level from an ordinary Tracker still beats a lower Level from a
/// preferred one.
#[tokio::test]
async fn a_higher_level_beats_a_preferred_tracker() {
    let world = World::new();
    let liked = tracker(Vec::new(), vec![rule(Kind::Film, &[])]);
    let general = tracker(Vec::new(), Vec::new());
    let engine = engine(&world, &[("liked", &liked), ("general", &general)]);
    let title_id = film(&world, "Glass Orchard").await;
    let uhd = "Glass.Orchard.2019.2160p.WEB-DL.x265-B";
    liked.find(vec![offer(
        "liked",
        "Glass.Orchard.2019.1080p.WEB-DL.x264-A",
        15,
        5000,
    )]);
    general.find(vec![offer("general", uhd, 20, 2)]);

    assert_eq!(search(&world, &engine, &title_id).await, [uhd]);
}

/// A rule's Tags must all be on the Title: preferred for anime, a film without the Tag ranks
/// its Releases as any other's, and one with it prefers them.
#[tokio::test]
async fn preferred_for_needs_the_rules_tags() {
    for (anime, expected) in [(false, "B"), (true, "A")] {
        let world = World::new();
        let liked = tracker(Vec::new(), vec![rule(Kind::Film, &["anime"])]);
        let general = tracker(Vec::new(), Vec::new());
        let engine = engine(&world, &[("liked", &liked), ("general", &general)]);
        let title_id = film(&world, "Glass Orchard").await;
        if anime {
            add_tag(&world, &title_id, "anime").await;
        }
        let name = |group: &str| format!("Glass.Orchard.2019.2160p.WEB-DL.x265-{group}");
        liked.find(vec![offer("liked", &name("A"), 10, 50)]);
        general.find(vec![offer("general", &name("B"), 40, 50)]);

        assert_eq!(
            search(&world, &engine, &title_id).await,
            [name(expected)],
            "anime {anime}"
        );
    }
}

/// The one Tracker, used for shows, and for films too once `widened` in Settings.
fn widening(
    shows: &Arc<FakeFeed>,
    both: &Arc<FakeFeed>,
    widened: &Arc<AtomicBool>,
) -> Arc<Indexers> {
    let (shows, both, widened) = (Arc::clone(shows), Arc::clone(both), Arc::clone(widened));
    Arc::new(move || {
        let tracker: Arc<dyn IndexerProtocol> = if widened.load(Ordering::SeqCst) {
            both.clone()
        } else {
            shows.clone()
        };
        BTreeMap::from([(IndexerId::new("tracker"), tracker)])
    })
}

/// One search per round, so a search spent on one Title is one another does not get.
fn one_search_a_round(world: &World) -> EngineSettings {
    EngineSettings {
        start_spacing_seconds: 3600,
        poll_interval_seconds: 1,
        ..world.settings()
    }
}

async fn jobs_of(world: &World, title_id: &TitleId) -> i64 {
    let id = title_id.clone();
    world
        .store
        .call(move |c| {
            Ok(c.query_row(
                "SELECT count(*) FROM job WHERE json_extract(body, '$.title_id') = ?1",
                [&id],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap()
}

fn context() -> CallContext {
    CallContext {
        caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
    }
}

/// #1542: a film no Tracker is used for reads No Tracker, starts no Job and spends no search
/// turn, until a Tracker's Used for takes it in.
#[tokio::test(start_paused = true)]
async fn a_title_no_tracker_is_used_for_reads_no_tracker_and_starts_no_search() {
    let world = World::new();
    let shows = tracker(vec![rule(Kind::Show, &[])], Vec::new());
    let both = tracker(
        vec![rule(Kind::Show, &[]), rule(Kind::Film, &[])],
        Vec::new(),
    );
    let widened = Arc::new(AtomicBool::new(false));
    let plugins = Plugins {
        indexers: widening(&shows, &both, &widened),
        profiles: profiles(),
        ..world.plugins()
    };
    let engine = world.engine(one_search_a_round(&world), plugins);
    let registry = world.registry_with(&profiles(), &engine);
    let film = film(&world, "Glass Orchard").await;
    let show = world
        .matched_show("Ferrowind", 2021, "p", &[(1, 1)], None)
        .await
        .title
        .id;
    let read = async |op: &str, input: serde_json::Value| {
        registry.call(context(), op, input).await.unwrap()
    };

    let got = read("title_get", json!({ "title_id": film })).await;
    assert_eq!(got["want"]["state"], "no_tracker");
    let plan = read("want_search", json!({ "title_id": film, "plan": true })).await;
    assert_eq!(plan["not_searched"], "no_tracker");
    assert_eq!(plan["part_ids"], json!([]));

    let start = now();
    engine.pace_at(start).await;
    engine.tick_at(start).await.unwrap();
    assert_eq!(jobs_of(&world, &film).await, 0, "no Job for the film");
    assert_eq!(
        jobs_of(&world, &show).await,
        1,
        "the round's one search went to the show"
    );

    widened.store(true, Ordering::SeqCst);
    let got = read("title_get", json!({ "title_id": film })).await;
    assert_eq!(got["want"]["state"], "missing");
    engine.pace_at(start + 7200).await;
    assert_eq!(
        jobs_of(&world, &film).await,
        1,
        "searched once a Tracker is used for it"
    );
}
