//! Bulk work as Tasks: `library_scan` queues a `media_path.scan` Task per Media path,
//! and every other kind runs before a bulk one.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(clippy::disallowed_methods, reason = "tests set up their own files")]

use crate::common;

use bowerbird_core::ErrorKind;
use common::{Rig, World, hd};
use serde_json::json;

/// The newest run's Tasks: `(kind, name, state)`, in the order queued.
async fn tasks(rig: &Rig) -> Vec<(String, String, String)> {
    let listed = rig.call("task_list", json!({})).await;
    (common::queue_order(&listed).iter())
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

fn row(kind: &str, name: &str, state: &str) -> (String, String, String) {
    (kind.into(), name.into(), state.into())
}

/// `library_scan` queues a `media_path.scan` Task per Media path, named by it,
/// and answers before either runs. A second call while they wait queues nothing and is
/// refused. What each scan found is listed once its Task ends.
#[tokio::test]
async fn library_scan_queues_a_scan_task_per_media_path_and_answers_before_it_runs() {
    let world = World::with_media_paths(|dir| {
        vec![
            ("films", dir.join("films")),
            ("archive", dir.join("archive")),
        ]
    });
    let rig = Rig::with(world, hd(), |_| {});
    let film = rig.path("films/Paper Lanterns (2019)/Paper Lanterns (2019).mkv");
    std::fs::create_dir_all(film.parent().unwrap()).unwrap();
    std::fs::write(&film, b"a film").unwrap();

    let started = rig.call("library_scan", json!({})).await;
    assert_eq!(started["media_paths"], json!(["films", "archive"]));
    let refused = rig.try_call("library_scan", json!({})).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict, "{refused:?}");
    let one = rig
        .try_call("library_scan", json!({"media_path_id": "films"}))
        .await;
    assert_eq!(one.unwrap_err().kind, ErrorKind::Conflict);
    let first = json!({"media_path_id": "films", "unscanned": true});
    let waiting = rig.call("library_scan", first.clone()).await;
    assert_eq!(waiting["media_paths"], json!([]), "a first scan waits");
    let scan = "media_path.scan";
    assert_eq!(
        tasks(&rig).await,
        [row(scan, "films", "queued"), row(scan, "archive", "queued")]
    );
    let listed = async || -> i64 {
        let sql = "SELECT count(*) FROM library_unmatched";
        let count = |c: &mut rusqlite::Connection| Ok(c.query_row(sql, [], |row| row.get(0))?);
        rig.store.call(count).await.unwrap()
    };
    assert_eq!(listed().await, 0, "nothing scanned before a Task runs");

    rig.engine.run_tasks().await;

    assert_eq!(
        tasks(&rig).await,
        [row(scan, "films", "done"), row(scan, "archive", "done")]
    );
    assert_eq!(listed().await, 1, "the films scan listed the film");
    let ended = rig.call("library_scan", first).await;
    assert_eq!(ended["media_paths"], json!([]), "its first scan ended");
    let every = rig.call("library_scan", json!({"unscanned": true})).await;
    assert_eq!(every["media_paths"], json!([]), "every first scan ended");
    let again = rig
        .call("library_scan", json!({"media_path_id": "films"}))
        .await;
    assert_eq!(again["media_paths"], json!(["films"]), "they ended");
}
