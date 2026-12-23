//! When a Download counts as stuck, or vanished from the client. Pure: the clock is passed
//! in, tokio's so a test on the paused clock moves it.

use std::time::Duration;

use bowerbird_core::plugin::{
    ClientDownload, DownloadProgress, DownloadState, Slow, Stuck, StuckKind,
};
use bowerbird_core::{Percent, date};
use tokio::time::Instant;

/// How long a Download the client has never listed may stay unlisted before it counts as
/// vanished. qBittorrent lists a torrent only once libtorrent has it, which can be seconds
/// after it answered the add.
pub(crate) const UNLISTED_GRACE: Duration = Duration::from_secs(60);

/// How long without progress before pages read a Download as stuck: a slow torrent finishes
/// no piece between two polls, and the word would flicker.
const SHOWN_AFTER: Duration = Duration::from_secs(10 * 60);

const DAY: Duration = Duration::from_secs(24 * 3_600);

/// One moment on both clocks: waits are measured on the first, which nobody can set, and
/// stored by the second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct At {
    pub instant: Instant,
    /// Unix seconds.
    pub wall: i64,
}

impl At {
    /// Now, with `wall` as the wall clock.
    pub fn now(wall: i64) -> Self {
        Self {
            instant: Instant::now(),
            wall,
        }
    }

    fn until(self, now: Self) -> Duration {
        now.instant.saturating_duration_since(self.instant)
    }

    /// The stored `at` as seen from `now`; `None` when that is longer ago than the monotonic
    /// clock can go back (macOS counts from boot).
    fn stored(at: &str, now: Self) -> Option<Self> {
        let wall = date::seconds(at)?;
        let ago = Duration::from_secs(now.wall.saturating_sub(wall).max(0).unsigned_abs());
        Some(Self {
            instant: now.instant.checked_sub(ago)?,
            wall,
        })
    }
}

/// What the worker remembers of a Download between polls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Watch {
    /// Never listed by the client yet.
    Unlisted { since: Instant },
    Listed {
        done: u64,
        got_data: bool,
        progressed_at: At,
        pace: Pace,
    },
}

/// Whether the Download gains `least` a day, measured one day after another, so a trickle
/// never adds up to progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pace {
    /// When it last gained that much.
    since: At,
    /// The day measured now, and how far the Download was as it began.
    day_from: At,
    day_done: u64,
    /// In the units of [`done`].
    least: u64,
}

impl Pace {
    fn new(done: u64, least: u64, now: At) -> Self {
        Self {
            since: now,
            day_from: now,
            day_done: done,
            least,
        }
    }

    /// Whether `gained` over `days` is less than its least for them.
    fn short(self, done: u64, days: Duration) -> bool {
        let gained = done.saturating_sub(self.day_done);
        let asked = u128::from(self.least) * days.as_millis();
        gained == 0 || u128::from(gained) * DAY.as_millis() < asked
    }

    fn after(self, done: u64, least: u64, now: At) -> Self {
        let pace = Self { least, ..self };
        let day = pace.day_from.until(now);
        if !pace.short(done, day.max(DAY)) {
            Self::new(done, least, now)
        } else if day >= DAY {
            Self {
                day_from: now,
                day_done: done,
                ..pace
            }
        } else {
            pace
        }
    }

    pub fn stored(self) -> Slow {
        Slow {
            since: date::timestamp(self.since.wall),
            day_from: date::timestamp(self.day_from.wall),
            day_done: self.day_done,
        }
    }
}

/// When a Download is stuck: it gains less than `least` of itself a day, for `after`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Limits {
    pub after: Duration,
    pub least: Percent,
}

impl Limits {
    /// `least` of the Download in the units of [`done`]; with its size unknown, any byte.
    fn least_of(&self, status: &ClientDownload) -> u64 {
        let figures = &status.figures;
        let whole = match figures.bytes_done {
            Some(_) => figures.bytes.or(figures.total_bytes).unwrap_or(0),
            None => MILLIONTHS,
        };
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a share of a size, never negative; a cast past u64 saturates"
        )]
        let least = (whole as f64 * self.least.value() / 100.0).ceil() as u64;
        least.max(1)
    }
}

const MILLIONTHS: u64 = 1_000_000;

