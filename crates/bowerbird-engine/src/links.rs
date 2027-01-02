//! Asking Trackers for a Release's link: each Tracker for one at a time, and no Tracker waits
//! for another (searching.md).

use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::id::{JobId, TitleId, TrackerId};
use bowerbird_core::plugin::{DownloadFile, FailingCause, FetchedLink, TrackerProtocol};
use bowerbird_core::{ErrorKind, OperationError, Release, TorrentHashes, torrent_files};

use crate::engine::Engine;
use crate::tracker_line::Turn;

/// What a Release's link gave, a torrent file read.
pub(crate) struct Linked {
    pub fetched: Result<FetchedLink, OperationError>,
    /// `None` for a magnet and for a file that is no torrent, as `files`.
    pub hashes: Option<TorrentHashes>,
    pub files: Option<Vec<DownloadFile>>,
}

impl Engine {
    /// The link of the Job's `release`, asked for beside the round. `None` while it is not
    /// there. One that led to no Download is asked for again after the poll interval, however
    /// often the worker is woken: it wakes the worker itself.
    pub(crate) async fn link_beside(
        &self,
        (job_id, title_id): (&JobId, &TitleId),
        tracker: &Arc<dyn TrackerProtocol>,
        release: &Release,
        in_line: bool,
    ) -> Option<Linked> {
        let links = &self.inner.links;
        loop {
            let (engine, title_id) = (self.clone(), title_id.clone());
            let (tracker, asked) = (Arc::clone(tracker), release.clone());
            let asking = async move {
                let fetched = engine
                    .ask_link(Some(&title_id), tracker.as_ref(), &asked)
                    .await?;
                let linked = read(fetched).await;
                engine.inner.wake.notify_one();
                Some(linked)
            };
            let ended = links.step(job_id.clone(), release.id.clone(), in_line, asking);
            match ended.await? {
                Some(linked) => {
                    if !in_line {
                        let poll = self.inner.settings.get().poll_interval_seconds.max(1);
                        let engine = self.clone();
                        links.start(job_id.clone(), release.id.clone(), async move {
                            tokio::time::sleep(Duration::from_secs(poll)).await;
                            engine.inner.wake.notify_one();
                            None
                        });
                    }
                    return Some(linked);
                }
                None if in_line || self.turning_down_links(&release.tracker_id).await => {
                    return None;
                }
                // Rested.
                None => {}
            }
        }
    }

    /// Asks for `release`'s link, and says so when the Tracker refuses its key. `None` when it
    /// turns down links by then. With a `line`, it waits its turn there first.
    pub(crate) async fn ask_link(
        &self,
        line: Option<&TitleId>,
        tracker: &dyn TrackerProtocol,
        release: &Release,
    ) -> Option<Result<FetchedLink, OperationError>> {
        let id = &release.tracker_id;
        // Held until the refusal is kept: the next in line reads it.
        let _turn = self.link_turn(line, id).await?;
        let fetched = tracker.fetch_link(release).await;
        if let Err(error) = &fetched
            && error.kind == ErrorKind::Forbidden
        {
            self.tracker_failed(id, FailingCause::LinkRefused, error.message.clone())
                .await;
        }
        Some(fetched)
    }

    /// A turn to ask the Tracker for a link, none without a `line`. The outer `None`: it turns
    /// down links.
    pub(crate) async fn link_turn(
        &self,
        line: Option<&TitleId>,
        id: &TrackerId,
    ) -> Option<Option<Turn<'_>>> {
        let turn = match line {
            Some(title_id) => Some(self.inner.link_lines.turn(id, title_id).await),
            None => None,
        };
        (!self.turning_down_links(id).await).then_some(turn)
    }
}

/// Hashing and listing a torrent file is CPU work.
async fn read(fetched: Result<FetchedLink, OperationError>) -> Linked {
    let read = bowerbird_core::blocking(move || {
        let torrent = match &fetched {
            Ok(FetchedLink::Torrent(torrent)) => Some(&torrent.0),
            _ => None,
        };
        Linked {
            hashes: torrent.and_then(|torrent| TorrentHashes::of(torrent)),
            files: torrent.and_then(|torrent| torrent_files(torrent)),
            fetched,
        }
    });
    read.await.unwrap_or_else(|error| Linked {
        fetched: Err(error),
        hashes: None,
        files: None,
    })
}
