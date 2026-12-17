#![allow(
    clippy::disallowed_methods,
    reason = "the relay's own cache folder; this binary has no Library"
)]

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::clock::{day_of, month_of};

/// Refills `rate` tokens a second up to `burst`. Time comes from the caller's clock.
#[derive(Debug, Clone)]
pub struct TokenBucket {
    rate: f64,
    burst: f64,
    tokens: f64,
    last: Duration,
}

impl TokenBucket {
    pub fn new(rate: f64, burst: u32, now: Duration) -> Self {
        let burst = f64::from(burst.max(1));
        Self {
            rate,
            burst,
            tokens: burst,
            last: now,
        }
    }

    fn refill(&mut self, now: Duration) {
        let elapsed = now.saturating_sub(self.last).as_secs_f64();
        self.tokens = (self.tokens + elapsed * self.rate).min(self.burst);
        self.last = self.last.max(now);
    }

    /// Undoes a `take` whose call was not made.
    pub fn give_back(&mut self) {
        self.tokens = (self.tokens + 1.0).min(self.burst);
    }

    pub fn take(&mut self, now: Duration) -> Result<(), Duration> {
        self.refill(now);
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            return Ok(());
        }
        if self.rate <= 0.0 {
            return Err(Duration::from_secs(60));
        }
        Err(Duration::try_from_secs_f64((1.0 - self.tokens) / self.rate).unwrap_or(Duration::MAX))
    }
}

/// The traffic cap in force; `/metrics` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cap {
    DailySoft,
    MonthlySoft,
    MonthlyHard,
}

impl Cap {
    pub fn label(self) -> &'static str {
        match self {
            Self::DailySoft => "daily_soft",
            Self::MonthlySoft => "monthly_soft",
            Self::MonthlyHard => "monthly_hard",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
struct Month {
    month: i64,
    bytes: u64,
    day: u64,
    day_bytes: u64,
}

/// The bytes the relay can see, both ways: upstream answers received and answers sent. Counted
/// this UTC month and day, and kept in a file so a restart does not reset the caps.
pub struct Egress {
    path: PathBuf,
    month: Mutex<Month>,
    writer: tokio::sync::Mutex<()>,
}

impl Egress {
    /// Also says whether the file was damaged; the count then starts again from zero.
    pub async fn open(path: PathBuf) -> std::io::Result<(Self, bool)> {
        let (month, damaged) = match tokio::fs::read(&path).await {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(month) => (month, false),
                Err(_) => (Month::default(), true),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Month::default(), false),
            Err(e) => return Err(e),
        };
        let egress = Self {
            path,
            month: Mutex::new(month),
            writer: tokio::sync::Mutex::new(()),
        };
        Ok((egress, damaged))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Month> {
        self.month.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// This month's bytes and today's.
    pub fn bytes(&self, now: Duration) -> (u64, u64) {
        let month = self.lock();
        let this_month = if month.month == month_of(now) {
            month.bytes
        } else {
            0
        };
        let today = if month.day == day_of(now) {
            month.day_bytes
        } else {
            0
        };
        (this_month, today)
    }

    pub fn add(&self, bytes: u64, now: Duration) {
        let (this_month, today) = (month_of(now), day_of(now));
        let mut month = self.lock();
        if month.month != this_month {
            month.month = this_month;
            month.bytes = 0;
        }
        if month.day != today {
            month.day = today;
            month.day_bytes = 0;
        }
        month.bytes = month.bytes.saturating_add(bytes);
        month.day_bytes = month.day_bytes.saturating_add(bytes);
    }

    pub async fn save(&self) -> std::io::Result<()> {
        let _writing = self.writer.lock().await;
        let bytes = serde_json::to_vec(&*self.lock()).map_err(std::io::Error::other)?;
        let temp = self.path.with_extension("tmp");
        tokio::fs::write(&temp, bytes).await?;
        tokio::fs::rename(&temp, &self.path).await
    }
}

/// Retry-After in whole seconds, at least 1.
pub fn retry_after_secs(wait: Duration) -> u64 {
    wait.as_secs()
        .saturating_add(u64::from(wait.subsec_nanos() > 0))
        .max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bucket_refuses_past_its_burst_and_refills_with_time() {
        let start = Duration::from_secs(1000);
        let mut bucket = TokenBucket::new(2.0, 2, start);
        assert!(bucket.take(start).is_ok(), "first of the burst");
        assert!(bucket.take(start).is_ok(), "second of the burst");
        let wait = bucket.take(start).unwrap_err();
        assert_eq!(
            wait,
            Duration::from_millis(500),
            "half a second at 2 a second"
        );
        assert!(
            bucket.take(start + Duration::from_millis(500)).is_ok(),
            "refilled"
        );
    }

    #[test]
    fn a_tiny_rate_waits_long_and_never_panics() {
        let start = Duration::from_secs(1000);
        let mut bucket = TokenBucket::new(1e-300, 1, start);
        assert!(bucket.take(start).is_ok(), "the burst");
        assert_eq!(
            bucket.take(start),
            Err(Duration::MAX),
            "a wait past any clock"
        );
    }

    #[test]
    fn retry_after_rounds_up_to_whole_seconds() {
        assert_eq!(
            retry_after_secs(Duration::from_millis(1)),
            1,
            "a millisecond"
        );
        assert_eq!(retry_after_secs(Duration::from_secs(2)), 2, "exact");
        assert_eq!(
            retry_after_secs(Duration::from_millis(2100)),
            3,
            "rounded up"
        );
        assert_eq!(retry_after_secs(Duration::ZERO), 1, "never 0");
        assert_eq!(retry_after_secs(Duration::MAX), u64::MAX, "saturates");
    }
}
