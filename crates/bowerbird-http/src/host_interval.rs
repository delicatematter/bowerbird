use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use tokio::time::Instant;

use crate::lock_or_reset;

/// Spaces requests to one host at least `interval` apart, in arrival order.
pub(crate) struct HostInterval {
    interval: Duration,
    next_slot: Mutex<HashMap<String, Instant>>,
}

impl HostInterval {
    pub(crate) fn new(interval: Duration) -> Self {
        Self {
            interval,
            next_slot: Mutex::default(),
        }
    }

    pub(crate) async fn wait_turn(&self, host: &str) {
        if self.interval.is_zero() {
            return;
        }
        let slot = {
            let mut next_slot = lock_or_reset(&self.next_slot);
            let now = Instant::now();
            let slot = next_slot.get(host).map_or(now, |next| (*next).max(now));
            next_slot.insert(host.to_owned(), slot + self.interval);
            slot
        };
        tokio::time::sleep_until(slot).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn requests_to_one_host_are_spaced_and_other_hosts_are_not() {
        let limit = HostInterval::new(Duration::from_secs(1));
        let start = Instant::now();
        limit.wait_turn("a").await;
        limit.wait_turn("b").await;
        assert_eq!(start.elapsed(), Duration::ZERO, "first calls go at once");
        limit.wait_turn("a").await;
        limit.wait_turn("a").await;
        assert_eq!(
            start.elapsed(),
            Duration::from_secs(2),
            "the third call to a waits two intervals"
        );
    }
}
