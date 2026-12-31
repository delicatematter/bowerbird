//! Each Download is saved in a folder of its own, `<download folder>/<info hash>`: two torrents
//! that name the same file then never write one. The hash is the v1 one, or the v2 one cut to 40
//! characters for a torrent with no other. One added by an older build stays where it is: the
//! client says where that is.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::plugin::{ClientDownloadId, DownloadClient, FetchedLink};
use bowerbird_core::{InfoHash, OperationError, Release, blocking, confined};
use tokio::time::Instant;

use crate::engine::Engine;

/// How long a removed Download's folder is tried again: a client answers before it deletes the
/// files.
const DELETED_WITHIN: Duration = Duration::from_secs(3_600);

/// The download folder that holds `save_path`, when that is a Download's own folder.
pub(crate) fn holder_of(save_path: &Path) -> Option<&Path> {
    let name = save_path.file_name()?.to_str()?;
    name.parse::<InfoHash>().ok().and(save_path.parent())
}

/// Each id the client can know what `fetched` holds by.
pub(crate) async fn ids_of(
    client: &Arc<dyn DownloadClient>,
    release: &Release,
    fetched: &FetchedLink,
) -> Result<Vec<ClientDownloadId>, OperationError> {
    let (client, release, fetched) = (Arc::clone(client), release.clone(), fetched.clone());
    // Hashes a torrent file: CPU work.
    blocking(move || client.ids_of(&release, &fetched)).await
}

impl Engine {
    /// Where the client saves the Download, `id` the first of its ids.
    pub(crate) async fn own_folder(
        &self,
        id: Option<&ClientDownloadId>,
        download_folder: PathBuf,
    ) -> PathBuf {
        // No client adds a link without a hash, so nothing is saved then.
        let Some(id) = id else {
            return download_folder;
        };
        let own = download_folder.join(id.as_str());
        self.inner.left_folders.lock().await.remove(&own);
        own
    }

    /// The Download saved there is gone from the client, or was never added.
    pub(crate) async fn left_folder(&self, save_path: PathBuf) {
        if holder_of(&save_path).is_some() {
            let mut left = self.inner.left_folders.lock().await;
            left.insert(save_path, Instant::now());
        }
    }

    /// A person took the Download `id` out of the client, which no longer says where it was
    /// saved: its folder is looked for in every download folder set now. A hybrid torrent's is
    /// not found in qBittorrent, whose id for it is not the v1 hash that names the folder.
    pub(crate) async fn left_by_hand(&self, id: &ClientDownloadId) {
        let Some(library) = self.inner.library_config.library() else {
            return;
        };
        for media_path in &library.media_paths {
            if let Some(folder) = media_path.own_download_folder() {
                self.left_folder(folder.join(id.as_str())).await;
            }
        }
    }

    /// Removes each folder left, once nothing is in it.
    pub(crate) async fn remove_left_folders(&self) {
        // Held to the end: an add into one waits.
        let mut left = self.inner.left_folders.lock().await;
        if left.is_empty() {
            return;
        }
        let folders: Vec<PathBuf> = left.keys().cloned().collect();
        let removed = blocking(move || {
            let gone = |folder: &PathBuf| {
                if let Some(holder) = holder_of(folder) {
                    confined::remove_empty_dirs(holder, folder);
                }
                !folder.exists()
            };
            folders.into_iter().filter(gone).collect::<Vec<_>>()
        });
        let removed = removed.await.unwrap_or_default();
        left.retain(|folder, since| !removed.contains(folder) && since.elapsed() < DELETED_WITHIN);
    }
}
