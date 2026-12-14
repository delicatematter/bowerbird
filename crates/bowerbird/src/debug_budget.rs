//! DEBUG is read by an agent chasing a fault: a line per decision, none per idle tick
//! (#1350). The engine's own budget, one Want from ask to placed, is in its `debug_lines`.

use std::time::Duration;

use tracing::Level;

use crate::logs::Logs;

/// The most Bowerbird DEBUG lines an idle hour may write, start included: today one per
/// built-in Schedule's first run. Schedules read the wall clock, which the paused clock
/// does not move, so their later runs are not in the hour.
const IDLE_HOUR: usize = 8;

#[tokio::test]
async fn an_idle_hour_at_debug_writes_a_handful_of_lines() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = crate::app_in(dir.path());
    let logs = Logs::capture_at(Level::DEBUG);
    app.engine.start();
    app.schedules.start().await;
    // Paused time does not auto-advance during Store::call's spawn_blocking.
    tokio::time::pause();
    tokio::time::sleep(Duration::from_secs(3600)).await;
    let logged = logs.finish();
    let debug: Vec<&str> = logged
        .lines()
        .filter(|line| line.contains("DEBUG"))
        .collect();
    assert!(
        debug.len() <= IDLE_HOUR,
        "{} DEBUG lines in an idle hour:\n{}",
        debug.len(),
        debug.join("\n")
    );
}
