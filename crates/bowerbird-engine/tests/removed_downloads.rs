//! Invariant 12: a Library file outlives its Download in qBittorrent, however it was placed.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out their own Download, remove it as qBittorrent does and read their own Library"
)]

use crate::common;

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::JobId;
use bowerbird_core::plugin::{
    ClientDownloadId, DestinationPath, DownloadFile, Placed, PlacementMethod, Placer, Retire,
    SourcePath, StorageProbe,
};
use bowerbird_core::{OperationError, PartState, RemoveWhen, SeedingRule, Span};
use bowerbird_engine::{JobState, Plugins};
use bowerbird_files::placer::FilePlacer;
use bowerbird_files::process::{HeaderReader, Unpack};
use common::{World, fixed};
use futures::future::BoxFuture;
use serde_json::json;

/// The real Placer, a Download's own file placed by `0` alone. An unpacked video is Bowerbird's
/// and keeps the methods the engine gives.
struct Only(PlacementMethod);

impl Placer for Only {
    fn place(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
        retire: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        let only = [self.0];
        let methods = if self.0 == PlacementMethod::Move {
            methods
        } else {
            &only
        };
        FilePlacer.place(source, destination, job, methods, retire)
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        FilePlacer.probe(dir)
    }
}

const RELEASE: &str = "Copper.Meadow.2019.720p.BluRay.x264-PLOVER";
const PLACED: &str = "films/Copper Meadow (2019)/Copper Meadow (2019) [Bluray-720p].mkv";

/// The Release in stored RAR volumes, copied into the downloads folder.
fn archives(download: &Path) -> Vec<DownloadFile> {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/scene")
        .join(RELEASE);
    let mut found = Vec::new();
    let mut pending = vec![fixture.clone()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let from = entry.unwrap().path();
            if from.is_dir() {
                pending.push(from);
                continue;
            }
            let path = download.join(from.strip_prefix(&fixture).unwrap());
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let bytes = std::fs::copy(&from, &path).unwrap();
            found.push(DownloadFile { path, bytes });
        }
    }
    found
}

/// Places the film by `method` (`move`: out of archives), removes its Download with its files,
/// by a `managed` rule or by a person in qBittorrent, and reads the Library file after.
async fn removed_after_placing(method: PlacementMethod, managed: bool) {
    let case = format!("{method}, managed {managed}");
    let world = World::new();
    let download = world.path("downloads").join(RELEASE);
    let unpacked = method == PlacementMethod::Move;
    let files = if unpacked {
        archives(&download)
    } else {
        let path = download.join("copper.meadow.mkv");
        std::fs::create_dir_all(&download).unwrap();
        std::fs::write(&path, b"the film").unwrap();
        vec![DownloadFile { path, bytes: 8 }]
    };
    let release = bowerbird_core::Release {
        bytes: Some(files.iter().map(|file| file.bytes).sum()),
        ..common::release_from("tracker", RELEASE)
    };
    let default = world.plugins();
    let plugins = Plugins {
        indexers: common::indexers(vec![("tracker", FakeFeed::finding(vec![release]))]),
        profiles: common::profiles(json!({"hd": {"levels": [{"resolution": "720p"}]}})),
        container_reader: if unpacked {
            Arc::new(HeaderReader)
        } else {
            default.container_reader.clone()
        },
        processor: Some(Arc::new(Unpack)),
        placer: Arc::new(Only(method)),
        seeding_rules: fixed(SeedingRule {
            managed,
            ratio: None,
            seed_time: Some(Span::from_seconds(0)),
            remove_when: RemoveWhen::Any,
        }),
        ..default
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, _) = world
        .matched_film("Copper Meadow", 2019, "hd", PartState::Missing, None)
        .await;
    let jobs = engine.search(want.id).await.unwrap();
    engine.tick().await.unwrap();
    let id = ClientDownloadId::new("fake-1");
    let source = files[0].path.clone();
    world.client.complete(&id, files);
    for _ in 0..3 {
        engine.tick().await.unwrap();
    }
    let (job, steps) = world.job(&engine, &jobs[0]).await;
    assert_eq!(job.state, JobState::Succeeded, "{case}: {steps:#?}");

    let placed = world.path(PLACED);
    let inode = |path: &Path| std::fs::metadata(path).unwrap().ino();
    assert_eq!(
        inode(&placed) == inode(&source),
        method == PlacementMethod::Hardlink,
        "{case}: only a hard link shares the file"
    );
    let before = common::read(&placed);
    if managed {
        assert_eq!(world.client.removed(), [id], "{case}: {steps:#?}");
        assert_eq!(world.client.kept_files(), [], "{case}: with its files");
    }
    std::fs::remove_dir_all(&download).unwrap();
    assert_eq!(common::read(&placed), before, "{case}");
}

#[tokio::test]
async fn removing_a_download_leaves_the_library_file_however_it_was_placed() {
    let mut methods = vec![
        PlacementMethod::Hardlink,
        PlacementMethod::Copy,
        PlacementMethod::Move,
    ];
    // `copy_file_range` is Linux's.
    if cfg!(target_os = "linux") {
        methods.push(PlacementMethod::BlockShare);
    }
    for method in methods {
        for managed in [true, false] {
            removed_after_placing(method, managed).await;
        }
    }
}
