//! Calendar dates as `YYYY-MM-DD` text, the form metadata sources give and the store
//! keeps. Day arithmetic only, so no date crate.

use std::str::FromStr;
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The Playground clock: time running `rate` times real time from `since` (Unix
/// seconds), so a soak lives a week in an hour. Two processes given the same one agree,
/// and a restart carries on where it left off.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaygroundClock {
    pub rate: f64,
    pub since: i64,
}

/// Why a `RATE@SINCE` was refused.
#[derive(Debug, thiserror::Error)]
pub enum PlaygroundClockError {
    #[error("{0:?}: expected RATE@SINCE, e.g. 168@1765497600")]
    Shape(String),
    #[error("{0:?}: not a rate")]
    Rate(String),
    #[error("{0:?}: not Unix seconds")]
    Since(String),
    #[error("rate {0}: must be 1 or more")]
    TooSlow(f64),
    #[error("rate {0}: must be at most {MAX_RATE}")]
    TooFast(f64),
}

/// Keeps `instant()`'s `Instant` arithmetic far from overflow.
const MAX_RATE: f64 = 1e6;

impl FromStr for PlaygroundClock {
    type Err = PlaygroundClockError;

    /// `RATE@SINCE`, e.g. `168@1765497600`.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (rate, since) = text
            .split_once('@')
            .ok_or_else(|| PlaygroundClockError::Shape(text.to_owned()))?;
        let rate: f64 = rate
            .parse()
            .map_err(|_| PlaygroundClockError::Rate(rate.to_owned()))?;
        let since: i64 = since
            .parse()
            .map_err(|_| PlaygroundClockError::Since(since.to_owned()))?;
        if rate.is_nan() || rate < 1.0 {
            return Err(PlaygroundClockError::TooSlow(rate));
        }
        if rate > MAX_RATE {
            return Err(PlaygroundClockError::TooFast(rate));
        }
        Ok(Self { rate, since })
    }
}

struct Running {
    clock: PlaygroundClock,
    started: Instant,
}

static PLAYGROUND: OnceLock<Running> = OnceLock::new();

/// Runs this process on `clock` from now on; only the first call counts. Settings cannot
/// set one: only a flag given by hand can.
pub fn set_playground_clock(clock: PlaygroundClock) -> bool {
    PLAYGROUND
        .set(Running {
            clock,
            started: Instant::now(),
        })
        .is_ok()
}

pub fn playground_clock() -> Option<PlaygroundClock> {
    PLAYGROUND.get().map(|running| running.clock)
}

/// Now as Unix seconds, on the Playground clock when one is set.
pub fn now_seconds() -> i64 {
    let real = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |since| since.as_secs_f64());
    let now = match playground_clock() {
        Some(clock) => {
            #[allow(clippy::cast_precision_loss, reason = "Unix seconds fit an f64")]
            let since = clock.since as f64;
            since + (real - since) * clock.rate
        }
        None => real,
    };
    #[allow(
        clippy::cast_possible_truncation,
        reason = "saturating; Unix seconds fit an i64"
    )]
    let seconds = now.floor() as i64;
    seconds
}

/// A monotonic now at the Playground clock's rate, for waits measured with an `Instant`.
pub fn instant() -> Instant {
    match PLAYGROUND.get() {
        Some(running) => running.started + running.started.elapsed().mul_f64(running.clock.rate),
        None => Instant::now(),
    }
}

/// How long to sleep in real time for `wait` to pass on the clock.
pub fn real_wait(wait: Duration) -> Duration {
    match playground_clock() {
        Some(clock) => wait.div_f64(clock.rate),
        None => wait,
    }
}

/// Today in UTC.
pub fn today() -> String {
    let (year, month, day) = civil(now_seconds() / 86_400);
    format!("{year:04}-{month:02}-{day:02}")
}

