//! Another download client is chosen, or it has another address. The Downloads in progress are
//! lost: each is taken out of the client it is in, and its Release is fetched again a round later.
//! A finished one stays where it is.

use std::collections::{HashMap, HashSet};

use bowerbird_core::id::JobId;
use bowerbird_core::plugin::{
    CHECKING, ClientDownload, ClientDownloadId, DownloadClient, DownloadClientKind, DownloadState,
    RemoveFiles,
};
use bowerbird_core::{ErrorKind, OperationError};

use crate::engine::Engine;
use crate::job::{self, JobRow, Stage};

impl Engine {
    /// How many Downloads in progress a save that chooses the client `kind` at `address` loses.
    /// Asks no client.
    pub async fn lost_downloads(
        &self,
        kind: DownloadClientKind,
        address: &str,
    ) -> Result<u32, OperationError> {
        let running = self.inner.store.call(|c| job::running(c)).await?;
        let lost: HashSet<ClientDownloadId> = (running.into_iter())
            .filter(|row| row.job.stage == Stage::Fetch && !row.is_in(kind, address))
            .filter_map(|row| row.job.client_download_id)
            .collect();
        Ok(u32::try_from(lost.len()).unwrap_or(u32::MAX))
    }

    /// Another client is chosen than the one the Job's Download is in, or it has another
    /// address.
    pub(crate) fn client_switched(&self, running: &JobRow) -> bool {
        running.job.client_download_id.is_some()
            && (self.inner.plugins.download_client)()
                .is_some_and(|client| !running.is_in(client.kind(), &client.address()))
    }

    /// The Jobs whose Download is in another client than the one chosen now. Each such client is
    /// asked once, and what is unfinished is taken out of it: two clients writing the same folder
    /// spoil each other's files. With no answer it stays there.
    pub(crate) async fn leave_clients(&self, running: &[JobRow]) -> HashSet<JobId> {
        type At = (DownloadClientKind, Option<String>);
        let mut left = HashSet::new();
        let mut clients: HashMap<At, HashSet<ClientDownloadId>> = HashMap::new();
        for row in running.iter().filter(|row| self.client_switched(row)) {
            left.insert(row.job.id.clone());
            // Past Fetch it is finished.
            if let Some(id) = &row.job.client_download_id
                && row.job.stage == Stage::Fetch
            {
                let of = (row.client, row.client_address.clone());
                clients.entry(of).or_default().insert(id.clone());
            }
        }
        for ((kind, address), ids) in clients {
            let Some(client) = (self.inner.plugins.former_client)(kind, address.as_deref()) else {
                continue;
            };
            if let Err(error) = self.remove_unfinished(client.as_ref(), &ids).await {
                tracing::warn!(client = %kind, %error,
                    "downloads in progress stay in the client chosen before");
            }
        }
        left
    }

    async fn remove_unfinished(
        &self,
        client: &dyn DownloadClient,
        ids: &HashSet<ClientDownloadId>,
    ) -> Result<(), OperationError> {
        // Only its own: a person can have moved one to another category.
        for download in client.list().await? {
            let id = &download.client_download_id;
            if !ids.contains(id) || may_be_finished(&download) {
                continue;
            }
            let there = client.files(id).await;
            let save_path = (there.as_ref().ok()).map(|files| files.save_path.clone());
            let files = match self.keeps(there).await? {
                None if self.shared(client, id).await.is_none() => RemoveFiles::Delete,
                _ => RemoveFiles::Keep,
            };
            match client.remove(id, files).await {
                Err(error) if error.kind == ErrorKind::Unavailable => return Err(error),
                Err(error) => {
                    tracing::warn!(%id, %error, "removing a download from its old client")
                }
                Ok(()) => {
                    if let Some(save_path) = save_path {
                        self.left_folder(save_path).await;
                    }
                }
            }
        }
        Ok(())
    }
}

fn may_be_finished(download: &ClientDownload) -> bool {
    match download.state {
        DownloadState::Completed => true,
        // Deluge says 100% of one in error.
        DownloadState::Error => false,
        // One whose files it checks can be a finished one, at any progress.
        _ => download.progress >= 1.0 || download.message.as_deref() == Some(CHECKING),
    }
}
