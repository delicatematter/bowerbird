//! Shadow on a read-only library: no Probe runs, no Media path counts as read-only,
//! and a removal that would delete files is refused. The Media path is a real folder with its
//! write bit off, over the real Placer. CI runs as root, where the bit stops nothing, so a
//! write would show there as a changed folder.
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::collections::BTreeMap;
use std::ops::{Deref, DerefMut};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::MediaPathId;
use bowerbird_core::plugin::StorageProbe;
use bowerbird_core::{ErrorKind, Mode, PartState};
use bowerbird_files::placer::FilePlacer;
use bowerbird_library::media_path_storage;
use common::{Rig, World, hd, release_from};
use serde_json::{Value, json};

const HELD: &str = "Paper Lanterns (2025)/Paper Lanterns (2025).mkv";
const FOUND: &str = "Quiet.Harbour.2024.1080p.WEB-DL.x264-GRP";

/// A Shadow Rig whose `films` is read-only. Dropped, it gives the write bit back, so the temp
/// folder can be removed.
struct ReadOnly(Rig);

impl Deref for ReadOnly {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.0
    }
}

impl DerefMut for ReadOnly {
    fn deref_mut(&mut self) -> &mut Rig {
        &mut self.0
    }
}

impl Drop for ReadOnly {
    fn drop(&mut self) {
        set_mode(&self.path("films"), 0o755);
        set_mode(self.path("films").join(HELD).parent().unwrap(), 0o755);
    }
}

/// `films` holds one file and was probed read-only by an Active run, then had its write bit
/// taken off. The real Placer, a Tracker with [`FOUND`], and no download client: Shadow needs
/// none.
async fn read_only_shadow() -> ReadOnly {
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
        denied: None,
        cannot_move: None,
    };
    world
        .store
        .call(move |c| media_path_storage::record(c, &id, &path, &Ok(probe)))
        .await
        .unwrap();
    for dir in [held.parent().unwrap(), &world.path("films")] {
        set_mode(dir, 0o555);
    }
    let feed = FakeFeed::finding(vec![release_from("fake", FOUND)]);
    ReadOnly(Rig::with(world, hd(), |plugins| {
        plugins.indexers = common::indexers(vec![("fake", feed)]);
        plugins.download_client = Arc::new(|| None);
        plugins.placer = Arc::new(FilePlacer);
    }))
}

fn set_mode(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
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

/// A Want is added and one is decided, with no new Probe and nothing written.
#[tokio::test(start_paused = true)]
async fn in_shadow_a_read_only_media_path_is_decided_and_nothing_is_written_under_it() {
    let h = read_only_shadow().await;
    let probed = || async {
        h.store
            .call(|c| media_path_storage::get(c, &MediaPathId::new("films")))
            .await
            .unwrap()
    };
    let (before, first_probe) = (snapshot(&h.path("films")), probed().await);
    let add = json!({"kind": "film", "name": "Copper Fields", "year": 2024});
    h.call("title_create", add).await;

    let (want, _) = h
        .matched_film("Quiet Harbour", 2024, "hd", PartState::Missing, None)
        .await;
    let get = json!({"want_id": want.id});
    let got = h.call("title_read", get.clone()).await;
    assert_eq!(
        (&got["want"]["state"], &got["want"]["read_only_media_path"]),
        (&json!("missing"), &Value::Null),
        "wanted: {got:#}"
    );

    h.engine.start();
    tokio::time::timeout(Duration::from_secs(60), async {
        let mut every = tokio::time::interval(Duration::from_secs(1));
        loop {
            every.tick().await;
            let jobs = h.call("job_list", json!({})).await;
            if jobs["items"][0]["release_name"] == FOUND {
                return;
            }
        }
    })
    .await
    .expect("Decide picks the release");
    // Past the Probe's ten-minute retry of a read-only Media path.
    tokio::time::advance(Duration::from_secs(601)).await;
    tokio::task::yield_now().await;

    let got = h.call("title_read", get).await;
    assert_ne!(got["want"]["state"], json!("read_only"), "decided: {got:#}");
    assert_eq!(probed().await, first_probe, "decided: no new probe");
    assert_eq!(snapshot(&h.path("films")), before, "decided: written");
}

/// One Title holding a file, one holding none, with `delete_files_of_removed_titles` at its
/// default, on; then off.
#[tokio::test]
async fn in_shadow_only_a_removal_that_deletes_files_is_refused() {
    let mut h = read_only_shadow().await;
    let (held, part) = h
        .matched_film("Paper Lanterns", 2025, "hd", PartState::Available, None)
        .await;
    h.store
        .call(move |c| common::hold(c, &part, "films", HELD, 5, common::NOT_READ))
        .await
        .unwrap();
    let (empty, _) = h
        .matched_film("Copper Fields", 2024, "hd", PartState::Missing, None)
        .await;
    let kept = |h: &Rig| common::read(&h.path("films").join(HELD));

    let mut remove = json!({"title_id": held.title.id, "deletes_files": true});
    let refused = h.try_call("title_delete", remove.clone()).await;
    let refused = refused.expect_err("deleting: not refused");
    assert_eq!(
        (refused.kind, refused.message.as_str()),
        (ErrorKind::Conflict, "Shadow deletes no files"),
        "deleting"
    );
    assert_eq!(h.live().await.len(), 1, "deleting: nothing removed");
    assert_eq!(kept(&h), b"video", "deleting");

    let removed = h
        .call(
            "title_delete",
            json!({"title_id": empty.title.id, "deletes_files": true}),
        )
        .await;
    assert_eq!(
        (&removed["applied"], &removed["files"]),
        (&json!(true), &json!(0)),
        "no files"
    );

    h.world.storage.delete_files_of_removed_titles = false;
    h.restart();
    remove["deletes_files"] = json!(false);
    let removed = h.call("title_delete", remove).await;
    assert_eq!(
        (&removed["applied"], &removed["deletes_files"]),
        (&json!(true), &json!(false)),
        "keeping files"
    );
    assert_eq!(kept(&h), b"video", "keeping files");
}
