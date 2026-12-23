//! Tasks (#2663), through `task_add`, `task_list` and `task_cancel`, against real folders: a
//! list of changes runs in order, survives a restart, and a queued Task can be canceled.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(clippy::disallowed_methods, reason = "tests set up their own files")]

use crate::common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::id::{JobId, PartId, TitleId, UserId};
use bowerbird_core::plugin::{
    DestinationPath, Placed, PlacementMethod, Placer, Retire, SourcePath, StorageProbe,
};
use bowerbird_core::{CallContext, Caller, LoggedEvent, Mode, OperationError, PartState, Registry};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_files::placer::FilePlacer;
use bowerbird_profiles::Profiles;
use common::{Across, World, read};
use futures::FutureExt;
use futures::future::BoxFuture;
use serde_json::{Value, json};
use tokio::sync::broadcast;

struct Lib {
    world: World,
    engine: Engine,
    registry: Registry,
    events: broadcast::Receiver<LoggedEvent>,
}

/// A held film in `films`: its id and its folder's name.
struct Film {
    id: TitleId,
    folder: String,
}

fn profiles() -> Profiles {
    common::profiles(json!({
        "hd": {"levels": [{"resolution": "1080p"}]},
        "uhd": {"levels": [{"resolution": "2160p"}]},
    }))
}

fn engine(world: &World, placer: Arc<dyn Placer>) -> Engine {
    let plugins = Plugins {
        placer,
        profiles: profiles(),
        ..world.plugins()
    };
    world.engine(world.settings(), plugins)
}

async fn lib(placer: Arc<dyn Placer>) -> Lib {
    let world = World::with_media_paths(|dir| {
        vec![
            ("films", dir.join("films")),
            ("archive", dir.join("archive")),
        ]
    });
    let engine = engine(&world, placer);
    let registry = world.registry_with(&profiles(), &engine);
    let events = world.bus.subscribe();
    Lib {
        world,
        engine,
        registry,
        events,
    }
}

