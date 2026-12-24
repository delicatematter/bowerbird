//! In Shadow the folder check runs no probe, and only the copy check writes in the folder.
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::sync::Arc;

use bowerbird_core::Mode;
use bowerbird_files::placer::FilePlacer;
use common::{Rig, World};
use serde_json::json;

#[tokio::test]
async fn in_shadow_the_folder_check_does_not_probe_and_leaves_nothing() {
    for (mode, probed) in [(Mode::Shadow, false), (Mode::Active, true)] {
        let mut world = World::new();
        world.mode = mode;
        let rig = Rig::with(world, json!({}), |plugins| {
            plugins.placer = Arc::new(FilePlacer);
        });
        let (folder, downloads) = (rig.path("typed"), rig.path("downloads"));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::create_dir_all(&downloads).unwrap();
        rig.client.set_save_path(downloads.clone());
        let before = std::fs::metadata(&folder).unwrap().modified().unwrap();
        let checked = rig.engine.check_folder(folder.clone(), None, None).await;
        assert!(checked.folder);
        assert_eq!(checked.found.is_some(), probed, "{mode:?}");
        assert!(!checked.copies, "{mode:?}: one filesystem");
        for folder in [&folder, &downloads] {
            assert_eq!(std::fs::read_dir(folder).unwrap().count(), 0, "{mode:?}");
        }
        let after = std::fs::metadata(&folder).unwrap().modified().unwrap();
        assert_ne!(after, before, "{mode:?}: the copy check writes there");
    }
}
