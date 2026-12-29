//! A size as people write it, `700MB`, `40GB`, `1.5TB`, in powers of 1,000 as the pages show
//! sizes; a Rate is a size per hour of running time, `1.8GB/h`; a SizePer a size per day or week,
//! `500GB/d`; a Percent is `10%`.

use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Largest first, so a size is written in the largest unit it fills.
const UNITS: [(&str, u32); 5] = [("TB", 12), ("GB", 9), ("MB", 6), ("KB", 3), ("B", 0)];

/// A whole number of bytes. Written in the largest unit it fills, so `1500GB` reads back
/// `1.5TB`; nothing finer than a byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Size {
    bytes: u64,
}

impl Size {
    pub const EXPECTS: &'static str = "a size, like 700MB, 40GB or 1.5TB";

    pub const fn from_bytes(bytes: u64) -> Self {
        Self { bytes }
    }

    pub const fn bytes(self) -> u64 {
        self.bytes
    }

    /// A measured size, rounded half up to three significant digits: 1,374,191,851 bytes is
    /// `1.37GB`. Near `u64::MAX` the half step saturates, so it rounds down: `18400000TB`.
    pub const fn measured(bytes: u64) -> Self {
        let step = third_digit(bytes);
        Self::from_bytes(bytes.saturating_add(step / 2) / step * step)
    }
}

/// The place of the third significant digit of `bytes`: 1 below 1,000.
pub(crate) const fn third_digit(bytes: u64) -> u64 {
    let mut step = 1;
    while bytes / step >= 1000 {
        step *= 10;
    }
    step
}

impl fmt::Display for Size {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (unit, power) = UNITS
            .into_iter()
            .find(|(_, power)| self.bytes >= 10u64.pow(*power))
            .unwrap_or(("B", 0));
        let scale = 10u64.pow(power);
        let whole = self.bytes / scale;
        let rest = self.bytes % scale;
        if rest == 0 {
            return write!(f, "{whole}{unit}");
        }
        let width = power as usize;
        let fraction = format!("{rest:0width$}");
        write!(f, "{whole}.{}{unit}", fraction.trim_end_matches('0'))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}", Size::EXPECTS)]
pub struct NotASize;

impl FromStr for Size {
    type Err = NotASize;

    fn from_str(text: &str) -> Result<Self, NotASize> {
        let (number, power) = UNITS
            .into_iter()
            .find_map(|(unit, power)| Some((text.strip_suffix(unit)?, power)))
            .ok_or(NotASize)?;
        let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
        let digits = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
        if whole.is_empty() || !digits(whole) || !digits(fraction) {
            return Err(NotASize);
        }
        if number.ends_with('.') {
            return Err(NotASize);
        }
        let fraction = fraction.trim_end_matches('0');
        // A digit past the unit's last one is a part of a byte.
        let Some(pad) = (power as usize).checked_sub(fraction.len()) else {
            return Err(NotASize);
        };
        let scale = 10u64.pow(power);
        let fraction: u64 = if fraction.is_empty() {
            0
        } else {
            let parsed: u64 = fraction.parse().map_err(|_| NotASize)?;
            parsed * 10u64.pow(u32::try_from(pad).map_err(|_| NotASize)?)
        };
        let whole: u64 = whole.parse().map_err(|_| NotASize)?;
        let bytes = whole
            .checked_mul(scale)
            .and_then(|bytes| bytes.checked_add(fraction))
            .ok_or(NotASize)?;
        Ok(Self { bytes })
    }
}

/// A Size per hour of running time: how a Level measures a file whatever its length.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Rate {
    per_hour: Size,
}

impl Rate {
    pub const EXPECTS: &'static str = "a size per hour, like 1.8GB/h";
    const SUFFIX: &'static str = "/h";

    pub const fn per_hour(size: Size) -> Self {
        Self { per_hour: size }
    }

    pub const fn bytes(self) -> u64 {
        self.per_hour.bytes()
    }

    /// For a Level's arithmetic, which is in GB per hour.
    #[allow(clippy::cast_precision_loss, reason = "exact to 2^53 bytes, 9 PB")]
    pub fn gb_per_hour(self) -> f64 {
        self.per_hour.bytes() as f64 / 1e9
    }

    /// The Rate nearest `gb`, to the byte: for a number an older build stored. `None` for one
    /// that is not finite and 0 or more.
    pub fn from_gb_per_hour(gb: f64) -> Option<Self> {
        if !gb.is_finite() || gb < 0.0 {
            return None;
        }
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "finite and 0 or more; `as` saturates"
        )]
        let bytes = (gb * 1e9).round() as u64;
        Some(Self::per_hour(Size::from_bytes(bytes)))
    }
}

impl fmt::Display for Rate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.per_hour, Self::SUFFIX)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}", Rate::EXPECTS)]
pub struct NotARate;

