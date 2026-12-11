//! When a Download counts as stalled. Pure: the clock is passed in.

use std::time::{Duration, Instant};

use bowerbird_core::plugin::{DownloadState, DownloadStatus};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StallLimits {
    /// No progress for this long, once some data came.
    pub stalled: Duration,
    /// No data at all for this long: no peers, or a magnet whose metadata never came.
    pub unstarted: Duration,
}

/// What the worker remembers of a Download between polls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Watch {
    done: u64,
    got_data: bool,
    progressed_at: Instant,
}

/// How far the Download is, comparable between polls: bytes when the client says,
/// otherwise millionths of its progress.
pub(crate) fn done(status: &DownloadStatus) -> u64 {
    status.bytes_done.unwrap_or_else(|| {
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
    let got_data = done > 0 || last.is_some_and(|last| last.got_data);
    let progressed = match last {
        Some(last) => state != DownloadState::Downloading || done > last.done,
        None => true,
    };
    Watch {
        done: last.map_or(done, |last| last.done.max(done)),
        got_data,
        progressed_at: if progressed {
            now
        } else {
            last.map_or(now, |last| last.progressed_at)
        },
    }
}

/// Why the Download counts as stalled, if it does.
pub(crate) fn stalled(watch: &Watch, limits: StallLimits, now: Instant) -> Option<String> {
    let waited = now.saturating_duration_since(watch.progressed_at);
    let (limit, what) = if watch.got_data {
        (limits.stalled, "no progress")
    } else {
        (limits.unstarted, "no data")
    };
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

    const LIMITS: StallLimits = StallLimits {
        stalled: Duration::from_secs(60 * 60),
        unstarted: Duration::from_secs(20 * 60),
    };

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
        stalled(&watch.unwrap(), LIMITS, now)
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
    fn a_download_that_never_got_data_stalls_sooner() {
        let nothing: Vec<_> = (0..=20).map(|_| (Downloading, 0)).collect();
        assert_eq!(
            run(&nothing).as_deref(),
            Some("stalled: no data for 20 minutes")
        );
        assert_eq!(run(&nothing[..20]), None);
    }

    #[test]
    fn queued_or_paused_in_the_client_never_stalls() {
        let mut waiting: Vec<_> = (0..120).map(|_| (Queued, 0)).collect();
        waiting.extend((0..120).map(|_| (Paused, 0)));
        assert_eq!(run(&waiting), None);
        // The clock starts at the last poll that found it waiting.
        waiting.extend((0..19).map(|_| (Downloading, 0)));
        assert_eq!(run(&waiting), None);
        waiting.push((Downloading, 0));
        assert!(run(&waiting).is_some());
    }
}
