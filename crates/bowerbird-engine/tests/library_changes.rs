//! What the worker does when the Library's Config changes under it.

use crate::common;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{LibraryId, MediaPathId};
use bowerbird_core::{Kind, Library, Mode, Nudge, PartState, PlacementRule, Tag};
use bowerbird_engine::Plugins;
use bowerbird_library::{LibraryConfig, LibraryScanInput};
use common::{World, library};
use serde_json::json;
use tokio::sync::{broadcast, watch};

/// Starts the worker over a Library of films, adds shows, and answers the first Media path scan
/// that starts within `wait`.
#[allow(clippy::unwrap_used, reason = "test helper")]
async fn scan_after_adding_shows(world: &World, wait: Duration) -> Option<MediaPathId> {
    let films = ("films", world.path("films"));
    let shows = ("shows", world.path("shows"));
    std::fs::create_dir_all(&shows.1).unwrap();
    let (config, receiver) = watch::channel(library(std::slice::from_ref(&films)));
    let library_config = LibraryConfig::new(receiver);
    let engine = world.engine_in(world.settings(), world.plugins(), library_config);
    let mut nudges = world.bus.subscribe_nudges();
    engine.start();

    config.send_replace(library(&[films, shows]));
    tokio::time::timeout(wait, async {
        loop {
            if let Nudge::Scan {
                media_path_id,
                running: true,
            } = nudges.recv().await.unwrap()
            {
                return media_path_id;
            }
        }
    })
    .await
    .ok()
}

/// The poll is 30 seconds; the scan comes at the change, and only of the added path, in a
/// Library never scanned before. In Shadow too: a scan writes nothing to the library (BEHAVIORS.md 8.2).
#[tokio::test(start_paused = true)]
async fn a_media_path_added_is_scanned_at_once() {
    for mode in [Mode::Active, Mode::Shadow] {
        let mut world = World::new();
        world.mode = mode;
        let scan = scan_after_adding_shows(&world, Duration::from_secs(5)).await;
        assert_eq!(
            scan.expect("a scan starts at once").as_str(),
            "shows",
            "{mode:?}"
        );
    }
}

