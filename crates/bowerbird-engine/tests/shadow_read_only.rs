//! Shadow on a read-only library (#1238): no Probe runs, no Media path counts as read-only,
//! and a removal that would delete files is refused. The Media path is a real folder with its
//! write bit off, over the real Placer. CI runs as root, where the bit stops nothing, so a
//! write would show there as a changed folder.
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::MediaPathId;
use bowerbird_core::plugin::{IndexerProtocol, StorageProbe};
use bowerbird_core::{CallContext, Caller, ErrorKind, Mode, OperationError, PartState, Registry};
use bowerbird_engine::{Engine, EngineSettings, Plugins};
use bowerbird_files::placer::FilePlacer;
use bowerbird_library::media_path_storage;
use common::World;
use serde_json::{Value, json};

const HELD: &str = "Paper Lanterns (2025)/Paper Lanterns (2025).mkv";

/// A Shadow World whose `films` holds one file and was probed read-only by an Active run,
/// then had its write bit taken off.
async fn read_only_shadow() -> World {
    let mut world = World::new();
    world.mode = Mode::Shadow;
    let held = world.path("films").join(HELD);
    std::fs::create_dir_all(held.parent().unwrap()).unwrap();
    std::fs::write(&held, b"video").unwrap();
    let (id, path) = (MediaPathId::new("films"), world.path("films"));
    let probe = StorageProbe {
        filesystem: "zfs".into(),
        methods: Vec::new(),
        fell_back: Vec::new(),
        read_only: true,
    };
    world
        .store
        .call(move |c| media_path_storage::record(c, &id, &path, &Ok(probe)))
        .await
        .unwrap();
    for dir in [held.parent().unwrap(), &world.path("films")] {
        set_mode(dir, 0o555);
    }
    world
}

fn set_mode(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// Gives the write bit back, so the temp folder can be removed.
fn writable(world: &World) {
    set_mode(&world.path("films"), 0o755);
    set_mode(world.path("films").join(HELD).parent().unwrap(), 0o755);
}

/// Every entry under `root`: its bytes for a file, and when it last changed.
fn snapshot(root: &Path) -> BTreeMap<PathBuf, (Option<Vec<u8>>, SystemTime)> {
    let mut found = BTreeMap::new();
    let mut pending = vec![root.to_owned()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let meta = std::fs::symlink_metadata(&path).unwrap();
            let bytes = meta.is_file().then(|| std::fs::read(&path).unwrap());
            if meta.is_dir() {
                pending.push(path.clone());
            }
            found.insert(path, (bytes, meta.modified().unwrap()));
        }
    }
    found.insert(
        root.to_owned(),
        (None, std::fs::metadata(root).unwrap().modified().unwrap()),
    );
    found
}

fn hd() -> bowerbird_profiles::Profiles {
    common::profiles(json!({"hd": {
        "levels": [{"resolution": "1080p"}],
    }}))
}

/// The real Placer, the Feed, and no download client: Shadow needs none.
fn engine(world: &World, feed: &Arc<FakeFeed>, settings: EngineSettings) -> Engine {
    let indexer: Arc<dyn IndexerProtocol> = feed.clone();
    let plugins = Plugins {
        indexers: common::indexers(vec![("fake", indexer)]),
        profiles: hd(),
        download_client: Arc::new(|| None),
        placer: Arc::new(FilePlacer),
        ..world.plugins()
    };
    world.engine(settings, plugins)
}

async fn call(registry: &Registry, name: &str, input: Value) -> Result<Value, OperationError> {
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    registry.call(context, name, input).await
}

