//! What the worker does when the Library's Config changes under it.

use crate::common;

use std::collections::BTreeMap;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{LibraryId, MediaPathId};
use bowerbird_core::plugin::{Container, ContainerReader, ReadFailure};
use bowerbird_core::{Library, Mode, Nudge, PartState, Tag, WarningKind};
use bowerbird_engine::Plugins;
use bowerbird_library::{LibraryConfig, LibraryScanInput};
use common::{World, library};
use serde_json::json;
use tokio::sync::{Semaphore, broadcast, watch};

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
    assert_eq!(next_scanned(&mut nudges).await, "films", "never scanned");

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

/// The poll is 30 seconds; the scan comes at the change, and only of the added path.
/// In Shadow too: a scan writes nothing to the library (BEHAVIORS.md 8.2). The clock is real,
/// since a paused one can pass `wait` while the scan reads the disk.
#[tokio::test]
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

/// The Media path whose scan ends next. With no timeout: a paused clock can pass one while the
/// scan reads the disk.
#[allow(clippy::unwrap_used, reason = "test helper")]
async fn next_scanned(nudges: &mut broadcast::Receiver<Nudge>) -> String {
    loop {
        if let Nudge::Scan {
            media_path_id,
            running: false,
        } = nudges.recv().await.unwrap()
        {
            return media_path_id.to_string();
        }
    }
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
/// Kinds, Tags and order do neither. None of it searches or reads a Feed, though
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
    assert_eq!(next_scanned(&mut nudges).await, "films", "never scanned");
    let two = library(&[("films", films.clone()), ("shows", shows.clone())]);
    config.send_replace(two);
    assert_eq!(next_scanned(&mut nudges).await, "shows", "added");
    assert_eq!(world.placer.probed(), [films.clone(), shows.clone()]);

    // The Tags change in the save that adds a path, whose scan tells they were seen.
    let three = library(&[
        ("films", films.clone()),
        ("shows", shows.clone()),
        ("more", more.clone()),
    ]);
    let ruled = changed(&three, |library| {
        library.media_paths[1].shows = true;
        library.media_paths[1].tags = vec![vec![Tag::new("anime").unwrap()]];
        library.media_paths.reverse();
    });
    config.send_replace(ruled.clone());
    assert_eq!(next_scanned(&mut nudges).await, "more", "added, new Tags");
    config.send_replace(changed(&ruled, |library| {
        library.media_paths[1].path = moved.clone();
    }));
    assert_eq!(next_scanned(&mut nudges).await, "shows", "moved");
    assert_eq!(world.placer.probed(), [films, shows, more, moved]);

    assert_eq!(feed.searches(), 1, "no search");
    assert_eq!(feed.pages_read(), Vec::<u32>::new(), "no Feed read");
}

/// A Media path whose first scan a restart came before is scanned at the start, and one scanned
/// before is not.
#[tokio::test(start_paused = true)]
async fn a_start_scans_a_media_path_never_scanned() {
    let world = World::new();
    let [films, shows] = ["films", "shows"].map(|name| (name, world.path(name)));
    std::fs::create_dir_all(&shows.1).unwrap();
    let engine = |library| {
        let library_config = LibraryConfig::new(watch::channel(library).1);
        world.engine_in(world.settings(), world.plugins(), library_config)
    };
    // Never started: left running, it could take the next one's scan, of a path it does not know.
    let before = engine(library(std::slice::from_ref(&films)));
    before.scan_library().await.unwrap();
    let mut nudges = world.bus.subscribe_nudges();
    engine(library(&[films, shows])).start();
    assert_eq!(next_scanned(&mut nudges).await, "shows");
}

