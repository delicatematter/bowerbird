use std::fmt;
use std::path::PathBuf;

use futures::future::BoxFuture;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::id::PartId;
use crate::operation::OperationError;
use crate::plugin::FetchedLink;
use crate::release::Release;
use crate::text_enum;

/// Add, status, remove a Download. One value per configured client; category and save
/// path are its own settings.
pub trait DownloadClient: Send + Sync {
    /// Adds what the Release's Indexer fetched; the client never reaches an Indexer.
    /// `invalid_input` refuses the Release; `unavailable` retries. The message becomes the
    /// Refusal's reason, which a person reads beside the Release's name: leave the name out.
    fn add<'a>(
        &'a self,
        release: &'a Release,
        fetched: FetchedLink,
    ) -> BoxFuture<'a, Result<ClientDownloadId, OperationError>>;

    /// `not_found` when the client no longer has it.
    fn status<'a>(
        &'a self,
        id: &'a ClientDownloadId,
    ) -> BoxFuture<'a, Result<DownloadStatus, OperationError>>;

    fn remove<'a>(
        &'a self,
        id: &'a ClientDownloadId,
        files: RemoveFiles,
    ) -> BoxFuture<'a, Result<(), OperationError>>;

    /// Every Download in the client's own category, in one call.
    fn list(&self) -> BoxFuture<'_, Result<Vec<ClientDownload>, OperationError>>;
}

/// One Download as the client lists it. Only these fields: the client's own record can
/// carry a tracker URL with a passkey.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ClientDownload {
    pub client_download_id: ClientDownloadId,
    /// The client's name for it, mostly the Release's.
    pub name: String,
    pub state: DownloadState,
    /// 0.0 to 1.0 by contract, unchecked, as in `DownloadStatus`.
    pub progress: f32,
    pub message: Option<String>,
    pub bytes: Option<u64>,
}

/// The client's own id for a Download, e.g. a torrent's info hash.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct ClientDownloadId(String);

impl ClientDownloadId {
    pub fn new(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ClientDownloadId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DownloadStatus {
    pub state: DownloadState,
    /// 0.0 to 1.0 by contract, unchecked: clients can send NaN or more than 1, so the engine clamps.
    pub progress: f32,
    /// The client's own words, mostly when `failed`.
    pub message: Option<String>,
    /// Empty until the client knows them, e.g. a magnet before its metadata arrives.
    pub files: Vec<DownloadFile>,
    /// `None` where the client does not say.
    #[serde(default)]
    pub bytes: Option<u64>,
    #[serde(default)]
    pub bytes_done: Option<u64>,
    #[serde(default)]
    pub bytes_per_second: Option<u64>,
    /// `None` also when the client cannot tell, e.g. no peers.
    #[serde(default)]
    pub seconds_left: Option<u64>,
    /// Share ratio: bytes uploaded over bytes downloaded.
    #[serde(default)]
    pub ratio: Option<f64>,
}

/// A running Download's latest Download status, without its files: what a page shows
/// without asking the client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DownloadProgress {
    pub client_download_id: ClientDownloadId,
    /// Every Part the Download is for.
    pub part_ids: Vec<PartId>,
    /// `queued` waits in the client's queue; the Parts are `downloading` either way.
    pub state: DownloadState,
    /// 0.0 to 1.0.
    pub progress: f32,
    pub bytes: Option<u64>,
    pub bytes_done: Option<u64>,
    pub bytes_per_second: Option<u64>,
    pub seconds_left: Option<u64>,
    pub message: Option<String>,
    /// RFC 3339, UTC: when the client gave these figures. Pages show them as of then.
    pub reported_at: String,
}

impl DownloadProgress {
    pub fn new(
        client_download_id: ClientDownloadId,
        part_ids: Vec<PartId>,
        status: &DownloadStatus,
        reported_at: String,
    ) -> Self {
        let progress = if status.progress.is_nan() {
            0.0
        } else {
            status.progress.clamp(0.0, 1.0)
        };
        Self {
            client_download_id,
            part_ids,
            state: status.state,
            progress,
            bytes: status.bytes,
            bytes_done: status.bytes_done,
            bytes_per_second: status.bytes_per_second,
            seconds_left: status.seconds_left,
            message: status.message.clone(),
            reported_at,
        }
    }
}

text_enum! {
    pub enum DownloadState ("download state") {
        Queued = "queued",
        Downloading = "downloading",
        Paused = "paused",
        /// Every byte is on disk; it may still be seeding.
        Completed = "completed",
        Failed = "failed",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DownloadFile {
    /// Absolute, as Bowerbird sees it: the client maps its own paths if they differ.
    pub path: PathBuf,
    pub bytes: u64,
}

/// Whether removing a Download also deletes its files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoveFiles {
    Keep,
    Delete,
}
