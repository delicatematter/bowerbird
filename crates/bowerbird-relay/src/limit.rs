use std::time::Duration;

/// Refills `rate` tokens a second up to `burst`. Time comes from the caller's clock.
#[derive(Debug, Clone)]
pub struct RateLimit {
    rate: f64,
    burst: f64,
    tokens: f64,
    last: Duration,
}

impl RateLimit {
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
        let mut bucket = RateLimit::new(2.0, 2, start);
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
        let mut bucket = RateLimit::new(1e-300, 1, start);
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
