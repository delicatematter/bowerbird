//! Another download client is chosen, or it has another address. A Download in progress is removed
//! from the client it is in, with its files, before its Release is fetched again: two clients
//! writing the same folder spoil each other's files. A finished one stays where it is.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::plugin::{
    CHECKING, ClientDownload, ClientDownloadId, ClientLeft, DownloadClient, DownloadClientKind,
    DownloadFiles, DownloadState, FetchedLink, RemoveFiles,
};
use bowerbird_core::{ErrorKind, OperationError, Release, blocking};
use bowerbird_library::guard;
use tokio::time::Instant;

use crate::engine::Engine;
use crate::job::{self, Hold, JobRow, Stage, StepOutcome};
use crate::plugins::FormerClient;

/// How long a client chosen before is not asked again once it did not answer.
const SILENT_FOR: Duration = Duration::from_secs(60);

/// A client in a container on a Mac sees a folder for up to 25 ms after it is deleted outside. Deluge
/// then does not make it again, and ends in error.
const SEEN_LATE: Duration = Duration::from_millis(250);

/// How long to wait after each look for what a client removes: 5 seconds in all.
fn waits() -> impl Iterator<Item = Duration> {
    (0..9).map(|look| Duration::from_millis(10 << look))
}

/// Where a Download stands in a client chosen before.
enum Standing {
    Gone,
    Finished,
    InProgress(RemoveFiles),
    /// Why Bowerbird cannot remove it.
    Stays(String),
}

/// What became of the Download a Job leaves in the client chosen before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Left {
    Removed,
    Finished,
    Stays,
}

impl Left {
    pub(crate) fn outcome(self) -> StepOutcome {
        match self {
            Self::Removed | Self::Finished => StepOutcome::Ok,
            Self::Stays => StepOutcome::Failed,
        }
    }

    pub(crate) fn words(self, client: DownloadClientKind) -> String {
        let client = client.name();
        match self {
            Self::Removed => format!("client changed: removed from {client}"),
            Self::Finished => format!("client changed: finished in {client}, left there"),
            Self::Stays => format!("client changed: still in {client}, remove it there"),
        }
    }
}

impl Engine {
    /// What a save that chooses the client `kind` at `address` does to the Downloads in progress
    /// in any other. Removes nothing.
    pub async fn left_behind(
        &self,
        kind: DownloadClientKind,
        address: &str,
        former: &FormerClient,
    ) -> Result<Vec<ClientLeft>, OperationError> {
        let running = self.inner.store.call(|c| job::running(c)).await?;
        type At = (DownloadClientKind, Option<String>);
        let mut clients: Vec<(At, Vec<ClientDownloadId>)> = Vec::new();
        // On their way into the Library.
        let mut placing = HashSet::new();
        for row in running {
            let elsewhere = !row.is_in(kind, address);
            let Some(id) = row.job.client_download_id.filter(|_| elsewhere) else {
                continue;
            };
            if row.job.stage != Stage::Fetch {
                placing.insert(id.clone());
            }
            let of = (row.client, row.client_address);
            match clients.iter_mut().find(|(client, _)| *client == of) {
                Some((_, ids)) if ids.contains(&id) => {}
                Some((_, ids)) => ids.push(id),
                None => clients.push((of, vec![id])),
            }
        }
        let mut left = Vec::new();
        for ((client, address), ids) in clients {
            let standing = match former(client, address.as_deref()) {
                Some(client) => self.standing(client.as_ref(), &ids).await.ok(),
                None => None,
            };
            let (mut removed, mut stays, mut finished) = (0_u32, 0_u32, 0_u32);
            for id in &ids {
                match standing.as_ref().map(|all| all.get(id)) {
                    _ if placing.contains(id) => finished += 1,
                    Some(Some(Standing::InProgress(_))) => removed += 1,
                    Some(Some(Standing::Finished)) => finished += 1,
                    Some(Some(Standing::Gone)) => {}
                    Some(Some(Standing::Stays(_)) | None) | None => stays += 1,
                }
            }
            if removed + stays + finished > 0 {
                left.push(ClientLeft {
                    client,
                    address: address.unwrap_or_default(),
                    removed,
                    stays,
                    finished,
                });
            }
        }
        Ok(left)
    }

