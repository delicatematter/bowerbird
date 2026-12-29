//! What a Sink that tells a media server which folders changed shares with every other:
//! what an Event changed, the batch and its retries, and the runner. Changes are batched over
//! a window, and a failed call is retried from the cursor rather than skipped, since a rescan
//! is safe to repeat and a skipped one leaves the server stale.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bowerbird_core::id::EventId;
use bowerbird_core::path_mapping;
use bowerbird_core::store::{Store, event_log};
use bowerbird_core::{Event, EventBus, LoggedEvent, MediaPath, ValidationError};
use serde::Serialize;
use tokio::time::Instant;

use crate::events::sink::{SinkError, SinkName};
use crate::events::sink_runner::{self, BATCH, POLL};

/// A media server a Sink tells which folders changed.
pub(crate) trait MediaServer: Send + Sync {
    /// Tells it to rescan `changes`' folders alone; past [`MAX_FOLDERS`], whole libraries.
    fn announce(
        &self,
        changes: &BTreeMap<PathBuf, Update>,
    ) -> impl Future<Output = Result<(), SinkError>> + Send;
}

/// Jellyfin's `UpdateType`. It rescans the folder either way; the type only says why.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) enum Update {
    Created,
    Deleted,
    Modified,
}

impl Update {
    fn and(self, other: Self) -> Self {
        if self == other { self } else { Self::Modified }
    }
}

/// The folders an Event changed: placed files' as `Created`, deleted files' as `Deleted`.
/// A file replaced in place is covered by its folder's refresh.
pub(crate) fn changes(event: &Event) -> Vec<(PathBuf, Update)> {
    let (files, update) = match event {
        Event::TitlePlaced { files, .. } => (files, Update::Created),
        Event::TitleRemoved { files, .. }
        | Event::SeasonDeleted { files, .. }
        | Event::TitleCleanedUp { files, .. }
        | Event::SeasonCleanedUp { files, .. }
        | Event::TitleDeduplicated { files, .. } => (files, Update::Deleted),
        Event::TitleMoved {
            from_folder,
            to_folder,
            files,
            ..
        } if *files > 0 => {
            return vec![
                (from_folder.clone(), Update::Deleted),
                (to_folder.clone(), Update::Created),
            ];
        }
        _ => return Vec::new(),
    };
    let mut folders: Vec<(PathBuf, Update)> = Vec::new();
    for file in files {
        let folder = file.parent().unwrap_or(file).to_path_buf();
        if !folders.iter().any(|(seen, _)| *seen == folder) {
            folders.push((folder, update));
        }
    }
    folders
}

/// `path` as the server sees it, by `(Bowerbird's, the server's)` pairs; the first match wins.
pub(crate) fn map_path<'a>(
    mut mappings: impl Iterator<Item = (&'a Path, &'a Path)>,
    path: &Path,
) -> PathBuf {
    mappings
        .find_map(|(local, server)| path_mapping::map_prefix(local, server, path))
        .unwrap_or_else(|| path.to_owned())
}

/// What is wrong with a server's `path_mappings`, whose own path is under `key`.
pub(crate) fn check_mappings<'a>(
    mappings: impl Iterator<Item = (&'a Path, &'a Path)>,
    key: &str,
) -> Vec<ValidationError> {
    let mut errors = Vec::new();
    for (index, (local, server)) in mappings.enumerate() {
        for (path, key, example) in [
            (local, "path_in_bowerbird", MediaPath::EXAMPLE),
            (server, key, SERVER_PATH_EXAMPLE),
        ] {
            if !path.is_absolute() {
                errors.push(ValidationError::new(
                    format!("path_mappings.{index}.{key}"),
                    format!("an absolute path, like {example}"),
                ));
            }
        }
    }
    errors
}

/// A server's own path, as its empty field shows it and its refusal names it.
pub(crate) const SERVER_PATH_EXAMPLE: &str = "/data/films";

/// Changes this close together go in one call, and calls are at least this far apart, so a
/// season pack is one rescan. Also long enough that a TitleRemoved, logged before its files
/// are deleted, is not rescanned while they are still there.
const WINDOW: Duration = Duration::from_secs(10);
const FIRST_RETRY: Duration = Duration::from_secs(5);
const MAX_RETRY: Duration = Duration::from_secs(600);

/// How long a Sink batches and first waits to retry: [`WINDOW`] and [`FIRST_RETRY`], shorter
/// in tests that wait for a call in real time.
#[derive(Debug, Clone, Copy)]
pub struct SinkPace {
    pub window: Duration,
    pub first_retry: Duration,
}

impl Default for SinkPace {
    fn default() -> Self {
        Self {
            window: WINDOW,
            first_retry: FIRST_RETRY,
        }
    }
}

/// More folders than this at once rescan whole libraries instead: after a long
/// outage one scan is cheaper than hundreds of folder refreshes.
pub(crate) const MAX_FOLDERS: usize = 100;

