//! Calendar dates as `YYYY-MM-DD` text, the form metadata sources give and the store
//! keeps. Day arithmetic only, so no date crate.

use std::time::{SystemTime, UNIX_EPOCH};

/// Now as Unix seconds.
pub fn now_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
        })
}

/// Today in UTC.
pub fn today() -> String {
    date(now_seconds() / 86_400)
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

/// `days` since 1970 as `YYYY-MM-DD`.
pub fn date(days: i64) -> String {
    let (year, month, day) = civil(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// `days` since 1970 as a page writes a day, for a sentence: `30 Mar 2027`.
pub fn day_words(days: i64) -> String {
    let (year, month, day) = civil(days);
    let name = match month {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        _ => "Dec",
    };
    format!("{day} {name} {year}")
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

/// The `YYYY-MM-DD` of a date or timestamp.
pub fn day(text: &str) -> Option<String> {
    days(text)?;
    text.get(0..10).map(str::to_owned)
}

/// The year a date or timestamp starts with.
pub fn year(date: &str) -> Option<u16> {
    date.get(0..4)?.parse().ok()
}

/// Serde for a stored record's time held as Unix seconds, written as a [`timestamp`].
pub mod stored {
    use serde::de::Error;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(seconds: &i64, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&super::timestamp(*seconds))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
        let text = String::deserialize(deserializer)?;
        super::seconds(&text)
            .ok_or_else(|| D::Error::custom(format!("`{text}` is not YYYY-MM-DDTHH:MM:SSZ")))
    }
}

/// [`stored`] for an `Option`. A missing field is refused, not read as `None`.
pub mod stored_option {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(
        seconds: &Option<i64>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match seconds {
            Some(seconds) => super::stored::serialize(seconds, serializer),
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<i64>, D::Error> {
        #[derive(Deserialize)]
        struct Stored(#[serde(with = "super::stored")] i64);
        Ok(Option::<Stored>::deserialize(deserializer)?.map(|Stored(seconds)| seconds))
    }
}

/// Serde for a stored record's day held as days since 1970: written as `YYYY-MM-DD`.
pub mod stored_day {
    use serde::de::Error;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(days: &i64, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&super::date(*days))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
        let text = String::deserialize(deserializer)?;
        Some(&text)
            .filter(|text| text.len() == 10)
            .and_then(|text| super::days(text))
            .ok_or_else(|| D::Error::custom(format!("`{text}` is not YYYY-MM-DD")))
    }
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
    fn today_is_a_date() {
        assert!(days(&today()).is_some_and(|d| d > 20_000), "{}", today());
    }

    #[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    struct Stored {
        #[serde(with = "stored")]
        at: i64,
        #[serde(with = "stored_option")]
        until: Option<i64>,
        #[serde(with = "stored_day")]
        day: i64,
    }

    #[test]
    fn a_stored_time_reads_back_as_the_same_instant() {
        let at = Stored {
            at: 1_781_258_115,
            until: Some(1_781_258_116),
            day: 20_616,
        };
        let body = serde_json::to_string(&at).unwrap();
        assert_eq!(
            body,
            r#"{"at":"2026-06-12T09:55:15Z","until":"2026-06-12T09:55:16Z","day":"2026-06-12"}"#
        );
        assert_eq!(serde_json::from_str::<Stored>(&body).unwrap(), at);
        let none = r#"{"at":"2026-06-12T09:55:15Z","until":null,"day":"2026-06-12"}"#;
        assert_eq!(serde_json::from_str::<Stored>(none).unwrap().until, None);
    }

    #[test]
    fn a_stored_time_missing_or_in_another_form_is_refused() {
        for body in [
            r#"{"at":"2026-06-12T09:55:15Z","day":"2026-06-12"}"#,
            r#"{"at":1781258115,"until":null,"day":"2026-06-12"}"#,
            r#"{"at":"2026-06-12T09:55:15.000Z","until":null,"day":"2026-06-12"}"#,
            r#"{"at":"2026-06-12T09:55:15Z","until":null,"day":"2026-06-12T00:00:00Z"}"#,
        ] {
            assert!(serde_json::from_str::<Stored>(body).is_err(), "{body}");
        }
    }

    #[test]
    fn stored_times_sort_as_text_in_time_order() {
        // Across a day and a year boundary.
        let times = [1_767_225_599, 1_767_225_600, 1_767_311_999, 1_767_312_000];
        let texts: Vec<String> = times.iter().map(|&at| timestamp(at)).collect();
        let mut sorted = texts.clone();
        sorted.sort();
        assert_eq!(sorted, texts);
        assert_eq!(texts[0], "2025-12-31T23:59:59Z");
    }
}