/// How far the Download is, comparable between polls: bytes when the client says,
/// otherwise millionths of its progress.
pub(crate) fn done(status: &ClientDownload) -> u64 {
    status.figures.bytes_done.unwrap_or_else(|| {
        let fraction = f64::from(status.progress);
        let fraction = if fraction.is_nan() {
            0.0
        } else {
            fraction.clamp(0.0, 1.0)
        };
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to 0 to 1_000_000"
        )]
        let millionths = (fraction * MILLIONTHS as f64) as u64;
        millionths
    })
}

/// The clocks run only while the client says `downloading`: a Download queued or paused
/// in the client waits on the client, not on its peers.
pub(crate) fn observe(
    last: Option<Watch>,
    status: &ClientDownload,
    limits: &Limits,
    now: At,
) -> Watch {
    let (done, least) = (done(status), limits.least_of(status));
    let downloading = status.state == DownloadState::Downloading;
    match last {
        Some(Watch::Listed {
            done: last_done,
            got_data,
            progressed_at,
            pace,
        }) if downloading => Watch::Listed {
            done: last_done.max(done),
            got_data: got_data || done > 0,
            progressed_at: if done > last_done { now } else { progressed_at },
            pace: pace.after(done, least, now),
        },
        Some(Watch::Listed {
            done: last_done,
            got_data,
            ..
        }) => Watch::Listed {
            done: last_done.max(done),
            got_data: got_data || done > 0,
            progressed_at: now,
            pace: Pace::new(done, least, now),
        },
        Some(Watch::Unlisted { .. }) | None => Watch::Listed {
            done,
            got_data: done > 0,
            progressed_at: now,
            pace: Pace::new(done, least, now),
        },
    }
}

/// The client does not list the Download: `None` once it counts as vanished, else what to
/// remember while waiting for the first listing. One listed before in this run is vanished
/// at once.
pub(crate) fn unlisted(last: Option<Watch>, now: Instant) -> Option<Watch> {
    let since = match last {
        Some(Watch::Listed { .. }) => return None,
        Some(Watch::Unlisted { since }) => since,
        None => now,
    };
    (now.saturating_duration_since(since) < UNLISTED_GRACE).then_some(Watch::Unlisted { since })
}

/// How a Download makes no progress, and since when.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StuckFor {
    pub kind: StuckKind,
    since: At,
    pub waited: Duration,
    /// Stuck as [`Limits`] says, not only without a byte for a while.
    pub up: bool,
}

impl StuckFor {
    /// Whether pages read it: see [`SHOWN_AFTER`].
    pub fn shown(&self) -> bool {
        self.up || self.waited >= SHOWN_AFTER
    }

    pub fn served(&self, reason: Option<String>) -> Stuck {
        Stuck {
            kind: self.kind,
            since: date::timestamp(self.since.wall),
            reason,
        }
    }
}

/// How long the Download has gone without a byte while downloading, however short, or without
/// enough of them once that is past the limit.
pub(crate) fn waiting(watch: &Watch, limits: &Limits, now: At) -> Option<StuckFor> {
    let Watch::Listed {
        done,
        got_data,
        progressed_at,
        pace,
    } = *watch
    else {
        return None;
    };
    // The day not over yet counts by its pace so far: one that came back after an outage is
    // not given up on for the days before.
    let up = pace.since.until(now) >= limits.after && pace.short(done, pace.day_from.until(now));
    let since = if up { pace.since } else { progressed_at };
    let waited = since.until(now);
    let kind = if got_data {
        StuckKind::Stalled
    } else {
        StuckKind::NotStarted
    };
    (up || !waited.is_zero()).then_some(StuckFor {
        kind,
        since,
        waited,
        up,
    })
}

/// The pace to store: only while it downloads, as its clock starts again at every other poll.
pub(crate) fn slow(watch: &Watch, status: &ClientDownload) -> Option<Slow> {
    match watch {
        Watch::Listed { pace, .. } if status.state == DownloadState::Downloading => {
            Some(pace.stored())
        }
        _ => None,
    }
}

/// The Watch a restart picks up from the `stored` progress, so its time keeps counting; `None`
/// starts the clocks again. An older build stored no `slow`: its `stuck` stands in.
pub(crate) fn resumed(stored: &DownloadProgress, done: u64, now: At) -> Option<Watch> {
    let stuck = stored.stuck.as_ref();
    let stuck_at = stuck.and_then(|stuck| At::stored(&stuck.since, now));
    let pace = match (&stored.slow, stuck_at) {
        (Some(slow), _) => Pace {
            since: At::stored(&slow.since, now)?,
            day_from: At::stored(&slow.day_from, now)?,
            day_done: slow.day_done,
            least: 1,
        },
        (None, at) => Pace::new(done, 1, at?),
    };
    Some(Watch::Listed {
        done,
        got_data: stuck.is_some_and(|stuck| stuck.kind == StuckKind::Stalled) || done > 0,
        progressed_at: stuck_at.unwrap_or(now),
        pace,
    })
}

