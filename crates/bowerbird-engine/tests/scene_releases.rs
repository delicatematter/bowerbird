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

use crate::common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bowerbird_core::PartState;
use bowerbird_core::fake::FakeFeed;
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile};
use bowerbird_engine::JobState;
use bowerbird_files::placer::FilePlacer;
use bowerbird_files::process::{HeaderReader, Unpack};
use common::{Rig, World, levels, release_from};
use serde_json::json;

/// One Release and what it should end as.
struct Scene {
    title: &'static str,
    year: u16,
    /// Its season and number; a film has none.
    episode: Option<(u32, u32)>,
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

/// Searches the Title, completes its Download with the Release's whole folder, and checks the
/// video is placed and verified from its own headers, the Download untouched and no Unpack
/// folder left.
async fn run(scene: &Scene) {
    let release = scene.release;
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/scene");
    let seeded = files(&fixture.join(release));
    let found = bowerbird_core::Release {
        // The folder's size, as a tracker lists it.
        bytes: Some(seeded.values().map(|bytes| bytes.len() as u64).sum()),
        ..release_from("tracker", release)
    };
    let profile = json!({ "hd": levels(&["1080p", "720p"]) });
    let rig = Rig::with(World::new(), profile, |plugins| {
        plugins.indexers = common::indexers(vec![("tracker", FakeFeed::finding(vec![found]))]);
        plugins.container_reader = Arc::new(HeaderReader);
        plugins.processor = Some(Arc::new(Unpack));
        plugins.placer = Arc::new(FilePlacer);
    });
    let (title, year) = (scene.title, scene.year);
    let want = match scene.episode {
        Some(episode) => rig.matched_show(title, year, "hd", &[episode], None).await,
        None => {
            let film = rig.matched_film(title, year, "hd", PartState::Missing, None);
            film.await.0
        }
    };
    let jobs = rig.engine.search(want.id).await.unwrap();
    assert_eq!(jobs.len(), 1, "{release}: one Job");
    rig.tick().await;
    // One Release taken, so its Download is `fake-1`.
    assert_eq!(rig.taken(), [release], "the Release taken");

    let download = rig.path("downloads").join(release);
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
    rig.client
        .complete(&ClientDownloadId::new("fake-1"), reported);
    rig.tick().await;
    let (job, steps) = rig.job(&rig.engine, &jobs[0]).await;
    assert_eq!(job.state, JobState::Succeeded, "{release}: {steps:#?}");

    let rows = rig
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
    assert_eq!(placed.len(), 1, "{release}: one video placed: {placed:#?}");
    let (path, body) = &placed[0];
    assert_eq!(
        path, scene.placed,
        "{release}: named as Radarr or Sonarr names it"
    );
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
    assert_eq!(
        read, want,
        "{release}: running time and picture read from the file"
    );
    assert_eq!(
        body["unchecked"],
        serde_json::Value::Null,
        "{release}: Verify read it"
    );
    let on_disk = std::fs::metadata(rig.path("films").join(path)).unwrap();
    assert_eq!(on_disk.len(), scene.bytes, "{release}: the whole video");

    assert_eq!(
        files(&download),
        seeded,
        "{release}: the Download is untouched"
    );
    let left: Vec<String> = std::fs::read_dir(rig.path("films"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".bowerbird-unpack-"))
        .collect();
    assert!(
        left.is_empty(),
        "{release}: an Unpack folder was left: {left:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_film_or_episode_in_rar4_or_rar5_volumes_is_placed_and_verified() {
    for scene in [
        // RAR 4 in the old naming: `.rar`, `.r00`, `.r01`.
        Scene {
            title: "Copper Meadow",
            year: 2019,
            episode: None,
            release: "Copper.Meadow.2019.720p.BluRay.x264-PLOVER",
            placed: "Copper Meadow (2019)/Copper Meadow (2019) [Bluray-720p].mkv",
            bytes: 10_720,
            running_seconds: 117 * 60,
            width: 1280,
            height: 720,
        },
        // RAR 5, `.partNN.rar`, a scope picture that is still 1080p.
        Scene {
            title: "Tin Lighthouse",
            year: 2016,
            episode: None,
            release: "Tin.Lighthouse.2016.1080p.BluRay.x264-PLOVER",
            placed: "Tin Lighthouse (2016)/Tin Lighthouse (2016) [Bluray-1080p].mkv",
            bytes: 12_451,
            running_seconds: 101 * 60,
            width: 1920,
            height: 800,
        },
        // RAR 4 in the `.partNN.rar` naming.
        Scene {
            title: "Quiet Orchard",
            year: 2020,
            episode: Some((2, 3)),
            release: "Quiet.Orchard.S02E03.1080p.WEB.H264-PLOVER",
            placed: "Quiet Orchard (2020)/Season 02/Quiet Orchard - S02E03 [WEBDL-1080p].mkv",
            bytes: 6_130,
            running_seconds: 22 * 60,
            width: 1920,
            height: 1080,
        },
    ] {
        run(&scene).await;
    }
}
