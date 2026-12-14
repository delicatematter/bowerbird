//! How often, as people write it: a count per Span, `4/h`, `10/m`, `1000/d`, `1/2h`. A Span
//! of one unit is written by its letter alone.

use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::Span;
use crate::size::written;

/// Equal only as written: `60/h` is not `1/m`, as a daily quota is not an hourly one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frequency {
    count: u32,
    per: Span,
}

impl Frequency {
    pub const EXPECTS: &'static str = "a count per length of time, like 4/h, 10/m or 1000/d";

    pub const fn new(count: u32, per: Span) -> Self {
        Self { count, per }
    }

    pub fn count(self) -> u32 {
        self.count
    }

    pub fn per(self) -> Span {
        self.per
    }

    /// The time between two at an even pace; `None` at 0.
    pub fn spacing(self) -> Option<Duration> {
        (self.count > 0).then(|| self.per.to_std() / self.count)
    }

    /// How many fit in `span`, rounded down.
    pub fn in_span(self, span: Span) -> u64 {
        u64::from(self.count) * span.seconds() / self.per.seconds().max(1)
    }

    /// Whichever allows fewer in the same Span.
    pub fn slower(self, other: Self) -> Self {
        let per_time = |a: Self, b: Self| u128::from(a.count) * u128::from(b.per.seconds());
        if per_time(other, self) < per_time(self, other) {
            other
        } else {
            self
        }
    }
}

impl fmt::Display for Frequency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let per = self.per.to_string();
        let unit = per.strip_prefix('1').filter(|unit| unit.len() == 1);
        write!(f, "{}/{}", self.count, unit.unwrap_or(&per))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}", Frequency::EXPECTS)]
pub struct NotAFrequency;

impl FromStr for Frequency {
    type Err = NotAFrequency;

    fn from_str(text: &str) -> Result<Self, NotAFrequency> {
        let (count, per) = text.split_once('/').ok_or(NotAFrequency)?;
        if count.is_empty() || !count.bytes().all(|b| b.is_ascii_digit()) {
            return Err(NotAFrequency);
        }
        let per: Span = if per.len() == 1 {
            format!("1{per}").parse()
        } else {
            per.parse()
        }
        .map_err(|_| NotAFrequency)?;
        if per.is_zero() {
            return Err(NotAFrequency);
        }
        Ok(Self {
            count: count.parse().map_err(|_| NotAFrequency)?,
            per,
        })
    }
}

written!(
    Frequency,
    r"^[0-9]+/([wdhms]|(?=.)([0-9]+w)?([0-9]+d)?([0-9]+h)?([0-9]+m)?([0-9]+s)?)$"
);

#[cfg(test)]
mod tests {
    use super::*;

    fn frequency(text: &str) -> Frequency {
        text.parse().unwrap()
    }

    #[test]
    fn reads_back_as_written() {
        for text in [
            "4/h", "10/m", "1000/d", "1/2h", "0/h", "3/1h30m", "1/w", "5/10s",
        ] {
            assert_eq!(frequency(text).to_string(), text);
            let json = serde_json::to_string(&frequency(text)).unwrap();
            assert_eq!(
                serde_json::from_str::<Frequency>(&json).unwrap(),
                frequency(text)
            );
        }
        assert_eq!(frequency("4/1h").to_string(), "4/h");
        assert_eq!(frequency("10/m"), Frequency::new(10, Span::minutes(1)));
    }

    #[test]
    fn spaces_and_counts_by_its_span() {
        assert_eq!(frequency("4/h").spacing(), Some(Duration::from_secs(900)));
        assert_eq!(frequency("1/2h").spacing(), Some(Duration::from_secs(7200)));
        assert_eq!(frequency("0/h").spacing(), None);
        assert_eq!(frequency("120/m").in_span(Span::minutes(1)), 120);
        assert_eq!(frequency("600/h").in_span(Span::minutes(1)), 10);
        assert_eq!(frequency("1/h").in_span(Span::minutes(1)), 0);
    }

    #[test]
    fn the_slower_has_fewer_in_the_same_time() {
        let slower = |a: &str, b: &str| frequency(a).slower(frequency(b)).to_string();
        assert_eq!(slower("100/m", "1/s"), "1/s");
        assert_eq!(slower("1/s", "100/m"), "1/s");
        assert_eq!(slower("60/m", "2/s"), "60/m");
    }

    #[test]
    fn refuses_what_is_not_a_count_per_span() {
        for wrong in [
            "",
            "4",
            "4/",
            "/h",
            "4/0s",
            "4/0h",
            "-4/h",
            "4.5/h",
            "4/x",
            "4/hh",
            "4 /h",
            "4/H",
            "+4/h",
            "4/h1d",
            "99999999999/h",
        ] {
            assert_eq!(wrong.parse::<Frequency>(), Err(NotAFrequency), "{wrong:?}");
        }
        let bare = serde_json::from_str::<Frequency>("4")
            .unwrap_err()
            .to_string();
        assert!(bare.contains(Frequency::EXPECTS), "a bare number: {bare}");
    }
}
