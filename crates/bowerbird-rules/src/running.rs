//! Sizes per hour of running time, which is what a Level's numbers are.

use bowerbird_core::{Kind, Span};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The running time a size is measured against: a film's, or the sum of the episodes a
/// release holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Running {
    /// Whole minutes, like `2h10m`.
    pub length: Span,
    /// The metadata source did not give it for at least one Part, so a usual length
    /// stands in.
    pub assumed: bool,
}

impl Running {
    /// Stands in for a film of unknown running time.
    pub const FILM_MINUTES: u32 = 120;
    /// Stands in for an episode of unknown running time.
    pub const EPISODE_MINUTES: u32 = 45;

    pub fn known(minutes: u32) -> Self {
        Self {
            length: Span::from_seconds(u64::from(minutes) * 60),
            assumed: false,
        }
    }

    /// Truncates, which is exact: `length` is always whole minutes.
    pub fn minutes(self) -> u32 {
        u32::try_from(self.length.seconds() / 60).unwrap_or(u32::MAX)
    }

    /// A Span to the nearest whole minute, half up, as a metadata source gives running times.
    pub fn minutes_of(span: Span) -> u32 {
        u32::try_from(span.seconds().saturating_add(30) / 60).unwrap_or(u32::MAX)
    }

    /// `parts` Parts of unknown running time.
    pub fn assumed_for(kind: Kind, parts: usize) -> Self {
        Self::of(kind, std::iter::repeat_n(None, parts.max(1)))
    }

    /// The sum over the Parts, each unknown or zero one assumed.
    pub fn of(kind: Kind, parts: impl IntoIterator<Item = Option<u32>>) -> Self {
        let usual = if kind == Kind::Film {
            Self::FILM_MINUTES
        } else {
            Self::EPISODE_MINUTES
        };
        let (mut total, mut assumed) = (0u32, false);
        for minutes in parts {
            let minutes = minutes.filter(|m| *m > 0);
            assumed |= minutes.is_none();
            total = total.saturating_add(minutes.unwrap_or(usual));
        }
        if total == 0 {
            return Self::assumed_for(kind, 1);
        }
        Self {
            length: Span::from_seconds(u64::from(total) * 60),
            assumed,
        }
    }

    pub fn hours(self) -> f64 {
        f64::from(self.minutes()) / 60.0
    }

    /// `2 h`, `45 min`, `1 h 30 min`, `1 d 6 h`, with `, running time assumed` when it was.
    /// From a day, whole hours half up, as the UI's `durationLabel` writes it.
    pub fn words(self) -> String {
        let (hours, minutes) = (self.minutes() / 60, self.minutes() % 60);
        let mut words = match (hours, minutes) {
            (0, m) => format!("{m} min"),
            (24.., _) => {
                let hours = (self.minutes() + 30) / 60;
                match (hours / 24, hours % 24) {
                    (d, 0) => format!("{d} d"),
                    (d, h) => format!("{d} d {h} h"),
                }
            }
            (h, 0) => format!("{h} h"),
            (h, m) => format!("{h} h {m} min"),
        };
        if self.assumed {
            words.push_str(", running time assumed");
        }
        words
    }
}

/// A release's or file's whole size against the running time of every Part it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Measured {
    pub bytes: Option<u64>,
    pub running: Running,
    /// A held file no scan has read for its HDR yet (#2267), so its Quality's missing HDR
    /// says nothing. Never set for a Release.
    pub hdr_unread: bool,
}

impl Measured {
    pub fn bytes_per_hour(self) -> Option<u64> {
        let bytes = u128::from(self.bytes?);
        let minutes = u128::from(self.running.minutes().max(1));
        u64::try_from(bytes * 60 / minutes).ok()
    }

    pub fn gb_per_hour(self) -> Option<f64> {
        #[allow(
            clippy::cast_precision_loss,
            reason = "bytes fit an f64 closely enough"
        )]
        let bytes = self.bytes? as f64;
        Some(bytes / 1e9 / self.running.hours().max(1.0 / 60.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn running_time_sums_and_says_when_it_was_assumed() {
        assert_eq!(Running::of(Kind::Film, [Some(150)]), Running::known(150));
        let pack = Running::of(Kind::Show, [Some(50), None, Some(0)]);
        assert_eq!(pack.minutes(), 140);
        assert!(pack.assumed);
        assert_eq!(pack.words(), "2 h 20 min, running time assumed");
        assert_eq!(
            Running::assumed_for(Kind::Film, 1).words(),
            "2 h, running time assumed"
        );
        assert_eq!(Running::of(Kind::Show, []).minutes(), 45);
        assert_eq!(Running::known(30 * 60 + 15).words(), "1 d 6 h");
        assert_eq!(Running::known(48 * 60 + 40).words(), "2 d 1 h");
    }
}
