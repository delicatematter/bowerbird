//! #1466: scene-shaped Releases from finished Download to placed, verified file, with the real
//! Unpack, HeaderReader and Placer. Each Release in `fixtures/scene` holds a real H.264 video in
//! stored RAR 4 or RAR 5 volumes, beside a sample, an nfo, an sfv and a subtitles archive.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out their own Download and read their own Library"
)]

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bowerbird_core::PartState;
use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::WantId;
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile};
use bowerbird_engine::{Engine, JobState, Plugins};
use bowerbird_files::placer::FilePlacer;
use bowerbird_files::process::{HeaderReader, Unpack};
use common::World;
use serde_json::json;

/// What one Release should end as.
struct Scene {
    /// Its folder under `fixtures/scene`, and its Release name.
    release: &'static str,
    /// The Library path of the placed video, under the Media path.
    placed: &'static str,
    /// The video's bytes, as `make.py` packed it; changes whenever the fixtures are made again.
    bytes: u64,
    running_seconds: u64,
    width: u64,
    height: u64,
}

/// Every file under `dir`, with its bytes, by path relative to `dir`.
fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(at) = pending.pop() {
        for entry in std::fs::read_dir(&at).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let bytes = std::fs::read(&path).unwrap();
                found.insert(path.strip_prefix(dir).unwrap().to_path_buf(), bytes);
            }
        }
    }
    found
}

async fn tick(engine: &Engine) {
    for _ in 0..3 {
        engine.tick().await.unwrap();
    }
}

/// Searches `want`, completes its Download with the Release's whole folder, and checks the
/// video is placed and verified from its own headers, the Download untouched and no Unpack
/// folder left.
async fn run(world: &World, engine: &Engine, want: WantId, scene: &Scene) {
    let jobs = engine.search(want).await.unwrap();
    assert_eq!(jobs.len(), 1, "one Job");
    tick(engine).await;
    let added = world.client.added();
    assert_eq!(
        added.len(),
        1,
        "one Release taken, so its Download is `fake-1`"
    );
    assert_eq!(added[0].name, scene.release, "the Release taken");

    let download = world.path("downloads").join(scene.release);
    let seeded = files(&fixture(scene.release));
    for (relative, bytes) in &seeded {
        let path = download.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
    }
    let reported = seeded
        .iter()
        .map(|(relative, bytes)| DownloadFile {
            path: download.join(relative),
            bytes: bytes.len() as u64,
        })
        .collect();
    world
        .client
        .complete(&ClientDownloadId::new("fake-1"), reported);
    tick(engine).await;
    let (job, steps) = world.job(engine, &jobs[0]).await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");

    let rows = world
        .store
        .call(|c| {
            let mut statement = c.prepare("SELECT path, body FROM media_file")?;
            let rows = statement
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await
        .unwrap();
    let placed: Vec<(String, serde_json::Value)> = rows
        .into_iter()
        .map(|(path, body)| (path, serde_json::from_str(&body).unwrap()))
        .collect();
    assert_eq!(placed.len(), 1, "one video placed: {placed:#?}");
    let (path, body) = &placed[0];
    assert_eq!(path, scene.placed, "named as Radarr or Sonarr names it");
    let read = (
        body["running_seconds"].as_u64(),
        body["width"].as_u64(),
        body["height"].as_u64(),
    );
    let want = (
        Some(scene.running_seconds),
        Some(scene.width),
        Some(scene.height),
    );
    assert_eq!(read, want, "running time and picture read from the file");
    assert_eq!(body["unchecked"], serde_json::Value::Null, "Verify read it");
    let on_disk = std::fs::metadata(world.path("films").join(path)).unwrap();
    assert_eq!(on_disk.len(), scene.bytes, "the whole video");

    assert_eq!(files(&download), seeded, "the Download is untouched");
    let left: Vec<String> = std::fs::read_dir(world.path("films"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".bowerbird-unpack-"))
        .collect();
    assert!(left.is_empty(), "an Unpack folder was left: {left:?}");
}

fn plugins(world: &World, release: &str, bytes: u64) -> Plugins {
    let release = bowerbird_core::Release {
        bytes: Some(bytes),
        ..common::release_from("tracker", release)
    };
    Plugins {
        indexers: common::indexers(vec![("tracker", FakeFeed::finding(vec![release]))]),
        profiles: common::profiles(json!({"hd": {
            "levels": [{ "resolution": "1080p" }, { "resolution": "720p" }],
            "choose_after": "0s",
        }})),
        container_reader: Arc::new(HeaderReader),
        processor: Some(Arc::new(Unpack)),
        placer: Arc::new(FilePlacer),
        ..world.plugins()
    }
}

fn fixture(release: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/scene")
        .join(release)
}

/// The Release folder's size, as a tracker lists it.
fn release_bytes(release: &str) -> u64 {
    files(&fixture(release))
        .values()
        .map(|bytes| bytes.len() as u64)
        .sum()
}

async fn film(name: &str, year: u16, scene: Scene) {
    let world = World::new();
    let plugins = plugins(&world, scene.release, release_bytes(scene.release));
    let engine = world.engine(world.settings(), plugins);
    let (want, _) = world
        .matched_film(name, year, "hd", PartState::Missing, None)
        .await;
    run(&world, &engine, want.id, &scene).await;
}

async fn episode(name: &str, year: u16, episode: (u32, u32), scene: Scene) {
    let world = World::new();
    let plugins = plugins(&world, scene.release, release_bytes(scene.release));
    let engine = world.engine(world.settings(), plugins);
    let want = world.matched_show(name, year, "hd", &[episode], None).await;
    run(&world, &engine, want.id, &scene).await;
}

/// RAR 4 in the old naming: `.rar`, `.r00`, `.r01`.
#[tokio::test(start_paused = true)]
async fn a_rar4_film_in_r00_volumes_is_placed_and_verified() {
    film(
        "Copper Meadow",
        2019,
        Scene {
            release: "Copper.Meadow.2019.720p.BluRay.x264-PLOVER",
            placed: "Copper Meadow (2019)/Copper Meadow (2019) [Bluray-720p].mkv",
            bytes: 10_720,
            running_seconds: 117 * 60,
            width: 1280,
            height: 720,
        },
    )
    .await;
}

/// RAR 4 in the `.partNN.rar` naming, an episode.
#[tokio::test(start_paused = true)]
async fn a_rar4_episode_in_part_volumes_is_placed_and_verified() {
    episode(
        "Quiet Orchard",
        2020,
        (2, 3),
        Scene {
            release: "Quiet.Orchard.S02E03.1080p.WEB.H264-PLOVER",
            placed: "Quiet Orchard (2020)/Season 02/Quiet Orchard - S02E03 [WEBDL-1080p].mkv",
            bytes: 6_130,
            running_seconds: 22 * 60,
            width: 1920,
            height: 1080,
        },
    )
    .await;
}

/// RAR 5, `.partNN.rar`, a scope picture that is still 1080p.
#[tokio::test(start_paused = true)]
async fn a_rar5_film_in_part_volumes_is_placed_and_verified() {
    film(
        "Tin Lighthouse",
        2016,
        Scene {
            release: "Tin.Lighthouse.2016.1080p.BluRay.x264-PLOVER",
            placed: "Tin Lighthouse (2016)/Tin Lighthouse (2016) [Bluray-1080p].mkv",
            bytes: 12_451,
            running_seconds: 101 * 60,
            width: 1920,
            height: 800,
        },
    )
    .await;
}
