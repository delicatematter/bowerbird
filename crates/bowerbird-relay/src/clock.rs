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

const DAY: u64 = 86_400;

/// The UTC day a time falls in, counted from the epoch.
pub fn day_of(since_epoch: Duration) -> u64 {
    since_epoch.as_secs() / DAY
}

/// The next 00:00 UTC, when the daily cap resets.
pub fn next_day_start(since_epoch: Duration) -> Duration {
    Duration::from_secs((day_of(since_epoch) + 1) * DAY)
}

/// The calendar month (UTC) a time falls in, as `year * 12 + month - 1`.
pub fn month_of(since_epoch: Duration) -> i64 {
    // Howard Hinnant's days-to-civil algorithm.
    let days = i64::try_from(since_epoch.as_secs() / 86_400).unwrap_or(i64::MAX);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    year * 12 + month - 1
}

/// The start of the next calendar month (UTC), when monthly caps reset.
pub fn next_month_start(since_epoch: Duration) -> Duration {
    // Howard Hinnant's days-from-civil algorithm, for the 1st of the next month.
    let next = month_of(since_epoch) + 1;
    let (year, month) = (next.div_euclid(12), next.rem_euclid(12) + 1);
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((month + 9) % 12) + 2) / 5;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Duration::from_secs(u64::try_from(days * 86_400).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn months_turn_at_utc_midnight() {
        // 2024-02-29T23:59:59Z and 2024-03-01T00:00:00Z.
        let leap_day_end = Duration::from_secs(1_709_251_199);
        assert_eq!(month_of(leap_day_end), 2024 * 12 + 1, "February 2024");
        assert_eq!(
            month_of(leap_day_end + Duration::from_secs(1)),
            2024 * 12 + 2,
            "March 2024"
        );
        assert_eq!(month_of(Duration::ZERO), 1970 * 12, "January 1970");
    }

    #[test]
    fn the_next_month_starts_on_its_first_day() {
        // 2024-02-10 and 2024-12-31 to 2024-03-01 and 2025-01-01.
        let mid_february = Duration::from_secs(1_707_523_200);
        assert_eq!(
            next_month_start(mid_february),
            Duration::from_secs(1_709_251_200),
            "March 1st after a leap February"
        );
        let new_years_eve = Duration::from_secs(1_735_603_200);
        assert_eq!(
            next_month_start(new_years_eve),
            Duration::from_secs(1_735_689_600),
            "January 1st of the next year"
        );
    }
}
