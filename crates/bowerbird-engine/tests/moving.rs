//! Move to, through `title_move` against real folders: a rename on one filesystem,
//! a copy to another (a Placer that answers "another filesystem" stands in for one),
//! and every refusal. A file that must survive is checked by its bytes.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(clippy::disallowed_methods, reason = "tests set up their own files")]

use crate::common;

use std::collections::BTreeMap;
use std::ops::Deref;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::id::{MediaPathId, PartId, TitleId};
use bowerbird_core::plugin::{Placer, StorageProbe};
use bowerbird_core::{Mode, OperationError, PartState, Registry};
use bowerbird_library::gauges::Statting;
use bowerbird_library::placer::FilePlacer;
use bowerbird_library::{LiveLibrary, STANDS, media_path_storage};
use common::{Across, Rig, World, read};
use serde_json::{Value, json};
use tokio::sync::watch;

const FILM: &str = "Copper Harbor (2019)/Copper Harbor (2019).mkv";
const SUBTITLE: &str = "Copper Harbor (2019)/Copper Harbor (2019).en.srt";
const FOLDER: &str = "Copper Harbor (2019)";
/// What no name of its files says.
const QUALITY: &str = r#"{"resolution":"720p","source":"blu_ray","modifier":"remux","three_d":false,"interlaced":false}"#;
const VIDEO: &[u8] = b"the film itself, on disk before the move";
const TEXT: &[u8] = b"1\n00:00:01,000 --> 00:00:02,000\nHello\n";

struct Lib {
    rig: Rig,
    title: TitleId,
    part: PartId,
}

