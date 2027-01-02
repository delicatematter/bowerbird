//! Deluge's JSON, and how its states map onto a Download state.

use std::path::PathBuf;

use bowerbird_core::plugin::{
    CHECKING, ClientDownload, ClientDownloadId, DownloadFigures, DownloadState,
};
use serde::Deserialize;

use crate::client_text::printable;

/// One torrent of `core.get_torrents_status`; only the fields Bowerbird reads.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Torrent {
    pub name: String,
    pub state: String,
    /// The words behind the state `Error`; `OK` otherwise.
    pub message: String,
    /// 0 to 100: of a recheck while it runs, else of the files it is to fetch.
    pub progress: f32,
    /// Stays true while a paused torrent is rechecked.
    pub is_finished: bool,
    /// The files it is to fetch; 0 for a magnet without its file list.
    pub total_wanted: u64,
    pub total_remaining: u64,
    pub total_size: u64,
    pub download_payload_rate: u64,
    pub upload_payload_rate: u64,
    /// Seconds; 0 or less when Deluge cannot tell.
    pub eta: i64,
    /// Connected peers that have every piece, and the others.
    pub num_seeds: u32,
    pub num_peers: u32,
    /// Both since the torrent was added, across restarts.
    pub all_time_download: u64,
    pub total_uploaded: u64,
    /// -1 while it has no byte.
    pub ratio: f64,
}

/// The fields [`Torrent`] reads.
pub(crate) const TORRENT_FIELDS: &[&str] = &[
    "name",
    "state",
    "message",
    "progress",
    "is_finished",
    "total_wanted",
    "total_remaining",
    "total_size",
    "download_payload_rate",
    "upload_payload_rate",
    "eta",
    "num_seeds",
    "num_peers",
    "all_time_download",
    "total_uploaded",
    "ratio",
];

/// A torrent's own mark: whose it is.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Labeled {
    pub label: String,
    pub name: String,
}

/// Where a torrent's files are, and what they are.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Contents {
    pub download_location: PathBuf,
    pub files: Vec<FileEntry>,
}

/// The fields [`Contents`] reads.
pub(crate) const CONTENTS_FIELDS: &[&str] = &["download_location", "files"];

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct FileEntry {
    /// Relative, `/`-separated, starting with the torrent's folder if it has one.
    pub path: String,
    pub size: u64,
}

impl Torrent {
    pub fn client_download(self, id: String) -> ClientDownload {
        let (state, message) = self.state();
        let figures = DownloadFigures {
            bytes: Some(self.total_wanted),
            bytes_done: Some(self.total_wanted.saturating_sub(self.total_remaining)),
            total_bytes: Some(self.total_size).filter(|size| *size > 0),
            bytes_per_second: Some(self.download_payload_rate),
            upload_bytes_per_second: Some(self.upload_payload_rate),
            // Of a finished one it is the time to its ratio.
            seconds_left: (u64::try_from(self.eta).ok())
                .filter(|eta| *eta > 0 && state == DownloadState::Downloading),
            seeders: Some(self.num_seeds),
            leechers: Some(self.num_peers),
            bytes_downloaded: Some(self.all_time_download),
            bytes_uploaded: Some(self.total_uploaded),
            ratio: Some(self.ratio.max(0.0)),
            reported_state: Some(self.state),
        };
        ClientDownload {
            client_download_id: ClientDownloadId::new(id),
            name: self.name,
            state,
            progress: self.progress / 100.0,
            message,
            figures,
        }
    }

    /// The state, and what Deluge says beyond it.
    fn state(&self) -> (DownloadState, Option<String>) {
        let word = |state, word: &str| (state, Some(word.to_owned()));
        let finished = self.is_finished && self.progress >= 100.0;
        match self.state.as_str() {
            "Seeding" => (DownloadState::Completed, None),
            "Paused" | "Queued" if finished => (DownloadState::Completed, None),
            "Paused" => (DownloadState::Paused, None),
            "Queued" | "Allocating" => (DownloadState::Queued, None),
            "Checking" => word(DownloadState::Queued, CHECKING),
            // Its files are on their way to another folder.
            "Downloading" | "Moving" => (DownloadState::Downloading, None),
            "Error" => (
                DownloadState::Error,
                printable(self.message.trim()).map(str::to_owned),
            ),
            // A state from a newer Deluge: keep waiting rather than give up on it.
            other => word(DownloadState::Queued, &format!("Deluge state {other}")),
        }
    }
}

/// What a torrent's Tracker last said. Its address carries a private Tracker's passkey, so it
/// is not read.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct TrackerStatus {
    /// `Announce OK`, or `Error: ` and the Tracker's words; empty before the first answer.
    pub tracker_status: String,
    /// Seeders the Tracker last reported; -1 when it has not said.
    pub total_seeds: i64,
}

impl TrackerStatus {
    /// Why the torrent gets no bytes; `None` when its Tracker names no trouble.
    pub fn why_stuck(&self) -> Option<String> {
        if let Some(said) = self.tracker_status.strip_prefix("Error: ") {
            let said = printable(said.trim()).unwrap_or("not working");
            return Some(format!("Tracker: {said}"));
        }
        let unseeded = self.tracker_status == "Announce OK" && self.total_seeds == 0;
        unseeded.then(|| "Tracker: no seeders".to_owned())
    }
}
