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
        let checked = rig
            .engine
            .check_folder(folder.clone(), None, None, None)
            .await;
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

/// An edit not saved yet is what a folder is checked against, not the Library saved: a Media
/// path moved away in it is in the way no more, and one moved there is.
#[tokio::test]
async fn a_folder_is_checked_against_the_media_paths_as_edited() {
    let rig = Rig::with(World::new(), json!({}), |_| {});
    let folder = |name: &str| rig.path(name);
    for (what, films, downloads, overlaps) in [
        ("saved", None, "apart", true),
        ("moved away", Some("films/a"), "apart", false),
        ("moved there", Some("films/b"), "apart", true),
        ("its downloads there", Some("films/a"), "films/b", true),
    ] {
        let edited = films.map(
            |films| json!([{"id": "films", "path": folder(films), "download_folder": folder(downloads)}]),
        );
        let typed = json!({"path": folder("films/b"), "media_paths": edited});
        let checked = rig.call("media_path_check", typed).await;
        assert_eq!(
            checked["overlaps"].is_string(),
            overlaps,
            "{what}: {checked}"
        );
    }
    for (films, overlaps) in [
        (None, true),
        (Some("films/a"), false),
        (Some("films/b"), true),
    ] {
        let edited = films.map(|films| json!([{"id": "films", "path": folder(films)}]));
        let typed = json!({"path": folder("films/b"), "downloads": true, "media_paths": edited});
        let checked = rig.call("media_path_check", typed).await;
        assert_eq!(
            checked["overlaps"].is_string(),
            overlaps,
            "{films:?}: {checked}"
        );
    }
}