impl Deref for Lib {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

/// `films` and `archive`, and a held film in `films` with its video and a subtitle.
async fn lib(placer: Arc<dyn Placer>) -> Lib {
    lib_in(Mode::default(), placer).await
}

async fn lib_in(mode: Mode, placer: Arc<dyn Placer>) -> Lib {
    let mut world = World::with_media_paths(|dir| {
        vec![
            ("films", dir.join("films")),
            ("archive", dir.join("archive")),
        ]
    });
    world.mode = mode;
    held(world, placer).await
}

/// The held film in `world`'s `films`.
async fn held(world: World, placer: Arc<dyn Placer>) -> Lib {
    let rig = Rig::with(world, json!({}), |plugins| plugins.placer = placer);
    let (want, part) = rig
        .matched_film("Copper Harbor", 2019, "hd", PartState::Available, None)
        .await;
    write(&rig, &format!("films/{FILM}"), VIDEO);
    write(&rig, &format!("films/{SUBTITLE}"), TEXT);
    hold(&rig, &part, "films", FILM).await;
    Lib {
        rig,
        title: want.title.id,
        part,
    }
}

fn write(world: &World, relative: &str, bytes: &[u8]) {
    let path = world.path(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

async fn hold(world: &World, part: &PartId, media_path: &'static str, path: &'static str) {
    let part = part.clone();
    world
        .store
        .call(move |c| common::hold(c, &part, media_path, path, 40, QUALITY))
        .await
        .unwrap();
}

impl Lib {
    /// The Rig's operations and the Library's.
    fn registry(&self) -> Registry {
        let mut registry = self.rig.registry();
        bowerbird_library::register(
            &mut registry,
            &self.store,
            &self.bus,
            &self.live_library,
            &self.profiles,
            self.engine.library_scan(),
            &Statting::default(),
            &bowerbird_titles::testing::no_remove_refused(),
            &self.engine.facts_of(),
        )
        .unwrap();
        registry
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        common::call(&self.registry(), name, input).await
    }

    async fn try_call(&self, name: &str, input: Value) -> Result<Value, OperationError> {
        common::try_call(&self.registry(), name, input).await
    }

    async fn plan(&self, to: &str) -> Value {
        let input = json!({"title_id": self.title, "media_path_id": to, "plan": true});
        self.call("title_move", input).await
    }

    /// `title_move`'s apply, then its Tasks run.
    async fn apply(&self, to: &str, shown: &Value) -> Result<Value, OperationError> {
        let input = json!({"title_id": self.title, "media_path_id": to, "files": shown["files"]});
        let queued = self.try_call("title_move", input).await?;
        self.engine.run_tasks().await;
        Ok(queued)
    }

    /// Moves the files to `archive`, which does not confirm the copies: the old files stay.
    async fn move_unconfirmed(&self) {
        use std::os::unix::fs::PermissionsExt;
        let plan = self.plan("archive").await;
        let input =
            json!({"title_id": self.title, "media_path_id": "archive", "files": plan["files"]});
        self.call("title_move", input).await;
        let folder = self.path(format!("archive/{FOLDER}"));
        std::fs::create_dir(&folder).unwrap();
        let mode =
            |mode| std::fs::set_permissions(&folder, PermissionsExt::from_mode(mode)).unwrap();
        mode(0o300);
        self.engine.run_tasks().await;
        mode(0o755);
    }

    /// How many files the Title says a move left: not moved, and copied but not deleted.
    async fn left(&self) -> [usize; 2] {
        let got = self
            .call("title_read", json!({"title_id": self.title}))
            .await;
        ["unmoved", "undeleted"].map(|key| got[key].as_array().map_or(0, Vec::len))
    }

    /// The newest run's Tasks: `(state, reason)`.
    async fn tasks(&self) -> Vec<(String, String)> {
        let listed = self.call("task_list", json!({})).await;
        (listed["items"].as_array().unwrap().iter())
            .map(|task| {
                (
                    task["state"].as_str().unwrap().to_owned(),
                    task["reason"].as_str().unwrap_or_default().to_owned(),
                )
            })
            .collect()
    }

    /// The Media path `title_explain_placement` gives the Title's files, and why.
    async fn placed(&self) -> (String, String) {
        let explained = self
            .call("title_explain_placement", json!({"title_id": self.title}))
            .await;
        let choice = &explained["choice"];
        (
            choice["media_path_id"].as_str().unwrap().to_owned(),
            choice["reason"].as_str().unwrap().to_owned(),
        )
    }

    /// The Title's live files as `title_read` serves them: `media_path:path`.
    async fn files(&self) -> Vec<String> {
        let got = self
            .call("title_read", json!({"title_id": self.title}))
            .await;
        let mut files: Vec<String> = got["media_files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|file| {
                format!(
                    "{}:{}",
                    file["media_path_id"].as_str().unwrap(),
                    file["path"].as_str().unwrap()
                )
            })
            .collect();
        files.sort();
        files
    }

    /// The Title's Jobs, newest first: `(stage, state)`.
    async fn jobs(&self) -> Vec<(String, String)> {
        let listed = self.call("job_list", json!({"title_id": self.title})).await;
        listed["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|job| {
                (
                    job["stage"].as_str().unwrap().to_owned(),
                    job["state"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    }

    fn causes(plan: &Value) -> Vec<String> {
        plan["refused"]
            .as_array()
            .unwrap()
            .iter()
            .map(|refusal| refusal["cause"].as_str().unwrap().to_owned())
            .collect()
    }

    /// Every file in the World's folders, and its bytes.
    fn on_disk(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(dir: &Path, into: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for entry in std::fs::read_dir(dir).into_iter().flatten() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, into);
                } else {
                    into.insert(path.clone(), read(&path));
                }
            }
        }
        let mut found = BTreeMap::new();
        for folder in std::fs::read_dir(self.world.dir.path()).unwrap() {
            let folder = folder.unwrap().path();
            if folder.is_dir() {
                walk(&folder, &mut found);
            }
        }
        found
    }

    /// The plan of a move to `to` is refused for `cause`, and so is its apply, which changes no
    /// file and starts no Job. Returns the refusal's reason.
    async fn refuses(&self, to: &str, cause: &str) -> String {
        let before = self.on_disk();
        assert!(!before.is_empty(), "{cause}");
        let plan = self.plan(to).await;
        assert_eq!(Self::causes(&plan), [cause], "{cause}: {to}");
        assert!(self.apply(to, &plan).await.is_err(), "{cause}: {to}");
        assert!(self.on_disk() == before, "{cause}: {to}: a file changed");
        assert_eq!(self.jobs().await, [], "{cause}: {to}");
        plan["refused"][0]["reason"].as_str().unwrap().to_owned()
    }

    /// Both files whole in `films`, and none in `archive`.
    fn untouched(&self, step: &str) {
        assert_eq!(
            read(&self.path(format!("films/{FILM}"))),
            VIDEO,
            "{step}: the video"
        );
        assert_eq!(
            read(&self.path(format!("films/{SUBTITLE}"))),
            TEXT,
            "{step}: the subtitle"
        );
        assert!(
            std::fs::read_dir(self.path(format!("archive/{FOLDER}")))
                .map_or(true, |mut files| files.next().is_none()),
            "{step}: no file at the destination"
        );
    }

    /// The last probe found `archive` read-only.
    async fn archive_reads_read_only(&self) {
        let path = self.path("archive");
        let recorded = self.store.call(move |c| {
            let probe = StorageProbe {
                read_only: true,
                denied: None,
            };
            media_path_storage::record(c, &MediaPathId::new("archive"), &path, &Ok(probe))
        });
        recorded.await.unwrap();
    }

    fn archive_entries(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.path("archive"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

/// A Tag added to a held Title moves no file, even where a rule now names another Media path.
/// A move on one filesystem: one rename of the folder. The file keeps its inode and its hard
/// link to the Download, `title_explain_placement` then names the new Media path as `already_there`, and a
/// scan of both Media paths changes nothing.
#[tokio::test]
async fn a_move_on_one_filesystem_renames_the_folder_and_keeps_its_hard_links() {
    let lib = lib(Arc::new(FilePlacer)).await;
    let download = lib.path("downloads/copper.harbor.2019.mkv");
    std::fs::create_dir_all(download.parent().unwrap()).unwrap();
    std::fs::hard_link(lib.path(format!("films/{FILM}")), &download).unwrap();
    let inode = std::fs::metadata(&download).unwrap().ino();

    lib.call(
        "title_update",
        json!({"title_id": lib.title, "tags_added": ["archive"]}),
    )
    .await;
    lib.engine.tick().await.unwrap();
    lib.untouched("tagged");
    assert_eq!(lib.placed().await.0, "films", "tagged");

    let plan = lib.plan("archive").await;
    assert_eq!(plan["copies"], json!(false), "plan");
    assert_eq!(plan["needs_bytes"], json!(0), "plan");
    assert_eq!(plan["folder"], json!(FOLDER), "plan");
    assert_eq!(Lib::causes(&plan), Vec::<String>::new(), "plan");
    let methods: Vec<&str> = (plan["files"].as_array().unwrap().iter())
        .map(|file| file["method"].as_str().unwrap())
        .collect();
    assert_eq!(methods, ["rename", "rename"], "plan");

    let moved = lib.apply("archive", &plan).await.unwrap();
    assert_eq!(moved["applied"], json!(true), "moved");
    assert_eq!(
        moved["task_ids"].as_array().unwrap().len(),
        2,
        "moved: {moved}"
    );
    let done = ("done".to_owned(), String::new());
    assert_eq!(lib.tasks().await, [done.clone(), done], "moved");
    assert_eq!(lib.jobs().await, Vec::new(), "a move is no job");
    assert_eq!(
        moved["files"], plan["files"],
        "the move did what the plan showed"
    );
    let placed = lib.path(format!("archive/{FILM}"));
    let metadata = std::fs::metadata(&placed).unwrap();
    assert_eq!((metadata.ino(), metadata.nlink()), (inode, 2), "moved");
    assert_eq!(
        read(&lib.path(format!("archive/{SUBTITLE}"))),
        TEXT,
        "moved"
    );
    assert!(!lib.path(format!("films/{FOLDER}")).exists(), "moved");
    assert_eq!(read(&download), VIDEO, "moved");
    assert_eq!(
        lib.placed().await,
        ("archive".to_owned(), "already_there".to_owned()),
        "moved"
    );
    assert_eq!(lib.files().await, [format!("archive:{FILM}")], "moved");

    lib.call("library_scan", json!({})).await;
    assert_eq!(lib.files().await, [format!("archive:{FILM}")], "scanned");
    let remuxes = "SELECT count(*) FROM media_file WHERE media_path_id = 'archive'
         AND json_extract(body, '$.quality.source') = 'blu_ray'
         AND json_extract(body, '$.quality.modifier') = 'remux'";
    assert_eq!(lib.count(remuxes).await, 1, "its source moved with it");
    assert!(
        lib.open_warnings(bowerbird_core::WarningKind::FileGone)
            .await
            .is_empty(),
        "scanned"
    );
}

/// Held after Copper Harbor.
const LATER: &str = "Dune Lantern (2021)/Dune Lantern (2021).mkv";
const ADDED_ORDER: [&str; 2] = ["Dune Lantern", "Copper Harbor"];

impl Lib {
    /// Held Titles' names, Recently added first.
    async fn recently_added(&self) -> Vec<String> {
        let listed = self.call("title_list", json!({"sort": "added"})).await;
        (listed["items"].as_array().unwrap().iter())
            .map(|item| item["title"]["name"].as_str().unwrap().to_owned())
            .collect()
    }
}

/// A plan writes nothing, on disk or in the store. A move to another filesystem: each file
/// copied, then the old files deleted through the Guard and the emptied folder removed;
/// a Download's hard-linked file stays where it is. A move is no arrival, nor is another
/// file found at the Title's own path, which a scan records under a new id: Recently added keeps
/// the Title's place.
#[tokio::test]
async fn a_move_to_another_filesystem_copies_deletes_and_is_no_arrival() {
    let lib = lib(Arc::new(Across::default())).await;
    let (_, later) = lib
        .matched_film("Dune Lantern", 2021, "hd", PartState::Available, None)
        .await;
    write(&lib, &format!("films/{LATER}"), VIDEO);
    hold(&lib, &later, "films", LATER).await;
    let film = lib.part.clone();
    lib.store
        .call(move |c| {
            for (part, day) in [(&film, "2026-12-01"), (&later, "2026-12-02")] {
                c.execute(
                    "UPDATE media_file SET body = json_set(body, '$.added_at', ?2 || 'T00:00:00Z')
                     WHERE part_id = ?1",
                    (part, day),
                )?;
            }
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(lib.recently_added().await, ADDED_ORDER, "held");
    let download = lib.path("downloads/copper.harbor.2019.mkv");
    std::fs::create_dir_all(download.parent().unwrap()).unwrap();
    std::fs::hard_link(lib.path(format!("films/{FILM}")), &download).unwrap();

    let last = || {
        lib.store
            .call(|c| bowerbird_core::store::event_log::last_id(c))
    };
    let events = last().await.unwrap();
    let unpicked = lib
        .call("title_move", json!({"title_id": lib.title, "plan": true}))
        .await;
    assert_eq!(
        (&unpicked["to"], &unpicked["offered"], &unpicked["by_rules"]),
        (&json!("archive"), &json!(["archive"]), &json!("films")),
        "plan"
    );
    let plan = lib.plan("archive").await;
    assert_eq!(plan["copies"], json!(true), "plan");
    let bytes = (VIDEO.len() + TEXT.len()) as u64;
    assert_eq!(plan["needs_bytes"], json!(bytes), "plan");
    assert!(plan["free_bytes"].as_u64().unwrap() > bytes, "plan");
    assert_eq!(
        plan["deletes_folder"],
        json!(lib.path(format!("films/{FOLDER}"))),
        "plan"
    );
    let methods: Vec<&str> = (plan["files"].as_array().unwrap().iter())
        .map(|file| file["method"].as_str().unwrap())
        .collect();
    assert_eq!(methods, ["copy", "copy"], "plan");
    lib.untouched("plan");
    assert!(lib.archive_entries().is_empty(), "plan");
    assert_eq!(lib.jobs().await, [], "plan");
    assert_eq!(lib.placed().await.0, "films", "plan");
    assert_eq!(last().await.unwrap(), events, "plan");

    lib.apply("archive", &plan).await.unwrap();
    let done = ("done".to_owned(), String::new());
    assert_eq!(lib.tasks().await, [done.clone(), done], "nothing kept");
    assert_eq!(read(&lib.path(format!("archive/{FILM}"))), VIDEO, "moved");
    assert_eq!(
        read(&lib.path(format!("archive/{SUBTITLE}"))),
        TEXT,
        "moved"
    );
    assert!(
        !lib.path(format!("films/{FOLDER}")).exists(),
        "the old folder stayed"
    );
    assert_eq!(read(&download), VIDEO, "moved");
    assert_eq!(
        lib.archive_entries(),
        [FOLDER],
        "the copy's own folder stayed"
    );
    assert_eq!(
        lib.placed().await,
        ("archive".to_owned(), "already_there".to_owned()),
        "moved"
    );
    assert_eq!(lib.files().await, [format!("archive:{FILM}")], "moved");
    assert_eq!(lib.recently_added().await, ADDED_ORDER, "moved");

    lib.engine.scan_library().await.unwrap().unwrap();
    assert_eq!(lib.recently_added().await, ADDED_ORDER, "scanned");

    let another = b"another, longer file at the same path";
    write(&lib, &format!("archive/{FILM}"), another);
    let scanned = lib.engine.scan_library().await.unwrap().unwrap();
    let archive = &scanned.media_paths[&MediaPathId::new("archive")];
    assert_eq!(archive.adopted, 1, "replaced on disk");
    assert_eq!(lib.recently_added().await, ADDED_ORDER, "replaced on disk");
}

/// The plan read one filesystem, and the disk refuses the rename as to another: the file is
/// copied instead, and a copy that fails loses nothing. On Linux alone, which has
/// a second filesystem to write to.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_rename_the_disk_refuses_is_made_as_a_copy() {
    for full in [false, true] {
        let shm = tempfile::TempDir::new_in("/dev/shm").unwrap();
        let archive = shm.path().join("archive");
        let world = World::with_media_paths(|dir| {
            vec![("films", dir.join("films")), ("archive", archive.clone())]
        });
        let device = |path: &Path| std::fs::metadata(path).unwrap().dev();
        assert_ne!(device(&world.path("films")), device(&archive), "two disks");
        let placer = Across {
            reads_as_one: true,
            full,
            ..Across::default()
        };
        let lib = held(world, Arc::new(placer)).await;
        let plan = lib.plan("archive").await;
        assert_eq!(plan["copies"], json!(false), "the plan reads one disk");
        lib.apply("archive", &plan).await.unwrap();

        let states: Vec<String> = (lib.tasks().await.into_iter())
            .map(|(state, _)| state)
            .collect();
        let copied = "SELECT count(*) FROM task WHERE json_extract(body, '$.file.method') = 'copy'";
        assert_eq!(lib.count(copied).await, 2, "a restart copies too");
        let left: Vec<_> = (std::fs::read_dir(&archive).unwrap())
            .map(|entry| entry.unwrap().file_name())
            .collect();
        if full {
            assert_eq!(states, ["failed", "failed"]);
            assert_eq!(read(&lib.path(format!("films/{FILM}"))), VIDEO);
            assert_eq!(read(&lib.path(format!("films/{SUBTITLE}"))), TEXT);
            assert_eq!(lib.files().await, [format!("films:{FILM}")]);
            assert!(left.is_empty(), "{left:?}");
        } else {
            assert_eq!(states, ["done", "done"]);
            assert_eq!(read(&archive.join(FILM)), VIDEO);
            assert_eq!(read(&archive.join(SUBTITLE)), TEXT);
            assert!(!lib.path(format!("films/{FOLDER}")).exists());
            assert_eq!(lib.files().await, [format!("archive:{FILM}")]);
            assert_eq!(left, [FOLDER], "the copy's own folder went");
        }
    }
}

/// A copy the disk has no room for deletes no old file, and the Title stays where it was.
#[tokio::test]
async fn a_copy_that_fails_deletes_nothing() {
    let lib = lib(Arc::new(Across {
        full: true,
        ..Across::default()
    }))
    .await;
    let plan = lib.plan("archive").await;
    lib.apply("archive", &plan).await.unwrap();
    let tasks = lib.tasks().await;
    assert!(
        tasks
            .iter()
            .all(|(state, reason)| state == "failed" && reason.contains("disk_full")),
        "{tasks:?}"
    );
    lib.untouched("full");
    assert_eq!(lib.left().await, [tasks.len(), 0]);
    let failed = lib.call("task_list", json!({})).await["items"][0]["id"].clone();
    let (old, renamed) = (
        lib.path(format!("films/{FILM}")),
        lib.path("films/renamed.mkv"),
    );
    std::fs::rename(&old, &renamed).unwrap();
    assert_eq!(lib.left().await, [1, 0], "one is no longer there");
    std::fs::rename(&renamed, &old).unwrap();
    let again = json!({"title_id": lib.title, "media_path_id": "archive", "files": plan["files"]});
    lib.call("title_move", again).await;
    assert_eq!(lib.left().await, [0, 0], "asked again");
    let one = lib.call("task_list", json!({"id": failed})).await;
    assert_eq!(one["items"][0]["state"], "failed", "of an older run: {one}");
    assert!(
        lib.archive_entries().is_empty(),
        "{:?}",
        lib.archive_entries()
    );
    assert_eq!(lib.placed().await.0, "films");
    assert_eq!(lib.files().await, [format!("films:{FILM}")]);
}

/// The disk the file is on failed, not the one it goes to.
#[tokio::test]
async fn a_move_that_cannot_read_the_file_names_the_media_path_it_is_on() {
    use std::os::unix::fs::PermissionsExt;
    let lib = lib(Arc::new(Across::default())).await;
    let plan = lib.plan("archive").await;
    let film = lib.path(format!("films/{FILM}"));
    let mode = |mode| std::fs::set_permissions(&film, PermissionsExt::from_mode(mode)).unwrap();
    mode(0o000);
    lib.apply("archive", &plan).await.unwrap();
    mode(0o644);
    let tasks = lib.tasks().await;
    let failed: Vec<&String> = (tasks.iter())
        .filter(|(state, _)| state == "failed")
        .map(|(_, reason)| reason)
        .collect();
    assert!(
        matches!(failed[..], [reason] if reason.contains("media path films")),
        "{tasks:?}"
    );
}

/// A copy cut short: meanwhile the Title reads Busy. The next start copies over the partial copy.
#[tokio::test]
async fn a_copy_cut_short_by_a_restart_is_made_again_over_the_partial_one() {
    let across = Arc::new(Across {
        stall: Some(1),
        ..Across::default()
    });
    let mut lib = lib(across.clone()).await;
    let plan = lib.plan("archive").await;
    let input = json!({"title_id": lib.title, "media_path_id": "archive", "files": plan["files"]});
    lib.call("title_move", input).await;
    let running = lib.engine.clone();
    let moving = tokio::spawn(async move { running.run_tasks().await });
    across.stalled.notified().await;
    let plan = lib.plan("archive").await;
    assert_eq!(Lib::causes(&plan), ["busy"], "{plan}");
    let halves = || lib.on_disk().into_values().filter(|file| file == b"half");
    assert_eq!(halves().count(), 1);
    lib.engine.scan_library().await.unwrap().unwrap();
    assert_eq!(halves().count(), 1, "a copy being written is no leftover");
    moving.abort();

    // `Engine::start`'s first steps.
    lib.rig.plugins.placer = Arc::new(Across::default());
    lib.rig.restart();
    assert_eq!(read(&lib.path(format!("films/{FILM}"))), VIDEO);
    lib.engine.requeue_cut_short_tasks().await;
    lib.engine.run_tasks().await;
    assert_eq!(lib.files().await, [format!("archive:{FILM}")]);
    assert_eq!(lib.on_disk().len(), 2, "{:?}", lib.on_disk().into_keys());
}

/// The disk goes in the middle of a copy, or a crash cuts the copy and the disk is gone at the
/// start. Once it is back, the partial copy refuses no move, and the next scan removes it.
#[tokio::test]
async fn a_partial_copy_on_a_disk_that_was_away_refuses_no_move_and_a_scan_removes_it() {
    for (crashes, scans) in [(false, false), (false, true), (true, false), (true, true)] {
        let case = format!("crashes {crashes}, scans {scans}");
        let across = Arc::new(Across {
            stall: crashes.then_some(1),
            pulled: !crashes,
            ..Across::default()
        });
        let mut lib = lib(across.clone()).await;
        let (archive, away) = (lib.path("archive"), lib.path("away"));
        let shown = lib.plan("archive").await;
        if crashes {
            let input =
                json!({"title_id": lib.title, "media_path_id": "archive", "files": shown["files"]});
            lib.call("title_move", input).await;
            let running = lib.engine.clone();
            let moving = tokio::spawn(async move { running.run_tasks().await });
            across.stalled.notified().await;
            moving.abort();
            std::fs::rename(&archive, &away).unwrap();
            lib.rig.plugins.placer = Arc::new(Across::default());
            lib.rig.restart();
            lib.engine.requeue_cut_short_tasks().await;
            lib.engine.run_tasks().await;
        } else {
            lib.apply("archive", &shown).await.unwrap();
        }
        assert!(!archive.exists(), "{case}");
        assert_eq!(lib.left().await, [2, 0], "{case}");
        std::fs::rename(&away, &archive).unwrap();
        assert_eq!(lib.archive_entries(), [FOLDER], "{case}: the partial copy");

        if scans {
            lib.call("library_scan", json!({})).await;
            lib.engine.run_tasks().await;
            assert_eq!(lib.archive_entries(), [""; 0], "{case}");
        } else {
            (lib.live_library.looks()).age(STANDS + Duration::from_secs(1));
        }
        let plan = lib.plan("archive").await;
        assert_eq!(Lib::causes(&plan), [""; 0], "{case}: {plan}");
        lib.apply("archive", &plan).await.unwrap();
        assert_eq!(lib.files().await, [format!("archive:{FILM}")], "{case}");
        assert_eq!(read(&lib.path(format!("archive/{FILM}"))), VIDEO, "{case}");
        lib.engine.scan_library().await.unwrap().unwrap();
        assert_eq!(lib.on_disk().len(), 2, "{case}");
    }
}

/// The start copies again, over the copy. A start whose run fails leaves both files, and a scan
/// lists the copy.
#[tokio::test]
async fn a_crash_after_a_copy_got_its_name_ends_in_a_second_copy() {
    for loaded in [true, false] {
        let across = Arc::new(Across {
            cut_after: Some(2),
            ..Across::default()
        });
        let mut lib = lib(across.clone()).await;
        let plan = lib.plan("archive").await;
        let input =
            json!({"title_id": lib.title, "media_path_id": "archive", "files": plan["files"]});
        lib.call("title_move", input).await;
        let running = lib.engine.clone();
        let moving = tokio::spawn(async move { running.run_tasks().await });
        across.stalled.notified().await;
        moving.abort();
        let (film, copy) = (
            lib.path(format!("films/{FILM}")),
            lib.path(format!("archive/{FILM}")),
        );
        assert_eq!((read(&film), read(&copy)), (VIDEO.into(), VIDEO.into()));
        // A power cut can leave the copy at its size with other bytes.
        std::fs::write(&copy, vec![0; VIDEO.len()]).unwrap();

        let (archive, away) = (lib.path("archive"), lib.path("away"));
        if !loaded {
            std::fs::rename(&archive, &away).unwrap();
        }
        let copies = Arc::new(Across::default());
        lib.rig.plugins.placer = copies.clone();
        lib.rig.restart();
        lib.engine.requeue_cut_short_tasks().await;
        lib.engine.run_tasks().await;

        let held = if loaded {
            assert_eq!(copies.sources.lock().unwrap().len(), 1);
            assert_eq!(read(&copy), VIDEO);
            assert!(!film.parent().unwrap().exists());
            format!("archive:{FILM}")
        } else {
            std::fs::rename(&away, &archive).unwrap();
            assert_eq!(lib.left().await, [1, 0]);
            assert_eq!(read(&film), VIDEO);
            lib.engine.scan_library().await.unwrap().unwrap();
            let listed = lib.call("library_unmatched", json!({})).await;
            let found = &listed["items"][0];
            assert_eq!(
                [&found["path"], &found["reason"]],
                [FILM, "extra_video"],
                "{listed}"
            );
            format!("films:{FILM}")
        };
        assert_eq!(lib.files().await, [held]);
        assert_eq!(lib.count("SELECT count(*) FROM in_flight").await, 0);
    }
}

/// A restart of the machine can give a disk another device number.
#[tokio::test]
async fn a_queued_move_runs_after_its_disk_got_another_device_number() {
    let lib = lib(Arc::new(Across::default())).await;
    let plan = lib.plan("archive").await;
    let input = json!({"title_id": lib.title, "media_path_id": "archive", "files": plan["files"]});
    lib.call("title_move", input).await;
    let other = "UPDATE task SET body = json_replace(body, '$.file.identity.dev', 1)";
    (lib.store.call(move |c| Ok(c.execute(other, [])?)).await).unwrap();
    lib.engine.run_tasks().await;
    let done = ("done".to_owned(), String::new());
    assert_eq!(lib.tasks().await, [done.clone(), done]);
}

/// Until the disk confirms the new file, a power cut can take its name back. A folder that cannot be opened stands in for a disk that
/// does not confirm.
#[tokio::test]
async fn a_copy_the_disk_does_not_confirm_keeps_the_old_file() {
    let lib = lib(Arc::new(Across::default())).await;
    lib.move_unconfirmed().await;

    for (path, bytes) in [(FILM, VIDEO), (SUBTITLE, TEXT)] {
        assert_eq!(read(&lib.path(format!("films/{path}"))), bytes, "kept");
        assert_eq!(read(&lib.path(format!("archive/{path}"))), bytes, "copied");
    }
    let tasks = lib.tasks().await;
    for (path, next) in [(FILM, "Keep this"), (SUBTITLE, "the old file in films")] {
        assert!(
            (tasks.iter()).any(|(state, reason)| state == "done"
                && reason.starts_with(path)
                && reason.contains(next)),
            "each names the file it kept, and only a video waits for a scan: {tasks:?}"
        );
    }
    assert_eq!(lib.left().await, [0, 2]);
    std::fs::remove_file(lib.path(format!("films/{FILM}"))).unwrap();
    assert_eq!(lib.left().await, [0, 1], "one was deleted by hand");
    assert_eq!(lib.files().await, [format!("archive:{FILM}")]);
}

/// Keep this on the old file of a move: it is the same file, with all that was known of it.
#[tokio::test]
async fn an_old_file_kept_over_its_moved_copy_is_the_same_file() {
    let lib = lib(Arc::new(Across::default())).await;
    lib.store
        .call(|c| {
            let known = "UPDATE media_file SET body = json_set(body,
                 '$.release_name', 'Copper.Harbor.2019', '$.arrived_at', '2020-01-02T03:04:05Z')";
            Ok(c.execute(known, [])?)
        })
        .await
        .unwrap();
    let known = || async {
        let read = lib.call("title_read", json!({"title_id": lib.title})).await;
        let file = &read["media_files"][0];
        ["media_path_id", "release_name", "added_at", "quality"].map(|key| file[key].clone())
    };
    let [_, before @ ..] = known().await;
    assert!(before.iter().all(|fact| !fact.is_null()), "{before:?}");

    lib.move_unconfirmed().await;
    lib.engine.scan_library().await.unwrap().unwrap();
    let at = |media_path: &str| json!({"media_path_id": media_path, "path": FILM});
    let keep = json!({"kind": "file.keep", "keep": at("films"), "drop": [at("archive")], "deletes_files": true});
    lib.call("task_add", json!({"changes": [keep]})).await;
    lib.engine.run_tasks().await;

    assert!(!lib.path(format!("archive/{FILM}")).exists());
    let [media_path, after @ ..] = known().await;
    assert_eq!(media_path, "films");
    assert_eq!(after, before);
}

/// A folder of the Title's name with other files in it takes the Title's beside them.
#[tokio::test]
async fn a_folder_at_the_destination_takes_the_files_beside_its_own() {
    for placer in [
        Arc::new(FilePlacer) as Arc<dyn Placer>,
        Arc::new(Across::default()),
    ] {
        let lib = lib(placer).await;
        let poster = format!("archive/{FOLDER}/poster.jpg");
        write(&lib, &poster, b"poster");
        let plan = lib.plan("archive").await;
        assert_eq!(Lib::causes(&plan), [""; 0], "{plan}");
        lib.apply("archive", &plan).await.unwrap();
        assert_eq!(lib.files().await, [format!("archive:{FILM}")]);
        assert_eq!(read(&lib.path(&poster)), b"poster");
        assert_eq!(lib.on_disk().len(), 3);
    }
}

/// A file there with the name of one that moves keeps that one back, and no other.
#[tokio::test]
async fn a_file_of_the_same_name_at_the_destination_keeps_back_only_its_own() {
    for placer in [
        Arc::new(FilePlacer) as Arc<dyn Placer>,
        Arc::new(Across::default()),
    ] {
        let lib = lib(placer).await;
        write(&lib, &format!("archive/{SUBTITLE}"), b"a person's");
        let plan = lib.plan("archive").await;
        assert_eq!(Lib::causes(&plan), [""; 0], "{plan}");
        lib.apply("archive", &plan).await.unwrap();
        assert_eq!(lib.files().await, [format!("archive:{FILM}")]);
        assert_eq!(
            read(&lib.path(format!("archive/{SUBTITLE}"))),
            b"a person's"
        );
        assert_eq!(read(&lib.path(format!("films/{SUBTITLE}"))), TEXT);
        assert_eq!(lib.left().await, [1, 0]);
        let tasks = lib.tasks().await;
        let failed: Vec<_> = tasks
            .iter()
            .filter(|(state, _)| state == "failed")
            .collect();
        assert!(
            matches!(failed[..], [(_, why)] if why.starts_with(SUBTITLE) && why.contains("archive")),
            "{tasks:?}"
        );
    }
}

/// Each refusal, with its one word; an apply refused moves nothing.
#[tokio::test]
async fn a_move_that_cannot_be_made_is_refused_with_its_cause_and_changes_no_file() {
    let shadow = lib_in(Mode::Shadow, Arc::new(FilePlacer)).await;
    shadow.refuses("archive", "shadow").await;

    let shared = lib(Arc::new(FilePlacer)).await;
    let (_, other) = shared
        .matched_film(
            "Copper Harbor Returns",
            2021,
            "hd",
            PartState::Available,
            None,
        )
        .await;
    let beside = "Copper Harbor (2019)/Copper Harbor Returns (2021).mkv";
    write(&shared, &format!("films/{beside}"), b"x");
    hold(&shared, &other, "films", beside).await;
    shared.refuses("archive", "shared_folder").await;

    let loose = lib(Arc::new(FilePlacer)).await;
    let cut = "Copper Harbor (2019) cut.mkv";
    write(&loose, &format!("films/{cut}"), VIDEO);
    hold(&loose, &loose.part, "films", cut).await;
    assert_eq!(loose.refuses("archive", "loose").await, cut);

    // A symlinked Title folder: a rename would move only the link.
    let linked = lib(Arc::new(FilePlacer)).await;
    let outside = linked.path("outside");
    let folder = linked.path(format!("films/{FOLDER}"));
    std::fs::rename(&folder, &outside).unwrap();
    std::os::unix::fs::symlink(&outside, &folder).unwrap();
    linked.refuses("archive", "overlap").await;

    let absent = lib(Arc::new(FilePlacer)).await;
    std::fs::remove_dir(absent.path("archive")).unwrap();
    absent.refuses("archive", "absent").await;

    let read_only = lib(Arc::new(FilePlacer)).await;
    read_only.archive_reads_read_only().await;
    read_only.refuses("archive", "read_only").await;
}

/// With no file nothing moves, in Shadow too: the next file goes to the Media path picked. Only
/// what a pick at title_create is refused for refuses it.
#[tokio::test]
async fn a_title_with_no_file_changes_its_media_path_alone() {
    for mode in [Mode::Active, Mode::Shadow] {
        let lib = lib_in(mode, Arc::new(FilePlacer)).await;
        let (title, before) = (lib.title.clone(), lib.on_disk());
        let gone = move |c: &mut rusqlite::Connection| {
            Ok(c.execute(
                "UPDATE media_file SET body = json_set(body, '$.gone_at', '2026-12-23T10:00:00Z')",
                [],
            )?)
        };
        lib.store.call(gone).await.unwrap();
        assert_eq!(lib.placed().await, ("films".into(), "default".into()));
        let task = json!({"kind": "file.move", "title_id": title, "media_path_id": "archive"});
        let refused = lib.call("task_add", json!({"changes": [task]})).await;
        let why = refused["items"][0]["refused"].as_str().unwrap();
        assert!(why.contains("no files on disk"), "{mode:?}: {why}");

        let plan = lib.plan("archive").await;
        assert_eq!(Lib::causes(&plan), Vec::<String>::new(), "{mode:?}");
        assert_eq!(
            (&plan["from"], &plan["folder"]),
            (&json!("films"), &Value::Null)
        );
        assert_eq!(lib.placed().await.0, "films", "{mode:?}: a plan");
        lib.apply("archive", &plan).await.unwrap();
        assert_eq!(lib.placed().await, ("archive".into(), "picked".into()));
        assert_eq!(lib.tasks().await, [], "{mode:?}");
        assert!(lib.on_disk() == before, "{mode:?}: a file changed");

        // Shadow runs no probe, so an old one counts for nothing there.
        lib.archive_reads_read_only().await;
        let refused = Lib::causes(&lib.plan("archive").await);
        assert_eq!(
            refused.is_empty(),
            mode == Mode::Shadow,
            "{mode:?}: {refused:?}"
        );
    }
}

/// A file added to the folder after the plan: the apply carrying the plan's files
/// refuses and moves nothing.
#[tokio::test]
async fn files_changed_since_the_plan_refuse_the_move() {
    let lib = lib(Arc::new(FilePlacer)).await;
    let plan = lib.plan("archive").await;
    write(&lib, &format!("films/{FOLDER}/folder.jpg"), b"art");
    let refused = lib.apply("archive", &plan).await.unwrap_err();
    assert!(refused.message.contains("changed"), "{refused:?}");
    lib.untouched("changed since the plan");
    assert_eq!(lib.jobs().await, Vec::new());
}

/// `films` takes films, `shows` and `series` shows, and `both` both Kinds.
async fn kinds_lib() -> Lib {
    let ids = ["films", "shows", "both", "series"];
    let mut world = World::with_media_paths(|dir| ids.map(|id| (id, dir.join(id))).to_vec());
    let mut items = (*common::library(&ids.map(|id| (id, world.path(id))))).clone();
    let library = items.values_mut().next().unwrap();
    for media_path in &mut library.media_paths {
        let id = media_path.id.as_str();
        media_path.films = ["films", "both"].contains(&id);
        media_path.shows = id != "films";
    }
    world.live_library = LiveLibrary::new(watch::channel(Arc::new(items)).1);
    held(world, Arc::new(FilePlacer)).await
}

/// A Media path that takes only shows, refuses a film in
/// the plan and the move; one with a rule for each Kind takes it.
#[tokio::test]
async fn a_media_path_for_shows_only_refuses_a_film_and_one_for_both_kinds_takes_it() {
    let lib = kinds_lib().await;
    for to in ["shows", "series"] {
        let reason = lib.refuses(to, "other_kind").await;
        assert_eq!(reason, format!("Media path {to} takes no films"));
        assert!(!lib.path(format!("{to}/{FOLDER}")).exists(), "{to}");
    }
    assert_eq!(lib.files().await, [format!("films:{FILM}")], "refused");

    let plan = lib.plan("both").await;
    assert_eq!(Lib::causes(&plan), Vec::<String>::new(), "both");
    lib.apply("both", &plan).await.unwrap();
    assert_eq!(read(&lib.path(format!("both/{FILM}"))), VIDEO, "both");
    assert_eq!(lib.files().await, [format!("both:{FILM}")], "both");
}

/// Each rename takes the one recorded file of its Media path, which says nothing of the disk.
#[tokio::test]
async fn a_film_moved_away_goes_right_back() {
    let lib = lib(Arc::new(FilePlacer)).await;
    for (to, from) in [("archive", "films"), ("films", "archive")] {
        lib.apply(to, &lib.plan(to).await).await.unwrap();
        assert!(lib.path(format!("{to}/{FILM}")).exists(), "{to}");
        assert!(!lib.path(format!("{from}/{FOLDER}")).exists(), "{to}");
        assert_eq!(lib.placed().await.0, to);
    }
}
