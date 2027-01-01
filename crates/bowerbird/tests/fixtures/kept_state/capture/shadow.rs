//! A Shadow state on the fixture, written by this build's engine: `capture/shadow.sh` copies
//! this file into bowerbird-engine's tests and runs it on a copy of the fixture's store.
#![allow(clippy::unwrap_used, reason = "a capture, not a check")]
#![allow(
    clippy::disallowed_methods,
    reason = "lays out the file Radarr would place"
)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bowerbird_core::fake::{FakeDownloadClient, FakeFeed, FakePlacer};
use bowerbird_core::{EventBus, Mode, PartState, Release};
use bowerbird_engine::{Engine, Plugins, TrackerSettings};
use bowerbird_profiles::Profiles;
use common::World;
use tokio::sync::watch;

const MOVIES: &str = "/tmp/bowerbird-kept-state/library/movies";
const MINUTE: i64 = 60;
const HOUR: i64 = 3600;

/// `gb` bytes on the fixture's own Tracker, `example`.
fn release(name: &str, gb: u64) -> Release {
    Release {
        bytes: Some(gb * 1_000_000_000),
        ..common::release_from("example", name)
    }
}

/// A file of `gb` under movies, as Radarr places one.
fn place(path: &str, gb: u64) {
    let path = Path::new(MOVIES).join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = std::fs::File::create(&path).unwrap();
    file.set_len(gb * 1_000_000_000).unwrap();
}

#[tokio::test(start_paused = true)]
#[ignore = "run by capture/shadow.sh"]
async fn capture() {
    let db = PathBuf::from(std::env::var("KEPT_STATE_DB").unwrap());
    let world = World {
        dir: tempfile::tempdir().unwrap(),
        store: bowerbird_core::store::Store::open(db,bowerbird_wants::testing::AREAS).unwrap(),
        bus: EventBus::default(),
        client: Arc::new(FakeDownloadClient::default()),
        placer: Arc::new(FakePlacer::default()),
        library_config: common::library_config(&[("movies", PathBuf::from(MOVIES))]),
        indexer_settings: TrackerSettings::default(),
        mode: Mode::Shadow,
    };
    let tracker = FakeFeed::new(true);
    let plugins = Plugins {
        indexers: common::indexers(vec![("example", tracker.clone())]),
        profiles: Profiles::new(watch::channel(Arc::new(bowerbird_profiles::shipped_profiles())).1),
        download_client: None,
        ..world.plugins()
    };
    let engine: Engine = world.engine(world.settings(), plugins);
    let run = |at: i64| {
        let engine = engine.clone();
        async move {
            engine.follow(at).await;
            engine.pace_at(at).await;
            engine.tick_at(at).await.unwrap();
        }
    };
    let feed = |releases: Vec<Release>| {
        tracker.publish(releases.clone());
        tracker.find(releases);
    };

    let start = common::now();
    // Lantern Harbor: a 1080p pick, then a 2160p one in its place. Quiet Meadow: a 1080p pick
    // that waits beside its 720p file. Ember Road: a pick whose file Radarr then places.
    for (name, year, profile) in [
        ("Lantern Harbor", 2022, "2160p-compressed"),
        ("Quiet Meadow", 2019, "1080p-compressed"),
        ("Ember Road", 2018, "1080p-compressed"),
    ] {
        world
            .matched_film(name, year, profile, PartState::Missing, Some(120))
            .await;
    }
    place("Quiet Meadow (2019)/Quiet.Meadow.2019.720p.HDTV.x264-GRP.mkv", 3);
    engine.scan_library().await.unwrap().unwrap();
    run(start).await;
    feed(vec![
        release("Lantern.Harbor.2022.1080p.WEB-DL.DDP5.1.H.264-GRP", 9),
        release("Quiet.Meadow.2019.1080p.BluRay.x264-GRP", 10),
        release("Ember.Road.2018.1080p.WEB-DL.DDP5.1.H.264-GRP", 8),
    ]);
    for round in 1..=12 {
        run(start + round * HOUR).await;
    }
    feed(vec![release(
        "Lantern.Harbor.2022.2160p.WEB-DL.DDP5.1.HDR.H.265-GRP",
        18,
    )]);
    let later = start + 13 * HOUR;
    for round in 0..=12 {
        run(later + round * HOUR).await;
    }

    place("Ember Road (2018)/Ember.Road.2018.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv", 8);
    engine.scan_library().await.unwrap().unwrap();
    let last = later + 13 * HOUR;
    for round in 0..=3 {
        run(last + round * MINUTE).await;
    }
    world.store.call(|_| Ok(())).await.unwrap();
}
