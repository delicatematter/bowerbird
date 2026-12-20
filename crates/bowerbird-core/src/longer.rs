//! A held film far longer than its listed running time: most likely another film under its
//! name (#2910). It only warns; the file stays.

use std::time::Duration;

use crate::title::Kind;

/// A film that runs 50% or more over the minutes listed for its Parts. Extended cuts stay
/// under the line: Kingdom of Heaven's Director's Cut runs 35% over. Never a show, as with
/// [`crate::Incomplete::of_running`]: a source lists a show's usual time for an episode it
/// has no time for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Longer {
    pub listed_minutes: u32,
    pub found: Duration,
}

impl Longer {
    /// `found` against the minutes listed for every Part the video holds.
    pub fn of_running(kind: Kind, found: Duration, listed_minutes: u32) -> Option<Self> {
        let listed_seconds = u64::from(listed_minutes) * 60;
        let longer = listed_seconds > 0 && found.as_secs() * 2 >= listed_seconds * 3;
        (!kind.is_show() && longer).then_some(Self {
            listed_minutes,
            found,
        })
    }

    /// "57 min listed, 91 min found", as [`crate::Incomplete::words`] says it.
    pub fn words(self) -> String {
        format!(
            "{} min listed, {} min found",
            self.listed_minutes,
            self.found.as_secs() / 60
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minutes(m: u64) -> Duration {
        Duration::from_secs(m * 60)
    }

    #[test]
    fn half_again_or_more_is_longer() {
        let longer =
            |found, listed| Longer::of_running(Kind::Film, found, listed).map(Longer::words);
        assert_eq!(
            longer(minutes(91), 57),
            Some("57 min listed, 91 min found".to_owned()),
            "a special holding another film"
        );
        assert_eq!(
            longer(minutes(194), 144),
            None,
            "Kingdom of Heaven's Director's Cut"
        );
        assert_eq!(
            longer(minutes(60), 40),
            Some("40 min listed, 60 min found".to_owned())
        );
        assert_eq!(longer(minutes(59), 40), None);
        assert_eq!(longer(minutes(91), 0), None, "nothing listed");
        assert_eq!(
            Longer::of_running(Kind::Show, minutes(91), 57),
            None,
            "a show's listing may be its usual, not the episode's"
        );
    }
}
