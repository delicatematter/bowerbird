//! What the worker does when the Library's Config changes under it.

mod common;

use std::time::Duration;

use bowerbird_core::id::RootId;
use bowerbird_core::{Event, Nudge};
use bowerbird_library::PlacementScript;
use bowerbird_store::event_log;
use common::{World, library, scripts};
use tokio::sync::watch;

/// Starts the worker over a Library of films, adds shows, and answers the first Root scan
/// that starts within `wait`.
#[allow(clippy::unwrap_used, reason = "test helper")]
async fn scan_after_adding_shows(world: &World, wait: Duration) -> Option<RootId> {
    let films = ("films", world.path("films"));
    let shows = ("shows", world.path("shows"));
    std::fs::create_dir_all(&shows.1).unwrap();
    let (config, receiver) = watch::channel(library(std::slice::from_ref(&films)));
    let placement = PlacementScript::new(&scripts(), receiver);
    let engine = world.engine_in(world.settings(), world.plugins(), placement);
    let mut nudges = world.bus.subscribe_nudges();
    engine.start();

    config.send_replace(library(&[films, shows]));
    tokio::time::timeout(wait, async {
        loop {
            if let Nudge::Scan {
                root_id,
                running: true,
            } = nudges.recv().await.unwrap()
            {
                return root_id;
            }
        }
    })
    .await
    .ok()
}

/// The poll is 30 seconds; the scan comes at the change, and only of the added path.
#[tokio::test]
async fn a_media_path_added_is_scanned_at_once() {
    let world = World::new();
    let scanned = Event::LibraryScanned {
        root_id: RootId::new("films"),
        titles: 0,
        adopted: 0,
        known: 0,
        unmatched: 0,
        gone: 0,
        profiled: 0,
    };
    world
        .store
        .call(move |c| event_log::append(c, &scanned))
        .await
        .unwrap();
    let scan = scan_after_adding_shows(&world, Duration::from_secs(5)).await;
    assert_eq!(scan.expect("a scan starts at once").as_str(), "shows");
}

/// Onboarding's First scan step comes after Import (import.md).
#[tokio::test]
async fn roots_added_to_a_never_scanned_library_are_not_scanned() {
    let world = World::new();
    let scan = scan_after_adding_shows(&world, Duration::from_secs(2)).await;
    assert_eq!(scan, None);
}
