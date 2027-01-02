//! When a Download counts as stuck, or vanished from the client. Pure: the clock is passed in,
//! in Unix seconds.

use std::time::Duration;

use bowerbird_core::plugin::{
    ClientDownload, DownloadProgress, DownloadState, SlowDays, Stuck, StuckKind,
};
use bowerbird_core::{Percent, date, duration_words};

/// How long a Download the client has never listed may stay unlisted before it counts as
/// vanished. An add answers before the client lists it, and says nothing of one rTorrent
/// cannot read.
pub(crate) const UNLISTED_GRACE: i64 = 60;

/// How long without progress before pages read a Download as stuck: a slow torrent finishes
/// no piece between two polls, and the word would flicker.
const SHOWN_AFTER: i64 = 10 * 60;

const DAY: u32 = 24 * 3_600;

/// What the worker remembers of a Download between polls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Watch {
    /// Never listed by the client yet.
    Unlisted {
        since: i64,
    },
    Listed {
        done: u64,
        progressed_at: i64,
    },
}

/// `least` of the Download in the units of [`done`]; with its size unknown, any byte.
fn least_of(status: &ClientDownload, least: Percent) -> u64 {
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
    let least = (whole as f64 * least.value() / 100.0).ceil() as u64;
    least.max(1)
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

/// The clock runs only while the client says `downloading`: a Download queued or paused in the
/// client waits on the client, not on its peers.
pub(crate) fn observe(last: Option<Watch>, status: &ClientDownload, now: i64) -> Watch {
    let done = done(status);
    match last {
        Some(Watch::Listed {
            done: last_done,
            progressed_at,
        }) => Watch::Listed {
            done: last_done.max(done),
            progressed_at: if done > last_done || status.state != DownloadState::Downloading {
                now
            } else {
                progressed_at
            },
        },
        Some(Watch::Unlisted { .. }) | None => Watch::Listed {
            done,
            progressed_at: now,
        },
    }
}

/// The client does not list the Download: `None` once it counts as vanished, else what to
/// remember while waiting for the first listing. One listed before in this run is vanished
/// at once.
pub(crate) fn unlisted(last: Option<Watch>, now: i64) -> Option<Watch> {
    let since = match last {
        Some(Watch::Listed { .. }) => return None,
        Some(Watch::Unlisted { since }) => since,
        None => now,
    };
    (now - since < UNLISTED_GRACE).then_some(Watch::Unlisted { since })
}

fn kind(done: u64) -> StuckKind {
    match done {
        0 => StuckKind::NotStarted,
        _ => StuckKind::Stalled,
    }
}

/// How pages read a Download without a byte for [`SHOWN_AFTER`].
pub(crate) fn shown(watch: &Watch, now: i64) -> Option<Stuck> {
    match *watch {
        Watch::Listed {
            done,
            progressed_at,
        } if now - progressed_at >= SHOWN_AFTER => Some(Stuck {
            kind: kind(done),
            since: date::timestamp(progressed_at),
            reason: None,
        }),
        _ => None,
    }
}

/// The Watch a restart picks up from the `stored` progress, so one already stuck does not get
/// stuck again.
pub(crate) fn resumed(stored: &DownloadProgress, done: u64) -> Option<Watch> {
    let progressed_at = date::seconds(&stored.stuck.as_ref()?.since)?;
    Some(Watch::Listed {
        done,
        progressed_at,
    })
}

/// What the hourly check stores of the Download: its days in a row under `least`, each measured
/// from the check that found the last one over. Time Bowerbird was off makes that day longer, so
/// it counts once. `None` while the client does not say it downloads.
pub(crate) fn checked(
    last: Option<&SlowDays>,
    status: &ClientDownload,
    least: Percent,
    now: i64,
) -> Option<SlowDays> {
    if status.state != DownloadState::Downloading {
        return None;
    }
    let done = done(status);
    let day = |in_a_row| SlowDays {
        in_a_row,
        day_from: now,
        day_done: done,
    };
    Some(match last {
        None => day(0),
        Some(last) if done.saturating_sub(last.day_done) >= least_of(status, least) => day(0),
        Some(last) if now - last.day_from >= i64::from(DAY) => day(last.in_a_row + 1),
        Some(last) => last.clone(),
    })
}

/// The Refusal's kind and reason once the Download was slow for `after`, in whole days.
pub(crate) fn given_up(
    slow: &SlowDays,
    status: &ClientDownload,
    after: Duration,
) -> Option<(StuckKind, String)> {
    let waited = Duration::from_secs(u64::from(slow.in_a_row) * u64::from(DAY));
    let kind = kind(done(status));
    (waited >= after).then(|| (kind, reason(kind, waited)))
}

fn reason(kind: StuckKind, waited: Duration) -> String {
    match kind {
        StuckKind::NotStarted => format!("did not start in {}", duration_words(waited)),
        StuckKind::Stalled => format!("stalled for {}", duration_words(waited)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use DownloadState::{Downloading, Paused, Queued};
    use bowerbird_core::plugin::{ClientDownloadId, DownloadFigures};

    const GB: u64 = 1_000_000_000;
    const START: i64 = 1_800_000_000;
    const HOUR: i64 = 3_600;
    const AFTER: Duration = Duration::from_secs(7 * 24 * 3_600);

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

    /// Checks once an hour through `history` (state, done): why the last one gives up on it.
    fn run(history: &[(DownloadState, u64)]) -> Option<String> {
        let (mut slow, mut given_up_on) = (None, None);
        for (hour, &(state, done)) in (0..).zip(history) {
            let status = status(state, done);
            let now = START + hour * HOUR;
            slow = checked(slow.as_ref(), &status, Percent::whole(1), now);
            given_up_on = slow
                .as_ref()
                .and_then(|slow| given_up(slow, &status, AFTER));
        }
        given_up_on.map(|(_, reason)| reason)
    }

    /// `done` after each hour of `days`, gaining `a_day` evenly from `from`.
    fn downloading(days: u64, from: u64, a_day: u64) -> Vec<(DownloadState, u64)> {
        (0..=days * 24)
            .map(|hour| (Downloading, from + a_day * hour / 24))
            .collect()
    }

    /// BEHAVIORS 5.2: stuck is less than 1% of the download a day, for 7 days.
    #[test]
    fn a_download_is_given_up_after_seven_days_under_its_least_a_day() {
        let not_started = Some("did not start in 7 days".to_owned());
        let stalled = Some("stalled for 7 days".to_owned());
        let mb = GB / 1_000;
        for (case, history, expected) in [
            ("no byte, 6 days", downloading(6, 0, 0), None),
            ("no byte, 7 days", downloading(7, 0, 0), not_started),
            ("stopped, 6 days", downloading(6, GB, 0), None),
            ("stopped, 7 days", downloading(7, GB, 0), stalled.clone()),
            (
                "under 1% a day",
                downloading(7, GB, 90 * mb),
                stalled.clone(),
            ),
            ("over 1% a day", downloading(30, GB, 110 * mb), None),
            (
                "queued, then 6 days",
                [vec![(Queued, 0); 200], downloading(6, 0, 0)].concat(),
                None,
            ),
            (
                "6 days, paused, then 6 days",
                [
                    downloading(6, GB, 0),
                    vec![(Paused, GB); 2],
                    downloading(6, GB, 0),
                ]
                .concat(),
                None,
            ),
            (
                "5% on day 6, then nothing",
                [downloading(6, GB, 0), downloading(3, GB + 500 * mb, 0)].concat(),
                None,
            ),
        ] {
            assert_eq!(run(&history), expected, "{case}");
        }
    }

    /// A day without a check, such as with Bowerbird off, is not several.
    #[test]
    fn a_long_outage_counts_as_one_day() {
        let (status, least) = (status(Downloading, GB), Percent::whole(1));
        let first = checked(None, &status, least, START).unwrap();
        let back = checked(Some(&first), &status, least, START + 20 * 24 * HOUR).unwrap();
        assert_eq!(back.in_a_row, 1);
        assert_eq!(given_up(&back, &status, AFTER), None);
    }

    /// BEHAVIORS 5.32: the word stays Downloading for the first 10 minutes, so a torrent between
    /// two pieces does not flicker. A restart keeps the time of one that reads stuck.
    #[test]
    fn a_download_reads_stuck_only_after_ten_minutes_without_a_byte() {
        let polled = status(Downloading, 0);
        let watch = observe(None, &polled, START);
        assert_eq!(shown(&watch, START + SHOWN_AFTER - 1), None);
        let stuck = shown(&watch, START + SHOWN_AFTER).unwrap();
        assert_eq!(
            (stuck.kind, &stuck.since),
            (StuckKind::NotStarted, &date::timestamp(START))
        );

        let mut stored = DownloadProgress::new(Vec::new(), &polled, String::new());
        assert_eq!(resumed(&stored, 0), None);
        stored.stuck = Some(stuck);
        let later = START + 2 * SHOWN_AFTER;
        let watch = observe(resumed(&stored, 0), &polled, later);
        assert_eq!(shown(&watch, later), stored.stuck);
        let moved = observe(Some(watch), &status(Downloading, 1), later);
        assert_eq!(shown(&moved, later + 1), None);
        let queued = observe(Some(watch), &status(Queued, 0), later);
        assert_eq!(shown(&queued, later + 1), None);
    }

    #[test]
    fn a_download_never_listed_vanishes_after_the_grace_one_listed_at_once() {
        let waiting = unlisted(None, START);
        assert!(unlisted(waiting, START + UNLISTED_GRACE - 1).is_some());
        assert_eq!(unlisted(waiting, START + UNLISTED_GRACE), None);
        let listed = observe(waiting, &status(Downloading, 0), START);
        assert_eq!(unlisted(Some(listed), START), None);
    }
}
