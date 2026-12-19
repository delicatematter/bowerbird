//! Bulk work as Tasks (#2690): `library_scan` queues a `media_path.scan` Task per Media path,
//! and every other kind runs before a bulk one.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(clippy::disallowed_methods, reason = "tests set up their own files")]

mod common;

use bowerbird_core::id::UserId;
use bowerbird_core::{CallContext, Caller, ErrorKind, OperationError, PartState, Registry};
use bowerbird_engine::{Engine, OWN, Plugins};
use bowerbird_library::LibraryScanInput;
use bowerbird_rules::Profiles;
use common::World;
use serde_json::{Value, json};

fn profiles() -> Profiles {
    common::profiles(json!({
        "hd": {"levels": [{"resolution": "1080p"}]},
        "uhd": {"levels": [{"resolution": "2160p"}]},
    }))
}

struct Lib {
    world: World,
    engine: Engine,
    registry: Registry,
}

fn lib() -> Lib {
    let world = World::with_media_paths(|dir| {
        vec![
            ("films", dir.join("films")),
            ("archive", dir.join("archive")),
        ]
    });
    let plugins = Plugins {
        profiles: profiles(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let registry = world.registry_with(&profiles(), &engine);
    Lib {
        world,
        engine,
        registry,
    }
}

impl Lib {
    async fn call(&self, name: &str, input: Value) -> Result<Value, OperationError> {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        self.registry.call(context, name, input).await
    }

    /// The newest run's Tasks: `(kind, name, state)`, in the order queued.
    async fn tasks(&self) -> Vec<(String, String, String)> {
        let listed = self.call("task_list", json!({})).await.unwrap();
        (listed["items"].as_array().unwrap().iter())
            .map(|task| {
                let text = |key: &str| task[key].as_str().unwrap_or_default().to_owned();
                (
                    task["change"]["kind"].as_str().unwrap().to_owned(),
                    text("name"),
                    text("state"),
                )
            })
            .collect()
    }
}

fn row(kind: &str, name: &str, state: &str) -> (String, String, String) {
    (kind.into(), name.into(), state.into())
}

/// #1537, #2690: `library_scan` queues a `media_path.scan` Task per Media path, named by it,
/// and answers before either runs. A second call while they wait queues nothing and is
/// refused. What each scan found is listed once its Task ends.
/// Mutation: `queue` without `kind_has_task`: the second call answers.
#[tokio::test]
async fn library_scan_queues_a_scan_task_per_media_path_and_answers_before_it_runs() {
    let lib = lib();
    let film = lib
        .world
        .path("films/Paper Lanterns (2019)/Paper Lanterns (2019).mkv");
    std::fs::create_dir_all(film.parent().unwrap()).unwrap();
    std::fs::write(&film, b"a film").unwrap();

    let started = lib.call("library_scan", json!({})).await.unwrap();
    assert_eq!(started["media_paths"], json!(["films", "archive"]));
    let refused = lib.call("library_scan", json!({})).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict, "{refused:?}");
    let one = lib
        .call("library_scan", json!({"media_path_id": "films"}))
        .await;
    assert_eq!(one.unwrap_err().kind, ErrorKind::Conflict);
    let scan = "media_path.scan";
    assert_eq!(
        lib.tasks().await,
        [row(scan, "films", "queued"), row(scan, "archive", "queued")]
    );
    let held = || async { lib.call("title_list", json!({})).await.unwrap()["total"].clone() };
    assert_eq!(held().await, 0, "nothing scanned before a Task runs");

    lib.engine.run_tasks().await;

    assert_eq!(
        lib.tasks().await,
        [row(scan, "films", "done"), row(scan, "archive", "done")]
    );
    assert_eq!(held().await, 1, "the films scan took the film in");
    let again = lib
        .call("library_scan", json!({"media_path_id": "films"}))
        .await;
    assert_eq!(
        again.unwrap()["media_paths"],
        json!(["films"]),
        "they ended"
    );
}

/// #2690: a Profile change queued after two scans runs before them: every kind that is not
/// bulk goes first. Mutation: `next_queued` reading only the oldest queued Task: the change
/// runs last.
#[tokio::test]
async fn a_profile_change_queued_behind_scans_runs_before_them() {
    let lib = lib();
    let (want, part) = lib
        .world
        .matched_film("Amber Field", 2019, "hd", PartState::Available, None)
        .await;
    let file = "Amber Field (2019)/Amber Field (2019).mkv";
    let path = lib.world.path(format!("films/{file}"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"a film").unwrap();
    (lib.world.store)
        .call(move |c| common::hold(c, &part, "films", file, 6, r#"{"resolution":"720p"}"#))
        .await
        .unwrap();
    let queued = lib.engine.queue_scans(LibraryScanInput::default(), OWN);
    assert_eq!(queued.await.unwrap().len(), 2);
    let change = json!({"kind": "title.set_profile", "title_id": want.title.id,
        "profile_id": "uhd"});
    lib.call("task_add", json!({"changes": [change]}))
        .await
        .unwrap();
    let mut events = lib.world.bus.subscribe();

    lib.engine.run_tasks().await;

    let mut names = Vec::new();
    while let Ok(logged) = events.try_recv() {
        let name = logged.event.name();
        if ["want_changed", "library_scanned"].contains(&name) {
            names.push(name.to_owned());
        }
    }
    assert_eq!(
        names,
        ["want_changed", "library_scanned", "library_scanned"]
    );
}
