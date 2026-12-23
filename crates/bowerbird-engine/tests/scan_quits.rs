//! #2690: a `media_path.scan` Task quits by its own rule. The rule reads a count every scan
//! in the process adds to, so another test's scan only delays it.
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

/// A scan stuck on a header read for 10 minutes quits, fails saying so, and frees the queue.
#[tokio::test(start_paused = true)]
async fn a_scan_that_reads_nothing_for_10_minutes_quits() {
    let world = World::new();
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

    tokio::time::timeout(Duration::from_secs(60 * 60), rig.engine.run_tasks())
        .await
        .expect("the scan quit on its own");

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
