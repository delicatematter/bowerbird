//! Whether files placed in each Media path are copied from the download folder, and who is told.
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::id::{LibraryId, MediaPathId};
use bowerbird_core::plugin::PlacedAs;
use bowerbird_core::{ErrorKind, Library, Mode, OperationError, WarningKind};
use bowerbird_library::LibraryConfig;
use common::{Rig, World};
use serde_json::{Value, json};
use tokio::sync::watch;

type Saved = watch::Sender<Arc<BTreeMap<LibraryId, Library>>>;

fn library(world: &World, change: impl FnOnce(&mut Value)) -> Arc<BTreeMap<LibraryId, Library>> {
    let mut library = json!({
        "media_paths": [
            {"id": "kids", "path": world.path("kids"), "films": true, "tags": [["kids"]]},
            {"id": "films", "path": world.path("films"), "films": true},
            {"id": "tv", "path": world.path("tv"), "shows": true},
        ],
    });
    change(&mut library);
    let library: Library = serde_json::from_value(library).unwrap();
    Arc::new(BTreeMap::from([(LibraryId::new(Library::ID), library)]))
}

/// Downloads are saved in `downloads`, since no Media path has its own folder.
fn rig(mode: Mode) -> (Rig, Saved) {
    let mut world = World::with_media_paths(|dir| {
        (["kids", "films", "tv"].into_iter())
            .map(|id| (id, dir.join(id)))
            .collect()
    });
    world.mode = mode;
    let saved = watch::Sender::new(library(&world, |_| {}));
    world.library_config = LibraryConfig::new(saved.subscribe());
    world.client.set_save_path(world.path("downloads"));
    (Rig::with(world, json!({}), |_| {}), saved)
}

impl Rig {
    /// Files placed in `id` are `placed` from now on.
    fn placed_as(&self, id: &str, placed: PlacedAs) {
        self.placer.place_as(self.path(id), placed);
    }

    /// A start of the worker, or one of its later rounds; the Media paths it checked.
    async fn round(&self, start: bool) -> Vec<(PathBuf, PathBuf)> {
        self.engine.check_copies(start).await.unwrap();
        self.placer.take_checked()
    }

    fn copies(&self, id: &str) -> bool {
        let checks = self.engine.library_scan().copy_checks();
        checks.copies(&MediaPathId::new(id))
    }

    /// Each open Warning: the Media paths it names, and whether it is dismissed.
    async fn warned(&self) -> Vec<(Vec<String>, bool)> {
        let open = self.open_warnings(WarningKind::FilesCopied).await;
        (open.into_iter())
            .map(|open| (open.paths, open.dismissed.is_some()))
            .collect()
    }
}

/// Each Media path is checked once, from its own download folder or the client's, and again only
/// when one of the two folders is another.
#[tokio::test]
async fn a_media_path_is_checked_again_only_when_a_folder_changes() {
    for mode in [Mode::Shadow, Mode::Active] {
        let (rig, saved) = rig(mode);
        let of = |downloads: &str, ids: &[&str]| -> Vec<_> {
            (ids.iter())
                .map(|id| (rig.path(downloads), rig.path(id)))
                .collect()
        };
        rig.placed_as("films", PlacedAs::Copy);
        rig.placed_as("tv", PlacedAs::Shared);
        assert!(!rig.copies("films"), "{mode:?}: not checked yet");
        let start = rig.round(true).await;
        assert_eq!(start, of("downloads", &["kids", "films", "tv"]), "{mode:?}");
        let found = ["kids", "films", "tv"].map(|id| rig.copies(id));
        assert_eq!(found, [false, true, false], "{mode:?}");
        assert_eq!(rig.round(false).await, [], "{mode:?}: nothing changed");

        let own = rig.path("own");
        let with_own = |l: &mut Value| l["media_paths"][1]["download_folder"] = json!(own);
        saved.send_replace(library(&rig, with_own));
        rig.placed_as("films", PlacedAs::HardLink);
        let round = rig.round(false).await;
        assert_eq!(round, of("own", &["films"]), "{mode:?}: its own folder");
        assert!(!rig.copies("films"), "{mode:?}: its own folder");

        let moved = rig.path("moved");
        std::fs::create_dir(&moved).unwrap();
        saved.send_replace(library(&rig, |l| {
            with_own(l);
            l["media_paths"][2]["path"] = json!(moved);
        }));
        let round = rig.round(false).await;
        assert_eq!(round, of("downloads", &["moved"]), "{mode:?}: moved");

        rig.client.set_save_path(rig.path("other"));
        let round = rig.round(false).await;
        assert_eq!(round, of("other", &["kids", "moved"]), "{mode:?}: client");
    }
}

