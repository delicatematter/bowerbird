//! A Download's files Bowerbird cannot read are a person's to fix, not the Release's: with
//! the real Unpack, HeaderReader and Placer on a temp folder.
#![allow(clippy::unwrap_used, reason = "test helpers")]
#![allow(clippy::disallowed_methods, reason = "tests set up their own files")]

mod common;

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, PartId, WantId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile, IndexerProtocol};
use bowerbird_core::{PartState, Release};
use bowerbird_engine::{Engine, EngineSettings, Indexers, Plugins, StepResult};
use bowerbird_files::placer::FilePlacer;
use common::{World, release_from};

const FILM: &[u8] = include_bytes!("fixtures/ffmpeg/film-1h52m-1920x800.avi");

fn zip_of(members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    let mut writer = zip::ZipWriter::new(&mut out);
    for (name, bytes) in members {
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        writer.start_file(*name, options).unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap();
    out.into_inner()
}

struct Hunt {
    world: World,
    engine: Engine,
}

fn hunt(found: Vec<Release>) -> Hunt {
    let world = World::with_media_paths(|dir| vec![("media", dir.join("media"))]);
    let indexers: Arc<Indexers> = Arc::new(move || {
        let indexer: Arc<dyn IndexerProtocol> = FakeFeed::finding(found.clone());
        BTreeMap::from([(IndexerId::new("fake"), indexer)])
    });
    let plugins = Plugins {
        indexers,
        profiles: common::profiles(serde_json::json!({"hd": {
            "levels": [{ "resolution": "1080p" }],
            "choose_after": "0s",
        }})),
        processor: Some(Arc::new(bowerbird_files::process::Unpack)),
        container_reader: Arc::new(bowerbird_files::process::HeaderReader),
        placer: Arc::new(FilePlacer),
        ..world.plugins()
    };
    let settings = EngineSettings {
        take_files_it_cannot_check: false,
        ..world.settings()
    };
    let engine = world.engine(settings, plugins);
    Hunt { world, engine }
}

impl Hunt {
    fn download(&self, relative: &str, bytes: &[u8]) -> DownloadFile {
        let path = self.world.path("downloads").join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        DownloadFile {
            path,
            bytes: bytes.len() as u64,
        }
    }

    fn files(&self) -> Vec<String> {
        fn walk(root: &Path, dir: &Path, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(root, &path, found);
                } else {
                    found.push(
                        path.strip_prefix(root)
                            .unwrap()
                            .to_string_lossy()
                            .into_owned(),
                    );
                }
            }
        }
        let root = self.world.path("media");
        let mut found = Vec::new();
        walk(&root, &root, &mut found);
        found.sort();
        found
    }
}

fn said(steps: &[StepResult]) -> Vec<String> {
    steps
        .iter()
        .map(|s| format!("{} {:?}: {}", s.step, s.outcome, s.reason))
        .collect()
}

const NAME: &str = "Dune.2021.1080p.BluRay.x264-SPARKS";

struct Finished {
    h: Hunt,
    steps: Vec<String>,
    state: PartState,
    want: WantId,
    part: PartId,
}

/// The first of two Releases is taken and its Download completes with `files`.
async fn finished(files: impl FnOnce(&Hunt) -> Vec<DownloadFile>) -> Finished {
    let h = hunt(vec![
        release_from("fake", NAME),
        release_from("fake", &NAME.replace("SPARKS", "OTHER")),
    ]);
    let (want, part) = h
        .world
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    let jobs = h.engine.search(want.id.clone()).await.unwrap();
    h.engine.tick().await.unwrap();
    let files = files(&h);
    h.world
        .client
        .complete(&ClientDownloadId::new("fake-1"), files);
    h.engine.tick().await.unwrap();
    let (_, steps) = h.world.job(&h.engine, &jobs[0]).await;
    let state = part_state(&h, &part).await;
    Finished {
        h,
        steps: said(&steps),
        state,
        want: want.id,
        part,
    }
}

async fn part_state(h: &Hunt, part: &PartId) -> PartState {
    let part = part.clone();
    h.world
        .store
        .call(move |c| Ok(bowerbird_wants::want::part(c, &part)?.state))
        .await
        .unwrap()
}

fn taken(h: &Hunt) -> Vec<String> {
    h.world.client.added().into_iter().map(|r| r.name).collect()
}

