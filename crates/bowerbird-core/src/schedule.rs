//! When a Schedule runs: every N minutes, hours or days (docs/architecture/schedules.md).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::text_enum;

text_enum! {
    /// One of the five built-in Schedules.
    #[derive(PartialOrd, Ord)]
    pub enum ScheduleName ("schedule") {
        FeedPoll = "feed_poll",
        MissingSearch = "missing_search",
        LibraryScan = "library_scan",
        TitleRefresh = "title_refresh",
        Retention = "retention",
    }
}

text_enum! {
    pub enum TimeUnit ("unit") {
        Minutes = "minutes",
        Hours = "hours",
        Days = "days",
    }
}

impl TimeUnit {
    const fn seconds(self) -> i64 {
        match self {
            Self::Minutes => 60,
            Self::Hours => 3600,
            Self::Days => 86_400,
        }
    }
}

/// When a Schedule runs: every this many units, counted from the last run's start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct When {
    #[schemars(range(min = 1))]
    pub every: u32,
    pub unit: TimeUnit,
}

impl When {
    pub const fn new(every: u32, unit: TimeUnit) -> Self {
        Self { every, unit }
    }

    /// The next run after one that started at `after`, Unix seconds.
    pub fn next_after(self, after: i64) -> i64 {
        after.saturating_add(i64::from(self.every) * self.unit.seconds())
    }

    /// Why this cannot be used, if it cannot.
    pub fn check(self) -> Result<(), String> {
        if self.every >= 1 {
            Ok(())
        } else {
            Err("every: a whole number, at least 1".to_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::date;

    #[test]
    fn each_unit_lands_on_its_instant() {
        let start = date::seconds("2026-12-12T03:00:00Z").unwrap();
        let next = |every, unit| date::timestamp(When::new(every, unit).next_after(start));
        assert_eq!(next(15, TimeUnit::Minutes), "2026-12-12T03:15:00Z");
        assert_eq!(next(6, TimeUnit::Hours), "2026-12-12T09:00:00Z");
        assert_eq!(next(1, TimeUnit::Days), "2026-12-13T03:00:00Z");
        assert_eq!(next(7, TimeUnit::Days), "2026-12-19T03:00:00Z");
    }

    #[test]
    fn zero_is_refused() {
        assert!(When::new(0, TimeUnit::Hours).check().is_err());
        assert!(When::new(1, TimeUnit::Minutes).check().is_ok());
    }

    #[test]
    fn reads_and_writes_a_whole_number_and_a_unit() {
        let when: When = serde_json::from_str(r#"{"every": 6, "unit": "hours"}"#).unwrap();
        assert_eq!(when, When::new(6, TimeUnit::Hours));
        let written = serde_json::to_string(&when).unwrap();
        assert_eq!(serde_json::from_str::<When>(&written).unwrap(), when);
        for wrong in [
            r#"{"every": 6}"#,
            r#"{"every": 0.5, "unit": "hours"}"#,
            r#"{"every": -1, "unit": "hours"}"#,
            r#"{"every": 6, "unit": "weeks"}"#,
            r#"{"every": 6, "unit": "hours", "at": "03:00"}"#,
        ] {
            assert!(serde_json::from_str::<When>(wrong).is_err(), "{wrong}");
        }
    }
}
