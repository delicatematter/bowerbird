//! A video that is not the whole film or episode, by the one rule Verify and the scan share.

use std::time::Duration;

use crate::plugin::Unchecked;
use crate::size::Size;
use crate::title::Kind;
use crate::warning::WarningCause;

/// Too short, with no doubt in it: the container says more bytes should be there, or a film
/// runs under half of what the Metadata source lists. Cuts, editions and intros left out
/// run between half and full, so nothing there is ever short; with no listed running time
/// only the container can say. An episode's listed time judges nothing: a source lists the
/// show's usual time for episodes it has no time for, and a store cannot tell which. An
/// empty file out of an unpack is a failed unpack. A held file whose container will not
/// parse is not whole either ([`Incomplete::of_held`]). One that will not open warns but
/// still holds its Part ([`Incomplete::holds_nothing`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Incomplete {
    UnderHalf {
        listed_minutes: u32,
        found: Duration,
    },
    CutShort {
        bytes: u64,
        declared: u64,
    },
    Empty,
    UnpackFailed,
    Unreadable,
    CannotOpen,
}

impl Incomplete {
    /// `found` against the minutes listed for every Part the video holds; never for a show.
    pub fn of_running(kind: Kind, found: Duration, listed_minutes: u32) -> Option<Self> {
        let under_half = found.as_secs() * 2 < u64::from(listed_minutes) * 60;
        (!kind.is_show() && under_half).then_some(Self::UnderHalf {
            listed_minutes,
            found,
        })
    }

    /// A file's `unchecked`, its size and the size its container declared: a reader's
    /// `cut_short` or `empty`.
    pub fn of_unchecked(why: Unchecked, bytes: u64, declared: Option<u64>) -> Option<Self> {
        match (why, declared) {
            (Unchecked::Empty, _) => Some(Self::Empty),
            (Unchecked::CutShort, Some(declared)) => Some(Self::CutShort { bytes, declared }),
            _ => None,
        }
    }

    /// [`Incomplete::of_unchecked`] for a Library file, where `unreadable` and `cannot_open`
    /// count too. Verify refuses an unreadable download without a Warning: the next Release is
    /// tried. A held file has no next, so only a Warning tells anyone.
    pub fn of_held(why: Unchecked, bytes: u64, declared: Option<u64>) -> Option<Self> {
        match why {
            Unchecked::Unreadable => Some(Self::Unreadable),
            Unchecked::CannotOpen => Some(Self::CannotOpen),
            _ => Self::of_unchecked(why, bytes, declared),
        }
    }

    /// Whether the file holds no copy of its Parts, so they are searched and any Release that
    /// fits replaces it. A file that will not open is most often a permission or mount
    /// change, not a broken file: it only warns.
    pub fn holds_nothing(self) -> bool {
        self != Self::CannotOpen
    }

    pub fn cause(self) -> WarningCause {
        match self {
            Self::UnderHalf { .. } => WarningCause::Shorter,
            Self::CutShort { .. } => WarningCause::CutShort,
            Self::Empty => WarningCause::Empty,
            Self::UnpackFailed => WarningCause::UnpackFailed,
            Self::Unreadable => WarningCause::Unreadable,
            Self::CannotOpen => WarningCause::CannotOpen,
        }
    }

    /// What was expected and what was found: "42 min listed, 9 min found".
    pub fn words(self) -> String {
        match self {
            Self::UnderHalf {
                listed_minutes,
                found,
            } => format!(
                "{listed_minutes} min listed, {} min found",
                found.as_secs() / 60
            ),
            Self::CutShort { bytes, declared } => {
                format!(
                    "{} expected, {} found",
                    Size::measured(declared),
                    Size::measured(bytes)
                )
            }
            Self::Empty => "0 bytes".to_owned(),
            Self::UnpackFailed => "unpack failed: 0 bytes".to_owned(),
            Self::Unreadable => "unreadable".to_owned(),
            Self::CannotOpen => "cannot open".to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_under_half_is_short() {
        let minutes = |m: u64| Duration::from_secs(m * 60);
        let short = |found, listed| {
            Incomplete::of_running(Kind::Film, found, listed).map(Incomplete::words)
        };
        assert_eq!(
            short(minutes(9), 42),
            Some("42 min listed, 9 min found".to_owned())
        );
        assert_eq!(short(minutes(21), 42), None, "half is not short");
        assert_eq!(short(minutes(34), 42), None, "a cut or no intro");
        assert_eq!(short(minutes(240), 150), None, "an extended edition");
        assert_eq!(
            Incomplete::of_running(Kind::Show, minutes(7), 15),
            None,
            "a show's listing may be its usual, not the episode's"
        );
    }

    #[test]
    fn says_what_was_expected_and_found() {
        let cut = Incomplete::CutShort {
            bytes: 800_000_000,
            declared: 6_200_000_000,
        };
        assert_eq!(cut.words(), "6.2GB expected, 800MB found");
        assert_eq!(Incomplete::UnpackFailed.words(), "unpack failed: 0 bytes");
    }
}
