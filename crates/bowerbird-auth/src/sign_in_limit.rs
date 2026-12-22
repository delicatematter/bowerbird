//! How many password sign-ins are tried, whoever tries them. Every attempt counts, right or
//! wrong. Each limit refills at an even pace rather than all at once, so after a flood the next
//! attempt waits one refill, not the rest of an hour. In memory alone: a restart starts it full.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use bowerbird_core::Frequency;

use crate::auth_settings::PasswordSettings;

/// When each limit is full again; past or `None` is full now.
#[derive(Debug, Default)]
struct FullAt {
    minute: Option<Instant>,
    hour: Option<Instant>,
}

#[derive(Debug, Default)]
pub(crate) struct SignInLimit(Mutex<FullAt>);

impl SignInLimit {
    /// Takes one attempt from both limits, or from neither: then how long until one fits.
    pub(crate) fn take(&self, settings: &PasswordSettings, now: Instant) -> Result<(), Duration> {
        let mut full_at = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let minute = after_one(full_at.minute, settings.tries, now);
        let hour = after_one(full_at.hour, settings.hourly_tries, now);
        match (minute, hour) {
            (Ok(minute), Ok(hour)) => {
                *full_at = FullAt {
                    minute: Some(minute),
                    hour: Some(hour),
                };
                Ok(())
            }
            (minute, hour) => Err(minute.err().max(hour.err()).unwrap_or_default()),
        }
    }
}

/// When `limit` is full again once one more is taken, or how long until one fits.
fn after_one(
    full_at: Option<Instant>,
    limit: Frequency,
    now: Instant,
) -> Result<Instant, Duration> {
    let period = limit.per().to_std();
    let full_at = full_at.map_or(now, |at| at.max(now)) + limit.spacing().unwrap_or(period);
    let wait = (full_at - now).saturating_sub(period);
    if wait.is_zero() {
        Ok(full_at)
    } else {
        Err(wait)
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::Span;

    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn limits(per_minute: u32, per_hour: u32) -> PasswordSettings {
        PasswordSettings {
            tries: Frequency::new(per_minute, Span::minutes(1)),
            hourly_tries: Frequency::new(per_hour, Span::hours(1)),
            ..PasswordSettings::default()
        }
    }

    #[test]
    fn ten_sign_ins_a_minute_then_one_each_6_seconds() {
        let (limit, settings) = (SignInLimit::default(), PasswordSettings::default());
        let start = Instant::now();
        for _ in 0..10 {
            assert_eq!(limit.take(&settings, start), Ok(()));
        }
        assert_eq!(limit.take(&settings, start), Err(6 * SECOND));
        assert_eq!(limit.take(&settings, start + 5 * SECOND), Err(SECOND));
        assert_eq!(limit.take(&settings, start + 6 * SECOND), Ok(()));
        assert_eq!(limit.take(&settings, start + 6 * SECOND), Err(6 * SECOND));
    }

    /// Someone who tries all the time keeps nobody out once they stop.
    #[test]
    fn after_an_hour_of_attempts_the_next_fits_within_36_seconds() {
        let (limit, settings) = (SignInLimit::default(), PasswordSettings::default());
        let start = Instant::now();
        let tried = (0..=3600).filter(|second| {
            let now = start + *second * SECOND;
            limit.take(&settings, now).is_ok()
        });
        assert_eq!(tried.count(), 200, "100 at the start and one each 36 s");
        let stopped = start + 3601 * SECOND;
        assert_eq!(limit.take(&settings, stopped), Err(35 * SECOND));
        assert_eq!(limit.take(&settings, stopped + 35 * SECOND), Ok(()));
    }

    #[test]
    fn an_attempt_one_limit_refuses_takes_nothing_from_the_other() {
        let (limit, start) = (SignInLimit::default(), Instant::now());
        assert_eq!(limit.take(&limits(1, 2), start), Ok(()));
        for _ in 0..5 {
            assert_eq!(limit.take(&limits(1, 2), start), Err(60 * SECOND));
        }
        assert_eq!(limit.take(&limits(1, 2), start + 60 * SECOND), Ok(()));
    }

    #[test]
    fn a_raised_limit_applies_to_the_next_attempt() {
        let (limit, start) = (SignInLimit::default(), Instant::now());
        assert_eq!(limit.take(&limits(1, 100), start), Ok(()));
        assert!(limit.take(&limits(1, 100), start).is_err());
        assert_eq!(limit.take(&limits(100, 100), start + SECOND), Ok(()));
    }
}
