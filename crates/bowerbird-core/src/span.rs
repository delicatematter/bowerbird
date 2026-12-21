//! A length of time as people write it: whole-number parts, largest first (`1w2d`, `5d12h`,
//! `90s`). A week is 7 days and a day 24 hours.

use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

const UNITS: [(char, u64); 5] = [
    ('w', 7 * 86_400),
    ('d', 86_400),
    ('h', 3600),
    ('m', 60),
    ('s', 1),
];

/// Parts are kept as written, so `7d` reads back `7d` and `1w` reads back `1w`; two Spans of
/// the same length are equal.
#[derive(Debug, Clone, Copy)]
pub struct Span {
    /// Weeks, days, hours, minutes, seconds.
    parts: [u32; 5],
}

impl Span {
    /// What a refused value gets.
    pub const EXPECTS: &'static str = "a length of time, like 1w2d, 6h or 90s";
    pub const ZERO: Self = Self { parts: [0; 5] };

    pub const fn days(days: u32) -> Self {
        Self {
            parts: [0, days, 0, 0, 0],
        }
    }

    pub const fn hours(hours: u32) -> Self {
        Self {
            parts: [0, 0, hours, 0, 0],
        }
    }

    pub const fn minutes(minutes: u32) -> Self {
        Self {
            parts: [0, 0, 0, minutes, 0],
        }
    }

    /// In days, hours, minutes and seconds: for a length stored as a number.
    pub fn from_seconds(seconds: u64) -> Self {
        let mut left = seconds;
        let mut parts = [0; 5];
        for (index, (_, size)) in UNITS.iter().enumerate().skip(1) {
            let count = u32::try_from(left / size).unwrap_or(u32::MAX);
            parts[index] = count;
            left -= u64::from(count) * size;
        }
        Self { parts }
    }

    pub fn seconds(self) -> u64 {
        self.parts
            .iter()
            .zip(UNITS)
            .map(|(count, (_, size))| u64::from(*count) * size)
            .sum()
    }

    /// For Unix-second arithmetic: `u32::MAX` weeks is far below `i64::MAX` seconds.
    pub fn as_i64(self) -> i64 {
        i64::try_from(self.seconds()).unwrap_or(i64::MAX)
    }

    pub fn to_std(self) -> std::time::Duration {
        std::time::Duration::from_secs(self.seconds())
    }

    pub fn is_zero(self) -> bool {
        self.seconds() == 0
    }
}

impl PartialEq for Span {
    fn eq(&self, other: &Self) -> bool {
        self.seconds() == other.seconds()
    }
}

impl Eq for Span {}

impl PartialOrd for Span {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Span {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.seconds().cmp(&other.seconds())
    }
}

impl fmt::Display for Span {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.parts == [0; 5] {
            return f.write_str("0s");
        }
        for (count, (unit, _)) in self.parts.iter().zip(UNITS) {
            if *count > 0 {
                write!(f, "{count}{unit}")?;
            }
        }
        Ok(())
    }
}

/// How a length of time reads in text the server writes: its largest unit and the next, the
/// next left out at 0: "45 secs", "3 hrs 45 mins", "2 days" (design-language.md, rule 45).
pub fn duration_words(length: Duration) -> String {
    const WORDS: [(u64, &str); 4] = [(86_400, "day"), (3600, "hr"), (60, "min"), (1, "sec")];
    let amount = |count: u64, word: &str| match count {
        1 => format!("1 {word}"),
        _ => format!("{count} {word}s"),
    };
    let seconds = length.as_secs();
    for pair in WORDS.windows(2) {
        let [(size, word), (next_size, next_word)] = pair else {
            continue;
        };
        if seconds >= *size {
            let lead = amount(seconds / size, word);
            return match seconds % size / next_size {
                0 => lead,
                rest => format!("{lead} {}", amount(rest, next_word)),
            };
        }
    }
    amount(seconds, "sec")
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}", Span::EXPECTS)]
pub struct NotASpan;

impl FromStr for Span {
    type Err = NotASpan;