impl FromStr for Rate {
    type Err = NotARate;

    fn from_str(text: &str) -> Result<Self, NotARate> {
        let size = text.strip_suffix(Self::SUFFIX).ok_or(NotARate)?;
        Ok(Self::per_hour(size.parse().map_err(|_| NotARate)?))
    }
}

/// The time a [`SizePer`] counts over, up to now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Per {
    Day,
    Week,
}

impl Per {
    const ALL: [Self; 2] = [Self::Day, Self::Week];

    const fn letter(self) -> &'static str {
        match self {
            Self::Day => "/d",
            Self::Week => "/w",
        }
    }

    pub const fn seconds(self) -> i64 {
        match self {
            Self::Day => 86_400,
            Self::Week => 7 * 86_400,
        }
    }
}

/// At most this Size in any day or week.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SizePer {
    pub size: Size,
    pub per: Per,
}

impl SizePer {
    pub const EXPECTS: &'static str = "a size per day or week, like 500GB/d or 2TB/w";
}

impl fmt::Display for SizePer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.size, self.per.letter())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}", SizePer::EXPECTS)]
pub struct NotASizePer;

impl FromStr for SizePer {
    type Err = NotASizePer;

    fn from_str(text: &str) -> Result<Self, NotASizePer> {
        let (size, per) = (Per::ALL.into_iter())
            .find_map(|per| Some((text.strip_suffix(per.letter())?, per)))
            .ok_or(NotASizePer)?;
        let size = size.parse().map_err(|_| NotASizePer)?;
        Ok(Self { size, per })
    }
}

/// A number with `%`: `10%`, `12.5%`. Never negative.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct Percent(f64);

impl Percent {
    pub const EXPECTS: &'static str = "a percentage, like 10%";

    /// `None` for one that is not finite and 0 or more.
    pub fn new(value: f64) -> Option<Self> {
        (value.is_finite() && value >= 0.0).then_some(Self(value))
    }

    pub const fn whole(value: u8) -> Self {
        Self(value as f64)
    }

    pub fn value(self) -> f64 {
        self.0
    }
}

impl fmt::Display for Percent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}%", self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}", Percent::EXPECTS)]
pub struct NotAPercent;

impl FromStr for Percent {
    type Err = NotAPercent;

    fn from_str(text: &str) -> Result<Self, NotAPercent> {
        let number = text.strip_suffix('%').ok_or(NotAPercent)?;
        let (whole, fraction) = number.split_once('.').unwrap_or((number, "0"));
        let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        if !digits(whole) || !digits(fraction) {
            return Err(NotAPercent);
        }
        number.parse().ok().and_then(Self::new).ok_or(NotAPercent)
    }
}

/// Serde and a JSON Schema for a type written as text: Settings and Config find its Fields by
/// the schema's name, and a bare number is refused in its own words.
macro_rules! written {
    ($type:ident, $pattern:literal) => {
        impl Serialize for $type {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_str(self)
            }
        }

        impl<'de> Deserialize<'de> for $type {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                struct Visitor;

                impl serde::de::Visitor<'_> for Visitor {
                    type Value = $type;

                    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                        f.write_str($type::EXPECTS)
                    }

                    fn visit_str<E: serde::de::Error>(self, text: &str) -> Result<$type, E> {
                        text.parse().map_err(E::custom)
                    }
                }

                deserializer.deserialize_str(Visitor)
            }
        }

        impl JsonSchema for $type {
            fn schema_name() -> Cow<'static, str> {
                stringify!($type).into()
            }

            fn json_schema(_: &mut SchemaGenerator) -> Schema {
                json_schema!({"type": "string", "pattern": $pattern})
            }
        }
    };
}

pub(crate) use written;

written!(Size, r"^[0-9]+(\.[0-9]+)?(TB|GB|MB|KB|B)$");
written!(Rate, r"^[0-9]+(\.[0-9]+)?(TB|GB|MB|KB|B)/h$");
written!(SizePer, r"^[0-9]+(\.[0-9]+)?(TB|GB|MB|KB|B)/[dw]$");
written!(Percent, r"^[0-9]+(\.[0-9]+)?%$");

#[cfg(test)]
mod tests {
    use super::*;

    fn size(text: &str) -> Size {
        text.parse().unwrap()
    }

    #[test]
    fn sizes_read_back_in_the_largest_unit_they_fill() {
        for text in [
            "700MB",
            "40GB",
            "1.5TB",
            "1.8GB",
            "0B",
            "512B",
            "2.222222222GB",
        ] {
            assert_eq!(size(text).to_string(), text);
        }
        assert_eq!(size("1.5TB").bytes(), 1_500_000_000_000);
        assert_eq!(size("1500GB").to_string(), "1.5TB");
        assert_eq!(size("0.7GB").to_string(), "700MB");
        assert_eq!(size("1.50GB").to_string(), "1.5GB");
        assert_eq!(size("0B"), size("0TB"));
        assert_eq!(serde_json::to_value(size("1.5TB")).unwrap(), "1.5TB");
    }

