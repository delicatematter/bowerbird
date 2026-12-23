//! The folder check's filesystem kind (#2946): read without writing, in Shadow too, and Plain
//! when `statfs` names no kind it knows.
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bowerbird_core::id::JobId;
use bowerbird_core::plugin::{
    DestinationPath, Placed, PlacementMethod, Placer, Retire, SourcePath, StorageProbe,
};
use bowerbird_core::{Mode, OperationError};
use bowerbird_files::placer::FilePlacer;
use common::{Rig, World};
use futures::future::BoxFuture;
use serde_json::json;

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

#[tokio::test]
async fn the_folder_check_names_the_filesystem_and_in_shadow_writes_nothing() {
    for (mode, name, kind, unsure) in [
        (Mode::Shadow, "zfs", "zfs", false),
        (Mode::Active, "nfs", "plain", true),
    ] {
        let mut world = World::new();
        world.mode = mode;
        let naming = Arc::new(Naming {
            name,
            probes: AtomicUsize::new(0),
        });
        let rig = Rig::with(world, json!({}), |plugins| plugins.placer = naming.clone());
        let folder = rig.path("typed");
        std::fs::create_dir_all(&folder).unwrap();
        let checked = rig.engine.check_folder(folder.clone(), None).await;
        let checked = serde_json::to_value(checked).unwrap();
        assert_eq!(
            checked["filesystem"],
            json!({"kind": kind, "unsure": unsure}),
            "{name}"
        );
        if mode == Mode::Shadow {
            assert_eq!(checked.get("found"), None);
            assert_eq!(naming.probes.load(Ordering::Relaxed), 0);
            assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
        }
    }
}
