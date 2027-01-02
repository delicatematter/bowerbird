use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Time since the Unix epoch. Injected so tests never sleep.
pub trait Clock: Send + Sync + 'static {
    fn now(&self) -> Duration;

    /// Waits `by`. A manual clock moves itself instead, so a test that waits takes no time.
    fn sleep(&self, by: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Duration {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
    }

    fn sleep(&self, by: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(tokio::time::sleep(by))
    }
}

pub struct ManualClock(AtomicU64);

impl ManualClock {
    pub fn at(since_epoch: Duration) -> Self {
        Self(AtomicU64::new(millis(since_epoch)))
    }

    pub fn advance(&self, by: Duration) {
        self.0.fetch_add(millis(by), Ordering::SeqCst);
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Duration {
        Duration::from_millis(self.0.load(Ordering::SeqCst))
    }

    fn sleep(&self, by: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        // Whole milliseconds, rounded up and at least one: a shorter wait would not move the
        // clock, and the waiter would spin.
        let ms = u64::try_from(by.as_nanos().div_ceil(1_000_000)).unwrap_or(u64::MAX);
        self.advance(Duration::from_millis(ms.max(1)));
        Box::pin(std::future::ready(()))
    }
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}
