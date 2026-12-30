use std::fmt;
use std::path::{Path, PathBuf};

use futures::future::BoxFuture;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::id::PartId;
use crate::operation::OperationError;
use crate::plugin::{FetchedLink, TorrentFile};
use crate::release::Release;
use crate::size::Percent;
use crate::text_enum;

text_enum! {
    /// The programs Bowerbird can hand a release to.
    #[derive(Default)]
    pub enum DownloadClientKind ("download client") {
        #[default]
        Qbittorrent = "qbittorrent",
        Transmission = "transmission",
        Deluge = "deluge",
        RTorrent = "rtorrent",
    }
}

impl DownloadClientKind {
    /// As its makers write it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Qbittorrent => "qBittorrent",
            Self::Transmission => "Transmission",
            Self::Deluge => "Deluge",
            Self::RTorrent => "rTorrent",
        }
    }
}

/// Downloads in progress in another client than the one a save chooses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ClientLeft {
    /// The client they are in, and its address, empty when unknown.
    pub client: DownloadClientKind,
    pub address: String,
    /// Those Bowerbird removes there, with their files.
    pub removed: u32,
    /// Those it cannot remove: they stay until a person removes them there.
    pub stays: u32,
    /// Finished ones not in the library yet: they stay too.
    pub finished: u32,
}

/// Add, read, remove a Download. One value per configured client; category and save
/// path are its own settings.
pub trait DownloadClient: Send + Sync {
    fn kind(&self) -> DownloadClientKind;

    /// Where it is: at another address stands another client, with none of its Downloads.
    fn address(&self) -> String;

    /// Adds what the Release's Indexer fetched; the client never reaches an Indexer.
    /// `invalid_input` refuses the Release; `unavailable` retries: a fault on the client's
    /// side, such as an add it would not take, is `unavailable` with Client state `error`.
    /// The message becomes the Refusal's reason, which a person reads beside the Release's
    /// name: leave the name out.
    /// Adding one the client already holds answers its id: a restart between the add and
    /// saving the id adds again.
    /// `folder` is where to save it, as Bowerbird sees it.
    fn add<'a>(
        &'a self,
        release: &'a Release,
        fetched: FetchedLink,
        folder: &'a Path,
    ) -> BoxFuture<'a, Result<ClientDownloadId, OperationError>>;

    /// Adds `torrent` over files already in `folder`, stopped, and has the client check them:
    /// nothing is fetched. Until the check ends it is `queued`; a client may say `paused` for a
    /// moment first. `folder` is as in [`DownloadClient::add`]. One the client already holds in
    /// its category is checked again.
    ///
    /// A client that finds a piece missing may rename the files it checked, so the caller reads
    /// them against the torrent's pieces first ([`crate::TorrentPieces`]).
    fn add_over_files<'a>(
        &'a self,
        release: &'a Release,
        torrent: &'a TorrentFile,
        folder: &'a Path,
    ) -> BoxFuture<'a, Result<ClientDownloadId, OperationError>>;

    /// Has the client check the files of a stopped Download again, as `add_over_files` does.
    fn check_again<'a>(
        &'a self,
        id: &'a ClientDownloadId,
    ) -> BoxFuture<'a, Result<(), OperationError>>;

    /// Why a Partial cross-seed cannot work in this client as it is set now: it saves an unfinished
    /// Download outside the folder it was given. In words that say what to change; `None` when it
    /// can.
    fn refuses_partial(&self) -> BoxFuture<'_, Result<Option<String>, OperationError>> {
        Box::pin(std::future::ready(Ok(None)))
    }

    /// Starts a stopped Download, a whole one to seed. `not_found` when the client no longer has
    /// it.
    fn start<'a>(&'a self, id: &'a ClientDownloadId) -> BoxFuture<'a, Result<(), OperationError>>;

    /// Each id the client can know what `fetched` holds by. The first is the v1 info hash, or the
    /// v2 one cut to 40 characters without one, and names its folder. None: an add refuses it.
    fn ids_of(&self, release: &Release, fetched: &FetchedLink) -> Vec<ClientDownloadId>;

    /// Asked before each `add`: why one into `folder` cannot work. Client state `error` is a fault
    /// of that folder only, and other folders still get theirs.
    fn takes_folder<'a>(&'a self, folder: &'a Path) -> BoxFuture<'a, Result<(), OperationError>>;

    /// Those of `ids` the client still has, in one call: one it no longer has is left out.
    fn downloads<'a>(
        &'a self,
        ids: &'a [ClientDownloadId],
    ) -> BoxFuture<'a, Result<Vec<ClientDownload>, OperationError>>;

    /// The Download's files; empty until the client knows them, e.g. a magnet before its
    /// metadata arrives. `not_found` when the client no longer has it.
    fn files<'a>(
        &'a self,
        id: &'a ClientDownloadId,
    ) -> BoxFuture<'a, Result<DownloadFiles, OperationError>>;

    /// Whether another torrent the client has, in any category, uses a file of the Download's:
    /// removing the Download with its files would take them from it.
    fn shares_files<'a>(
        &'a self,
        id: &'a ClientDownloadId,
    ) -> BoxFuture<'a, Result<bool, OperationError>>;

    fn remove<'a>(
        &'a self,
        id: &'a ClientDownloadId,
        files: RemoveFiles,
    ) -> BoxFuture<'a, Result<(), OperationError>>;

    /// Every Download in the client's own category, in one call.
    fn list(&self) -> BoxFuture<'_, Result<Vec<ClientDownload>, OperationError>>;

    /// Why the Download gets no bytes, in the client's words, such as its Tracker's error;
    /// `None` when the client says nothing is wrong. Asked only of a Stuck Download.
    fn why_stuck<'a>(
        &'a self,
        id: &'a ClientDownloadId,
    ) -> BoxFuture<'a, Result<Option<String>, OperationError>>;

    /// Where the client's own settings save a Download, as Bowerbird sees it. `None` when the
    /// client has none to tell.
    fn default_folder(&self) -> BoxFuture<'_, Result<Option<PathBuf>, OperationError>> {
        Box::pin(std::future::ready(Ok(None)))
    }

    /// The folder another program's downloads go to under its category `name`, as Bowerbird
    /// sees it; `None` when the client has no such category.
    fn category_folder<'a>(
        &'a self,
        _name: &'a str,
    ) -> BoxFuture<'a, Result<Option<PathBuf>, OperationError>> {
        Box::pin(std::future::ready(Ok(None)))
    }
}