    async fn standing(
        &self,
        client: &dyn DownloadClient,
        ids: &[ClientDownloadId],
    ) -> Result<HashMap<ClientDownloadId, Standing>, OperationError> {
        let there: HashMap<ClientDownloadId, ClientDownload> = (client.downloads(ids).await?)
            .into_iter()
            .map(|download| (download.client_download_id.clone(), download))
            .collect();
        let ours: HashSet<ClientDownloadId> = (client.list().await?.into_iter())
            .map(|download| download.client_download_id)
            .collect();
        let mut standing = HashMap::new();
        for id in ids {
            let at = match there.get(id) {
                None => Standing::Gone,
                Some(download) if is_finished(download) => Standing::Finished,
                Some(_) if !ours.contains(id) => {
                    Standing::Stays("it is not under Bowerbird's category".to_owned())
                }
                // It can be a finished one, at any progress.
                Some(download) if download.message.as_deref() == Some(CHECKING) => {
                    Standing::Stays("the client checks its files".to_owned())
                }
                Some(download) => match self.keeps(client.files(id).await).await? {
                    None => Standing::InProgress(RemoveFiles::Delete),
                    // Not a byte yet: there is no file to find.
                    Some(_) if has_nothing(download) => Standing::InProgress(RemoveFiles::Keep),
                    Some(reason) => Standing::Stays(reason),
                },
            };
            standing.insert(id.clone(), at);
        }
        Ok(standing)
    }

    /// Removes the Job's Download from the client it is in, one chosen before, if it is in
    /// progress there. Asked once: with no answer it stays.
    pub(crate) async fn leave_client(&self, running: &JobRow) -> Left {
        let Some(id) = &running.job.client_download_id else {
            return Left::Removed;
        };
        if running.job.stage != Stage::Fetch {
            return Left::Finished;
        }
        match self.remove_left(running, id).await {
            Ok(left) => left,
            Err(reason) => {
                tracing::warn!(job_id = %running.job.id, client = %running.client, %reason,
                    "a download stays in the client chosen before");
                Left::Stays
            }
        }
    }

    async fn remove_left(&self, running: &JobRow, id: &ClientDownloadId) -> Result<Left, String> {
        // Another Job let go of it first, and has it in the client chosen now: at a new address
        // that can be the same one.
        let rows = (self.inner.store.call(|c| job::running(c)).await).map_err(|e| e.to_string())?;
        let now = (self.inner.plugins.download_client)();
        if let Some(now) = now
            && (rows.iter()).any(|row| {
                row.job.id != running.job.id
                    && row.job.client_download_id.as_ref() == Some(id)
                    && row.is_in(now.kind(), &now.address())
            })
        {
            return Ok(Left::Removed);
        }
        let (kind, address) = (running.client, running.client_address.clone());
        let mut silent = self.inner.former_silent.lock().await;
        if let Some((silent, at, since)) = silent.as_ref()
            && (*silent, at) == (kind, &address)
            && since.elapsed() < SILENT_FOR
        {
            return Err("it did not answer".to_owned());
        }
        let client = (self.inner.plugins.former_client)(kind, address.as_deref())
            .ok_or("it has no address")?;
        let standing = match self
            .standing(client.as_ref(), std::slice::from_ref(id))
            .await
        {
            Ok(mut standing) => standing.remove(id),
            Err(error) => {
                *silent = Some((kind, address, Instant::now()));
                return Err(error.message);
            }
        };
        match standing {
            Some(Standing::InProgress(mut files)) => {
                if files == RemoveFiles::Delete && self.shared(client.as_ref(), id).await.is_some()
                {
                    files = RemoveFiles::Keep;
                }
                let deleted = match files {
                    RemoveFiles::Delete => client.files(id).await.ok(),
                    RemoveFiles::Keep => None,
                };
                match client.remove(id, files).await {
                    Ok(()) => {
                        if let Some(deleted) = deleted {
                            until_deleted(id, deleted).await;
                        }
                        Ok(Left::Removed)
                    }
                    Err(error) if error.kind == ErrorKind::NotFound => Ok(Left::Removed),
                    Err(error) => Err(error.message),
                }
            }
            Some(Standing::Finished) => Ok(Left::Finished),
            Some(Standing::Stays(reason)) => Err(reason),
            Some(Standing::Gone) | None => Ok(Left::Removed),
        }
    }