    #[test]
    fn a_measured_size_reads_to_three_significant_digits() {
        let measured = |bytes| Size::measured(bytes).to_string();
        assert_eq!(measured(1_374_191_851), "1.37GB");
        assert_eq!(measured(65_820_373_811), "65.8GB");
        assert_eq!(measured(658_249_999), "658MB");
        assert_eq!(measured(999_500_000), "1GB");
        assert_eq!(measured(1_234_567_890_123), "1.23TB");
        assert_eq!(measured(12_000_000_000), "12GB");
        assert_eq!(measured(512), "512B");
        assert_eq!(measured(0), "0B");
        assert_eq!(measured(u64::MAX), "18400000TB");
    }

    #[test]
    fn a_size_refuses_what_is_not_a_number_and_a_unit() {
        for wrong in [
            "",
            "40",
            "GB",
            "40 GB",
            "40gb",
            "40GiB",
            "-1GB",
            "+1GB",
            ".5GB",
            "5.GB",
            "1.5.0GB",
            "1e3GB",
            "0.5B",
            "1.0000000001GB",
            "99999999TB",
            " 40GB",
        ] {
            assert_eq!(wrong.parse::<Size>(), Err(NotASize), "{wrong:?}");
        }
    }

    #[test]
    fn a_rate_is_a_size_per_hour() {
        let rate: Rate = "1.8GB/h".parse().unwrap();
        assert_eq!(rate.to_string(), "1.8GB/h");
        assert_eq!(rate.gb_per_hour(), 1.8);
        assert_eq!(serde_json::to_value(rate).unwrap(), "1.8GB/h");
        for wrong in ["1.8GB", "1.8GB/m", "1.8/h", "1.8GB/hour", "1.8"] {
            assert_eq!(wrong.parse::<Rate>(), Err(NotARate), "{wrong:?}");
        }
        let bare = serde_json::from_str::<Rate>("1.8").unwrap_err().to_string();
        assert!(bare.contains(Rate::EXPECTS), "a bare number: {bare}");
    }

    #[test]
    fn a_size_per_day_or_week_reads_back_as_written() {
        for (text, bytes, seconds) in [
            ("500GB/d", 500_000_000_000, 86_400),
            ("1.5TB/w", 1_500_000_000_000, 604_800),
            ("0B/d", 0, 86_400),
        ] {
            let read: SizePer = text.parse().unwrap();
            assert_eq!((read.size.bytes(), read.per.seconds()), (bytes, seconds));
            assert_eq!(serde_json::to_value(read).unwrap(), text);
        }
        for wrong in ["500GB", "500GB/h", "500/d", "500GB/day", "/d", "-1GB/d", ""] {
            assert_eq!(wrong.parse::<SizePer>(), Err(NotASizePer), "{wrong:?}");
        }
    }

    /// An older build's numbers come back as the same f64, so a Level judges as it did.
    #[test]
    fn a_stored_number_of_gb_per_hour_reads_back_as_the_same_number() {
        for gb in [
            0.0, 0.7, 0.9, 1.5, 1.8, 2.22, 2.5, 4.0, 13.333, 45.0, 200.0, 1000.0,
        ] {
            let rate = Rate::from_gb_per_hour(gb).unwrap();
            assert_eq!(rate.gb_per_hour(), gb, "{rate}");
            assert_eq!(rate.to_string().parse::<Rate>().unwrap(), rate);
        }
        assert_eq!(Rate::from_gb_per_hour(0.7).unwrap().to_string(), "700MB/h");
        assert_eq!(Rate::from_gb_per_hour(1000.0).unwrap().to_string(), "1TB/h");
        assert_eq!(Rate::from_gb_per_hour(0.0).unwrap().to_string(), "0B/h");
        assert_eq!(Rate::from_gb_per_hour(-1.0), None);
        assert_eq!(Rate::from_gb_per_hour(f64::NAN), None);
    }

    #[test]
    fn a_percent_is_a_number_with_a_percent_sign() {
        for text in ["10%", "12.5%", "0%", "100%"] {
            let percent: Percent = text.parse().unwrap();
            assert_eq!(percent.to_string(), text);
        }
        assert_eq!("10%".parse::<Percent>().unwrap().value(), 10.0);
        assert_eq!("10.0%".parse::<Percent>().unwrap().to_string(), "10%");
        for wrong in ["10", "%", "-1%", "1e2%", ".5%", "5.%", "10 %", "ten%"] {
            assert_eq!(wrong.parse::<Percent>(), Err(NotAPercent), "{wrong:?}");
        }
    }
}
