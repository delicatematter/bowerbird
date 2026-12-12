//! The one way a test waits: for a condition to hold, never for a length of time. A fixed
//! sleep is too short on a loaded machine and too long everywhere else;
//! `crates/bowerbird/tests/no_sleeps.rs` fails on any other `sleep(` in test code.

use std::time::Duration;

use tokio::time::Instant;

/// How often a condition is checked again.
const EVERY: Duration = Duration::from_millis(50);

/// A condition that did not hold in time.
#[derive(Debug, thiserror::Error)]
#[error("waited {within:?} for {what}; last saw: {last}")]
pub struct TimedOut {
    pub what: String,
    pub within: Duration,
    /// The last `Err` the check answered: the state the test was waiting on.
    pub last: String,
}

/// Checks `check` until it answers `Ok`, for at most `within`. An `Err` says what the
/// check saw instead; the last one is in the [`TimedOut`].
pub async fn until<T>(
    what: &str,
    within: Duration,
    mut check: impl AsyncFnMut() -> Result<T, String>,
) -> Result<T, TimedOut> {
    let deadline = Instant::now() + within;
    loop {
        let last = match check().await {
            Ok(done) => return Ok(done),
            Err(last) => last,
        };
        if Instant::now() >= deadline {
            return Err(TimedOut {
                what: what.to_owned(),
                within,
                last,
            });
        }
        tokio::time::sleep(EVERY).await;
    }
}