/// One download as the client reports it. Only these fields: the client's own record can
/// carry a tracker URL with a passkey. `None` where the client does not say.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ClientDownload {
    pub client_download_id: ClientDownloadId,
    /// The client's name for it, mostly the release's.
    pub name: String,
    pub state: DownloadState,
    /// 0.0 to 1.0 by contract, unchecked: clients can send NaN or more than 1, so the
    /// engine clamps.
    pub progress: f32,
    /// A short word where the client says more than `state`, e.g. `stalled`; pages show it as is.
    pub message: Option<String>,
    #[serde(flatten)]
    pub figures: DownloadFigures,
}

/// What a client reports of a download beyond its state and progress. `None` where it
/// does not say.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DownloadFigures {
    /// The client's own word for the download's state, e.g. qBittorrent's `stalledDL`.
    pub reported_state: Option<String>,
    pub bytes: Option<u64>,
    pub bytes_done: Option<u64>,
    /// The whole torrent, files the client leaves out included.
    pub total_bytes: Option<u64>,
    /// Download speed.
    pub bytes_per_second: Option<u64>,
    pub upload_bytes_per_second: Option<u64>,
    /// `None` also when the client cannot tell, e.g. no peers.
    pub seconds_left: Option<u64>,
    /// Connected peers that have every piece.
    pub seeders: Option<u32>,
    /// Connected peers that lack some piece.
    pub leechers: Option<u32>,
    /// Since the client added it, across its restarts.
    pub bytes_downloaded: Option<u64>,
    /// Since the client added it, across its restarts.
    pub bytes_uploaded: Option<u64>,
    /// Share ratio: bytes uploaded over bytes downloaded.
    pub ratio: Option<f64>,
}

impl DownloadFigures {
    /// Whether at least `share` of the whole torrent is downloaded. False while its size is
    /// unknown, as for a magnet without its file list. `bytes_downloaded` counts too: a
    /// recheck may lower `bytes_done`, not what the Tracker counted.
    pub fn is_past(&self, share: Percent) -> bool {
        let whole = self.total_bytes.or(self.bytes).unwrap_or(0);
        let done = self.bytes_done.max(self.bytes_downloaded).unwrap_or(0);
        whole > 0 && done as f64 * 100.0 >= share.value() * whole as f64
    }
}

/// The client's own id for a download, e.g. a torrent's info hash.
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

/// A running download as its client last reported it, without its files, with the parts
/// it is for: what a page shows without asking the client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DownloadProgress {
    pub client_download_id: ClientDownloadId,
    /// Every part the download is for.
    pub part_ids: Vec<PartId>,
    /// `queued` waits in the client's queue; the parts are `downloading` either way.
    pub state: DownloadState,
    /// 0.0 to 1.0.
    pub progress: f32,
    pub message: Option<String>,
    #[serde(flatten)]
    pub figures: DownloadFigures,
    /// RFC 3339, UTC: when the client first gave these figures. Pages show them as of
    /// then.
    pub reported_at: String,
    /// Downloading without progress for a while.
    #[serde(default)]
    pub stuck: Option<Stuck>,
    /// The day it is measured over for `downloads.stuck_after`. Absent while the client does
    /// not say it downloads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slow: Option<Slow>,
    /// No part it is for is wanted any more: its job lets go of it at the worker's next round.
    #[serde(default)]
    pub stopping: bool,
}