/// The changes waiting for their call, and when that call may go. Time is passed in, so
/// tests drive it.
#[derive(Debug)]
pub(crate) struct Batch {
    window: Duration,
    first_retry: Duration,
    pub(crate) changes: BTreeMap<PathBuf, Update>,
    /// The newest Event read; the cursor once the call works.
    pub(crate) through: Option<EventId>,
    opened: Option<Instant>,
    last_call: Option<Instant>,
    retry_at: Option<Instant>,
    retry_wait: Duration,
}

impl Batch {
    pub(crate) fn new(pace: SinkPace) -> Self {
        Self {
            window: pace.window,
            first_retry: pace.first_retry,
            changes: BTreeMap::new(),
            through: None,
            opened: None,
            last_call: None,
            retry_at: None,
            retry_wait: pace.first_retry,
        }
    }

    pub(crate) fn add(&mut self, now: Instant, event: &LoggedEvent) {
        self.through = Some(event.id.clone());
        for (folder, update) in changes(&event.event) {
            self.opened.get_or_insert(now);
            self.changes
                .entry(folder)
                .and_modify(|seen| *seen = seen.and(update))
                .or_insert(update);
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    /// When the call should go; `None` with nothing to announce.
    pub(crate) fn due(&self) -> Option<Instant> {
        let opened = self.opened.filter(|_| !self.is_empty())?;
        if let Some(retry_at) = self.retry_at {
            return Some(retry_at);
        }
        let spaced = self.last_call.map(|last| last + self.window);
        Some((opened + self.window).max(spaced.unwrap_or(opened)))
    }

    pub(crate) fn sent(&mut self, now: Instant) {
        self.changes.clear();
        self.opened = None;
        self.last_call = Some(now);
        self.retry_at = None;
        self.retry_wait = self.first_retry;
    }

    /// Keeps the changes; the next try waits twice as long as the last, up to ten minutes.
    pub(crate) fn failed(&mut self, now: Instant) {
        self.last_call = Some(now);
        self.retry_at = Some(now + self.retry_wait);
        self.retry_wait = (self.retry_wait * 2).min(MAX_RETRY);
    }
}

/// Reads the event log from `cursor`, batches what changed, announces it, and saves the
/// cursor only once the server took it. A failure keeps the batch and tries again later.
pub(crate) async fn run(
    store: Store,
    bus: EventBus,
    name: SinkName,
    server: impl MediaServer,
    cursor: Option<EventId>,
    pace: SinkPace,
) {
    let mut batch = Batch::new(pace);
    let mut read = cursor;
    let mut wake = bus.subscribe();
    loop {
        wake = wake.resubscribe();
        let events = match store
            .call({
                let read = read.clone();
                move |connection| event_log::after(connection, read.as_ref(), BATCH)
            })
            .await
        {
            Ok(events) => events,
            Err(error) => {
                tracing::error!(sink = %name, %error, "reading the event log");
                tokio::time::sleep(POLL).await;
                continue;
            }
        };
        let now = Instant::now();
        for event in &events {
            batch.add(now, event);
        }
        if let Some(last) = events.last() {
            read = Some(last.id.clone());
            // Nothing waits to be announced, so the cursor can move past these.
            if batch.is_empty() {
                sink_runner::save(&store, &bus, &name, &last.id, false).await;
            }
        }
        if events.len() == BATCH as usize {
            continue;
        }
        let due = batch.due();
        let announce = async {
            match due {
                Some(due) => tokio::time::sleep_until(due).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            _ = wake.recv() => continue,
            () = tokio::time::sleep(POLL) => continue,
            () = announce => {}
        }
        match server.announce(&batch.changes).await {
            Ok(()) => {
                if let Some(through) = &batch.through {
                    sink_runner::save(&store, &bus, &name, through, true).await;
                }
                batch.sent(Instant::now());
            }
            Err(error) => {
                tracing::warn!(sink = %name, %error, "announcing changed folders; retrying later");
                sink_runner::failing(&store, &bus, &name, error.to_string()).await;
                batch.failed(Instant::now());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::{JobId, TitleId};
    use bowerbird_core::title::{Kind, Title};

    use super::*;

    fn title() -> Title {
        Title {
            id: TitleId::generate(),
            ..Title::new(Kind::Film, "Dune", Some(2021))
        }
    }

    fn placed(files: &[&str]) -> LoggedEvent {
        LoggedEvent {
            id: EventId::generate(),
            happened_at: "2026-12-12T00:00:00Z".into(),
            event: Event::TitlePlaced {
                job_id: JobId::generate(),
                title: title(),
                want_id: None,
                parts: Vec::new(),
                release_id: bowerbird_core::id::ReleaseId::of(
                    &bowerbird_core::id::IndexerId::new("test"),
                    "Dune.2021",
                ),
                release_name: "Dune.2021".into(),
                files: files.iter().map(PathBuf::from).collect(),
                replaced: Vec::new(),
            },
        }
    }

    fn removed(files: &[&str]) -> LoggedEvent {
        LoggedEvent {
            id: EventId::generate(),
            happened_at: "2026-12-12T00:00:00Z".into(),
            event: Event::TitleRemoved {
                by: "user_a".into(),
                title: title(),
                files_deleted: true,
                files: files.iter().map(PathBuf::from).collect(),
                kept: Vec::new(),
            },
        }
    }

    #[test]
    fn a_season_pack_is_one_folder() {
        let pack: Vec<String> = (1..=10)
            .map(|n| format!("/shows/Show (2020)/Season 01/Show (2020) - S01E{n:02}.mkv"))
            .collect();
        let pack: Vec<&str> = pack.iter().map(String::as_str).collect();
        let mut batch = Batch::new(SinkPace::default());
        batch.add(Instant::now(), &placed(&pack));
        assert_eq!(
            batch.changes,
            BTreeMap::from([(
                PathBuf::from("/shows/Show (2020)/Season 01"),
                Update::Created
            )])
        );
    }

    #[test]
    fn changes_within_the_window_go_in_one_call_and_calls_are_spaced() {
        let start = Instant::now();
        let mut batch = Batch::new(SinkPace::default());
        assert_eq!(batch.due(), None, "nothing to announce");
        batch.add(start, &placed(&["/films/Dune (2021)/Dune (2021).mkv"]));
        batch.add(
            start + Duration::from_secs(4),
            &placed(&["/films/Heat (1995)/Heat (1995).mkv"]),
        );
        assert_eq!(
            batch.due(),
            Some(start + WINDOW),
            "the window opens at the first"
        );
        assert_eq!(batch.changes.len(), 2);

        let sent = start + WINDOW;
        batch.sent(sent);
        assert_eq!(batch.due(), None);
        // Long after: the window decides. Soon after: the spacing from the last call does.
        batch.add(
            sent + Duration::from_secs(2),
            &placed(&["/films/Up (2009)/Up.mkv"]),
        );
        assert_eq!(batch.due(), Some(sent + Duration::from_secs(12)));
    }

    #[test]
    fn an_event_that_changes_no_files_opens_no_window() {
        let mut batch = Batch::new(SinkPace::default());
        batch.add(Instant::now(), &removed(&[]));
        assert!(batch.is_empty());
        assert_eq!(batch.due(), None);
        assert!(batch.through.is_some(), "the cursor may still move past it");
    }

    #[test]
    fn a_folder_placed_into_and_deleted_from_is_modified() {
        let mut batch = Batch::new(SinkPace::default());
        let now = Instant::now();
        batch.add(now, &placed(&["/films/Dune (2021)/new.mkv"]));
        batch.add(now, &removed(&["/films/Dune (2021)/old.mkv"]));
        assert_eq!(
            batch.changes[Path::new("/films/Dune (2021)")],
            Update::Modified
        );
    }

    #[test]
    fn a_failure_keeps_the_changes_and_waits_longer_each_time() {
        let start = Instant::now();
        let mut batch = Batch::new(SinkPace::default());
        batch.add(start, &placed(&["/films/Dune (2021)/Dune.mkv"]));
        batch.failed(start);
        assert_eq!(batch.due(), Some(start + FIRST_RETRY));
        let second = start + FIRST_RETRY;
        batch.failed(second);
        assert_eq!(batch.due(), Some(second + FIRST_RETRY * 2));
        assert_eq!(batch.changes.len(), 1, "kept for the retry");
        let mut at = second;
        for _ in 0..20 {
            batch.failed(at);
            at += MAX_RETRY;
        }
        assert!(batch.due().unwrap() - at <= MAX_RETRY, "capped");
        batch.sent(at);
        assert!(batch.is_empty());
        batch.add(at, &placed(&["/films/Heat (1995)/Heat.mkv"]));
        batch.failed(at);
        assert_eq!(
            batch.due(),
            Some(at + FIRST_RETRY),
            "a success resets the wait"
        );
    }

    #[test]
    fn path_mappings_first_match_wins() {
        let mappings = [("/pool/films", "/media/movies"), ("/pool", "/data")]
            .map(|(local, server)| (Path::new(local), Path::new(server)));
        let map = |p: &str| map_path(mappings.into_iter(), Path::new(p));
        assert_eq!(
            map("/pool/films/Dune (2021)"),
            Path::new("/media/movies/Dune (2021)")
        );
        assert_eq!(
            map("/pool/shows/Severance"),
            Path::new("/data/shows/Severance")
        );
        assert_eq!(map("/pool/films"), Path::new("/media/movies"));
        // A prefix by characters but not by components is not a match.
        assert_eq!(map("/poolside/x"), Path::new("/poolside/x"));
    }
}
