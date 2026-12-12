//! When a Schedule runs. A time of day is read in a fixed UTC offset: the binary carries
//! no zone database (docs/architecture/schedules.md).

use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};

use crate::text_enum;

text_enum! {
    /// One of the six built-in Schedules.
    #[derive(PartialOrd, Ord)]
    pub enum ScheduleName ("schedule") {
        FeedPoll = "feed_poll",
        MissingSearch = "missing_search",
        LibraryScan = "library_scan",
        TitleRefresh = "title_refresh",
        Backup = "backup",
        Retention = "retention",
    }
}

/// When a Schedule runs.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum When {
    /// Every this many minutes, counted from the last run's start. Fractional, so a test
    /// can run one every second.
    Every { minutes: f64 },
    /// Every day at this time.
    Daily { at: TimeOfDay },
    /// Every week on this day at this time.
    Weekly { day: Weekday, at: TimeOfDay },
}

// JSON has no NaN, and `check` refuses it.
impl Eq for When {}

impl When {
    /// The first time this runs strictly after `after`, Unix seconds.
    pub fn next_after(self, after: i64, offset: UtcOffset) -> i64 {
        const DAY: i64 = 86_400;
        let local = after.saturating_add(offset.seconds());
        let today = local.div_euclid(DAY);
        let slot = |day: i64, at: TimeOfDay| day * DAY + at.seconds() - offset.seconds();
        match self {
            Self::Every { minutes } => after.saturating_add(every_seconds(minutes)),
            Self::Daily { at } => {
                let slot_today = slot(today, at);
                if slot_today > after {
                    slot_today
                } else {
                    slot(today + 1, at)
                }
            }
            Self::Weekly { day, at } => {
                // 1970-01-01 was a Thursday, three days after a Monday.
                let weekday = (today + 3).rem_euclid(7);
                let ahead = (i64::from(day.index()) - weekday).rem_euclid(7);
                let candidate = slot(today + ahead, at);
                if candidate > after {
                    candidate
                } else {
                    slot(today + ahead + 7, at)
                }
            }
        }
    }

    /// Why this cannot be used, if it cannot.
    pub fn check(self) -> Result<(), String> {
        match self {
            Self::Every { minutes } if !(minutes.is_finite() && minutes > 0.0) => {
                Err("every: minutes must be a number above 0".to_owned())
            }
            _ => Ok(()),
        }
    }
}

/// At least a second, so a run never follows the last at once.
#[allow(
    clippy::cast_possible_truncation,
    reason = "checked finite and positive; `as` saturates"
)]
fn every_seconds(minutes: f64) -> i64 {
    ((minutes * 60.0).round() as i64).max(1)
}

text_enum! {
    pub enum Weekday ("weekday") {
        Monday = "monday",
        Tuesday = "tuesday",
        Wednesday = "wednesday",
        Thursday = "thursday",
        Friday = "friday",
        Saturday = "saturday",
        Sunday = "sunday",
    }
}

impl Weekday {
    /// Monday is 0.
    fn index(self) -> u8 {
        match self {
            Self::Monday => 0,
            Self::Tuesday => 1,
            Self::Wednesday => 2,
            Self::Thursday => 3,
            Self::Friday => 4,
            Self::Saturday => 5,
            Self::Sunday => 6,
        }
    }
}

/// A time of day, `HH:MM` on a 24-hour clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct TimeOfDay {
    minutes: u16,
}

impl TimeOfDay {
    pub fn new(hour: u8, minute: u8) -> Option<Self> {
        (hour < 24 && minute < 60).then(|| Self {
            minutes: u16::from(hour) * 60 + u16::from(minute),
        })
    }

    /// For constants, where a time out of range fails the build.
    pub const fn at(hour: u8, minute: u8) -> Self {
        assert!(hour < 24 && minute < 60, "a time of day is before 24:00");
        Self {
            minutes: hour as u16 * 60 + minute as u16,
        }
    }

    fn seconds(self) -> i64 {
        i64::from(self.minutes) * 60
    }
}

impl fmt::Display for TimeOfDay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02}:{:02}", self.minutes / 60, self.minutes % 60)
    }
}

impl FromStr for TimeOfDay {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let wrong = || format!("{text:?}: expected HH:MM, e.g. 03:30");
        let (hour, minute) = text.split_once(':').ok_or_else(wrong)?;
        if hour.len() != 2 || minute.len() != 2 {
            return Err(wrong());
        }
        let hour: u8 = hour.parse().map_err(|_| wrong())?;
        let minute: u8 = minute.parse().map_err(|_| wrong())?;
        Self::new(hour, minute).ok_or_else(wrong)
    }
}

/// Seconds east of UTC, written `+HH:MM` or `-HH:MM`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UtcOffset {
    seconds: i32,
}

impl UtcOffset {
    pub const UTC: Self = Self { seconds: 0 };

    pub fn seconds(self) -> i64 {
        i64::from(self.seconds)
    }
}

impl fmt::Display for UtcOffset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.seconds < 0 { '-' } else { '+' };
        let minutes = self.seconds.unsigned_abs() / 60;
        write!(f, "{sign}{:02}:{:02}", minutes / 60, minutes % 60)
    }
}