/// `seconds` as RFC 3339 in UTC, `YYYY-MM-DDTHH:MM:SSZ`: the store's timestamp form.
pub fn timestamp(seconds: i64) -> String {
    let (year, month, day) = civil(seconds.div_euclid(86_400));
    let time = seconds.rem_euclid(86_400);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        time / 3600,
        time % 3600 / 60,
        time % 60
    )
}

/// The inverse of [`timestamp`].
pub fn seconds(timestamp: &str) -> Option<i64> {
    let day = days(timestamp)?;
    let field = |range: std::ops::Range<usize>, max: i64| {
        let value: i64 = timestamp.get(range)?.parse().ok()?;
        (0..=max).contains(&value).then_some(value)
    };
    let well_formed = timestamp.len() == 20
        && timestamp.get(10..11) == Some("T")
        && timestamp.get(13..14) == Some(":")
        && timestamp.get(16..17) == Some(":")
        && timestamp.ends_with('Z');
    if !well_formed {
        return None;
    }
    Some(day * 86_400 + field(11..13, 23)? * 3600 + field(14..16, 59)? * 60 + field(17..19, 59)?)
}

/// Days since 1970-01-01; `None` unless `date` starts with `YYYY-MM-DD`, so a timestamp
/// such as TMDB's `2021-10-22T00:00:00.000Z` reads as its date.
pub fn days(date: &str) -> Option<i64> {
    let year: i64 = date.get(0..4)?.parse().ok()?;
    let month: i64 = date.get(5..7)?.parse().ok()?;
    let day: i64 = date.get(8..10)?.parse().ok()?;
    let separators = date.get(4..5) == Some("-") && date.get(7..8) == Some("-");
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let month_days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if !separators || !(1..=12).contains(&month) || !(1..=month_days).contains(&day) {
        return None;
    }
    // Howard Hinnant's days_from_civil: years start in March, so the leap day is last.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    Some(era * 146_097 + day_of_era - 719_468)
}

/// The inverse of [`days`].
fn civil(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_and_civil_agree() {
        assert_eq!(days("1970-01-01"), Some(0));
        assert_eq!(days("2000-03-01"), Some(11_017));
        assert_eq!(days("2024-02-29T00:00:00.000Z"), Some(19_782));
        for day in [-1, 0, 59, 11_016, 19_782, 20_000, 60_000] {
            let (y, m, d) = civil(day);
            assert_eq!(days(&format!("{y:04}-{m:02}-{d:02}")), Some(day), "{day}");
        }
    }

    #[test]
    fn rejects_what_is_not_a_date() {
        for text in [
            "",
            "2021",
            "2021-13-01",
            "2021-02-29",
            "2021-04-31",
            "2021/01/01",
            "abcd-01-01",
        ] {
            assert_eq!(days(text), None, "{text}");
        }
    }

    #[test]
    fn timestamp_and_seconds_agree() {
        assert_eq!(timestamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(timestamp(1_781_258_115), "2026-06-12T09:55:15Z");
        for at in [0, 59, 86_399, 951_782_400, 1_781_258_115] {
            assert_eq!(seconds(&timestamp(at)), Some(at), "{at}");
        }
        assert_eq!(seconds("2026-06-12T24:00:00Z"), None);
        assert_eq!(seconds("2026-06-12 09:55:15Z"), None);
    }

    #[test]
    fn a_playground_clock_reads_rate_at_since() {
        let clock: PlaygroundClock = "168@1765497600".parse().unwrap();
        let expected = PlaygroundClock {
            rate: 168.0,
            since: 1_765_497_600,
        };
        assert_eq!(clock, expected);
        for wrong in ["168", "0.5@1", "x@1", "2@x", "inf@1", "NaN@1", "1e7@1"] {
            assert!(wrong.parse::<PlaygroundClock>().is_err(), "{wrong}");
        }
    }

    #[test]
    fn today_is_a_date() {
        assert!(days(&today()).is_some_and(|d| d > 20_000), "{}", today());
    }
}
