//! Running Downloads' progress for open pages, read from the client every few seconds while
//! a Live stream is open. Never an Event. Stored only when its state changed (`keep_states`).

use std::collections::HashMap;
use std::time::Duration;

use tokio::sync::watch;

use bowerbird_core::id::PartId;
use bowerbird_core::plugin::{
    ClientDownload, ClientDownloadId, DownloadProgress, DownloadState, Stuck,
};
use bowerbird_core::{Nudge, date};
use bowerbird_titles::want;

use crate::engine::Engine;
use crate::job::{self, Stage};

/// The Parts of each Download a Job watches in Fetch.
pub(crate) type Fetching = HashMap<ClientDownloadId, Vec<PartId>>;

/// qBittorrent refreshes its figures about every 1.5 s.
const READ_EVERY: Duration = Duration::from_secs(2);

impl Engine {
    /// Runs for the life of the process; `start` spawns it. Asks nothing while no Live stream
    /// is open, nothing is in Fetch or there is no client.
    pub async fn read_live_progress(&self) {
        let mut streams = self.inner.store.bus().live_streams();
        let mut fetching = self.inner.fetching.subscribe();
        // One keeper apart from the reads, so a slow store never slows them, and only the
        // newest read waiting: writes stay in order and never pile up.
        let (keep, mut to_keep) = watch::channel::<Option<(Vec<ClientDownload>, i64)>>(None);
        let keeper = self.clone();
        tokio::spawn(async move {
            while to_keep.changed().await.is_ok() {
                let newest = to_keep.borrow_and_update().clone();
                if let Some((read, now)) = newest {
                    keeper.keep_states(&read, now).await;
                }
            }
        });
        loop {
            // Never `Err`: the engine holds both senders. Each `Ref` drops at its `;`.
            let opened = streams.wait_for(|open| *open > 0).await.is_ok();
            if !opened {
                return;
            }
            let any_fetching = fetching.wait_for(|ids| !ids.is_empty()).await.is_ok();
            if !any_fetching {
                return;
            }
            // The last stream may have closed while waiting on `fetching`.
            if *streams.borrow() == 0 {
                continue;
            }
            let running = fetching.borrow().clone();
            let ids: Vec<ClientDownloadId> = running.keys().cloned().collect();
            let Some(client) = (self.inner.plugins.download_client)() else {
                tokio::time::sleep(READ_EVERY).await;
                continue;
            };
            match client.downloads(&ids).await {
                Ok(read) => {
                    let now = date::now_seconds();
                    let reported_at = date::timestamp(now);
                    let stuck = self.inner.stuck.lock().await.clone();
                    let downloads: Vec<DownloadProgress> = read
                        .iter()
                        .filter_map(|download| {
                            let parts = running.get(&download.client_download_id)?;
                            Some(progress(parts, download, &reported_at, &stuck))
                        })
                        .collect();
                    if !downloads.is_empty() {
                        self.inner.store.bus().nudge(Nudge::Downloads { downloads });
                    }
                    keep.send_replace(Some((read, now)));
                }
                // Not through `client_said`, which writes: the tick raises the Warning, and
                // pages keep the last report with its age.
                Err(error) => tracing::debug!(%error, "reading running downloads for open pages"),
            }
            tokio::time::sleep(READ_EVERY).await;
        }
    }

    /// Stores the state a read of the client found for each Download a running Job watches in
    /// Fetch, where the stored one differs or none is stored yet. The Want's state is read
    /// from the store, so every read of the client moves it with the Download's word.
    pub(crate) async fn keep_states(&self, read: &[ClientDownload], now: i64) {
        let read: HashMap<ClientDownloadId, ClientDownload> = (read.iter())
            .map(|download| (download.client_download_id.clone(), download.clone()))
            .collect();
        if read.is_empty() {
            return;
        }
        let reported_at = date::timestamp(now);
        let kept = self
            .inner
            .store
            .call(move |c| {
                let mut kept = Vec::new();
                for row in job::running(c)? {
                    let job = row.job;
                    let held = (job.client_download_id.as_ref()).and_then(|id| read.get(id));
                    let (Stage::Fetch, Some(download)) = (job.stage, held) else {
                        continue;
                    };
                    let stored = want::download_of(c, &job.part_ids)?;
                    let stored = stored
                        .filter(|stored| stored.client_download_id == download.client_download_id);
                    if (stored.as_ref()).is_some_and(|stored| stored.state == download.state) {
                        continue;
                    }
                    let mut progress =
                        progress(&job.part_ids, download, &reported_at, &HashMap::new());
                    // The round's watch measures both, and a stall fires its Automations there.
                    progress.slow = stored.and_then(|stored| stored.slow);
                    if want::set_download(c, &progress)?.changed {
                        kept.push(progress);
                    }
                }
                Ok(kept)
            })
            .await;
        match kept {
            Ok(kept) => {
                for download in kept {
                    self.inner.store.bus().nudge(Nudge::Download {
                        download: Box::new(download),
                    });
                }
            }
            Err(error) => tracing::warn!(%error, "keeping running downloads' states"),
        }
    }
}

/// The states the round's watch keeps on the Parts.
pub(crate) fn running(state: DownloadState) -> bool {
    matches!(
        state,
        DownloadState::Queued
            | DownloadState::Downloading
            | DownloadState::Paused
            | DownloadState::Error
    )
}

/// A read Download as pages get it, with the round's Stuck mark while the client says it
/// downloads: only that time counts, and the round's next watch clears it otherwise.
fn progress(
    parts: &[PartId],
    download: &ClientDownload,
    reported_at: &str,
    stuck: &HashMap<ClientDownloadId, Stuck>,
) -> DownloadProgress {
    let mut progress = DownloadProgress::new(parts.to_vec(), download, reported_at.to_owned());
    progress.stuck = (stuck.get(&download.client_download_id))
        .filter(|_| download.state == DownloadState::Downloading)
        .cloned();
    progress
}
