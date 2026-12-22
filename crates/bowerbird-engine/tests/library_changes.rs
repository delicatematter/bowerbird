//! What the worker does when the Library's Config changes under it.

use crate::common;

use std::time::Duration;

use bowerbird_core::id::MediaPathId;
use bowerbird_core::{Mode, Nudge};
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

/// The poll is 30 seconds; the scan comes at the change, and only of the added path, in a
/// Library never scanned before. In Shadow too: a scan writes nothing to the library (BEHAVIORS.md 8.2).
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
