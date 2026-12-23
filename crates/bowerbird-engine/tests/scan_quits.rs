//! #2690: a `media_path.scan` Task quits by what its own scan reads.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(clippy::disallowed_methods, reason = "tests set up their own files")]

use crate::common;

use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::id::MediaPathId;
use bowerbird_core::plugin::{Container, ContainerReader, ReadFailure};
use bowerbird_core::{Limit, Offset};
use bowerbird_engine::{OWN, TaskState};
use bowerbird_library::LibraryScanInput;
use common::{Rig, World};
use serde_json::json;

/// A file whose header read never ends, as on a stuck mount.
struct Hangs;

impl ContainerReader for Hangs {
    fn read<'a>(
        &'a self,
        _: &'a Path,
    ) -> Pin<Box<dyn Future<Output = Result<Option<Container>, ReadFailure>> + Send + 'a>> {
        Box::pin(std::future::pending())
    }
}

/// A scan stuck on a header read for 10 minutes quits, fails saying so, and frees the queue,
/// whatever another scan beside it reads.
#[tokio::test(start_paused = true)]
async fn a_scan_that_reads_nothing_for_10_minutes_quits() {
    let world = World::with_media_paths(|dir| {
        vec![("films", dir.join("films")), ("shows", dir.join("shows"))]
    });
    std::fs::write(world.path("shows/notes.txt"), b"read by every scan").unwrap();
    let film = world.path("films/Paper Lanterns (2019)/Paper Lanterns (2019).mkv");
    std::fs::create_dir_all(film.parent().unwrap()).unwrap();
    std::fs::write(&film, b"a film").unwrap();
    let rig = Rig::with(world, json!({}), |plugins| {
        plugins.container_reader = Arc::new(Hangs);
    });
    let input = LibraryScanInput {
        media_path_id: Some(MediaPathId::new("films")),
        ..LibraryScanInput::default()
    };
    rig.engine.queue_scans(input, OWN).await.unwrap();

    let beside = async {
        let mut every = tokio::time::interval(Duration::from_secs(60));
        loop {
            every.tick().await;
            let shows = LibraryScanInput {
                media_path_id: Some(MediaPathId::new("shows")),
                ..LibraryScanInput::default()
            };
            rig.engine.library_scan().scan(shows).await.unwrap();
        }
    };
    let tasks = tokio::time::timeout(Duration::from_secs(60 * 60), rig.engine.run_tasks());
    tokio::select! {
        ran = tasks => ran.expect("the scan quit on its own"),
        () = beside => {}
    }

    let listed = rig
        .engine
        .list_tasks(Offset::default(), Limit::default(), false);
    let task = listed.await.unwrap().page.items.pop().unwrap();
    assert_eq!(
        (task.state, task.reason.as_deref()),
        (
            TaskState::Failed,
            Some("the scan read nothing for 10 minutes")
        )
    );
}
