//! In Shadow the folder check writes nothing in the folder.
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::sync::Arc;

use bowerbird_core::Mode;
use bowerbird_files::placer::FilePlacer;
use common::{Rig, World};
use serde_json::json;

#[tokio::test]
async fn in_shadow_the_folder_check_writes_nothing() {
    for (mode, probed) in [(Mode::Shadow, false), (Mode::Active, true)] {
        let mut world = World::new();
        world.mode = mode;
        let rig = Rig::with(world, json!({}), |plugins| {
            plugins.placer = Arc::new(FilePlacer);
        });
        let folder = rig.path("typed");
        std::fs::create_dir_all(&folder).unwrap();
        let before = std::fs::metadata(&folder).unwrap().modified().unwrap();
        let checked = rig.engine.check_folder(folder.clone(), None).await;
        assert!(checked.folder);
        assert_eq!(checked.found.is_some(), probed, "{mode:?}");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0, "{mode:?}");
        let after = std::fs::metadata(&folder).unwrap().modified().unwrap();
        assert_eq!(after != before, probed, "{mode:?}: written to");
    }
}