/// Only a start raises it, once the client has answered; it follows what is copied until then.
#[tokio::test]
async fn a_start_raises_one_warning_naming_what_is_copied() {
    let (mut rig, _saved) = rig(Mode::Shadow);
    assert!(rig.engine.check_copies(true).await.unwrap(), "answered");
    rig.placed_as("films", PlacedAs::Copy);
    rig.placed_as("tv", PlacedAs::Copy);
    rig.client.set_save_path(rig.path("other"));
    rig.round(false).await;
    assert!(rig.copies("films"));
    assert_eq!(rig.warned().await, [], "not a start's");

    rig.restart();
    let away = OperationError::new(ErrorKind::Unavailable, "away");
    rig.client.set_down(Some(away));
    assert!(!rig.engine.check_copies(true).await.unwrap(), "asked again");
    assert_eq!(rig.warned().await, []);
    rig.client.set_down(None);
    rig.round(true).await;
    let both = vec!["films".to_owned(), "tv".to_owned()];
    assert_eq!(rig.warned().await, [(both, false)]);

    rig.restart();
    rig.placed_as("tv", PlacedAs::HardLink);
    rig.round(true).await;
    assert_eq!(rig.warned().await, [(vec!["films".to_owned()], false)]);

    rig.restart();
    rig.placed_as("films", PlacedAs::Shared);
    rig.round(true).await;
    assert_eq!(rig.warned().await, [], "nothing is copied");
}

#[tokio::test]
async fn a_dismissed_copy_warning_never_comes_back() {
    let (mut rig, _saved) = rig(Mode::Active);
    rig.placed_as("films", PlacedAs::Copy);
    rig.round(true).await;
    rig.call("warning_dismiss", json!({})).await;
    for (case, films, tv) in [
        ("still copied", PlacedAs::Copy, PlacedAs::HardLink),
        ("another too", PlacedAs::Copy, PlacedAs::Copy),
        ("none", PlacedAs::HardLink, PlacedAs::HardLink),
        ("copied again", PlacedAs::Copy, PlacedAs::HardLink),
    ] {
        rig.placed_as("films", films);
        rig.placed_as("tv", tv);
        rig.restart();
        rig.round(true).await;
        let warned = rig.warned().await;
        assert!(matches!(warned[..], [(_, true)]), "{case}: {warned:?}");
    }
}

/// With no client there is no download folder, and one that is away keeps what was found.
#[tokio::test]
async fn a_client_away_keeps_the_answer_and_none_has_none() {
    let (mut rig, _saved) = rig(Mode::Active);
    rig.placed_as("films", PlacedAs::Copy);
    rig.round(true).await;
    let away = OperationError::new(ErrorKind::Unavailable, "away");
    rig.client.set_down(Some(away));
    rig.round(false).await;
    assert!(rig.copies("films"));
    rig.plugins.download_client = Arc::new(|| None);
    rig.restart();
    assert_eq!(rig.round(true).await, []);
    assert!(!rig.copies("films"));
}

/// The client's default folder with no folder here is none: the start's Warning on the other
/// Media paths does not wait for it.
#[tokio::test]
async fn a_default_folder_not_mapped_holds_no_warning_back() {
    let (rig, saved) = rig(Mode::Active);
    let own = rig.path("own");
    saved.send_replace(library(&rig, |library| {
        library["media_paths"][0]["download_folder"] = json!(own);
    }));
    rig.placed_as("kids", PlacedAs::Copy);
    let unmapped = OperationError::new(ErrorKind::InvalidInput, "no path mapping");
    rig.client.set_down(Some(unmapped));
    rig.round(true).await;
    assert_eq!(rig.warned().await, [(vec!["kids".to_owned()], false)]);
}

/// A Media path not loaded is checked once it is: writing there would fill the folder a disk is
/// mounted on.
#[tokio::test]
async fn a_media_path_not_there_is_checked_once_it_is() {
    let (rig, saved) = rig(Mode::Shadow);
    let later = rig.path("later");
    saved.send_replace(library(&rig, |l| {
        l["media_paths"][1]["path"] = json!(later)
    }));
    let checked = rig.round(true).await;
    assert!(!checked.iter().any(|(_, into)| *into == later));
    assert!(!later.exists());
    std::fs::create_dir(&later).unwrap();
    assert_eq!(rig.round(false).await, [(rig.path("downloads"), later)]);
}

/// Before it is saved, a folder is checked from the download folder typed beside it, in Shadow too.
#[tokio::test]
async fn a_typed_folder_says_whether_files_would_be_copied() {
    let (rig, _saved) = rig(Mode::Shadow);
    let (typed, own) = (rig.path("typed"), rig.path("own"));
    std::fs::create_dir(&typed).unwrap();
    let check = async |own: Value| {
        let input = json!({"path": typed, "download_folder": own});
        rig.call("media_path_check", input).await["copies"].clone()
    };
    assert_eq!(check(json!(own)).await, false);
    rig.placed_as("typed", PlacedAs::Copy);
    assert_eq!(check(json!(own)).await, true);
    assert_eq!(check(json!("")).await, true);
    let from = [own.clone(), own, rig.path("downloads")];
    assert_eq!(
        rig.placer.take_checked(),
        from.map(|from| (from, typed.clone()))
    );
}
