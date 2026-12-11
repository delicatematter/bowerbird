use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::plugin::{ClientDownloadId, DownloadState};
use bowerbird_core::{
    CallContext, ErrorKind, NoInput, Operation, OperationError, Registry, RegistryError,
};
use schemars::JsonSchema;
use serde::Serialize;

use crate::qbittorrent::Qbittorrent;
use crate::torrent::download_state;

/// `client` is `None` when the `qbittorrent` section has no `url`; the operation then says so.
pub fn register(
    registry: &mut Registry,
    client: Option<Arc<Qbittorrent>>,
) -> Result<(), RegistryError> {
    registry.register(QbittorrentList { client })?;
    Ok(())
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct QbittorrentListOutput {
    pub downloads: Vec<QbittorrentDownload>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct QbittorrentDownload {
    pub client_download_id: ClientDownloadId,
    pub name: String,
    pub state: DownloadState,
    pub progress: f32,
    pub message: Option<String>,
    pub bytes: u64,
    /// The torrent's folder, or its file when it has one; as Bowerbird sees it.
    pub content_path: PathBuf,
}

pub struct QbittorrentList {
    client: Option<Arc<Qbittorrent>>,
}

impl Operation for QbittorrentList {
    const NAME: &'static str = "qbittorrent_list";
    const DESCRIPTION: &'static str =
        "List the torrents qBittorrent holds in Bowerbird's category.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = QbittorrentListOutput;

    async fn call(
        &self,
        _: CallContext,
        _: NoInput,
    ) -> Result<QbittorrentListOutput, OperationError> {
        let Some(client) = &self.client else {
            return Err(OperationError::new(
                ErrorKind::Unavailable,
                "qBittorrent is not configured",
            )
            .with_hint("set qbittorrent.url, and qbittorrent.login if it asks for one"));
        };
        let downloads = client
            .list()
            .await?
            .into_iter()
            .map(|torrent| {
                let (state, message) = download_state(&torrent.state);
                QbittorrentDownload {
                    content_path: client.map_path(&torrent.content_path),
                    client_download_id: ClientDownloadId::new(torrent.hash),
                    name: torrent.name,
                    state,
                    progress: torrent.progress,
                    message,
                    bytes: torrent.size,
                }
            })
            .collect();
        Ok(QbittorrentListOutput { downloads })
    }
}