/// The client names files Bowerbird cannot see: a path mapping missing, a share not mounted.
async fn unseen(file: &str) -> Finished {
    let path = PathBuf::from(format!("/not-mounted/{NAME}/{file}"));
    finished(|_| {
        vec![DownloadFile {
            path,
            bytes: FILM.len() as u64,
        }]
    })
    .await
}

/// Needs help names the file and what to check.
fn asks_for_help(steps: &[String], step: &str, file: &str) {
    let failed = format!("{step} Failed: ");
    assert!(
        steps.iter().any(|s| s.starts_with(&failed)
            && s.contains(&format!("/not-mounted/{NAME}/{file}"))
            && s.contains("path mapping")),
        "{steps:#?}"
    );
    assert!(!steps.iter().any(|s| s.contains("Rejected")), "{steps:#?}");
}

#[tokio::test]
async fn an_archive_bowerbird_cannot_see_refuses_no_release() {
    let Finished {
        h, steps, state, ..
    } = unseen("sparks-dune.rar").await;
    h.engine.tick().await.unwrap();
    let taken = taken(&h);
    assert_eq!(
        taken.len(),
        1,
        "a second Release was taken: {taken:?} {steps:#?}"
    );
    assert_eq!(state, PartState::NeedsHelp, "{steps:#?}");
    asks_for_help(&steps, "processor", "sparks-dune.rar");
}

#[tokio::test]
async fn a_video_bowerbird_cannot_see_refuses_no_release() {
    let Finished {
        h, steps, state, ..
    } = unseen("sparks-dune.mkv").await;
    h.engine.tick().await.unwrap();
    let taken = taken(&h);
    assert_eq!(
        taken.len(),
        1,
        "a second Release was taken: {taken:?} {steps:#?}"
    );
    assert_eq!(state, PartState::NeedsHelp, "{steps:#?}");
    asks_for_help(&steps, "verify", "sparks-dune.mkv");
}

/// A person fixes the mapping and tries the Part again: the Release is taken again, the
/// client answers with the Download it holds, and its file is placed.
#[tokio::test]
async fn once_the_files_can_be_read_a_retry_places_the_same_download() {
    let Finished {
        h,
        state,
        want,
        part,
        ..
    } = unseen("sparks-dune.avi").await;
    assert_eq!(state, PartState::NeedsHelp);
    let mapped = h.download(&format!("{NAME}/sparks-dune.avi"), FILM);
    let download = ClientDownloadId::new("fake-1");
    h.world.client.set_files(&download, vec![mapped]);

    let mut registry = bowerbird_core::Registry::default();
    bowerbird_engine::register(&mut registry, &h.engine, &h.world.store).unwrap();
    let context = bowerbird_core::CallContext {
        caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let input = serde_json::json!({ "part_id": part.as_str(), "keep": true });
    registry
        .call(context, "refusal_clear", input)
        .await
        .unwrap();
    h.engine.search(want).await.unwrap();
    h.engine.tick().await.unwrap();
    h.engine.tick().await.unwrap();

    assert_eq!(taken(&h), [NAME, NAME], "only the same Release again");
    assert_eq!(h.world.client.removed(), Vec::new(), "the Download stays");
    assert_eq!(part_state(&h, &part).await, PartState::Available);
    assert_eq!(h.files().len(), 1, "{:?}", h.files());
}

/// Bytes Bowerbird read and found wrong still refuse the Release, and the next is taken.
#[tokio::test]
async fn a_damaged_file_bowerbird_can_read_still_refuses_its_release() {
    let mut damaged = zip_of(&[("sparks-dune.avi", FILM)]);
    let middle = damaged.len() / 2;
    damaged[middle] ^= 0xff;
    let not_a_video = b"not a video at all, though named as one".repeat(64);
    for (file, bytes, step) in [
        ("sparks-dune.zip", damaged, "processor"),
        ("sparks-dune.mkv", not_a_video, "verify"),
    ] {
        let Finished {
            h, steps, state, ..
        } = finished(|h| vec![h.download(&format!("{NAME}/{file}"), &bytes)]).await;
        h.engine.tick().await.unwrap();
        assert!(
            steps
                .iter()
                .any(|s| s.starts_with(&format!("{step} Rejected: "))),
            "{file}: {steps:#?}"
        );
        assert_ne!(state, PartState::NeedsHelp, "{file}: {steps:#?}");
        assert_eq!(taken(&h).len(), 2, "{file}: the next Release is taken");
    }
}
