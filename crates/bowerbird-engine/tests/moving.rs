//! Move to (#2128), through `title_move` against real folders: a rename on one filesystem,
//! a checked copy to another (a Placer that answers "another filesystem" stands in for one),
//! and every refusal. A file that must survive is checked by its bytes.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(clippy::disallowed_methods, reason = "tests set up their own files")]

mod common;

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bowerbird_core::id::{JobId, MediaPathId, PartId, TitleId};
use bowerbird_core::plugin::{
    DestinationPath, Placed, PlacementMethod, Placer, Retire, SourcePath, StorageProbe,
};
use bowerbird_core::{
    CallContext, Caller, Kind, Mode, OperationError, PartState, PlacementRule, Registry,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_library::gauges::Statting;
use bowerbird_library::{LibraryConfig, media_path_storage};
use bowerbird_placer::FilePlacer;
use common::{World, read};
use futures::FutureExt as _;
use futures::future::BoxFuture;
use serde_json::{Value, json};
use tokio::sync::{Notify, watch};

const FILM: &str = "Copper Harbor (2019)/Copper Harbor (2019).mkv";
const SUBTITLE: &str = "Copper Harbor (2019)/Copper Harbor (2019).en.srt";
const FOLDER: &str = "Copper Harbor (2019)";
const VIDEO: &[u8] = b"the film itself, on disk before the move";
const TEXT: &[u8] = b"1\n00:00:01,000 --> 00:00:02,000\nHello\n";

/// The FilePlacer, answering that every two folders are on two filesystems. With `differ`, each
/// copy it writes is one byte off; with `stall`, the copy of that file (counting from 1) never
/// ends, as in a process cut short.
#[derive(Default)]
struct Across {
    differ: bool,
    stall: Option<usize>,
    placed: AtomicUsize,
    stalled: Notify,
}

impl Placer for Across {
    fn place(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
        retire: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        let job = job.clone();
        let methods = methods.to_vec();
        async move {
            let n = self.placed.fetch_add(1, Ordering::SeqCst) + 1;
            if self.stall == Some(n) {
                self.stalled.notify_one();
                return futures::future::pending().await;
            }
            let path = destination.as_path().to_path_buf();
            let placed = FilePlacer
                .place(source, destination, &job, &methods, retire)
                .await?;
            if self.differ {
                let mut bytes = std::fs::read(&path).unwrap();
                bytes[0] ^= 1;
                std::fs::write(&path, bytes).unwrap();
            }
            Ok(placed)
        }
        .boxed()
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        FilePlacer.probe(dir)
    }

    fn same_filesystem(&self, _: &Path, _: &Path) -> std::io::Result<bool> {
        Ok(false)
    }
}

struct Lib {
    world: World,
    engine: Engine,
    registry: Registry,
    title: TitleId,
    part: PartId,
}

impl std::ops::Deref for Lib {
    type Target = World;

    fn deref(&self) -> &World {
        &self.world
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
    let engine = engine(&world, placer);
    let (want, part) = world
        .matched_film("Copper Harbor", 2019, "hd", PartState::Available, None)
        .await;
    write(&world, &format!("films/{FILM}"), VIDEO);
    write(&world, &format!("films/{SUBTITLE}"), TEXT);
    hold(&world, &part, "films", FILM).await;
    let registry = registry(&world, &engine);
    Lib {
        world,
        engine,
        registry,
        title: want.title.id,
        part,
    }
}

fn engine(world: &World, placer: Arc<dyn Placer>) -> Engine {
    let plugins = Plugins {
        placer,
        ..world.plugins()
    };
    world.engine(world.settings(), plugins)
}

fn registry(world: &World, engine: &Engine) -> Registry {
    let mut registry = world.registry_with(&common::profiles(json!({})), engine);
    bowerbird_library::register(
        &mut registry,
        &world.store,
        &world.bus,
        &world.library_config,
        engine.library_scan(),
        &Statting::default(),
        &bowerbird_wants::testing::no_remove_refused(),
    )
    .unwrap();
    registry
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
        .call(move |c| common::hold(c, &part, media_path, path, 40, r#"{"resolution":"720p"}"#))
        .await
        .unwrap();
}

impl Lib {
    async fn call(&self, name: &str, input: Value) -> Result<Value, OperationError> {
        let context = CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        self.registry.call(context, name, input).await
    }

    async fn plan(&self, to: &str) -> Value {
        self.call(
            "title_move",
            json!({"title_id": self.title, "media_path_id": to, "plan": true}),
        )
        .await
        .unwrap()
    }

    async fn apply(&self, to: &str, shown: &Value) -> Result<Value, OperationError> {
        self.call(
            "title_move",
            json!({"title_id": self.title, "media_path_id": to, "files": shown["files"]}),
        )
        .await
    }

    /// The Media path `placement_explain` gives the Title's files, and why.
    async fn placed(&self) -> (String, String) {
        let explained = self
            .call("placement_explain", json!({"title_id": self.title}))
            .await
            .unwrap();
        let choice = &explained["choice"];
        (
            choice["media_path_id"].as_str().unwrap().to_owned(),
            choice["reason"].as_str().unwrap().to_owned(),
        )
    }

    /// The Title's live files as `title_get` serves them: `media_path:path`.
    async fn files(&self) -> Vec<String> {
        let got = self
            .call("title_get", json!({"title_id": self.title}))
            .await
            .unwrap();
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
        let listed = self
            .call("job_list", json!({"title_id": self.title}))
            .await
            .unwrap();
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

    /// Both copies of the folder as they are on disk.
    fn untouched(&self) {
        assert_eq!(
            read(&self.path(format!("films/{FILM}"))),
            VIDEO,
            "the video"
        );
        assert_eq!(
            read(&self.path(format!("films/{SUBTITLE}"))),
            TEXT,
            "the subtitle"
        );
        assert!(
            !self.path(format!("archive/{FOLDER}")).exists(),
            "nothing at the destination"
        );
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

/// One filesystem: one rename of the folder. The file keeps its inode and its hard link to
/// the Download, `placement_explain` then names the new Media path as `already_there`, and a
/// scan of both Media paths changes nothing.
#[tokio::test]
async fn a_move_on_one_filesystem_renames_the_folder_and_keeps_its_hard_links() {
    let lib = lib(Arc::new(FilePlacer)).await;
    let download = lib.path("downloads/copper.harbor.2019.mkv");
    std::fs::create_dir_all(download.parent().unwrap()).unwrap();
    std::fs::hard_link(lib.path(format!("films/{FILM}")), &download).unwrap();
    let inode = std::fs::metadata(&download).unwrap().ino();

    let plan = lib.plan("archive").await;
    assert_eq!(plan["copies"], json!(false));
    assert_eq!(plan["needs_bytes"], json!(0));
    assert_eq!(plan["folder"], json!(FOLDER));
    assert_eq!(Lib::causes(&plan), Vec::<String>::new());
    let methods: Vec<&str> = (plan["files"].as_array().unwrap().iter())
        .map(|file| file["method"].as_str().unwrap())
        .collect();
    assert_eq!(methods, ["rename", "rename"]);

    let moved = lib.apply("archive", &plan).await.unwrap();
    assert_eq!(moved["applied"], json!(true));
    assert!(moved["job_id"].is_string(), "{moved}");
    assert_eq!(
        lib.jobs().await,
        [("move".to_owned(), "succeeded".to_owned())]
    );
    assert_eq!(
        moved["files"], plan["files"],
        "the move did what the plan showed"
    );
    let placed = lib.path(format!("archive/{FILM}"));
    let metadata = std::fs::metadata(&placed).unwrap();
    assert_eq!((metadata.ino(), metadata.nlink()), (inode, 2));
    assert_eq!(read(&lib.path(format!("archive/{SUBTITLE}"))), TEXT);
    assert!(!lib.path(format!("films/{FOLDER}")).exists());
    assert_eq!(read(&download), VIDEO);
    assert_eq!(
        lib.placed().await,
        ("archive".to_owned(), "already_there".to_owned())
    );
    assert_eq!(lib.files().await, [format!("archive:{FILM}")]);

    lib.call("library_scan", json!({})).await.unwrap();
    assert_eq!(lib.files().await, [format!("archive:{FILM}")]);
    assert!(
        lib.open_warnings(bowerbird_core::WarningKind::FileGone)
            .await
            .is_empty()
    );
}

/// Another filesystem: each file copied, checked, then the old files deleted through the
/// Guard and the emptied folder removed. A Download's hard-linked file stays where it is.
#[tokio::test]
async fn a_move_to_another_filesystem_copies_checks_and_deletes_the_old_files() {
    let lib = lib(Arc::new(Across::default())).await;
    let download = lib.path("downloads/copper.harbor.2019.mkv");
    std::fs::create_dir_all(download.parent().unwrap()).unwrap();
    std::fs::hard_link(lib.path(format!("films/{FILM}")), &download).unwrap();

    let plan = lib.plan("archive").await;
    assert_eq!(plan["copies"], json!(true));
    let bytes = (VIDEO.len() + TEXT.len()) as u64;
    assert_eq!(plan["needs_bytes"], json!(bytes));
    assert!(plan["free_bytes"].as_u64().unwrap() > bytes);
    assert_eq!(
        plan["deletes_folder"],
        json!(lib.path(format!("films/{FOLDER}")))
    );
    let methods: Vec<&str> = (plan["files"].as_array().unwrap().iter())
        .map(|file| file["method"].as_str().unwrap())
        .collect();
    assert_eq!(methods, ["copy", "copy"]);

    let moved = lib.apply("archive", &plan).await.unwrap();
    assert_eq!(moved["kept"], json!([]));
    assert_eq!(read(&lib.path(format!("archive/{FILM}"))), VIDEO);
    assert_eq!(read(&lib.path(format!("archive/{SUBTITLE}"))), TEXT);
    assert!(
        !lib.path(format!("films/{FOLDER}")).exists(),
        "the old folder stayed"
    );
    assert_eq!(read(&download), VIDEO);
    assert_eq!(
        lib.archive_entries(),
        [FOLDER],
        "the copy's own folder stayed"
    );
    assert_eq!(
        lib.placed().await,
        ("archive".to_owned(), "already_there".to_owned())
    );
    assert_eq!(lib.files().await, [format!("archive:{FILM}")]);
}

/// A copy that reads back different deletes no old file, removes the copy, and the Title
/// stays where it was.
#[tokio::test]
async fn a_copy_that_differs_deletes_nothing_and_removes_the_copy() {
    let lib = lib(Arc::new(Across {
        differ: true,
        ..Across::default()
    }))
    .await;
    let plan = lib.plan("archive").await;
    let refused = lib.apply("archive", &plan).await.unwrap_err();
    assert!(refused.message.contains("differs"), "{refused:?}");
    lib.untouched();
    assert!(
        lib.archive_entries().is_empty(),
        "{:?}",
        lib.archive_entries()
    );
    assert_eq!(lib.placed().await.0, "films");
    assert_eq!(lib.files().await, [format!("films:{FILM}")]);
    assert_eq!(lib.jobs().await, [("move".to_owned(), "failed".to_owned())]);
}

/// A copy cut short: meanwhile the Title reads Busy. A fresh Engine's start, as `serve` runs
/// it, ends the move failed, removes the partial copy and deletes nothing; the Title stays.
#[tokio::test]
async fn a_copy_cut_short_by_a_restart_deletes_nothing_and_the_title_stays() {
    let across = Arc::new(Across {
        stall: Some(2),
        ..Across::default()
    });
    let lib = lib(across.clone()).await;
    let plan = lib.plan("archive").await;
    let registry = registry(&lib.world, &lib.engine);
    let files = plan["files"].clone();
    let title = lib.title.clone();
    let moving = tokio::spawn(async move {
        let input = json!({"title_id": title, "media_path_id": "archive", "files": files});
        let context = CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        registry.call(context, "title_move", input).await
    });
    across.stalled.notified().await;
    assert_eq!(Lib::causes(&lib.plan("archive").await), ["busy"]);
    assert_eq!(lib.archive_entries().len(), 1, "the copy's own folder");

    // `Engine::start`'s first steps.
    let restarted = engine(&lib.world, Arc::new(Across::default()));
    restarted.end_interrupted_moves().await;
    restarted.remove_placing_leftovers().await;
    restarted.remove_unpack_folders(None).await;
    lib.untouched();
    assert!(
        lib.archive_entries().is_empty(),
        "{:?}",
        lib.archive_entries()
    );
    assert_eq!(lib.jobs().await, [("move".to_owned(), "failed".to_owned())]);
    assert_eq!(lib.placed().await.0, "films");
    assert_eq!(lib.files().await, [format!("films:{FILM}")]);
    moving.abort();
}

/// A plan writes nothing, on disk or in the store.
#[tokio::test]
async fn a_plan_changes_nothing() {
    let lib = lib(Arc::new(Across::default())).await;
    let last = || lib.store.call(|c| bowerbird_store::event_log::last_id(c));
    let events = last().await.unwrap();
    let plan = lib
        .call("title_move", json!({"title_id": lib.title, "plan": true}))
        .await
        .unwrap();
    assert_eq!(
        (&plan["to"], &plan["offered"], &plan["by_rules"]),
        (&json!("archive"), &json!(["archive"]), &json!("films"))
    );
    lib.untouched();
    assert!(lib.archive_entries().is_empty());
    assert_eq!(lib.jobs().await, Vec::new());
    assert_eq!(lib.placed().await.0, "films");
    assert_eq!(last().await.unwrap(), events);
}

/// A Tag added to a held Title moves no file, even where a rule now names another Media path.
#[tokio::test]
async fn a_tag_edit_moves_no_file() {
    let lib = lib(Arc::new(FilePlacer)).await;
    lib.call("tag_add", json!({"title_id": lib.title, "tag": "archive"}))
        .await
        .unwrap();
    lib.engine.tick().await.unwrap();
    lib.untouched();
    assert_eq!(lib.placed().await.0, "films");
}

/// Each refusal, with its one word; an apply refused moves nothing.
#[tokio::test]
async fn shadow_refuses_a_move() {
    let lib = lib_in(Mode::Shadow, Arc::new(FilePlacer)).await;
    let plan = lib.plan("archive").await;
    assert_eq!(Lib::causes(&plan), ["shadow"]);
    assert!(lib.apply("archive", &plan).await.is_err());
    lib.untouched();
}

#[tokio::test]
async fn a_destination_holding_the_folder_name_refuses_a_move() {
    let lib = lib(Arc::new(FilePlacer)).await;
    write(
        &lib,
        &format!("archive/{FOLDER}/a person's notes.txt"),
        b"notes",
    );
    let plan = lib.plan("archive").await;
    assert_eq!(Lib::causes(&plan), ["taken"]);
    assert!(lib.apply("archive", &plan).await.is_err());
    assert_eq!(read(&lib.path(format!("films/{FILM}"))), VIDEO);
    assert_eq!(
        read(&lib.path(format!("archive/{FOLDER}/a person's notes.txt"))),
        b"notes"
    );
}

#[tokio::test]
async fn too_little_room_for_a_copy_refuses_it_with_the_numbers() {
    let lib = lib(Arc::new(Across::default())).await;
    let free = bowerbird_library::gauges::space(&lib.path("archive"))
        .unwrap()
        .free;
    std::fs::File::options()
        .write(true)
        .open(lib.path(format!("films/{FILM}")))
        .unwrap()
        .set_len(free + (1 << 30))
        .unwrap();
    let plan = lib.plan("archive").await;
    assert_eq!(Lib::causes(&plan), ["no_room"]);
    let reason = plan["refused"][0]["reason"].as_str().unwrap();
    assert!(
        reason.contains("needs") && reason.contains("free"),
        "{reason}"
    );
    assert!(lib.apply("archive", &plan).await.is_err());
    assert!(lib.archive_entries().is_empty());
}

#[tokio::test]
async fn a_folder_holding_another_titles_file_refuses_a_move() {
    let lib = lib(Arc::new(FilePlacer)).await;
    let (_, other) = lib
        .matched_film(
            "Copper Harbor Returns",
            2021,
            "hd",
            PartState::Available,
            None,
        )
        .await;
    write(
        &lib,
        "films/Copper Harbor (2019)/Copper Harbor Returns (2021).mkv",
        b"x",
    );
    hold(
        &lib,
        &other,
        "films",
        "Copper Harbor (2019)/Copper Harbor Returns (2021).mkv",
    )
    .await;
    let plan = lib.plan("archive").await;
    assert_eq!(Lib::causes(&plan), ["shared_folder"]);
    assert!(lib.apply("archive", &plan).await.is_err());
    lib.untouched();
}

#[tokio::test]
async fn a_file_in_no_folder_refuses_a_move() {
    let lib = lib(Arc::new(FilePlacer)).await;
    write(&lib, "films/Copper Harbor (2019) cut.mkv", VIDEO);
    let (_, part) = (lib.title.clone(), lib.part.clone());
    hold(&lib, &part, "films", "Copper Harbor (2019) cut.mkv").await;
    let plan = lib.plan("archive").await;
    assert_eq!(Lib::causes(&plan), ["loose"]);
    assert_eq!(plan["refused"][0]["reason"], "Copper Harbor (2019) cut.mkv");
    assert!(lib.apply("archive", &plan).await.is_err());
    lib.untouched();
}

/// A symlinked Title folder: a rename would move only the link. Mutation: the symlink check
/// dropped: the plan shows no refusal.
#[tokio::test]
async fn a_title_folder_outside_its_media_path_refuses_a_move() {
    let lib = lib(Arc::new(FilePlacer)).await;
    let outside = lib.path("outside");
    std::fs::rename(lib.path(format!("films/{FOLDER}")), &outside).unwrap();
    std::os::unix::fs::symlink(&outside, lib.path(format!("films/{FOLDER}"))).unwrap();
    let plan = lib.plan("archive").await;
    assert_eq!(Lib::causes(&plan), ["overlap"]);
    assert!(lib.apply("archive", &plan).await.is_err());
    assert_eq!(lib.jobs().await, Vec::new());
}

#[tokio::test]
async fn a_missing_destination_refuses_a_move() {
    let lib = lib(Arc::new(FilePlacer)).await;
    std::fs::remove_dir(lib.path("archive")).unwrap();
    let plan = lib.plan("archive").await;
    assert_eq!(Lib::causes(&plan), ["absent"]);
    assert!(lib.apply("archive", &plan).await.is_err());
    assert_eq!(read(&lib.path(format!("films/{FILM}"))), VIDEO);
}

#[tokio::test]
async fn a_read_only_destination_refuses_a_move() {
    let lib = lib(Arc::new(FilePlacer)).await;
    let path = lib.path("archive");
    lib.store
        .call(move |c| {
            let probe = StorageProbe {
                filesystem: "apfs".into(),
                methods: Vec::new(),
                fell_back: Vec::new(),
                read_only: true,
            };
            let id = bowerbird_core::id::MediaPathId::new("archive");
            media_path_storage::record(c, &id, &path, &Ok(probe))
        })
        .await
        .unwrap();
    let plan = lib.plan("archive").await;
    assert_eq!(Lib::causes(&plan), ["read_only"]);
    assert!(lib.apply("archive", &plan).await.is_err());
    lib.untouched();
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
    lib.untouched();
    assert_eq!(lib.jobs().await, Vec::new());
}

/// `films` is the films default, `shows` has a rule for shows, `both` one for each Kind, and
/// `series` no rule but is the shows default.
async fn kinds_lib() -> Lib {
    let ids = ["films", "shows", "both", "series"];
    let mut world = World::with_media_paths(|dir| ids.map(|id| (id, dir.join(id))).to_vec());
    let mut items = (*common::library(&ids.map(|id| (id, world.path(id))))).clone();
    let library = items.values_mut().next().unwrap();
    let rule = |kind| PlacementRule {
        kind,
        tags: Vec::new(),
    };
    library.media_paths[1].placement = vec![rule(Kind::Show)];
    library.media_paths[2].placement = vec![rule(Kind::Film), rule(Kind::Show)];
    library.default_for_films = Some(MediaPathId::new("films"));
    library.default_for_shows = Some(MediaPathId::new("series"));
    world.library_config = LibraryConfig::new(watch::channel(Arc::new(items)).1);
    held(world, Arc::new(FilePlacer)).await
}

/// #2155: a Media path that takes only shows, by a rule or as their default, refuses a film in
/// the plan and the move. Mutation: the Kind check dropped: both plans show no refusal.
#[tokio::test]
async fn a_media_path_for_shows_only_refuses_a_film() {
    let lib = kinds_lib().await;
    for to in ["shows", "series"] {
        let plan = lib.plan(to).await;
        assert_eq!(Lib::causes(&plan), ["other_kind"], "{to}");
        assert_eq!(
            plan["refused"][0]["reason"],
            format!("Media path {to} takes no films")
        );
        assert!(lib.apply(to, &plan).await.is_err(), "{to}");
        assert_eq!(read(&lib.path(format!("films/{FILM}"))), VIDEO);
        assert_eq!(read(&lib.path(format!("films/{SUBTITLE}"))), TEXT);
        assert!(!lib.path(format!("{to}/{FOLDER}")).exists(), "{to}");
    }
    assert_eq!(lib.jobs().await, Vec::new());
    assert_eq!(lib.files().await, [format!("films:{FILM}")]);
}

/// Mutation: refusing on any rule of the other Kind instead of only that Kind: this fails.
#[tokio::test]
async fn a_media_path_for_both_kinds_takes_a_film() {
    let lib = kinds_lib().await;
    let plan = lib.plan("both").await;
    assert_eq!(Lib::causes(&plan), Vec::<String>::new());
    lib.apply("both", &plan).await.unwrap();
    assert_eq!(read(&lib.path(format!("both/{FILM}"))), VIDEO);
    assert_eq!(lib.files().await, [format!("both:{FILM}")]);
}

/// `films` holds a second film, Dune Lantern, held after Copper Harbor.
async fn two_films() -> Lib {
    let lib = lib(Arc::new(Across::default())).await;
    let (_, part) = lib
        .matched_film("Dune Lantern", 2021, "hd", PartState::Available, None)
        .await;
    write(&lib, &format!("films/{LATER}"), VIDEO);
    hold(&lib, &part, "films", LATER).await;
    lib
}

const LATER: &str = "Dune Lantern (2021)/Dune Lantern (2021).mkv";

impl Lib {
    /// Held Titles' names, Recently added first.
    async fn recently_added(&self) -> Vec<String> {
        let listed = self
            .call("title_list", json!({"sort": "added"}))
            .await
            .unwrap();
        (listed["items"].as_array().unwrap().iter())
            .map(|item| item["title"]["name"].as_str().unwrap().to_owned())
            .collect()
    }
}

const ADDED_ORDER: [&str; 2] = ["Dune Lantern", "Copper Harbor"];

/// #2466: a move is no arrival. Recently added keeps the moved Title's place, after the
/// move and after a scan.
#[tokio::test]
async fn a_move_keeps_the_titles_place_in_recently_added() {
    let lib = two_films().await;
    assert_eq!(lib.recently_added().await, ADDED_ORDER);
    let plan = lib.plan("archive").await;
    lib.apply("archive", &plan).await.unwrap();
    assert_eq!(lib.recently_added().await, ADDED_ORDER, "after the move");
    lib.engine.scan_library().await.unwrap().unwrap();
    assert_eq!(lib.recently_added().await, ADDED_ORDER, "after a scan");
}

/// #2466: a scan that finds another file at a Title's own path records it under a new id;
/// the Title still arrived when its first file did.
#[tokio::test]
async fn a_file_replaced_on_disk_keeps_the_titles_place_in_recently_added() {
    let lib = two_films().await;
    write(
        &lib,
        &format!("films/{FILM}"),
        b"another, longer file at the same path",
    );
    let scanned = lib.engine.scan_library().await.unwrap().unwrap();
    assert_eq!(scanned.media_paths[&MediaPathId::new("films")].adopted, 1);
    assert_eq!(lib.recently_added().await, ADDED_ORDER);
}
