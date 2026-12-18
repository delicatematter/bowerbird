//! When a Download counts as stuck, or vanished from the client. Pure: the clock is passed
//! in, tokio's so a test on the paused clock moves it.

use std::time::Duration;

use bowerbird_core::date;
use bowerbird_core::plugin::{ClientDownload, DownloadState, Stuck, StuckKind};
use tokio::time::Instant;

/// How long a Download the client has never listed may stay unlisted before it counts as
/// vanished. qBittorrent lists a torrent only once libtorrent has it, which can be seconds
/// after it answered the add.
pub(crate) const UNLISTED_GRACE: Duration = Duration::from_secs(60);

/// How long without progress before pages read a Download as stuck: a slow torrent finishes
/// no piece between two polls, and the word would flicker.
const SHOWN_AFTER: Duration = Duration::from_secs(10 * 60);

/// What the worker remembers of a Download between polls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Watch {
    /// Never listed by the client yet.
    Unlisted { since: Instant },
    Listed {
        done: u64,
        got_data: bool,
        progressed_at: Instant,
    },
}

/// How long a stuck Download waits before another Release replaces it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Limits {
    pub not_started: Duration,
    pub stalled: Duration,
}

impl Limits {
    pub fn up(&self, kind: StuckKind, waited: Duration) -> bool {
        waited
            >= match kind {
                StuckKind::NotStarted => self.not_started,
                StuckKind::Stalled => self.stalled,
            }
    }
}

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
        let millionths = (fraction * 1_000_000.0) as u64;
        millionths
    })
}

