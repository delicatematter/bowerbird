//! A Download's files Bowerbird cannot read are a person's to fix, not the Release's: with
//! the real Unpack, HeaderReader and Placer on a temp folder.
#![allow(clippy::unwrap_used, reason = "test helpers")]
#![allow(clippy::disallowed_methods, reason = "tests set up their own files")]

use crate::common;

use std::io::Write as _;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{PartId, WantId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile};
use bowerbird_core::{PartState, Release};
use bowerbird_engine::StepResult;
use bowerbird_files::placer::FilePlacer;
use common::{Rig, World, hd, release_from};
use serde_json::json;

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

struct Hunt(Rig);

impl Deref for Hunt {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.0
    }
}

fn hunt(found: Vec<Release>) -> Hunt {
    let mut world = World::with_media_paths(|dir| vec![("media", dir.join("media"))]);
    world.storage.allow_unchecked_files = false;
    Hunt(Rig::with(world, hd(), |plugins| {
        plugins.indexers = common::indexers(vec![("fake", FakeFeed::finding(found))]);
        plugins.processor = Some(Arc::new(bowerbird_files::process::Unpack));
        plugins.container_reader = Arc::new(bowerbird_files::process::HeaderReader);
        plugins.placer = Arc::new(FilePlacer);
    }))
}

impl Hunt {
    fn download(&self, relative: &str, bytes: &[u8]) -> DownloadFile {
        let path = self.path("downloads").join(relative);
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
        let root = self.path("media");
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
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    let jobs = h.engine.search(want.id.clone()).await.unwrap();
    h.engine.tick().await.unwrap();
    let files = files(&h);
    h.client.complete(&ClientDownloadId::new("fake-1"), files);
    h.engine.tick().await.unwrap();
    let (_, steps) = h.job(&h.engine, &jobs[0]).await;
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
    h.store
        .call(move |c| Ok(bowerbird_wants::want::part(c, &part)?.state))
        .await
        .unwrap()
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

/// The Job's reason names the file and what to check.
fn names_the_cause(steps: &[String], step: &str, file: &str) {
    let failed = format!("{step} Failed: ");
    assert!(
        steps.iter().any(|s| s.starts_with(&failed)
            && s.contains(&format!("/not-mounted/{NAME}/{file}"))
            && s.contains("path mapping")),
        "{steps:#?}"
    );
    assert!(!steps.iter().any(|s| s.contains("Rejected")), "{steps:#?}");
}

/// A file Bowerbird cannot see refuses no Release and has no other taken. A person fixes the
/// mapping: the next search takes the Release again, and the file of the Download the client
/// holds is placed.
#[tokio::test]
async fn a_download_bowerbird_cannot_see_refuses_nothing_and_is_placed_once_it_can() {
    for (file, step) in [
        ("sparks-dune.rar", "processor"),
        ("sparks-dune.avi", "verify"),
    ] {
        let Finished {
            h,
            steps,
            state,
            want,
            part,
        } = unseen(file).await;
        assert_eq!(state, PartState::Missing, "{file}: unseen: {steps:#?}");
        names_the_cause(&steps, step, file);
        h.engine.tick().await.unwrap();
        assert_eq!(h.taken(), [NAME], "{file}: unseen, no other: {steps:#?}");

        let mapped = h.download(&format!("{NAME}/sparks-dune.avi"), FILM);
        let download = ClientDownloadId::new("fake-1");
        h.client.set_files(&download, vec![mapped]);
        h.engine.search(want).await.unwrap();
        h.engine.tick().await.unwrap();
        h.engine.tick().await.unwrap();
        assert_eq!(h.taken(), [NAME], "{file}: mapped, not sent again");
        let removed = h.client.removed();
        assert_eq!(removed, Vec::new(), "{file}: mapped, the download stays");
        let state = part_state(&h, &part).await;
        assert_eq!(state, PartState::Available, "{file}: mapped");
        assert_eq!(h.files().len(), 1, "{file}: mapped: {:?}", h.files());
    }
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
        let Finished { h, steps, .. } =
            finished(|h| vec![h.download(&format!("{NAME}/{file}"), &bytes)]).await;
        h.engine.tick().await.unwrap();
        assert!(
            steps
                .iter()
                .any(|s| s.starts_with(&format!("{step} Rejected: "))),
            "{file}: {steps:#?}"
        );
        assert_eq!(h.taken().len(), 2, "{file}: the next release is taken");
    }
}

/// Each limit is read when a download is unpacked, so a saved one counts from the next.
#[tokio::test]
async fn an_archive_is_held_to_the_limits_in_the_settings() {
    let two = zip_of(&[("sparks-dune.avi", FILM), ("sparks-dune.nfo", b"about")]);
    // Zeros after the film: 17 MiB, from a few KB.
    let mut padded = FILM.to_vec();
    padded.resize(17 << 20, 0);
    let mut out = std::io::Cursor::new(Vec::new());
    let mut writer = zip::ZipWriter::new(&mut out);
    let deflated = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    writer.start_file("sparks-dune.avi", deflated).unwrap();
    writer.write_all(&padded).unwrap();
    writer.finish().unwrap();
    let small = out.into_inner();
    let share = format!("{}%", 100 * padded.len().div_ceil(small.len()));

    for (key, value, archive, placed) in [
        ("max_archive_entries", json!(1), &two, false),
        ("max_archive_entries", json!(2), &two, true),
        ("max_unpacked_size", json!("200%"), &small, false),
        ("max_unpacked_size", json!(share), &small, true),
    ] {
        let mut h = hunt(vec![release_from("fake", NAME)]);
        let (engine, saving) = h.saving_engine(h.plugins.clone());
        h.0.engine = engine;
        let (want, part) = h
            .matched_film("Dune", 2021, "hd", PartState::Missing, None)
            .await;
        let jobs = h.engine.search(want.id.clone()).await.unwrap();
        h.engine.tick().await.unwrap();
        saving.save(&format!("security.{key}"), value.clone());
        let file = h.download(&format!("{NAME}/sparks-dune.zip"), archive);
        h.client
            .complete(&ClientDownloadId::new("fake-1"), vec![file]);
        h.engine.tick().await.unwrap();
        let (_, steps) = h.job(&h.engine, &jobs[0]).await;
        let state = part_state(&h, &part).await;
        let case = format!("{key} {value}: {:#?}", said(&steps));
        assert_eq!(state == PartState::Available, placed, "{case}");
        let refused = said(&steps)
            .iter()
            .any(|s| s.starts_with("processor Rejected: "));
        assert_eq!(refused, !placed, "{case}");
    }
}
