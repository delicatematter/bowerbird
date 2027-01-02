use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use tokio::sync::{broadcast, watch};

use crate::event::Event;
use crate::id::{ConfigItemId, EventId, JobId, MediaPathId, ScheduleId, TitleId, TrackerId};
use crate::plugin::DownloadProgress;
use crate::refusal_cause::RefusalCause;

/// An event as the event log holds it. What the bus carries and sinks send.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LoggedEvent {
    pub id: EventId,
    /// RFC 3339, UTC.
    #[schemars(with = "crate::Timestamp")]
    pub happened_at: String,
    #[serde(flatten)]
    pub event: Event,
}

/// Something changed that is not worth an event: a hint for what a live page re-reads.
/// Never logged, so lost when nobody listens.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "name", rename_all = "snake_case")]
pub enum Nudge {
    /// A running download's progress, as `fetch` just stored it. A page not showing it yet
    /// re-reads.
    Download { download: Box<DownloadProgress> },
    /// Every running download's progress as the client just reported it, every 2 s while a
    /// live stream is open. Not stored: pages only show it.
    Downloads { downloads: Vec<DownloadProgress> },
    /// A job started or moved; only some moves write an event.
    Job { job_id: JobId },
    /// A tracker's feed was read, or its link failure cleared.
    Feed { tracker_id: TrackerId },
    /// A title's metadata was read again: its parts, dates, tags or poster may differ.
    Title { title_id: TitleId },
    /// A library scan of the media path started, or ended (`media_path.scanned` follows unless it
    /// refused the media path).
    Scan {
        media_path_id: MediaPathId,
        running: bool,
    },
    /// What files placed in a media path take, as `media_path_list` says, changed.
    CopyCheck,
    /// How far a running scan is, about twice a second: `files` found so far, and how many of them
    /// it is `done` with once every folder is listed. Not stored: pages only show it.
    ScanProgress {
        media_path_id: MediaPathId,
        files: u32,
        done: Option<u32>,
    },
    /// An import from Radarr or Sonarr started, moved on, or ended (`import.finished`
    /// follows when it changed something).
    Import { running: bool },
    /// Shadow's poller kept new records from Sonarr's or Radarr's history.
    Compare,
    /// A sink's state in `sink_list` changed without a `sink.failed`: it sent again, or
    /// fell back to a full refresh.
    Sink { kind: String, id: ConfigItemId },
    /// A schedule's run started, or ended without a `schedule.ran` (it did nothing).
    Schedule {
        schedule_id: ScheduleId,
        running: bool,
    },
    /// `serve` restarts to apply a save in `seconds`: sent each second of the hold, to
    /// every open page.
    Restarting { seconds: u32 },
    /// A user's new want profile changed: every open page re-reads `profile_list`, other
    /// users' too, which is harmless because each read answers the caller's own.
    NewWantProfile,
    /// An agent's report about Bowerbird was sent.
    Feedback,
    /// A task was queued, started, ended or canceled.
    Task,
    /// Why something approved for cleanup is not deleted, as `cleanup_list` says, changed.
    Cleanup,
    /// The tuner's search of the title ended, kept or failed.
    TunerSearch { title_id: TitleId },
    /// A tracker answered a list Choose asked for with `progress`, or that list ended.
    ReleaseList,
    /// A renewed custom certificate is served: `system_info` gives its end.
    Certificate,
}

/// Room for a burst; a subscriber that falls further behind gets `Lagged` and should
/// catch up from the event log.
const CAPACITY: usize = 1024;
/// A Live stream whose Nudges lag tells the browser to re-read.
const NUDGE_CAPACITY: usize = 64;

/// The in-process bus. Publish only Events already committed to the event log, so a
/// subscriber can always fall back to reading the log. Cheap to clone.
#[derive(Debug, Clone)]
pub struct EventBus {
    sender: broadcast::Sender<LoggedEvent>,
    nudges: broadcast::Sender<Nudge>,
    /// How many Live streams are open.
    live_streams: Arc<watch::Sender<usize>>,
}

impl Default for EventBus {
    fn default() -> Self {
        Self {
            sender: broadcast::Sender::new(CAPACITY),
            nudges: broadcast::Sender::new(NUDGE_CAPACITY),
            live_streams: Arc::new(watch::Sender::new(0)),
        }
    }
}

impl EventBus {
    pub fn publish(&self, event: LoggedEvent) {
        count(&event);
        // No subscribers is normal (no Sink, no open page); the log has the Event anyway.
        let _ = self.sender.send(event);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<LoggedEvent> {
        self.sender.subscribe()
    }

    pub fn nudge(&self, nudge: Nudge) {
        let _ = self.nudges.send(nudge);
    }

    pub fn subscribe_nudges(&self) -> broadcast::Receiver<Nudge> {
        self.nudges.subscribe()
    }

    /// Counts a Live stream open until the guard drops.
    pub fn open_live_stream(&self) -> LiveStreamOpen {
        self.live_streams.send_modify(|open| *open += 1);
        LiveStreamOpen(Arc::clone(&self.live_streams))
    }

    /// How many Live streams are open, waking on each change.
    pub fn live_streams(&self) -> watch::Receiver<usize> {
        self.live_streams.subscribe()
    }
}

/// A Live stream open; see [`EventBus::open_live_stream`].
#[derive(Debug)]
pub struct LiveStreamOpen(Arc<watch::Sender<usize>>);

impl Drop for LiveStreamOpen {
    fn drop(&mut self) {
        self.0.send_modify(|open| *open = open.saturating_sub(1));
    }
}

// On publish, which follows the commit, so the counts never run ahead of the log.
fn count(logged: &LoggedEvent) {
    let event = &logged.event;
    metrics::counter!("bowerbird_events_total", "event" => event.name()).increment(1);
    match event {
        // Replaced by a better one, its Release is not refused.
        Event::TitleDownloadReplaced {
            cause: RefusalCause::Bettered,
            ..
        } => {}
        Event::TitleRefused { cause, .. } | Event::TitleDownloadReplaced { cause, .. } => {
            metrics::counter!("bowerbird_refusals_total", "cause" => cause.as_str()).increment(1);
        }
        Event::TitleCompleted { want, .. } => {
            if let (Some(added), Some(placed)) = (
                crate::date::seconds(&want.added_at),
                crate::date::seconds(&logged.happened_at),
            ) {
                let waited = placed.saturating_sub(added).max(0);
                metrics::histogram!("bowerbird_want_placed_seconds").record(waited as f64);
            }
        }
        _ => {}
    }
}
