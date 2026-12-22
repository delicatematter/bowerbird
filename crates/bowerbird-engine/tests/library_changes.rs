//! What the worker does when the Library's Config changes under it.

use crate::common;

use std::time::Duration;

use bowerbird_core::id::MediaPathId;
use bowerbird_core::store::event_log;
use bowerbird_core::{Event, Mode, Nudge};
use bowerbird_library::LibraryConfig;
use common::{World, library};
use tokio::sync::watch;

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

/// The poll is 30 seconds; the scan comes at the change, and only of the added path. In
/// Shadow too: a scan writes nothing to the library (BEHAVIORS.md 8.2).
#[tokio::test]
async fn a_media_path_added_is_scanned_at_once() {
    for mode in [Mode::Active, Mode::Shadow] {
        let mut world = World::new();
        world.mode = mode;
        scanned_before(&world).await;
        let scan = scan_after_adding_shows(&world, Duration::from_secs(5)).await;
        assert_eq!(
            scan.expect("a scan starts at once").as_str(),
            "shows",
            "{mode:?}"
        );
    }
}

/// Logs one `library_scanned`, so the Library counts as scanned before.
#[allow(clippy::unwrap_used, reason = "test helper")]
async fn scanned_before(world: &World) {
    let scanned = Event::LibraryScanned {
        by: None,
        media_path_id: MediaPathId::new("films"),
        titles: 0,
        adopted: 0,
        known: 0,
        unmatched: 0,
        gone: 0,
        profiled: 0,
        replaced: Vec::new(),
    };
    world
        .store
        .call(move |c| event_log::append(c, &scanned))
        .await
        .unwrap();
}

/// Onboarding's First scan step comes after Import (import.md).
#[tokio::test]
async fn media_paths_added_to_a_never_scanned_library_are_not_scanned() {
    let world = World::new();
    let scan = scan_after_adding_shows(&world, Duration::from_secs(2)).await;
    assert_eq!(scan, None);
}