/// The Refusal's reason once it is given up on.
pub(crate) fn reason(kind: StuckKind, waited: Duration) -> String {
    match kind {
        StuckKind::NotStarted => format!("did not start in {}", span(waited)),
        StuckKind::Stalled => format!("stalled for {}", span(waited)),
    }
}

fn span(duration: Duration) -> String {
    let plural = |n: u64, unit: &str| match n {
        1 => format!("1 {unit}"),
        n => format!("{n} {unit}s"),
    };
    match duration.as_secs() {
        seconds @ 0..120 => plural(seconds, "sec"),
        seconds @ 120..7_200 => plural(seconds / 60, "min"),
        seconds @ 7_200..172_800 => plural(seconds / 3_600, "hr"),
        seconds => plural(seconds / 86_400, "day"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use DownloadState::{Downloading, Paused, Queued};
    use bowerbird_core::plugin::{ClientDownloadId, DownloadFigures};

    const GB: u64 = 1_000_000_000;
    const LIMITS: Limits = Limits {
        after: Duration::from_secs(7 * 24 * 3_600),
        least: Percent::whole(1),
    };

    fn hours(hours: u64) -> Duration {
        Duration::from_secs(hours * 3_600)
    }

    fn at(start: Instant, after: Duration) -> At {
        At {
            instant: start + after,
            wall: 1_800_000_000 + i64::try_from(after.as_secs()).unwrap(),
        }
    }

    /// A Download of 10 GB: 1% is 100 MB.
    fn status(state: DownloadState, done: u64) -> ClientDownload {
        ClientDownload {
            client_download_id: ClientDownloadId::new("a"),
            name: "a".to_owned(),
            state,
            progress: 0.0,
            message: None,
            figures: DownloadFigures {
                bytes: Some(10 * GB),
                bytes_done: Some(done),
                ..DownloadFigures::default()
            },
        }
    }

    /// Polls once an hour through `history` (state, done): the last poll's stuck state as
    /// pages read it, and whether it is up.
    fn run(history: &[(DownloadState, u64)]) -> Option<(StuckKind, bool)> {
        let start = Instant::now();
        let mut watch = None;
        let mut now = at(start, Duration::ZERO);
        for (hour, &(state, done)) in history.iter().enumerate() {
            now = at(start, hours(hour as u64));
            watch = Some(observe(watch, &status(state, done), &LIMITS, now));
        }
        let stuck = waiting(&watch.unwrap(), &LIMITS, now).filter(StuckFor::shown)?;
        Some((stuck.kind, stuck.up))
    }

    /// `done` after each hour of `days`, gaining `a_day` evenly from `from`.
    fn downloading(days: u64, from: u64, a_day: u64) -> Vec<(DownloadState, u64)> {
        (0..=days * 24)
            .map(|hour| (Downloading, from + a_day * hour / 24))
            .collect()
    }

    /// BEHAVIORS 5.2: stuck is less than 1% of the download a day, for 7 days.
    #[test]
    fn a_download_is_up_after_seven_days_under_its_least_a_day() {
        use StuckKind::{NotStarted, Stalled};
        let up = |kind| Some((kind, true));
        let not_yet = |kind| Some((kind, false));
        let mb = GB / 1_000;
        for (case, history, expected) in [
            ("no byte, 6 days", downloading(6, 0, 0), not_yet(NotStarted)),
            ("no byte, 7 days", downloading(7, 0, 0), up(NotStarted)),
            ("stopped, 6 days", downloading(6, GB, 0), not_yet(Stalled)),
            ("stopped, 7 days", downloading(7, GB, 0), up(Stalled)),
            ("under 1% a day", downloading(7, GB, 90 * mb), up(Stalled)),
            ("over 1% a day", downloading(30, GB, 110 * mb), None),
            (
                "queued, then 6 days",
                [vec![(Queued, 0); 200], downloading(6, 0, 0)].concat(),
                not_yet(NotStarted),
            ),
            (
                "paused, then 7 days",
                [vec![(Paused, GB); 200], downloading(7, GB, 0)].concat(),
                up(Stalled),
            ),
            (
                "5% on day 6, then nothing",
                [downloading(6, GB, 0), downloading(3, GB + 500 * mb, 0)].concat(),
                not_yet(Stalled),
            ),
        ] {
            assert_eq!(run(&history), expected, "{case}");
        }
    }

    /// A trickling Download that gained enough lately is not up, however long before it did not:
    /// the days an outage took say nothing of the Download.
    #[test]
    fn a_download_back_at_pace_after_an_outage_is_not_up() {
        let start = Instant::now();
        let first = observe(
            None,
            &status(Downloading, GB),
            &LIMITS,
            at(start, Duration::ZERO),
        );
        let back = at(start, hours(9 * 24));
        let watch = observe(Some(first), &status(Downloading, GB), &LIMITS, back);
        assert!(waiting(&watch, &LIMITS, back).unwrap().up);
        let later = at(start, hours(9 * 24 + 1));
        let watch = observe(
            Some(watch),
            &status(Downloading, GB + GB / 100),
            &LIMITS,
            later,
        );
        let stuck = waiting(&watch, &LIMITS, later);
        assert!(stuck.is_none_or(|stuck| !stuck.up), "{stuck:?}");
    }

    /// BEHAVIORS 5.32: the word stays Downloading for the first
    /// 10 minutes, so a torrent between two pieces does not flicker.
    #[test]
    fn a_download_reads_stuck_only_after_ten_minutes_without_a_byte() {
        let start = Instant::now();
        let minutes = |minutes: u64| at(start, Duration::from_secs(minutes * 60));
        let watch = observe(None, &status(Downloading, 0), &LIMITS, minutes(0));
        let shown = |now| waiting(&watch, &LIMITS, now).filter(StuckFor::shown);
        assert_eq!(shown(minutes(9)), None, "9 minutes");
        let stuck = shown(minutes(10)).unwrap();
        assert_eq!(
            (stuck.kind, stuck.waited),
            (StuckKind::NotStarted, Duration::from_secs(600))
        );
    }

    /// Also from what a build before `slow` stored: `stuck` alone.
    #[test]
    fn a_restart_keeps_counting_from_the_stored_time() {
        let start = Instant::now();
        let polled = status(Downloading, GB);
        let first = observe(None, &polled, &LIMITS, at(start, Duration::ZERO));
        let stopped = at(start, hours(150));
        let watch = observe(Some(first), &polled, &LIMITS, stopped);
        let mut stored = DownloadProgress::new(Vec::new(), &polled, String::new());
        stored.stuck = waiting(&watch, &LIMITS, stopped).map(|stuck| stuck.served(None));
        stored.slow = slow(&watch, &polled);
        let mut older = stored.clone();
        older.slow = None;
        for (build, stored) in [("this", stored), ("an older", older)] {
            let resumed = resumed(&stored, GB, at(start, hours(151))).unwrap();
            for (hour, up) in [(167, false), (168, true)] {
                let now = at(start, hours(hour));
                let watch = observe(Some(resumed), &polled, &LIMITS, now);
                let stuck = waiting(&watch, &LIMITS, now).unwrap();
                assert_eq!((stuck.kind, stuck.up), (StuckKind::Stalled, up), "{build}");
            }
            let now = at(start, hours(152));
            let moved = observe(
                Some(resumed),
                &status(Downloading, GB + GB / 100),
                &LIMITS,
                now,
            );
            assert_eq!(waiting(&moved, &LIMITS, now), None, "{build}");
        }
    }

    #[test]
    fn a_reason_says_how_long() {
        assert_eq!(
            reason(StuckKind::NotStarted, hours(24)),
            "did not start in 24 hrs"
        );
        assert_eq!(
            reason(StuckKind::Stalled, hours(7 * 24)),
            "stalled for 7 days"
        );
    }

    #[test]
    fn a_download_never_listed_vanishes_after_the_grace_one_listed_at_once() {
        let start = Instant::now();
        let waiting = unlisted(None, start);
        assert!(unlisted(waiting, start + Duration::from_secs(59)).is_some());
        assert_eq!(unlisted(waiting, start + UNLISTED_GRACE), None);
        let listed = observe(
            waiting,
            &status(Downloading, 0),
            &LIMITS,
            at(start, Duration::ZERO),
        );
        assert_eq!(unlisted(Some(listed), start), None);
    }
}