impl Lib {
    async fn film(&self, name: &str) -> Film {
        let (want, part) = self
            .world
            .matched_film(name, 2019, "hd", PartState::Available, None)
            .await;
        let folder = format!("{name} (2019)");
        let file = format!("{folder}/{name} (2019).mkv");
        let path = self.world.path(format!("films/{file}"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, name.as_bytes()).unwrap();
        hold(&self.world, &part, file).await;
        Film {
            id: want.title.id,
            folder,
        }
    }

    async fn call(&self, name: &str, input: Value) -> Result<Value, OperationError> {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        self.registry.call(context, name, input).await
    }

    async fn add(&self, changes: Value) -> Vec<Value> {
        let added = self
            .call("task_add", json!({"changes": changes}))
            .await
            .unwrap();
        added["items"].as_array().unwrap().clone()
    }

    /// The newest run's Tasks: `(kind, state, reason)`, in the order queued.
    async fn tasks(&self) -> Vec<(String, String, String)> {
        let listed = self.call("task_list", json!({})).await.unwrap();
        common::queue_order(&listed)
            .iter()
            .map(|task| {
                (
                    task["change"]["kind"].as_str().unwrap().to_owned(),
                    task["state"].as_str().unwrap().to_owned(),
                    task["reason"].as_str().unwrap_or_default().to_owned(),
                )
            })
            .collect()
    }

    async fn profile_of(&self, film: &Film) -> String {
        let got = self
            .call("title_get", json!({"title_id": film.id}))
            .await
            .unwrap();
        got["title"]["profile_id"].as_str().unwrap().to_owned()
    }

    /// The names of the Events logged since the last call.
    fn logged(&mut self) -> Vec<String> {
        let mut names = Vec::new();
        while let Ok(logged) = self.events.try_recv() {
            names.push(logged.event.name().to_owned());
        }
        names
    }

    fn in_place(&self, media_path: &str, film: &Film) -> bool {
        let video = format!("{media_path}/{0}/{0}.mkv", film.folder);
        self.world.path(video).is_file()
    }
}

async fn hold(world: &World, part: &PartId, path: String) {
    let part = part.clone();
    world
        .store
        .call(move |c| common::hold(c, &part, "films", &path, 4, r#"{"resolution":"720p"}"#))
        .await
        .unwrap();
}

/// A restart: a fresh Engine over the same store and folders, through `Engine::start`'s first
/// steps.
async fn restart(lib: &Lib) -> Engine {
    let restarted = engine(&lib.world, Arc::new(Across::default()));
    restarted.remove_placing_leftovers().await;
    restarted.remove_unpack_folders(None).await;
    restarted.requeue_cut_short_tasks().await;
    restarted
}

/// A Profile, a move, a removal and a move whose files changed after it was queued: the
/// moves and the removal run in the order given, one at a time; the Profile runs beside them
/// (#2933). Each ends done, or failed with its reason. A change its plan refuses is
/// answered refused and never queued.
#[tokio::test]
async fn a_list_of_mixed_changes_runs_in_order_and_each_ends_done_or_failed() {
    let mut lib = lib(Arc::new(FilePlacer)).await;
    let (a, b, c, d) = (
        lib.film("Amber Field").await,
        lib.film("Birch Lane").await,
        lib.film("Cedar Point").await,
        lib.film("Dune Road").await,
    );
    lib.logged();
    let added = lib
        .add(json!([
            {"kind": "title.set_profile", "title_id": a.id, "profile_id": "uhd"},
            {"kind": "file.move", "title_id": b.id, "media_path_id": "archive"},
            {"kind": "title.remove", "title_id": c.id},
            {"kind": "file.move", "title_id": d.id, "media_path_id": "archive"},
            {"kind": "file.move", "title_id": a.id, "media_path_id": "films"},
        ]))
        .await;
    assert!(
        added[..4]
            .iter()
            .all(|item| item["task_ids"].as_array().unwrap().len() == 1),
        "{added:?}"
    );
    assert!(
        added[4]["refused"].as_str().unwrap().contains("already"),
        "{added:?}"
    );
    // Dune Road's file grows after its plan.
    let video = lib.world.path(format!("films/{0}/{0}.mkv", d.folder));
    std::fs::write(&video, b"a longer file than the plan read").unwrap();

    lib.engine.run_tasks().await;

    let tasks = lib.tasks().await;
    let states: Vec<(&str, &str)> = tasks
        .iter()
        .map(|(kind, state, _)| (kind.as_str(), state.as_str()))
        .collect();
    assert_eq!(
        states,
        [
            ("title.set_profile", "done"),
            ("file.move", "done"),
            ("title.remove", "done"),
            ("file.move", "failed")
        ]
    );
    assert!(tasks[3].2.contains("changed"), "{tasks:?}");
    let mut logged = lib.logged();
    let profile = logged
        .iter()
        .position(|name| name == "want_changed")
        .unwrap();
    logged.remove(profile);
    assert_eq!(logged, ["title_moved", "want_canceled", "title_removed"]);
    assert_eq!(lib.profile_of(&a).await, "uhd");
    assert!(lib.in_place("archive", &b) && !lib.in_place("films", &b));
    assert!(lib.in_place("films", &d) && !lib.in_place("archive", &d));
}

/// Three copies that each fit, of 10, 10 and 5 bytes with 16 free: the second does not fit
/// beside the first, the smaller third does. The plan and the apply answer alike.
#[tokio::test]
async fn copies_that_do_not_fit_together_are_refused_from_the_first_past_the_room() {
    let lib = lib(Arc::new(Across {
        free: Some(16),
        ..Across::default()
    }))
    .await;
    let (a, b, c) = (
        lib.film("Birch Lane").await,
        lib.film("Cedar Glen").await,
        lib.film("Dunes").await,
    );
    let changes = moves_to_archive(&[&a, &b, &c]);
    let planned = lib
        .call("task_add", json!({"changes": changes, "plan": true}))
        .await
        .unwrap();
    for added in [
        planned["items"].as_array().unwrap().clone(),
        lib.add(changes).await,
    ] {
        assert!(added[0]["refused"].is_null(), "{added:?}");
        let refused = added[1]["refused"].as_str().unwrap();
        assert!(
            refused.starts_with("no_room") && refused.contains("20 B") && refused.contains("16 B"),
            "{refused}"
        );
        assert!(added[2]["refused"].is_null(), "{added:?}");
    }
    lib.engine.run_tasks().await;
    assert!(lib.in_place("archive", &a) && lib.in_place("archive", &c));
    assert!(lib.in_place("films", &b) && !lib.in_place("archive", &b));
}

/// Within one ZFS pool each old file is deleted before the next copy starts, so each must fit
/// only alone.
#[tokio::test]
async fn copies_within_one_pool_are_not_summed() {
    let lib = lib(Arc::new(Across {
        free: Some(16),
        one_pool: true,
        ..Across::default()
    }))
    .await;
    let (a, b) = (lib.film("Birch Lane").await, lib.film("Cedar Glen").await);
    let added = lib.add(moves_to_archive(&[&a, &b])).await;
    assert!(
        added.iter().all(|item| item["refused"].is_null()),
        "{added:?}"
    );
}

/// #3269: a copy still queued takes its room from every later move, however it is asked. Once
/// it has ended, only the free space counts.
#[tokio::test]
async fn a_move_that_does_not_fit_beside_the_queued_copies_is_refused() {
    let lib = lib(Arc::new(Across {
        free: Some(16),
        ..Across::default()
    }))
    .await;
    let (a, b, c) = (
        lib.film("Birch Lane").await,
        lib.film("Cedar Glen").await,
        lib.film("Dunes").await,
    );
    lib.add(moves_to_archive(&[&a])).await;
    let no_room = |reason: &Value| {
        let reason = reason.as_str().unwrap();
        assert!(
            reason.contains("20 B") && reason.contains("16 B"),
            "{reason}"
        );
    };

    no_room(&lib.add(moves_to_archive(&[&b])).await[0]["refused"]);
    for name in ["title_move", "title_save"] {
        let mut input = json!({"title_id": b.id, "media_path_id": "archive", "plan": true});
        let planned = lib.call(name, input.clone()).await.unwrap();
        assert_eq!(planned["refused"][0]["cause"], "no_room", "{name}");
        no_room(&planned["refused"][0]["reason"]);
        input["plan"] = json!(false);
        if name == "title_move" {
            input["files"] = planned["files"].clone();
        }
        assert!(lib.call(name, input).await.is_err(), "{name}");
    }
    assert_eq!(lib.tasks().await.len(), 1);
    assert!(lib.add(moves_to_archive(&[&c])).await[0]["refused"].is_null());

    lib.engine.run_tasks().await;
    assert!(lib.add(moves_to_archive(&[&b])).await[0]["refused"].is_null());
}

/// The free space is already without what a running copy wrote: 6 of its 10 bytes are there,
/// so 14 free hold its last 4 and another 10.
#[tokio::test]
async fn a_running_copy_takes_only_the_room_it_has_left() {
    let across = Arc::new(Across {
        free: Some(14),
        stall: Some(1),
        ..Across::default()
    });
    let lib = lib(across.clone()).await;
    let (a, b) = (lib.film("Birch Lane").await, lib.film("Cedar Glen").await);
    let added = lib.add(moves_to_archive(&[&a])).await;
    let task = added[0]["task_ids"][0].as_str().unwrap();
    let engine = lib.engine.clone();
    let running = tokio::spawn(async move { engine.run_tasks().await });
    across.stalled.notified().await;
    assert!(!lib.add(moves_to_archive(&[&b])).await[0]["refused"].is_null());
    let staged = format!("archive/.bowerbird-move-{task}/{}", a.folder);
    let staged = lib.world.path(staged);
    std::fs::create_dir_all(&staged).unwrap();
    std::fs::write(staged.join(".half"), b"Birch ").unwrap();
    let added = lib.add(moves_to_archive(&[&b])).await;
    assert!(added[0]["refused"].is_null(), "{added:?}");
    running.abort();
}

fn moves_to_archive(films: &[&Film]) -> Value {
    (films.iter())
        .map(|film| json!({"kind": "file.move", "title_id": film.id, "media_path_id": "archive"}))
        .collect()
}

/// A restart while the second of three Tasks runs: the first stays done and is not run again,
/// the cut-short move runs again and the third runs after it. Each change is logged once.
#[tokio::test]
async fn a_restart_mid_queue_runs_the_rest_and_no_task_twice() {
    let across = Arc::new(Across {
        stall: Some(1),
        ..Across::default()
    });
    let mut lib = lib(across.clone()).await;
    let (a, b, c) = (
        lib.film("Amber Field").await,
        lib.film("Birch Lane").await,
        lib.film("Cedar Point").await,
    );
    lib.logged();
    lib.add(json!([
        {"kind": "title.set_profile", "title_id": a.id, "profile_id": "uhd"},
        {"kind": "file.move", "title_id": b.id, "media_path_id": "archive"},
        {"kind": "title.remove", "title_id": c.id},
    ]))
    .await;
    let engine = lib.engine.clone();
    let running = tokio::spawn(async move { engine.run_tasks().await });
    across.stalled.notified().await;
    running.abort();

    let restarted = restart(&lib).await;
    restarted.run_tasks().await;

    let states: Vec<String> = lib.tasks().await.into_iter().map(|t| t.1).collect();
    assert_eq!(states, ["done", "done", "done"]);
    let logged = lib.logged();
    for name in ["want_changed", "title_moved", "title_removed"] {
        let times = logged.iter().filter(|logged| *logged == name).count();
        assert_eq!(times, 1, "{name}: {logged:?}");
    }
    assert!(lib.in_place("archive", &b) && !lib.in_place("films", &b));
}

/// A copy cut short by a restart: after the start the film is whole in its old place and
/// the partial copy is gone; then its Task runs again and the film is whole in its new place.
#[tokio::test]
async fn a_move_cut_short_by_a_restart_stays_whole_and_its_task_finishes() {
    let across = Arc::new(Across {
        stall: Some(1),
        ..Across::default()
    });
    let lib = lib(across.clone()).await;
    let film = lib.film("Birch Lane").await;
    lib.add(json!([{"kind": "file.move", "title_id": film.id, "media_path_id": "archive"}]))
        .await;
    let engine = lib.engine.clone();
    let running = tokio::spawn(async move { engine.run_tasks().await });
    across.stalled.notified().await;
    running.abort();

    let restarted = restart(&lib).await;
    let video = |media_path: &str| {
        lib.world
            .path(format!("{media_path}/{0}/{0}.mkv", film.folder))
    };
    assert_eq!(read(&video("films")), b"Birch Lane");
    let archive: Vec<_> = std::fs::read_dir(lib.world.path("archive"))
        .unwrap()
        .collect();
    assert!(archive.is_empty(), "the partial copy: {archive:?}");

    restarted.run_tasks().await;
    assert_eq!(read(&video("archive")), b"Birch Lane");
    assert!(!video("films").exists());
    assert_eq!(lib.tasks().await[0].1, "done");
}

/// A canceled Task never runs; the one before it does. A Task that ran cannot be canceled.
#[tokio::test]
async fn a_queued_task_canceled_never_runs() {
    let lib = lib(Arc::new(FilePlacer)).await;
    let (a, c) = (lib.film("Amber Field").await, lib.film("Cedar Point").await);
    let added = lib
        .add(json!([
            {"kind": "title.remove", "title_id": c.id},
            {"kind": "title.set_profile", "title_id": a.id, "profile_id": "uhd"},
        ]))
        .await;
    let task = |n: usize| json!({"task_id": added[n]["task_ids"][0]});
    lib.call("task_cancel", task(1)).await.unwrap();

    lib.engine.run_tasks().await;

    let states: Vec<String> = lib.tasks().await.into_iter().map(|t| t.1).collect();
    assert_eq!(states, ["done", "canceled"]);
    assert_eq!(lib.profile_of(&a).await, "hd");
    let refused = lib.call("task_cancel", task(0)).await.unwrap_err();
    assert!(refused.message.contains("done"), "{refused:?}");
}

/// The five files of `Fives (2019)`'s folder, in the order a move takes them; the store
/// records each as a piece of the film.
const FIVES: [&str; 5] = [
    "Fives (2019)/1 cover.jpg",
    "Fives (2019)/2 fanart.jpg",
    "Fives (2019)/3 Fives (2019).mkv",
    "Fives (2019)/4 Fives (2019).en.srt",
    "Fives (2019)/5 Fives (2019).nfo",
];

impl Lib {
    /// A held film in `films` whose folder holds [`FIVES`], each holding its own name.
    async fn fives(&self) -> TitleId {
        let (want, part) = self
            .world
            .matched_film("Fives", 2019, "hd", PartState::Available, None)
            .await;
        for file in FIVES {
            let path = self.world.path(format!("films/{file}"));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, file.as_bytes()).unwrap();
        }
        for file in FIVES {
            hold(&self.world, &part, file.to_owned()).await;
        }
        want.title.id
    }

    /// Which of [`FIVES`] are whole in `media_path`, by number from 1.
    fn whole_in(&self, media_path: &str) -> Vec<usize> {
        (FIVES.iter().enumerate())
            .filter(|(_, file)| {
                std::fs::read(self.world.path(format!("{media_path}/{file}")))
                    .is_ok_and(|bytes| bytes == file.as_bytes())
            })
            .map(|(n, _)| n + 1)
            .collect()
    }

    /// The Media path `title_list` lists the Title under.
    async fn listed_under(&self, title: &TitleId) -> String {
        let listed = self.call("title_list", json!({})).await.unwrap();
        let item = (listed["items"].as_array().unwrap().iter())
            .find(|item| item["title"]["id"] == json!(title))
            .unwrap();
        item["media_path_id"].as_str().unwrap().to_owned()
    }

    /// Where `title_get` has the Title's files: `media_path:path`, by path.
    async fn files_of(&self, title: &TitleId) -> Vec<String> {
        let got = self
            .call("title_get", json!({"title_id": title}))
            .await
            .unwrap();
        let mut files: Vec<(String, String)> = (got["media_files"].as_array().unwrap().iter())
            .map(|file| {
                let text = |key: &str| file[key].as_str().unwrap().to_owned();
                (text("path"), text("media_path_id"))
            })
            .collect();
        files.sort();
        files
            .into_iter()
            .map(|(path, media_path)| format!("{media_path}:{path}"))
            .collect()
    }

    async fn move_to_archive(&self, title: &TitleId) -> Vec<Value> {
        let added = self
            .add(json!([{"kind": "file.move", "title_id": title, "media_path_id": "archive"}]))
            .await;
        added[0]["task_ids"].as_array().unwrap().clone()
    }
}

/// #2685: a move of a Title with five files queues five Tasks, one per file, and they run in
/// the order of the plan's files.
#[tokio::test]
async fn a_move_of_five_files_queues_five_tasks_that_run_in_order() {
    let across = Arc::new(Across::default());
    let lib = lib(across.clone()).await;
    let title = lib.fives().await;

    assert_eq!(lib.move_to_archive(&title).await.len(), 5);
    let listed = lib.call("task_list", json!({})).await.unwrap();
    let queued = common::queue_order(&listed);
    let files: Vec<&str> = (queued.iter())
        .map(|task| task["file"].as_str().unwrap())
        .collect();
    assert_eq!(files, FIVES);

    lib.engine.run_tasks().await;

    let states: Vec<String> = lib.tasks().await.into_iter().map(|t| t.1).collect();
    assert_eq!(states, ["done"; 5]);
    let copied: Vec<String> = (across.sources.lock().unwrap().iter())
        .map(|source| source.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    let names: Vec<&str> = FIVES.iter().map(|file| &file[13..]).collect();
    assert_eq!(copied, names);
    assert_eq!(lib.whole_in("archive"), [1, 2, 3, 4, 5]);
    assert_eq!(lib.listed_under(&title).await, "archive");
}

/// #2685: of [`FIVES`] only the film is a file of the Title's in the store; the rest ride
/// along. Its Task goes last, so with it canceled the other four move and the Title is still
/// listed under `films`.
#[tokio::test]
async fn a_titles_recorded_file_moves_last_so_it_is_listed_where_it_was_until_then() {
    let lib = lib(Arc::new(Across::default())).await;
    let (want, part) = lib
        .world
        .matched_film("Fives", 2019, "hd", PartState::Available, None)
        .await;
    for file in FIVES {
        let path = lib.world.path(format!("films/{file}"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, file.as_bytes()).unwrap();
    }
    hold(&lib.world, &part, FIVES[2].to_owned()).await;
    let title = want.title.id;

    let task_ids = lib.move_to_archive(&title).await;
    let listed = lib.call("task_list", json!({})).await.unwrap();
    let queued = common::queue_order(&listed);
    let files: Vec<&str> = (queued.iter())
        .map(|task| task["file"].as_str().unwrap())
        .collect();
    assert_eq!(files, [FIVES[0], FIVES[1], FIVES[3], FIVES[4], FIVES[2]]);
    lib.call("task_cancel", json!({"task_id": task_ids[4]}))
        .await
        .unwrap();
    lib.engine.run_tasks().await;

    assert_eq!(lib.whole_in("archive"), [1, 2, 4, 5]);
    assert_eq!(lib.whole_in("films"), [3]);
    assert_eq!(lib.listed_under(&title).await, "films");
}

/// #2685: a move queued while Active and run after a restart in Shadow moves nothing: each
/// file's Task fails and every file stays whole where it was.
#[tokio::test]
async fn a_move_queued_before_a_restart_in_shadow_moves_nothing() {
    let mut lib = lib(Arc::new(Across::default())).await;
    let title = lib.fives().await;
    lib.move_to_archive(&title).await;

    lib.world.mode = Mode::Shadow;
    restart(&lib).await.run_tasks().await;

    let states: Vec<String> = lib.tasks().await.into_iter().map(|t| t.1).collect();
    assert_eq!(states, ["failed"; 5]);
    assert_eq!(lib.whole_in("films"), [1, 2, 3, 4, 5]);
    assert_eq!(lib.whole_in("archive"), Vec::<usize>::new());
}

/// Queues the move of [`FIVES`] to `archive` and runs it with a stranger's file where the third
/// goes, so its Task fails.
async fn third_failed() -> (Lib, TitleId) {
    let lib = lib(Arc::new(Across::default())).await;
    let title = lib.fives().await;
    lib.move_to_archive(&title).await;
    let stranger = lib.world.path(format!("archive/{}", FIVES[2]));
    std::fs::create_dir_all(stranger.parent().unwrap()).unwrap();
    std::fs::write(&stranger, b"a stranger's file").unwrap();
    lib.engine.run_tasks().await;
    (lib, title)
}

/// #2685: the third file's Task fails, here on a file already at its destination. The other
/// files go on; the third is whole in its old place, the stranger's file is untouched, and
/// the Title is still listed under its old Media path while each file reads where it is.
#[tokio::test]
async fn the_third_files_task_failing_leaves_it_whole_and_the_rest_move() {
    let (lib, title) = third_failed().await;

    let tasks = lib.tasks().await;
    let states: Vec<&str> = tasks.iter().map(|t| t.1.as_str()).collect();
    assert_eq!(states, ["done", "done", "failed", "done", "done"]);
    assert!(tasks[2].2.contains("taken"), "{tasks:?}");
    assert_eq!(lib.whole_in("archive"), [1, 2, 4, 5]);
    assert_eq!(lib.whole_in("films"), [3]);
    assert_eq!(
        read(&lib.world.path(format!("archive/{}", FIVES[2]))),
        b"a stranger's file"
    );
    assert_eq!(lib.listed_under(&title).await, "films");
    let at = |n: usize| if n == 2 { "films" } else { "archive" };
    let expected: Vec<String> = (FIVES.iter().enumerate())
        .map(|(n, file)| format!("{}:{file}", at(n)))
        .collect();
    assert_eq!(lib.files_of(&title).await, expected);
}

/// #2685: queuing that move again, once the stranger's file is gone, makes one Task, for the
/// file still in its old place; after it the Title is listed under the new Media path and the
/// old folder is gone.
#[tokio::test]
async fn queuing_the_move_again_makes_one_task_and_lands_the_title() {
    let (mut lib, title) = third_failed().await;
    std::fs::remove_file(lib.world.path(format!("archive/{}", FIVES[2]))).unwrap();
    lib.logged();

    assert_eq!(lib.move_to_archive(&title).await.len(), 1);
    lib.engine.run_tasks().await;

    let states: Vec<String> = lib.tasks().await.into_iter().map(|t| t.1).collect();
    assert_eq!(states, ["done"], "a run of its own");
    assert_eq!(lib.whole_in("archive"), [1, 2, 3, 4, 5]);
    assert!(!lib.world.path("films/Fives (2019)").exists());
    assert_eq!(lib.listed_under(&title).await, "archive");
    let expected: Vec<String> = FIVES.iter().map(|file| format!("archive:{file}")).collect();
    assert_eq!(lib.files_of(&title).await, expected);
    assert_eq!(lib.logged(), ["title_moved"]);
}

/// #2685: a restart during the third file's copy leaves that file whole in its old place,
/// with no partial copy; the first two are in their new place and the last two in their old.
/// After the start the move finishes.
#[tokio::test]
async fn a_restart_during_the_third_files_copy_leaves_it_whole_and_the_move_finishes() {
    let across = Arc::new(Across {
        stall: Some(3),
        ..Across::default()
    });
    let lib = lib(across.clone()).await;
    let title = lib.fives().await;
    lib.move_to_archive(&title).await;
    let engine = lib.engine.clone();
    let running = tokio::spawn(async move { engine.run_tasks().await });
    across.stalled.notified().await;
    running.abort();

    let restarted = restart(&lib).await;
    assert_eq!(lib.whole_in("films"), [3, 4, 5]);
    assert_eq!(lib.whole_in("archive"), [1, 2]);
    let archive: Vec<String> = std::fs::read_dir(lib.world.path("archive"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        archive,
        ["Fives (2019)"],
        "the partial copy's folder is gone"
    );
    assert_eq!(lib.listed_under(&title).await, "films");

    restarted.run_tasks().await;
    let states: Vec<String> = lib.tasks().await.into_iter().map(|t| t.1).collect();
    assert_eq!(states, ["done"; 5]);
    assert_eq!(lib.whole_in("archive"), [1, 2, 3, 4, 5]);
    assert!(!lib.world.path("films/Fives (2019)").exists());
    assert_eq!(lib.listed_under(&title).await, "archive");
}

/// #2673: a run of 600 Tasks (a move of 600 files) lists in pages of at most 500.
#[tokio::test]
async fn the_task_list_pages_past_500() {
    let lib = lib(Arc::new(FilePlacer)).await;
    let film = lib.film("Many Parts").await;
    for n in 0..599 {
        let path = lib
            .world
            .path(format!("films/{}/extra {n:03}.txt", film.folder));
        std::fs::write(path, b"x").unwrap();
    }
    assert_eq!(lib.move_to_archive(&film.id).await.len(), 600);

    let first = lib.call("task_list", json!({"limit": 500})).await.unwrap();
    assert_eq!(first["items"].as_array().unwrap().len(), 500);
    assert_eq!(
        (&first["total"], &first["queued"]),
        (&json!(600), &json!(600))
    );
    let next = &first["next_offset"];
    let second = lib
        .call("task_list", json!({"offset": next, "limit": 500}))
        .await
        .unwrap();
    let items = second["items"].as_array().unwrap();
    assert_eq!(items.len(), 100);
    assert_ne!(items[0]["id"], first["items"][0]["id"]);
    assert_eq!(second["next_offset"], json!(null));
}

/// #2673: a run that ended more than 30 days ago is deleted with its Tasks; one younger stays.
#[tokio::test]
async fn tasks_of_a_run_ended_30_days_ago_are_deleted() {
    let lib = lib(Arc::new(FilePlacer)).await;
    let film = lib.film("Amber Field").await;
    lib.add(json!([{"kind": "title.set_profile", "title_id": film.id, "profile_id": "uhd"}]))
        .await;
    lib.engine.run_tasks().await;
    let day = 24 * 60 * 60;
    let now = bowerbird_core::date::now_seconds();

    lib.engine.prune_tasks(now + 29 * day).await;
    assert_eq!(lib.tasks().await.len(), 1);
    lib.engine.prune_tasks(now + 31 * day).await;
    assert_eq!(lib.tasks().await, []);
}

/// The Organizer's count of a Title's Tasks: one move of five files, the third failed, reads
/// four done of five, failed, with why.
#[tokio::test]
async fn a_titles_tasks_count_as_one_done_of_all_and_failed() {
    let (lib, title) = third_failed().await;
    let listed = lib
        .call("task_list", json!({"limit": 1, "titles": true}))
        .await
        .unwrap();
    let counts = &listed["titles"][0];
    assert_eq!(counts["title_id"], json!(title));
    assert_eq!(
        (&counts["tasks"], &counts["done"], &counts["failed"]),
        (&json!(5), &json!(4), &json!(1))
    );
    assert!(
        counts["reason"].as_str().unwrap().contains("taken"),
        "{listed}"
    );
    let plain = lib.call("task_list", json!({"limit": 1})).await.unwrap();
    assert_eq!(plain["titles"], json!([]));
}

/// A copy that writes four bytes and then hangs, as on a stuck mount.
#[derive(Default)]
struct Stuck {
    started: tokio::sync::Notify,
}

impl Placer for Stuck {
    fn place(
        &self,
        _: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        _: &[PlacementMethod],
        _: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        let writing = destination.placing_path(job).unwrap();
        async move {
            std::fs::create_dir_all(writing.parent().unwrap()).unwrap();
            std::fs::write(&writing, b"half").unwrap();
            self.started.notify_one();
            futures::future::pending().await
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

/// #2697: a move whose copy moves no byte for 10 minutes quits on its own: its Task fails
/// with its reason, the half-written copy is gone and the film is whole where it was. Another
/// Title's Profile change runs beside it (#2933).
#[tokio::test(start_paused = true)]
async fn a_move_whose_copy_moves_no_byte_for_10_minutes_fails_and_then_the_next_runs() {
    let stuck = Arc::new(Stuck::default());
    let lib = lib(stuck.clone()).await;
    let (a, b) = (lib.film("Amber Field").await, lib.film("Birch Lane").await);
    lib.add(json!([
        {"kind": "file.move", "title_id": a.id, "media_path_id": "archive"},
        {"kind": "title.set_profile", "title_id": b.id, "profile_id": "uhd"},
    ]))
    .await;
    let start = tokio::time::Instant::now();
    let engine = lib.engine.clone();
    let mut worker = tokio::spawn(async move { engine.run_tasks().await });
    stuck.started.notified().await;
    assert!(
        std::fs::read_dir(lib.world.path("archive"))
            .unwrap()
            .next()
            .is_some(),
        "the half-written copy"
    );

    tokio::time::sleep_until(start + Duration::from_secs(10 * 60 + 30)).await;
    let states: Vec<String> = lib.tasks().await.into_iter().map(|t| t.1).collect();
    assert_eq!(states, ["running", "done"]);

    let ended = tokio::time::timeout(Duration::from_secs(60 * 60), &mut worker).await;
    let tasks = lib.tasks().await;
    worker.abort();
    assert!(ended.is_ok(), "{tasks:?}");
    assert_eq!(
        tasks,
        [
            (
                "file.move".to_owned(),
                "failed".to_owned(),
                "the copy moved no bytes for 10 minutes".to_owned()
            ),
            (
                "title.set_profile".to_owned(),
                "done".to_owned(),
                String::new()
            ),
        ]
    );
    let archive: Vec<_> = std::fs::read_dir(lib.world.path("archive"))
        .unwrap()
        .collect();
    assert!(archive.is_empty(), "the half-written copy: {archive:?}");
    assert!(lib.in_place("films", &a));
    assert_eq!(
        read(&lib.world.path(format!("films/{0}/{0}.mkv", a.folder))),
        b"Amber Field"
    );
}

/// #2697: a file with a queued or running Task gets no second one: not from a second move in
/// the same list, nor from a later list. Once it ended, a move of it queues again.
#[tokio::test]
async fn a_second_move_of_a_file_with_a_waiting_task_makes_no_second_task() {
    let lib = lib(Arc::new(FilePlacer)).await;
    let film = lib.film("Birch Lane").await;
    let to = |media_path: &str| json!({"kind": "file.move", "title_id": film.id, "media_path_id": media_path});
    let added = lib.add(json!([to("archive"), to("archive")])).await;
    assert_eq!(
        added[0]["task_ids"].as_array().unwrap().len(),
        1,
        "{added:?}"
    );
    assert_eq!(
        (&added[1]["task_ids"], &added[1]["refused"]),
        (&json!([]), &json!("queued already")),
        "{added:?}"
    );
    let again = lib.add(json!([to("archive")])).await;
    assert!(again[0]["refused"].is_string(), "{again:?}");
    assert_eq!(lib.tasks().await.len(), 1);

    lib.engine.run_tasks().await;
    let back = lib.add(json!([to("films")])).await;
    assert_eq!(back[0]["task_ids"].as_array().unwrap().len(), 1, "{back:?}");
}

/// #2697: `task_add` takes only a kind with a handler: an old word is never read as a new one.
#[tokio::test]
async fn task_add_refuses_a_kind_with_no_handler() {
    let lib = lib(Arc::new(FilePlacer)).await;
    let film = lib.film("Birch Lane").await;
    let old =
        json!({"changes": [{"kind": "move", "title_id": film.id, "media_path_id": "archive"}]});
    assert!(lib.call("task_add", old).await.is_err());
    assert!(lib.tasks().await.is_empty());
}