impl FromStr for UtcOffset {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let wrong = || format!("{text:?}: expected +HH:MM or -HH:MM, e.g. +01:00");
        let (sign, rest) = match text.as_bytes().first() {
            Some(b'+') => (1, &text[1..]),
            Some(b'-') => (-1, &text[1..]),
            _ => return Err(wrong()),
        };
        let at: TimeOfDay = rest.parse().map_err(|_| wrong())?;
        if at.minutes > 14 * 60 {
            return Err(wrong());
        }
        Ok(Self {
            seconds: sign * i32::from(at.minutes) * 60,
        })
    }
}

/// Serialized as their text, described as a string with its pattern.
macro_rules! as_text {
    ($name:ident, $pattern:literal, $description:literal) => {
        impl Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_str(self)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                String::deserialize(deserializer)?
                    .parse()
                    .map_err(serde::de::Error::custom)
            }
        }

        impl JsonSchema for $name {
            fn schema_name() -> Cow<'static, str> {
                stringify!($name).into()
            }

            fn json_schema(_: &mut SchemaGenerator) -> Schema {
                json_schema!({
                    "type": "string",
                    "pattern": $pattern,
                    "description": $description,
                })
            }
        }
    };
}

as_text!(
    TimeOfDay,
    "^([01][0-9]|2[0-3]):[0-5][0-9]$",
    "A time of day, HH:MM on a 24-hour clock, in schedules.utc_offset."
);
as_text!(
    UtcOffset,
    "^[+-]([01][0-9]|2[0-3]):[0-5][0-9]$",
    "Hours and minutes east of UTC, +HH:MM or -HH:MM."
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::date;

    fn at(text: &str) -> TimeOfDay {
        text.parse().unwrap()
    }

    fn seconds(timestamp: &str) -> i64 {
        date::seconds(timestamp).unwrap()
    }

    #[test]
    fn daily_lands_on_its_time_today_or_tomorrow() {
        let daily = When::Daily { at: at("03:30") };
        let next = |now: &str| date::timestamp(daily.next_after(seconds(now), UtcOffset::UTC));
        assert_eq!(next("2026-12-12T01:00:00Z"), "2026-12-12T03:30:00Z");
        assert_eq!(
            next("2026-12-12T03:30:00Z"),
            "2026-12-13T03:30:00Z",
            "strictly after"
        );
        assert_eq!(next("2026-12-31T23:59:00Z"), "2027-01-01T03:30:00Z");
    }

    #[test]
    fn an_offset_moves_the_instant_not_the_clock_reading() {
        let daily = When::Daily { at: at("03:30") };
        let plus_two: UtcOffset = "+02:00".parse().unwrap();
        let next = daily.next_after(seconds("2026-12-12T00:00:00Z"), plus_two);
        assert_eq!(date::timestamp(next), "2026-12-12T01:30:00Z");
        let minus: UtcOffset = "-05:00".parse().unwrap();
        // 23:00 UTC on the 12th is 18:00 on the 12th in -05:00: 03:30 there is 08:30 UTC on the 13th.
        let next = daily.next_after(seconds("2026-12-12T23:00:00Z"), minus);
        assert_eq!(date::timestamp(next), "2026-12-13T08:30:00Z");
    }

    #[test]
    fn weekly_lands_on_its_weekday() {
        // 2026-12-12 is a Saturday.
        let weekly = |day| When::Weekly {
            day,
            at: at("04:00"),
        };
        let next =
            |day, now: &str| date::timestamp(weekly(day).next_after(seconds(now), UtcOffset::UTC));
        assert_eq!(
            next(Weekday::Sunday, "2026-12-12T12:00:00Z"),
            "2026-12-13T04:00:00Z"
        );
        assert_eq!(
            next(Weekday::Saturday, "2026-12-12T03:00:00Z"),
            "2026-12-12T04:00:00Z"
        );
        assert_eq!(
            next(Weekday::Saturday, "2026-12-12T04:00:00Z"),
            "2026-12-19T04:00:00Z"
        );
        assert_eq!(
            next(Weekday::Friday, "2026-12-12T12:00:00Z"),
            "2026-12-18T04:00:00Z"
        );
    }

    #[test]
    fn every_counts_from_after() {
        let every = When::Every { minutes: 90.0 };
        assert_eq!(every.next_after(1000, UtcOffset::UTC), 1000 + 5400);
        assert!(When::Every { minutes: 0.0 }.check().is_err());
        assert!(When::Every { minutes: 0.01 }.check().is_ok());
    }

    #[test]
    fn text_forms_read_back() {
        for text in ["00:00", "23:59", "03:05"] {
            assert_eq!(at(text).to_string(), text);
        }
        for wrong in ["24:00", "3:05", "03:60", "0305", ""] {
            assert!(wrong.parse::<TimeOfDay>().is_err(), "{wrong}");
        }
        for text in ["+00:00", "-05:00", "+05:30"] {
            assert_eq!(text.parse::<UtcOffset>().unwrap().to_string(), text);
        }
        for wrong in ["05:00", "+15:00", "UTC"] {
            assert!(wrong.parse::<UtcOffset>().is_err(), "{wrong}");
        }
        let when: When =
            serde_json::from_str(r#"{"weekly": {"day": "sunday", "at": "03:00"}}"#).unwrap();
        assert_eq!(
            when,
            When::Weekly {
                day: Weekday::Sunday,
                at: at("03:00")
            }
        );
    }
}
