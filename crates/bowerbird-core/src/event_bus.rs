use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

use crate::event::Event;
use crate::id::{ConfigItemId, EventId, IndexerId, JobId, RootId, ScheduleId, TitleId};
use crate::plugin::DownloadProgress;

/// An Event as the event log holds it. What the bus carries and Sinks send.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LoggedEvent {
    pub id: EventId,
    /// RFC 3339, UTC.
    pub happened_at: String,
    #[serde(flatten)]
    pub event: Event,
}

/// Something changed that is not worth an Event: a hint for what a live page re-reads.
/// Never logged, so lost when nobody listens.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "name", rename_all = "snake_case")]
pub enum Nudge {
    /// A running Download's progress, as Fetch just stored it.
    Download { download: Box<DownloadProgress> },
    /// A Job started or moved; only some moves write an Event.
    Job { job_id: JobId },
    /// An Indexer's Feed was read, or its link failure cleared.
    Feed { indexer_id: IndexerId },
    /// A Title's metadata was read again: its Parts, dates, Tags or poster may differ.
    Title { title_id: TitleId },
    /// A Library scan of the Root started, or ended (`library_scanned` follows unless it
    /// refused the Root).
    Scan { root_id: RootId, running: bool },
    /// An import from Radarr or Sonarr started, moved on, or ended (`import_finished`
    /// follows when it changed something).
    Import { running: bool },
    /// A Sink's state in `sink_list` changed without a `sink_failing`: it sent again, or
    /// fell back to a full refresh.
    Sink { kind: String, id: ConfigItemId },
    /// A Schedule's run started, or ended without a `schedule_ran` (it did nothing).
    Schedule {
        schedule_id: ScheduleId,
        running: bool,
    },
}

/// Room for a burst; a subscriber that falls further behind gets `Lagged` and should
/// catch up from the event log.
const CAPACITY: usize = 1024;
/// A lagging Nudge subscriber loses only hints; the next one supersedes them.
const NUDGE_CAPACITY: usize = 64;

/// The in-process bus. Publish only Events already committed to the event log, so a
/// subscriber can always fall back to reading the log. Cheap to clone.
#[derive(Debug, Clone)]
pub struct EventBus {
    sender: broadcast::Sender<LoggedEvent>,
    nudges: broadcast::Sender<Nudge>,
}

impl Default for EventBus {
    fn default() -> Self {
        Self {
            sender: broadcast::Sender::new(CAPACITY),
            nudges: broadcast::Sender::new(NUDGE_CAPACITY),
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
}

// On publish, which follows the commit, so the counts never run ahead of the log.
fn count(logged: &LoggedEvent) {
    let event = &logged.event;
    metrics::counter!("bowerbird_events_total", "event" => event.name()).increment(1);
    match event {
        Event::ReleaseRefused { cause, .. } => {
            metrics::counter!("bowerbird_refusals_total", "cause" => cause.as_str()).increment(1);
        }
        Event::WantFulfilled { want, .. } => {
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