/// A Media path that never held a file, refused because its folder was missing: a start creates
/// the folder first and scans after, so the Warning closes (BEHAVIORS.md 8.4).
#[tokio::test(start_paused = true)]
async fn a_start_creates_a_missing_folder_before_it_scans_it() {
    let world = World::new();
    let [films, shows] = ["films", "shows"].map(|name| world.path(name));
    std::fs::create_dir_all(&shows).unwrap();
    let both = library(&[("films", films.clone()), ("shows", shows.clone())]);
    let (_config, receiver) = watch::channel(both);
    let library_config = LibraryConfig::new(receiver);
    let engine = world.engine_in(world.settings(), world.plugins(), library_config);
    engine.scan_library().await.unwrap();
    #[allow(clippy::disallowed_methods, reason = "the folder the test made")]
    std::fs::remove_dir(&shows).unwrap();
    engine.scan_library().await.unwrap();
    let refused = world.open_warnings(WarningKind::ScanRefused).await;
    assert_eq!(refused.len(), 1, "no folder");

    let held = world.placer.hold_probe(films);
    let mut nudges = world.bus.subscribe_nudges();
    engine.start();
    held.began.notified().await;
    let early = async { while !matches!(nudges.recv().await.unwrap(), Nudge::Scan { .. }) {} };
    let early = tokio::time::timeout(Duration::from_secs(5), early).await;
    assert!(early.is_err(), "scanned before its folder is there");
    held.end.notify_one();
    assert_eq!(next_scanned(&mut nudges).await, "shows");
    assert!(shows.is_dir(), "created");
    let refused = world.open_warnings(WarningKind::ScanRefused).await;
    assert_eq!(refused.len(), 0, "closed: {refused:?}");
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
    assert_eq!(next_scanned(&mut nudges).await, "films", "never scanned");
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

/// A Media path removed, by whatever changed the Library: what its scan listed goes at once.
#[tokio::test(start_paused = true)]
async fn a_removed_media_path_takes_its_listed_files() {
    let world = World::new();
    let [films, more] = ["films", "more"].map(|name| world.path(name));
    write_film(&more);
    let one = library(&[("films", films.clone())]);
    let (config, receiver) = watch::channel(one.clone());
    let library_config = LibraryConfig::new(receiver);
    let engine = world.engine_in(world.settings(), world.plugins(), library_config);
    let mut nudges = world.bus.subscribe_nudges();
    engine.start();
    assert_eq!(next_scanned(&mut nudges).await, "films", "never scanned");
    config.send_replace(library(&[("films", films), ("more", more)]));
    assert_eq!(next_scanned(&mut nudges).await, "more");
    const LISTED: &str = "SELECT count(*) FROM library_unmatched";
    assert_eq!(count(&world, LISTED).await, 1);

    config.send_replace(one);
    assert_eq!(next_scanned(&mut nudges).await, "more", "pages read again");
    assert_eq!(count(&world, LISTED).await, 0);
}

#[allow(clippy::unwrap_used, reason = "test helper")]
fn write_film(media_path: &Path) {
    let film = media_path.join("Heat (1995)");
    std::fs::create_dir_all(&film).unwrap();
    std::fs::write(film.join("Heat (1995).mkv"), "a film").unwrap();
}

#[allow(clippy::unwrap_used, reason = "test helper")]
async fn count(world: &World, sql: &'static str) -> i64 {
    let read = move |c: &mut rusqlite::Connection| Ok(c.query_row(sql, [], |row| row.get(0))?);
    world.store.call(read).await.unwrap()
}

/// Holds every read until it is given a permit.
struct Held {
    began: Arc<Semaphore>,
    end: Arc<Semaphore>,
}

impl ContainerReader for Held {
    fn read<'a>(
        &'a self,
        _: &'a Path,
    ) -> Pin<Box<dyn Future<Output = Result<Option<Container>, ReadFailure>> + Send + 'a>> {
        Box::pin(async {
            self.began.add_permits(1);
            let _end = self.end.acquire().await;
            Ok(None)
        })
    }
}

/// The scans of removed Media paths: one that waits is canceled, and those that run end as done, not
/// failed. The clock is real, since a paused one gives a held scan up as quiet.
#[tokio::test]
async fn a_removed_media_paths_scans_are_canceled_or_end_as_done() {
    /// One more than run at once (`SCANS`), so the last waits.
    const REMOVED: [&str; 9] = ["a", "b", "c", "d", "e", "f", "g", "h", "i"];
    let world = World::new();
    let mut media_paths = vec![("films", world.path("films"))];
    let one = library(&media_paths);
    for id in REMOVED {
        write_film(&world.path(id));
        media_paths.push((id, world.path(id)));
    }
    let (config, receiver) = watch::channel(library(&media_paths));
    let [began, end] = [(); 2].map(|()| Arc::new(Semaphore::new(0)));
    let plugins = Plugins {
        container_reader: Arc::new(Held {
            began: began.clone(),
            end: end.clone(),
        }),
        ..world.plugins()
    };
    let engine = world.engine_in(world.settings(), plugins, LibraryConfig::new(receiver));
    for id in REMOVED {
        let scan = LibraryScanInput {
            media_path_id: Some(MediaPathId::new(id)),
            ..LibraryScanInput::default()
        };
        engine.queue_scans(scan, "ada").await.unwrap();
    }
    engine.start();
    let ended = async |state: &'static str, wanted| {
        let sql = match state {
            "canceled" => {
                "SELECT count(*) FROM task WHERE json_extract(body, '$.state') = 'canceled'"
            }
            _ => "SELECT count(*) FROM task WHERE json_extract(body, '$.state') = 'done'",
        };
        let reached = async { while count(&world, sql).await != wanted {} };
        let reached = tokio::time::timeout(Duration::from_secs(10), reached).await;
        assert!(reached.is_ok(), "{state}: {}", count(&world, sql).await);
    };
    let running = began.acquire_many(8);
    let running = tokio::time::timeout(Duration::from_secs(10), running).await;
    assert!(running.is_ok(), "8 scans read");

    config.send_replace(one);
    ended("canceled", 1).await;
    end.add_permits(REMOVED.len());
    // `films`, never scanned, is too.
    ended("done", 9).await;
}