    /// Takes the client's own Download of `fetched` out of it when no Job holds it, such as one
    /// that stayed there while another client was chosen. What it says of its files is old: added
    /// again, the client checks them. The files stay, as another client can have them too.
    pub(crate) async fn clear_given_up(
        &self,
        client: &Arc<dyn DownloadClient>,
        release: &Release,
        fetched: &FetchedLink,
    ) -> Result<(), OperationError> {
        let ids = {
            let (client, release, fetched) = (Arc::clone(client), release.clone(), fetched.clone());
            // Hashes a torrent file: CPU work.
            blocking(move || client.ids_of(&release, &fetched)).await?
        };
        let there = client.downloads(&ids).await?;
        if there.is_empty() {
            return Ok(());
        }
        let ours = client.list().await?;
        for id in ids {
            // One of another program is the add's to refuse.
            if !ours.iter().any(|one| one.client_download_id == id)
                || self.is_held(client.kind(), &id).await?
            {
                continue;
            }
            tracing::info!(%id, "removing a download no job holds, to add it again");
            match client.remove(&id, RemoveFiles::Keep).await {
                Err(error) if error.kind != ErrorKind::NotFound => return Err(error),
                _ => {}
            }
            for wait in waits() {
                if (client.downloads(std::slice::from_ref(&id)).await?).is_empty() {
                    break;
                }
                tokio::time::sleep(wait).await;
            }
        }
        Ok(())
    }

    /// Whether a Job runs with the Download `id` in the client `kind`, placed from it or seeds it
    /// out.
    async fn is_held(
        &self,
        kind: DownloadClientKind,
        id: &ClientDownloadId,
    ) -> Result<bool, OperationError> {
        let id = id.clone();
        let holders = (self.inner.store)
            .call(move |c| job::download_holders(c, &id))
            .await?;
        Ok(holders.iter().any(|holder| match holder.hold {
            Hold::Own => holder.client == kind,
            Hold::SeedingOut(_) => !holder.removal_unanswered,
        }))
    }
}

/// A client answers a removal before it deletes the files. Another one given the Release by then
/// starts on files about to go, and ends in error.
async fn until_deleted(id: &ClientDownloadId, files: DownloadFiles) {
    let files: Arc<[PathBuf]> = files.files.into_iter().map(|file| file.path).collect();
    for wait in waits() {
        let looked = files.clone();
        let there = move || looked.iter().any(|file| guard::on_disk(file).is_ok());
        if !blocking(there).await.unwrap_or(false) {
            tokio::time::sleep(SEEN_LATE).await;
            return;
        }
        tokio::time::sleep(wait).await;
    }
    tracing::warn!(%id, "the files of a removed download are still there");
}

fn is_finished(download: &ClientDownload) -> bool {
    match download.state {
        DownloadState::Completed => true,
        // Deluge says 100% of one in error.
        DownloadState::Error => false,
        _ => download.progress >= 1.0,
    }
}

/// The client has not a byte of it.
pub(crate) fn has_nothing(download: &ClientDownload) -> bool {
    download.progress <= 0.0 && download.figures.bytes_done.unwrap_or(0) == 0
}
