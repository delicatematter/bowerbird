//! The folder check's filesystem kind (#2946): read without writing, in Shadow too, and Plain
//! when `statfs` names no kind it knows.
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bowerbird_core::Mode;
use bowerbird_core::OperationError;
use bowerbird_core::id::JobId;
use bowerbird_core::plugin::{
    DestinationPath, Placed, PlacementMethod, Placer, Retire, SourcePath, StorageProbe,
};
use bowerbird_files::placer::FilePlacer;
use common::World;
use futures::future::BoxFuture;
use serde_json::{Value, json};

/// The real Placer on a filesystem `statfs` would name `name`, counting its probes.
struct Naming {
    name: &'static str,
    probes: AtomicUsize,
}

impl Placer for Naming {
    fn place(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
        retire: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        FilePlacer.place(source, destination, job, methods, retire)
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        self.probes.fetch_add(1, Ordering::Relaxed);
        FilePlacer.probe(dir)
    }

    fn filesystem_name(&self, _: &Path) -> String {
        self.name.to_owned()
    }
}

async fn check(mode: Mode, name: &'static str) -> (Value, usize, Vec<PathBuf>) {
    let world = World::new();
    let naming = Arc::new(Naming {
        name,
        probes: AtomicUsize::new(0),
    });
    let mut plugins = world.plugins();
    plugins.placer = naming.clone();
    let engine = world.engine_as(
        mode,
        world.settings(),
        plugins,
        world.library_config.clone(),
    );
    let folder = world.path("typed");
    std::fs::create_dir_all(&folder).unwrap();
    let checked = engine.check_folder(folder.clone(), None).await;
    let left = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    (
        serde_json::to_value(checked).unwrap(),
        naming.probes.load(Ordering::Relaxed),
        left,
    )
}

#[tokio::test]
async fn in_shadow_the_folder_check_names_the_filesystem_and_writes_nothing() {
    let (checked, probes, left) = check(Mode::Shadow, "zfs").await;
    assert_eq!(
        checked["filesystem"],
        json!({"kind": "zfs", "unsure": false})
    );
    assert_eq!(checked.get("found"), None);
    assert_eq!(probes, 0);
    assert_eq!(left, Vec::<PathBuf>::new());
}

#[tokio::test]
async fn a_filesystem_it_cannot_tell_answers_plain_and_says_so() {
    let (checked, _, _) = check(Mode::Active, "nfs").await;
    assert_eq!(
        checked["filesystem"],
        json!({"kind": "plain", "unsure": true})
    );
}
