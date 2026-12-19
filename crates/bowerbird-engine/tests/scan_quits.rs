//! #2690: a `media_path.scan` Task quits by its own rule. Alone in its test binary: the rule
//! reads a count every scan in the process adds to.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(clippy::disallowed_methods, reason = "tests set up their own files")]

mod common;

use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::id::MediaPathId;
use bowerbird_core::plugin::{Container, ContainerReader, ReadFailure};
use bowerbird_core::{Limit, Offset};
use bowerbird_engine::{OWN, Plugins, TaskState};
use bowerbird_library::LibraryScanInput;
use common::World;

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
/// Mutation: `MediaPathScanTask::run` awaiting the scan without `unless_quiet`: it never ends,
/// and the test's own limit fails it.
#[tokio::test(start_paused = true)]
async fn a_scan_that_reads_nothing_for_10_minutes_quits() {
    let world = World::with_media_paths(|dir| vec![("films", dir.join("films"))]);
    let film = world.path("films/Paper Lanterns (2019)/Paper Lanterns (2019).mkv");
    std::fs::create_dir_all(film.parent().unwrap()).unwrap();
    std::fs::write(&film, b"a film").unwrap();
    let plugins = Plugins {
        container_reader: Arc::new(Hangs),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let input = LibraryScanInput {
        media_path_id: Some(MediaPathId::new("films")),
        ..LibraryScanInput::default()
    };
    engine.queue_scans(input, OWN).await.unwrap();

    tokio::time::timeout(Duration::from_secs(60 * 60), engine.run_tasks())
        .await
        .expect("the scan quit on its own");

    let listed = engine.list_tasks(Offset::default(), Limit::default(), false);
    let task = listed.await.unwrap().page.items.pop().unwrap();
    assert_eq!(
        (task.state, task.reason.as_deref()),
        (
            TaskState::Failed,
            Some("the scan read nothing for 10 minutes")
        )
    );
}