text_enum! {
    pub enum StuckKind ("stuck kind") {
        /// Not a byte yet.
        NotStarted = "not_started",
        /// No progress since its last bytes.
        Stalled = "stalled",
    }
}

/// A download the client says is downloading that has made no progress, or less than
/// `downloads.least_daily_progress` for `downloads.stuck_after`, since `since`.
/// Time queued or paused in the client does not count.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Stuck {
    pub kind: StuckKind,
    /// RFC 3339, UTC.
    pub since: String,
    /// Why, in the download client's words, such as its tracker's error.
    #[serde(default)]
    pub reason: Option<String>,
}

/// How long a download gains less than `downloads.least_daily_progress`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Slow {
    /// RFC 3339, UTC: when it last gained that much.
    pub since: String,
    /// RFC 3339, UTC: when the day measured now began.
    pub day_from: String,
    /// How far it was then: bytes, or millionths of a download whose client gives no bytes.
    pub day_done: u64,
}

impl DownloadProgress {
    pub fn new(part_ids: Vec<PartId>, download: &ClientDownload, reported_at: String) -> Self {
        let progress = if download.progress.is_nan() {
            0.0
        } else {
            download.progress.clamp(0.0, 1.0)
        };
        Self {
            client_download_id: download.client_download_id.clone(),
            part_ids,
            state: download.state,
            progress,
            message: download.message.clone(),
            figures: download.figures.clone(),
            reported_at,
            stuck: None,
            slow: None,
            stopping: false,
        }
    }

    /// The same figures for the same Parts, whenever reported.
    pub fn same_as(&self, other: &Self) -> bool {
        self.client_download_id == other.client_download_id
            && self.part_ids == other.part_ids
            && self.state == other.state
            && self.progress == other.progress
            && self.message == other.message
            && self.figures == other.figures
            && self.stuck == other.stuck
            && self.slow == other.slow
    }
}

text_enum! {
    /// Where the download client stands.
    pub enum ClientState ("client state") {
        /// None configured, or its password Secret is not set: nothing was asked.
        Off = "off",
        /// It answered.
        Ready = "ready",
        /// Any other `unavailable`: no answer, an error status, or an answer Bowerbird
        /// cannot read.
        Down = "down",
        /// It refused the login: a wrong username, password or API key, or a ban.
        Refused = "refused",
        /// It answers but fails at its own work: it would not add a Release, or stopped a
        /// Download on its own error, such as a full disk.
        Error = "error",
    }
}

impl ClientState {
    /// What a failed call says of the client.
    pub fn of(error: &OperationError) -> Self {
        error.client_state.unwrap_or(Self::Down)
    }
}

text_enum! {
    pub enum DownloadState ("download state") {
        Queued = "queued",
        Downloading = "downloading",
        Paused = "paused",
        /// Every byte is on disk; it may still be seeding.
        Completed = "completed",
        /// The client stopped it on its own error, such as a full disk, a save path it
        /// cannot write or its files gone. Not the Release's fault: it waits for a person.
        Error = "error",
    }
}

/// The `message` of a Download whose files the client checks, a finished one's included.
pub const CHECKING: &str = "checking";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DownloadFile {
    /// Absolute, as Bowerbird sees it: the client maps its own paths if they differ.
    pub path: PathBuf,
    pub bytes: u64,
}

/// A Download's files and the folder the client saved them under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadFiles {
    /// Other Downloads' files lie under it too.
    pub save_path: PathBuf,
    pub files: Vec<DownloadFile>,
}

/// Whether removing a Download also deletes its files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoveFiles {
    Keep,
    Delete,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Part's `download` written before the figures beyond speed and seconds left.
    #[test]
    fn a_stored_progress_without_the_newer_figures_reads() {
        let stored = r#"{"client_download_id":"abc","part_ids":["part_0123456789abcdefg"],"state":"downloading",
            "progress":0.5,"bytes":100,"bytes_done":50,"bytes_per_second":10,
            "seconds_left":5,"message":null,"reported_at":"2026-12-13T03:43:47Z"}"#;
        let progress: DownloadProgress = serde_json::from_str(stored).unwrap();
        assert_eq!(progress.figures.bytes_done, Some(50));
        assert_eq!(progress.figures.seeders, None);
        assert_eq!(progress.figures.reported_state, None);
        assert_eq!(progress.stuck, None);
    }
}
