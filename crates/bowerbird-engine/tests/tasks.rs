//! Tasks (#2663), through `task_add`, `task_list` and `task_cancel`, against real folders: a
//! list of changes runs in order, survives a restart, and a queued Task can be canceled.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(clippy::disallowed_methods, reason = "tests set up their own files")]

mod common;

use std::sync::Arc;

use bowerbird_core::id::{PartId, TitleId, UserId};
use bowerbird_core::plugin::Placer;
use bowerbird_core::{CallContext, Caller, LoggedEvent, OperationError, PartState, Registry};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_placer::FilePlacer;
use bowerbird_rules::Profiles;
use common::{Across, World, read};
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
        listed["items"]
            .as_array()
            .unwrap()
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
    restarted.end_interrupted_moves().await;
    restarted.remove_placing_leftovers().await;
    restarted.remove_unpack_folders(None).await;
    restarted.requeue_cut_short_tasks().await;
    restarted
}

/// A Profile, a move, a removal and a move whose files changed after it was queued: they run
/// in the order given, and each ends done, or failed with its reason. A change its plan
/// refuses is answered refused and never queued.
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
            {"kind": "profile", "title_id": a.id, "profile_id": "uhd"},
            {"kind": "move", "title_id": b.id, "media_path_id": "archive"},
            {"kind": "remove", "title_id": c.id},
            {"kind": "move", "title_id": d.id, "media_path_id": "archive"},
            {"kind": "move", "title_id": a.id, "media_path_id": "films"},
        ]))
        .await;
    assert!(added[..4].iter().all(|item| item["task_id"].is_string()));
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
            ("profile", "done"),
            ("move", "done"),
            ("remove", "done"),
            ("move", "failed")
        ]
    );
    assert!(tasks[3].2.contains("changed"), "{tasks:?}");
    assert_eq!(
        lib.logged(),
        [
            "want_changed",
            "title_moved",
            "want_canceled",
            "title_removed"
        ]
    );
    assert_eq!(lib.profile_of(&a).await, "uhd");
    assert!(lib.in_place("archive", &b) && !lib.in_place("films", &b));
    assert!(lib.in_place("films", &d) && !lib.in_place("archive", &d));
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
        {"kind": "profile", "title_id": a.id, "profile_id": "uhd"},
        {"kind": "move", "title_id": b.id, "media_path_id": "archive"},
        {"kind": "remove", "title_id": c.id},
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
    lib.add(json!([{"kind": "move", "title_id": film.id, "media_path_id": "archive"}]))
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
            {"kind": "remove", "title_id": c.id},
            {"kind": "profile", "title_id": a.id, "profile_id": "uhd"},
        ]))
        .await;
    let task = |n: usize| json!({"task_id": added[n]["task_id"]});
    lib.call("task_cancel", task(1)).await.unwrap();

    lib.engine.run_tasks().await;

    let states: Vec<String> = lib.tasks().await.into_iter().map(|t| t.1).collect();
    assert_eq!(states, ["done", "canceled"]);
    assert_eq!(lib.profile_of(&a).await, "hd");
    let refused = lib.call("task_cancel", task(0)).await.unwrap_err();
    assert!(refused.message.contains("done"), "{refused:?}");
}