/// The clock runs only while the client says `downloading`: a Download queued or paused
/// in the client waits on the client, not on its peers.
pub(crate) fn observe(last: Option<Watch>, state: DownloadState, done: u64, now: Instant) -> Watch {
    let Some(Watch::Listed {
        done: last_done,
        got_data,
        progressed_at,
    }) = last
    else {
        return Watch::Listed {
            done,
            got_data: done > 0,
            progressed_at: now,
        };
    };
    let progressed = state != DownloadState::Downloading || done > last_done;
    Watch::Listed {
        done: last_done.max(done),
        got_data: got_data || done > 0,
        progressed_at: if progressed { now } else { progressed_at },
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

/// Whether a Download stuck `waited` is shown so: see [`SHOWN_AFTER`].
pub(crate) fn shown(waited: Duration) -> bool {
    waited >= SHOWN_AFTER
}

/// How long the Download has gone without progress while downloading, however short: the
/// replace limits are compared with this, so a limit under [`SHOWN_AFTER`] still holds.
pub(crate) fn waiting(watch: &Watch, now: Instant) -> Option<(StuckKind, Duration)> {
    let Watch::Listed {
        got_data,
        progressed_at,
        ..
    } = *watch
    else {
        return None;
    };
    let waited = now.saturating_duration_since(progressed_at);
    let kind = if got_data {
        StuckKind::Stalled
    } else {
        StuckKind::NotStarted
    };
    (!waited.is_zero()).then_some((kind, waited))
}

/// A stuck Download as pages read it, dated on the wall clock at `wall_now`, Unix seconds.
pub(crate) fn served(kind: StuckKind, waited: Duration, wall_now: i64) -> Stuck {
    let waited = i64::try_from(waited.as_secs()).unwrap_or(i64::MAX);
    Stuck {
        kind,
        since: date::timestamp(wall_now.saturating_sub(waited)),
        reason: None,
    }
}

/// The Watch a restart picks up from the stored `stuck`, so its time keeps counting; `None`
/// starts the clock again, as it does when the wait is longer than the monotonic clock can
/// go back (macOS counts from boot).
pub(crate) fn resumed(stuck: &Stuck, done: u64, now: Instant, wall_now: i64) -> Option<Watch> {
    let since = date::seconds(&stuck.since)?;
    let waited = Duration::from_secs(wall_now.saturating_sub(since).max(0).unsigned_abs());
    Some(Watch::Listed {
        done,
        got_data: stuck.kind == StuckKind::Stalled || done > 0,
        progressed_at: now.checked_sub(waited)?,
    })
}

/// The Refusal's reason when another Release replaces it.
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
        seconds @ 0..120 => plural(seconds, "second"),
        seconds @ 120..7_200 => plural(seconds / 60, "minute"),
        seconds @ 7_200..172_800 => plural(seconds / 3_600, "hour"),
        seconds => plural(seconds / 86_400, "day"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use DownloadState::{Downloading, Paused, Queued};

    const LIMITS: Limits = Limits {
        not_started: Duration::from_secs(24 * 3_600),
        stalled: Duration::from_secs(7 * 24 * 3_600),
    };

    /// Whether pages read the Download as stuck, and for how long.
    fn stuck(watch: &Watch, now: Instant) -> Option<(StuckKind, Duration)> {
        waiting(watch, now).filter(|&(_, waited)| shown(waited))
    }

    fn hours(hours: u64) -> Duration {
        Duration::from_secs(hours * 3_600)
    }

    /// Polls once an hour through `history` (state, done): the last poll's stuck state,
    /// and whether its time is up.
    fn run(history: &[(DownloadState, u64)]) -> Option<(StuckKind, bool)> {
        let start = Instant::now();
        let mut watch = None;
        let mut now = start;
        for (hour, &(state, done)) in history.iter().enumerate() {
            now = start + hours(hour as u64);
            watch = Some(observe(watch, state, done, now));
        }
        let (kind, waited) = stuck(&watch.unwrap(), now)?;
        Some((kind, LIMITS.up(kind, waited)))
    }

    #[test]
    fn a_download_that_never_got_a_byte_is_up_after_a_day() {
        let nothing: Vec<_> = (0..=24).map(|_| (Downloading, 0)).collect();
        assert_eq!(run(&nothing[..24]), Some((StuckKind::NotStarted, false)));
        assert_eq!(run(&nothing), Some((StuckKind::NotStarted, true)));
    }

    #[test]
    fn a_download_that_stopped_part_way_is_up_after_seven_days() {
        let moving: Vec<_> = (0..90).map(|h| (Downloading, h * 10)).collect();
        assert_eq!(run(&moving), None, "progress every hour");

        let mut stalled: Vec<_> = (1..10).map(|h| (Downloading, h * 10)).collect();
        stalled.extend((0..6 * 24).map(|_| (Downloading, 90)));
        assert_eq!(run(&stalled), Some((StuckKind::Stalled, false)), "6 days");
        stalled.extend((0..24).map(|_| (Downloading, 90)));
        assert_eq!(run(&stalled), Some((StuckKind::Stalled, true)), "7 days");
    }

    #[test]
    fn queued_or_paused_in_the_client_does_not_count() {
        let mut waiting: Vec<_> = (0..48).map(|_| (Queued, 0)).collect();
        waiting.extend((0..48).map(|_| (Paused, 0)));
        assert_eq!(run(&waiting), None);
        // The clock starts at the last poll that found it waiting.
        waiting.extend((0..23).map(|_| (Downloading, 0)));
        assert_eq!(run(&waiting), Some((StuckKind::NotStarted, false)));
        waiting.push((Downloading, 0));
        assert_eq!(run(&waiting), Some((StuckKind::NotStarted, true)));
    }

    /// BEHAVIORS 5.32: the word stays Downloading for the first
    /// 10 minutes, so a torrent between two pieces does not flicker.
    #[test]
    fn a_download_reads_stuck_only_after_ten_minutes_without_a_byte() {
        let start = Instant::now();
        let watch = observe(None, Downloading, 0, start);
        let at = |minutes: u64| start + Duration::from_secs(minutes * 60);
        let watch = observe(Some(watch), Downloading, 0, at(5));
        assert_eq!(stuck(&watch, at(5)), None, "5 minutes");
        assert_eq!(
            stuck(&watch, at(10)),
            Some((StuckKind::NotStarted, Duration::from_secs(600)))
        );
    }

    #[test]
    fn a_restart_keeps_counting_from_the_stored_time() {
        let now = Instant::now() + hours(200);
        let wall_now = 1_800_000_000;
        let served = served(StuckKind::Stalled, hours(150), wall_now);
        let watch = resumed(&served, 90, now, wall_now).unwrap();
        let (kind, waited) = stuck(&watch, now + hours(18)).unwrap();
        assert_eq!(kind, StuckKind::Stalled);
        assert!(LIMITS.up(kind, waited), "150 hours before, 18 after");
        let moved = observe(Some(watch), Downloading, 91, now + hours(18));
        assert_eq!(stuck(&moved, now + hours(18)), None);
    }

    #[test]
    fn a_reason_says_how_long() {
        assert_eq!(
            reason(StuckKind::NotStarted, hours(24)),
            "did not start in 24 hours"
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
        let listed = observe(waiting, Downloading, 0, start);
        assert_eq!(unlisted(Some(listed), start), None);
    }
}