#[tokio::test(start_paused = true)]
async fn in_shadow_a_read_only_media_path_is_decided_and_nothing_is_written_under_it() {
    let world = read_only_shadow().await;
    let before = snapshot(&world.path("films"));
    let probed = world
        .store
        .call(|c| media_path_storage::get(c, &MediaPathId::new("films")))
        .await
        .unwrap();
    let feed = FakeFeed::new(false);
    feed.find(vec![common::release_from(
        "fake",
        "Quiet.Harbour.2024.1080p.WEB-DL.x264-GRP",
    )]);
    let engine = engine(&world, &feed, world.settings());
    let registry = world.registry_with(&hd(), &engine);
    let (want, _) = world
        .matched_film("Quiet Harbour", 2024, "hd", PartState::Missing, None)
        .await;
    let got = call(&registry, "want_get", json!({"want_id": want.id}))
        .await
        .unwrap();
    assert_eq!(
        (&got["want"]["state"], &got["want"]["read_only_media_path"]),
        (&json!("missing"), &Value::Null),
        "{got:#}"
    );

    engine.start();
    let picked = json!("Quiet.Harbour.2024.1080p.WEB-DL.x264-GRP");
    tokio::time::timeout(Duration::from_secs(60), async {
        let mut every = tokio::time::interval(Duration::from_secs(1));
        loop {
            every.tick().await;
            let jobs = call(&registry, "job_list", json!({})).await.unwrap();
            if jobs["items"][0]["release_name"] == picked {
                return;
            }
        }
    })
    .await
    .expect("Decide picks the Release");
    // Past the Probe's ten-minute retry of a read-only Media path.
    tokio::time::advance(Duration::from_secs(601)).await;
    tokio::task::yield_now().await;

    let got = call(&registry, "want_get", json!({"want_id": want.id}))
        .await
        .unwrap();
    assert_ne!(got["want"]["state"], json!("read_only"), "{got:#}");
    let after = world
        .store
        .call(|c| media_path_storage::get(c, &MediaPathId::new("films")))
        .await
        .unwrap();
    let written = snapshot(&world.path("films"));
    writable(&world);
    assert_eq!(after, probed, "no new probe");
    assert_eq!(written, before);
}

#[tokio::test]
async fn in_shadow_a_want_on_a_read_only_media_path_is_added() {
    let world = read_only_shadow().await;
    let added = call(
        &world.registry(&hd()),
        "want_add",
        json!({"kind": "film", "name": "Copper Fields", "year": 2024}),
    )
    .await;
    writable(&world);
    added.unwrap();
}

/// A held Title on the read-only Media path, with `delete_files_of_removed_titles` as given, or its
/// default.
async fn remove_held(delete: Option<bool>) -> (World, Result<Value, OperationError>) {
    let mut world = read_only_shadow().await;
    let feed = FakeFeed::new(false);
    if let Some(delete) = delete {
        world.storage.delete_files_of_removed_titles = delete;
    }
    let engine = engine(&world, &feed, world.settings());
    let registry = world.registry_with(&hd(), &engine);
    let (want, part) = world
        .matched_film("Paper Lanterns", 2025, "hd", PartState::Available, None)
        .await;
    world
        .store
        .call(move |c| common::hold(c, &part, "films", HELD, 5, "{}"))
        .await
        .unwrap();
    let removed = call(
        &registry,
        "title_remove",
        json!({"title_id": want.title.id}),
    )
    .await;
    (world, removed)
}

#[tokio::test]
async fn in_shadow_a_removal_that_deletes_files_is_refused() {
    let (world, removed) = remove_held(None).await;
    writable(&world);
    let refused = removed.unwrap_err();
    assert_eq!(
        (refused.kind, refused.message.as_str()),
        (ErrorKind::Conflict, "Shadow deletes no files")
    );
    assert_eq!(world.live().await.len(), 1, "nothing removed");
    assert_eq!(common::read(&world.path("films").join(HELD)), b"video");
}

#[tokio::test]
async fn in_shadow_a_removal_that_keeps_files_removes_the_title() {
    let (world, removed) = remove_held(Some(false)).await;
    writable(&world);
    let removed = removed.unwrap();
    assert_eq!(
        (&removed["applied"], &removed["deletes_files"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(common::read(&world.path("films").join(HELD)), b"video");
}

#[tokio::test]
async fn in_shadow_a_title_with_no_files_is_removed() {
    let world = read_only_shadow().await;
    let feed = FakeFeed::new(false);
    let engine = engine(&world, &feed, world.settings());
    let registry = world.registry_with(&hd(), &engine);
    let (want, _) = world
        .matched_film("Paper Lanterns", 2025, "hd", PartState::Missing, None)
        .await;
    let removed = call(
        &registry,
        "title_remove",
        json!({"title_id": want.title.id}),
    )
    .await;
    writable(&world);
    let removed = removed.unwrap();
    assert_eq!(
        (&removed["applied"], &removed["files"]),
        (&json!(true), &json!(0))
    );
}