/// The Media path whose scan ends next.
#[allow(clippy::unwrap_used, reason = "test helper")]
async fn next_scanned(nudges: &mut broadcast::Receiver<Nudge>) -> String {
    let next = async {
        loop {
            if let Nudge::Scan {
                media_path_id,
                running: false,
            } = nudges.recv().await.unwrap()
            {
                return media_path_id.to_string();
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(10), next)
        .await
        .unwrap()
}

/// `library` with `change` made to it.
fn changed(
    library: &Arc<BTreeMap<LibraryId, Library>>,
    change: impl FnMut(&mut Library),
) -> Arc<BTreeMap<LibraryId, Library>> {
    let mut items = (**library).clone();
    items.values_mut().for_each(change);
    Arc::new(items)
}

/// BEHAVIORS.md 8.2: a Media path added or moved is scanned and probed, that one alone. New
/// placement rules, defaults and order do neither. None of it searches or reads a Feed, though
/// a film is missing.
#[tokio::test(start_paused = true)]
async fn only_an_added_or_moved_media_path_is_scanned_and_nothing_is_searched() {
    let world = World::new();
    let [films, shows, more, moved] =
        ["films", "shows", "more", "moved"].map(|name| world.path(name));
    for folder in [&shows, &more, &moved] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let feed = FakeFeed::new(true);
    let plugins = Plugins {
        indexers: common::indexers(vec![("tracker", feed.clone())]),
        profiles: common::profiles(json!({"hd": {"levels": [{"resolution": "1080p"}]}})),
        ..world.plugins()
    };
    let start = library(&[("films", films.clone())]);
    let (config, receiver) = watch::channel(start);
    let engine = world.engine_in(world.settings(), plugins, LibraryConfig::new(receiver));
    world
        .matched_film("Arrow Lake", 2019, "hd", PartState::Missing, Some(120))
        .await;
    let now = common::now();
    engine.pace_at(now).await;
    engine.tick_at(now).await.unwrap();
    assert_eq!(feed.searches(), 1, "its own first search");

    let mut nudges = world.bus.subscribe_nudges();
    engine.start();
    let two = library(&[("films", films.clone()), ("shows", shows.clone())]);
    config.send_replace(two);
    assert_eq!(next_scanned(&mut nudges).await, "shows", "added");
    assert_eq!(world.placer.probed(), [films.clone(), shows.clone()]);

    // The rules change in the save that adds a path, whose scan tells they were seen.
    let three = library(&[
        ("films", films.clone()),
        ("shows", shows.clone()),
        ("more", more.clone()),
    ]);
    let ruled = changed(&three, |library| {
        library.media_paths[1].placement = vec![PlacementRule {
            kind: Kind::Show,
            tags: vec![Tag::new("anime").unwrap()],
        }];
        library.default_for_films = Some(MediaPathId::new("films"));
        library.default_for_shows = Some(MediaPathId::new("shows"));
        library.media_paths.reverse();
    });
    config.send_replace(ruled.clone());
    assert_eq!(next_scanned(&mut nudges).await, "more", "added, new rules");
    config.send_replace(changed(&ruled, |library| {
        library.media_paths[1].path = moved.clone();
    }));
    assert_eq!(next_scanned(&mut nudges).await, "shows", "moved");
    assert_eq!(world.placer.probed(), [films, shows, more, moved]);

    assert_eq!(feed.searches(), 1, "no search");
    assert_eq!(feed.pages_read(), Vec::<u32>::new(), "no Feed read");
}

/// Setup's Scan step asks for the scan of a Media path just saved while the worker still probes
/// it. A small one is scanned by the time the probe ends, and is not scanned again.
#[tokio::test(start_paused = true)]
async fn an_added_media_path_scanned_while_it_is_probed_is_scanned_once() {
    let world = World::new();
    let [films, shows, more] = ["films", "shows", "more"].map(|name| world.path(name));
    for folder in [&shows, &more] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let held = world.placer.hold_probe(shows.clone());
    let (config, receiver) = watch::channel(library(&[("films", films.clone())]));
    let library_config = LibraryConfig::new(receiver);
    let engine = world.engine_in(world.settings(), world.plugins(), library_config);
    let mut nudges = world.bus.subscribe_nudges();
    engine.start();
    let two = [("films", films), ("shows", shows)];
    config.send_replace(library(&two));
    held.began.notified().await;

    let asked = LibraryScanInput {
        media_path_id: Some(MediaPathId::new("shows")),
        unscanned: true,
        ..LibraryScanInput::default()
    };
    engine.queue_scans(asked, "ada").await.unwrap();
    assert_eq!(next_scanned(&mut nudges).await, "shows", "the step's scan");
    let done = |c: &mut rusqlite::Connection| {
        let sql = "SELECT count(*) FROM task WHERE json_extract(body, '$.state') = 'done'";
        Ok(c.query_row(sql, [], |row| row.get::<_, i64>(0))?)
    };
    while world.store.call(done).await.unwrap() == 0 {}
    held.end.notify_one();

    let [films, shows] = two;
    config.send_replace(library(&[films, shows, ("more", more)]));
    assert_eq!(next_scanned(&mut nudges).await, "more", "shows only once");
}

/// A Media path removed, by whatever changed the Library: what its scan listed goes at once, and a
/// scan of it still waiting is canceled.
#[tokio::test(start_paused = true)]
async fn a_removed_media_path_takes_its_listed_files_and_its_waiting_scan() {
    let world = World::new();
    let [films, more] = ["films", "more"].map(|name| world.path(name));
    let film = more.join("Heat (1995)");
    std::fs::create_dir_all(&film).unwrap();
    std::fs::write(film.join("Heat (1995).mkv"), "a film").unwrap();
    let count = |sql: &'static str| {
        let read = move |c: &mut rusqlite::Connection| {
            Ok(c.query_row(sql, [], |row| row.get::<_, i64>(0))?)
        };
        world.store.call(read)
    };
    let one = library(&[("films", films.clone())]);
    let both = library(&[("films", films), ("more", more)]);
    let (config, receiver) = watch::channel(both.clone());
    let library_config = LibraryConfig::new(receiver);
    let engine = world.engine_in(world.settings(), world.plugins(), library_config);
    let waiting = LibraryScanInput {
        media_path_id: Some(MediaPathId::new("more")),
        ..LibraryScanInput::default()
    };
    engine.queue_scans(waiting, "ada").await.unwrap();
    config.send_replace(one.clone());
    engine.start();
    const OPEN: &str = "SELECT count(*) FROM task
        WHERE json_extract(body, '$.state') IN ('queued', 'running')";
    while count(OPEN).await.unwrap() > 0 {}
    let canceled = "SELECT count(*) FROM task WHERE json_extract(body, '$.state') = 'canceled'";
    assert_eq!(count(canceled).await.unwrap(), 1, "its waiting scan");

    let mut nudges = world.bus.subscribe_nudges();
    config.send_replace(both);
    assert_eq!(next_scanned(&mut nudges).await, "more");
    const LISTED: &str = "SELECT count(*) FROM library_unmatched";
    assert_eq!(count(LISTED).await.unwrap(), 1);

    config.send_replace(one);
    assert_eq!(next_scanned(&mut nudges).await, "more", "pages read again");
    assert_eq!(count(LISTED).await.unwrap(), 0);
}
