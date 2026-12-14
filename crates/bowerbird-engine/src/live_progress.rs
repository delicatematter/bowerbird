//! Running Downloads' progress for open pages, read from the client every few seconds while
//! a Live stream is open. Never stored and never an Event: the tick keeps the stored copy.

use std::collections::HashMap;
use std::time::Duration;

use bowerbird_core::id::PartId;
use bowerbird_core::plugin::{ClientDownloadId, DownloadProgress};
use bowerbird_core::{Nudge, date};

use crate::engine::Engine;

/// The Parts of each Download a Job watches in Fetch.
pub(crate) type Fetching = HashMap<ClientDownloadId, Vec<PartId>>;

/// qBittorrent refreshes its figures about every 1.5 s.
const READ_EVERY: Duration = Duration::from_secs(2);

impl Engine {
    /// Runs for the life of the process; `start` spawns it. Asks nothing while no Live stream
    /// is open, nothing is in Fetch or there is no client.
    pub async fn read_live_progress(&self) {
        let mut streams = self.inner.bus.live_streams();
        let mut fetching = self.inner.fetching.subscribe();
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
                    let reported_at = date::timestamp(date::now_seconds());
                    let stuck = self.inner.stuck.lock().await.clone();
                    let downloads: Vec<DownloadProgress> = read
                        .iter()
                        .filter_map(|download| {
                            let id = &download.client_download_id;
                            let parts = running.get(id)?;
                            let mut progress =
                                DownloadProgress::new(parts.clone(), download, reported_at.clone());
                            progress.stuck = stuck.get(id).cloned();
                            Some(progress)
                        })
                        .collect();
                    if !downloads.is_empty() {
                        self.inner.bus.nudge(Nudge::Downloads { downloads });
                    }
                }
                // Not through `client_said`, which writes: the tick raises the Warning, and
                // pages keep the last report with its age.
                Err(error) => tracing::debug!(%error, "reading running Downloads for open pages"),
            }
            tokio::time::sleep(READ_EVERY).await;
        }
    }
}
