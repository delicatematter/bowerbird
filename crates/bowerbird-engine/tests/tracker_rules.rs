//! A Tracker's Used for and Preferred for, through searches and Feeds.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, ReleaseId, TitleId};
use bowerbird_core::plugin::IndexerProtocol;
use bowerbird_core::store::feed_reject;
use bowerbird_core::{Kind, PartState, PlacementRule, Release, Tag};
use bowerbird_engine::{EngineSettings, Indexers, Plugins};
use bowerbird_wants::want;
use common::{GB, Rig, World, now};
use serde_json::json;

fn rule(kind: Kind, tags: &[&str]) -> PlacementRule {
    PlacementRule {
        kind,
        tags: tags.iter().filter_map(|tag| Tag::new(tag)).collect(),
    }
}

/// A Tracker's `(film_points, show_points)`: none.
const NONE: (i64, i64) = (0, 0);
/// Liked for films.
const FILMS: (i64, i64) = (500, 0);
/// Liked for shows.
const SHOWS: (i64, i64) = (0, 500);

/// A Tracker with a Feed, its `search_for` and its points as given.
fn tracker(used_for: Vec<PlacementRule>, (film_points, show_points): (i64, i64)) -> Arc<FakeFeed> {
    Arc::new(FakeFeed {
        has_feed: true,
        used_for,
        film_points,
        show_points,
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

/// Two Levels, 2160p first; no size range, so the larger wins in a Level.
fn profiles() -> serde_json::Value {
    json!({ "p": common::levels(&["2160p", "1080p"]) })
}

fn rig(trackers: &[(&str, &Arc<FakeFeed>)]) -> Rig {
    let indexers = (trackers.iter())
        .map(|(id, tracker)| (*id, Arc::clone(tracker) as _))
        .collect();
    Rig::with(World::new(), profiles(), |plugins| {
        plugins.indexers = common::indexers(indexers);
    })
}

async fn film(world: &World, name: &str) -> TitleId {
    let (want, _) = world
        .matched_film(name, 2019, "p", PartState::Missing, Some(120))
        .await;
    want.title.id
}

/// A search for the Title, then the worker until it chose; the names sent to the client.
async fn search(rig: &Rig, title_id: &TitleId) -> Vec<String> {
    rig.engine.search_title(title_id.clone()).await.unwrap();
    rig.tick().await;
    rig.taken()
}

/// Done when: a Tracker used for shows only makes no call for a film. The general one is
/// used for everything, as before.
#[tokio::test]
async fn a_tracker_used_for_shows_only_is_never_searched_for_a_film() {
    let shows = tracker(vec![rule(Kind::Show, &[])], NONE);
    let general = tracker(Vec::new(), NONE);
    let rig = rig(&[("shows", &shows), ("general", &general)]);
    let title_id = film(&rig, "Glass Orchard").await;
    let name = "Glass.Orchard.2019.2160p.WEB-DL.x265-A";
    shows.find(vec![offer("shows", name, 20, 50)]);
    general.find(vec![offer("general", name, 10, 50)]);

    search(&rig, &title_id).await;
    assert_eq!(shows.searches(), 0, "no call spent");
    assert_eq!(general.searches(), 1);
    let taken = rig.client.added();
    assert_eq!(taken.len(), 1);
    assert_eq!(taken[0].indexer_id, IndexerId::new("general"));
}

/// With no Tracker to search for the Title, a person's search lists nothing and says why.
#[tokio::test]
async fn a_pick_with_no_tracker_used_for_the_title_is_refused() {
    let shows = tracker(vec![rule(Kind::Show, &[])], NONE);
    let feed_only = Arc::new(FakeFeed {
        has_feed: true,
        feed_only: true,
        ..FakeFeed::default()
    });
    let rig = rig(&[("shows", &shows), ("feed", &feed_only)]);
    let (want, part_id) = rig
        .matched_film("Glass Orchard", 2019, "p", PartState::Missing, Some(120))
        .await;
    // Out, or title_list_releases asks no Tracker and never reaches the Used for check.
    rig.store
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
    let input = json!({ "title_id": want.title.id });
    let refused = rig.try_call("title_list_releases", input).await;
    let error = refused.unwrap_err();
    assert!(error.message.contains("Used for"), "{}", error.message);
    assert_eq!((shows.searches(), feed_only.searches()), (0, 0));
}

/// A Feed's Release counts from a Tracker used for the Title. From another it is passed over:
/// no Job, and it is kept as a Feed reject that says so, which Compare reads.
#[tokio::test]
async fn a_feed_release_from_a_tracker_not_used_for_the_title_is_passed_over() {
    let name = "Glass.Orchard.2019.2160p.WEB-DL.x265-A";
    for used_for in [Kind::Film, Kind::Show] {
        let tracker = tracker(vec![rule(used_for, &[])], NONE);
        let rig = rig(&[("tracker", &tracker)]);
        let start = now();
        rig.engine.follow(start).await;
        let title_id = film(&rig, "Glass Orchard").await;
        tracker.publish([offer("tracker", name, 20, 50)]);

        rig.engine.follow(start + 60).await;
        rig.engine.tick_at(start + 60).await.unwrap();
        let expected: &[&str] = if used_for == Kind::Film { &[name] } else { &[] };
        assert_eq!(rig.taken(), expected, "used for {used_for:?}");
        if used_for == Kind::Show {
            let read = rig
                .store
                .call(move |c| feed_reject::for_title(c, &title_id));
            let rejects = read.await.unwrap();
            assert_eq!(rejects.len(), 1);
            assert!(rejects[0].passed_over);
        }
    }
}

/// A Tracker's show number adds nothing to a film's Release; its film number does.
/// Without it the larger wins.
#[tokio::test]
async fn a_trackers_show_number_adds_to_a_shows_release_and_not_to_a_films() {
    for (points, expected) in [(SHOWS, "B"), (FILMS, "A")] {
        let liked = tracker(Vec::new(), points);
        let general = tracker(Vec::new(), NONE);
        let rig = rig(&[("liked", &liked), ("general", &general)]);
        let title_id = film(&rig, "Glass Orchard").await;
        let name = |group: &str| format!("Glass.Orchard.2019.2160p.WEB-DL.x265-{group}");
        liked.find(vec![offer("liked", &name("A"), 10, 50)]);
        general.find(vec![offer("general", &name("B"), 40, 50)]);

        assert_eq!(
            search(&rig, &title_id).await,
            [name(expected)],
            "{points:?}"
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

/// A film no Tracker is used for reads No Tracker, starts no Job and spends no search
/// turn, until a Tracker's Used for takes it in.
#[tokio::test(start_paused = true)]
async fn a_title_no_tracker_is_used_for_reads_no_tracker_and_starts_no_search() {
    let world = World::new();
    let shows = tracker(vec![rule(Kind::Show, &[])], NONE);
    let both = tracker(vec![rule(Kind::Show, &[]), rule(Kind::Film, &[])], NONE);
    let widened = Arc::new(AtomicBool::new(false));
    let plugins = Plugins {
        indexers: widening(&shows, &both, &widened),
        profiles: common::profiles(profiles()),
        ..world.plugins()
    };
    let engine = world.engine(one_search_a_round(&world), plugins);
    let registry = world.registry_with(&common::profiles(profiles()), &engine);
    let film = film(&world, "Glass Orchard").await;
    let show = world
        .matched_show("Ferrowind", 2021, "p", &[(1, 1)], None)
        .await
        .title
        .id;
    let read = async |op: &str, input: serde_json::Value| common::call(&registry, op, input).await;

    let got = read("title_read", json!({ "title_id": film })).await;
    assert_eq!(got["want"]["state"], "no_tracker");
    let plan = read("title_search", json!({ "title_id": film, "plan": true })).await;
    assert_eq!(plan["not_searched"], "no_tracker");
    assert_eq!(plan["part_ids"], json!([]));

    let start = now();
    engine.pace_at(start).await;
    engine.tick_at(start).await.unwrap();
    assert_eq!(jobs_of(&world, &film).await, 0, "no job for the film");
    assert_eq!(
        jobs_of(&world, &show).await,
        1,
        "the round's one search went to the show"
    );

    widened.store(true, Ordering::SeqCst);
    let got = read("title_read", json!({ "title_id": film })).await;
    assert_eq!(got["want"]["state"], "missing");
    engine.pace_at(start + 7200).await;
    assert_eq!(
        jobs_of(&world, &film).await,
        1,
        "searched once a tracker is used for it"
    );
}

/// The only Tracker has a Feed alone: nothing is searched, and the Title says so without
/// reading No Tracker, as the Feed still brings its Releases.
#[tokio::test]
async fn a_title_whose_only_tracker_has_no_search_is_followed_and_never_searched() {
    let feed_only = Arc::new(FakeFeed {
        has_feed: true,
        feed_only: true,
        ..FakeFeed::default()
    });
    let rig = rig(&[("feed", &feed_only)]);
    let start = now();
    rig.engine.follow(start).await;
    let title_id = film(&rig, "Glass Orchard").await;
    let got = rig
        .call("title_read", json!({ "title_id": title_id }))
        .await;
    assert_eq!(got["want"]["state"], "missing");
    let asked = rig
        .call("title_search", json!({ "title_id": title_id }))
        .await;
    assert_eq!(asked["not_searched"], "no_tracker");
    rig.engine.pace_at(start).await;
    assert_eq!(jobs_of(&rig, &title_id).await, 0);

    let name = "Glass.Orchard.2019.2160p.WEB-DL.x265-A";
    feed_only.publish([offer("feed", name, 20, 50)]);
    rig.engine.follow(start + 60).await;
    rig.engine.tick_at(start + 60).await.unwrap();
    assert_eq!(rig.taken(), [name]);
    assert_eq!(feed_only.searches(), 0);
}

/// A new Tracker's first poll queues a search of it for what is missing: none for one that has
/// no search.
#[tokio::test]
async fn a_new_tracker_without_a_search_queues_none_for_what_is_missing() {
    for (feed_only, queued) in [(false, 1), (true, 0)] {
        let added = Arc::new(FakeFeed {
            has_feed: true,
            feed_only,
            ..FakeFeed::default()
        });
        let general = FakeFeed::new(false);
        let rig = rig(&[("added", &added), ("general", &general)]);
        let title_id = film(&rig, "Glass Orchard").await;
        search(&rig, &title_id).await;
        assert_eq!(general.searches(), 1);
        rig.engine.follow(now()).await;
        let tasks = rig.count("SELECT count(*) FROM task").await;
        assert_eq!(tasks, queued, "feed only: {feed_only}");
    }
}

const PREFERRED: &str = "Glass.Orchard.S01E01.1080p.WEB-DL.x264-A";
const OTHER: &str = "Glass.Orchard.S01E01.1080p.WEB-DL.x264-B";

/// What a search asked for downloads for an episode whose 6 GB file, off the 8 GB target,
/// came from the Tracker `held_from` (`None`: adopted) as `held_name`. `liked` is preferred
/// for shows; each Tracker offers its `(name, GB)`.
async fn replacing(
    held_from: Option<&'static str>,
    held_name: &'static str,
    liked_offers: (&str, u64),
    general_offers: (&str, u64),
) -> Vec<String> {
    let world = World::new();
    let liked = tracker(Vec::new(), SHOWS);
    let general = tracker(Vec::new(), NONE);
    let indexers = vec![
        ("liked", Arc::clone(&liked) as _),
        ("general", Arc::clone(&general) as _),
    ];
    let profiles = common::profiles(json!({"t": {
        "levels": [{ "resolution": "1080p", "target": "4GB/h" }],
    }}));
    let plugins = Plugins {
        indexers: common::indexers(indexers),
        profiles: profiles.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let start = now();
    engine.follow(start).await;
    let want = world
        .matched_show("Glass Orchard", 2019, "t", &[(1, 1)], Some(120))
        .await;
    let title_id = want.title.id.clone();
    let asked = json!({ "title_id": title_id });
    let part = world
        .store
        .call(move |c| want::parts(c, &title_id))
        .await
        .unwrap()
        .remove(0)
        .id;
    let path = "Glass Orchard (2019)/Season 01/Glass Orchard - S01E01.mkv";
    let on_disk = world.path("films").join(path);
    std::fs::create_dir_all(on_disk.parent().unwrap()).unwrap();
    std::fs::write(&on_disk, b"").unwrap();
    world
        .store
        .call(move |c| {
            want::set_part_state(c, &part, PartState::Available)?;
            let quality = r#"{"source":"web_dl","resolution":"1080p","modifier":null,"three_d":false,"interlaced":false}"#;
            let id = common::hold(c, &part, "films", path, 6 * GB, quality)?;
            if let Some(indexer) = held_from {
                c.execute(
                    "UPDATE media_file SET body = json_set(body, '$.release_name', ?2,
                         '$.indexer_id', ?3) WHERE id = ?1",
                    (&id, held_name, indexer),
                )?;
            }
            let title_id = want::part(c, &part)?.title_id;
            want::fulfill(c, &title_id)?;
            Ok(())
        })
        .await
        .unwrap();
    liked.find(vec![offer("liked", liked_offers.0, liked_offers.1, 50)]);
    general.find(vec![offer(
        "general",
        general_offers.0,
        general_offers.1,
        50,
    )]);
    let registry = world.registry_with(&profiles, &engine);
    common::call(&registry, "title_search", asked).await;
    for at in (0..3600).step_by(common::LOOK) {
        engine.tick_at(start + at).await.unwrap();
    }
    world.client.added().into_iter().map(|r| r.name).collect()
}

/// An upgrade ranks as a first choice does, Level, language, preferred Tracker, then
/// size.
#[tokio::test(start_paused = true)]
async fn a_preferred_trackers_copy_replaces_anothers_and_its_file_is_not_replaced_for_its_size() {
    // The other Tracker's copy on target does not replace the preferred one's file.
    let taken = replacing(Some("liked"), PREFERRED, (PREFERRED, 6), (OTHER, 8)).await;
    assert!(taken.is_empty(), "replaced by {taken:?}");
    // A file of no known Tracker skips the rung: on target betters it, from any Tracker.
    let taken = replacing(None, OTHER, (PREFERRED, 6), (OTHER, 8)).await;
    assert_eq!(taken, [OTHER]);
}