    fn from_str(text: &str) -> Result<Self, NotASpan> {
        let mut parts = [0; 5];
        let mut rest = text;
        // Each unit comes once, largest first.
        let mut next = 0;
        if rest.is_empty() {
            return Err(NotASpan);
        }
        while !rest.is_empty() {
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            let (number, tail) = rest.split_at(digits);
            let mut chars = tail.chars();
            let unit = chars.next().ok_or(NotASpan)?;
            let index = UNITS
                .iter()
                .position(|(letter, _)| *letter == unit)
                .ok_or(NotASpan)?;
            if digits == 0 || index < next {
                return Err(NotASpan);
            }
            parts[index] = number.parse().map_err(|_| NotASpan)?;
            next = index + 1;
            rest = chars.as_str();
        }
        Ok(Self { parts })
    }
}

impl Serialize for Span {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// A visitor, so a bare number is refused in [`Span::EXPECTS`]'s words too.
struct SpanVisitor;

impl serde::de::Visitor<'_> for SpanVisitor {
    type Value = Span;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(Span::EXPECTS)
    }

    fn visit_str<E: serde::de::Error>(self, text: &str) -> Result<Span, E> {
        text.parse().map_err(E::custom)
    }
}

impl<'de> Deserialize<'de> for Span {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_str(SpanVisitor)
    }
}

/// Settings and Config find their Span fields by this schema's name.
impl JsonSchema for Span {
    fn schema_name() -> Cow<'static, str> {
        "Span".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "string",
            "pattern": "^(?=.)([0-9]+w)?([0-9]+d)?([0-9]+h)?([0-9]+m)?([0-9]+s)?$",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(text: &str) -> Span {
        text.parse().unwrap()
    }

    #[test]
    fn the_examples_read_back_as_written() {
        for text in ["3w1d", "4h30s", "6d8h", "2d", "5h", "90s", "7d", "1w", "0s"] {
            assert_eq!(span(text).to_string(), text);
            let json = serde_json::to_string(&span(text)).unwrap();
            assert_eq!(
                serde_json::from_str::<Span>(&json).unwrap().to_string(),
                text
            );
        }
        assert_eq!(span("3w1d").seconds(), 22 * 86_400);
        assert_eq!(span("4h30s").seconds(), 14_430);
    }

    #[test]
    fn a_day_is_24_hours_and_a_week_7_days() {
        assert_eq!(span("1d"), span("24h"));
        assert_eq!(span("1w"), span("7d"));
        assert_eq!(span("0d"), Span::ZERO);
    }

    #[test]
    fn refuses_what_is_not_whole_parts_largest_first() {
        for wrong in [
            "",
            "7",
            "-1d",
            "1.5h",
            "1y",
            "d",
            "1d1d",
            "1h1d",
            "1d ",
            " 1d",
            "1D",
            "+1d",
            "99999999999w",
        ] {
            assert_eq!(wrong.parse::<Span>(), Err(NotASpan), "{wrong:?}");
        }
        let bare = serde_json::from_str::<Span>("7").unwrap_err().to_string();
        assert!(bare.contains(Span::EXPECTS), "a bare number: {bare}");
        assert_eq!(NotASpan.to_string(), Span::EXPECTS);
    }

    #[test]
    fn a_duration_reads_in_words_by_its_two_largest_units() {
        for (seconds, words) in [
            (0, "0 secs"),
            (1, "1 sec"),
            (59, "59 secs"),
            (60, "1 min"),
            (3453, "57 mins 33 secs"),
            (3600, "1 hr"),
            (3605, "1 hr"),
            (13_500, "3 hrs 45 mins"),
            (86_400, "1 day"),
            (2 * 86_400 + 3600, "2 days 1 hr"),
        ] {
            assert_eq!(duration_words(Duration::from_secs(seconds)), words);
        }
    }

    #[test]
    fn a_stored_number_reads_in_days_hours_minutes_and_seconds() {
        assert_eq!(Span::from_seconds(5400).to_string(), "1h30m");
        assert_eq!(Span::from_seconds(90 * 86_400).to_string(), "90d");
        assert_eq!(Span::from_seconds(0).to_string(), "0s");
    }
}
