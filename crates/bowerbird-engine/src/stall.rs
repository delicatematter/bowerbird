//! When a Download counts as stalled, or vanished from the client. Pure: the clock is passed
//! in, tokio's so a test on the paused clock moves it.

use std::time::Duration;

use bowerbird_core::plugin::{ClientDownload, DownloadState};
use tokio::time::Instant;

/// How long a Download the client has never listed may stay unlisted before it counts as
/// vanished. qBittorrent lists a torrent only once libtorrent has it, which can be seconds
/// after it answered the add.
pub(crate) const UNLISTED_GRACE: Duration = Duration::from_secs(60);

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

/// Why the Download counts as stalled, if it does. One limit for both: a Download that
/// never got data (no seeders, or a magnet whose metadata never came) and one that stopped.
pub(crate) fn stalled(watch: &Watch, limit: Duration, now: Instant) -> Option<String> {
    let Watch::Listed {
        got_data,
        progressed_at,
        ..
    } = *watch
    else {
        return None;
    };
    let waited = now.saturating_duration_since(progressed_at);
    let what = if got_data { "no progress" } else { "no data" };
    (waited >= limit).then(|| format!("stalled: {what} for {}", span(waited)))
}

fn span(duration: Duration) -> String {
    match duration.as_secs() {
        seconds @ 0..120 => format!("{seconds} seconds"),
        seconds => format!("{} minutes", seconds / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use DownloadState::{Downloading, Paused, Queued};

    const LIMIT: Duration = Duration::from_secs(60 * 60);

    fn minutes(minutes: u64) -> Duration {
        Duration::from_secs(minutes * 60)
    }

    /// Polls once a minute through `history` (state, done) and says whether the last
    /// poll found it stalled.
    fn run(history: &[(DownloadState, u64)]) -> Option<String> {
        let start = Instant::now();
        let mut watch = None;
        let mut now = start;
        for (minute, &(state, done)) in history.iter().enumerate() {
            now = start + minutes(minute as u64);
            watch = Some(observe(watch, state, done, now));
        }
        stalled(&watch.unwrap(), LIMIT, now)
    }

    #[test]
    fn a_download_stalls_after_its_limit_without_progress() {
        let moving: Vec<_> = (0..90).map(|m| (Downloading, m * 10)).collect();
        assert_eq!(run(&moving), None, "progress every minute");

        let mut stuck: Vec<_> = (0..10).map(|m| (Downloading, m * 10)).collect();
        stuck.extend((0..59).map(|_| (Downloading, 90)));
        assert_eq!(run(&stuck), None, "59 minutes without progress");
        stuck.push((Downloading, 90));
        assert_eq!(
            run(&stuck).as_deref(),
            Some("stalled: no progress for 60 minutes")
        );
    }

    #[test]
    fn a_download_that_never_got_data_stalls_after_the_same_limit() {
        let nothing: Vec<_> = (0..=60).map(|_| (Downloading, 0)).collect();
        assert_eq!(
            run(&nothing).as_deref(),
            Some("stalled: no data for 60 minutes")
        );
        assert_eq!(run(&nothing[..60]), None);
    }

    #[test]
    fn queued_or_paused_in_the_client_never_stalls() {
        let mut waiting: Vec<_> = (0..120).map(|_| (Queued, 0)).collect();
        waiting.extend((0..120).map(|_| (Paused, 0)));
        assert_eq!(run(&waiting), None);
        // The clock starts at the last poll that found it waiting.
        waiting.extend((0..59).map(|_| (Downloading, 0)));
        assert_eq!(run(&waiting), None);
        waiting.push((Downloading, 0));
        assert!(run(&waiting).is_some());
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
