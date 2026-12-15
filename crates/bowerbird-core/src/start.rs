//! An outside call made right after a start: at a host's start the network, or the source
//! itself, comes up a moment after Bowerbird (#1737).

use std::future::Future;
use std::time::Duration;

/// The waits between tries of a call at start that got no answer: 75 seconds in all.
/// Compare's tries per source must end well before its `POLL_EVERY`.
pub const START_WAITS: [Duration; 4] = [
    Duration::from_secs(5),
    Duration::from_secs(10),
    Duration::from_secs(20),
    Duration::from_secs(40),
];

/// `call`'s result, tried again after each of `waits` while `again` holds for it. The last
/// try's result stands. `what` names the call in the log.
pub async fn tried<T, F, Fut>(
    what: &str,
    waits: &[Duration],
    again: impl Fn(&T) -> bool,
    mut call: F,
) -> T
where
    F: FnMut() -> Fut,
    Fut: Future<Output = T>,
{
    let mut waits = waits.iter();
    loop {
        let result = call().await;
        match waits.next() {
            Some(wait) if again(&result) => {
                tracing::debug!(what, ?wait, "no answer at start; trying again");
                tokio::time::sleep(*wait).await;
            }
            _ => return result,
        }
    }
}
