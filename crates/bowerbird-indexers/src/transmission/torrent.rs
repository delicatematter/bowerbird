//! Transmission's JSON, and how its states map onto a Download state.

use std::path::PathBuf;

use bowerbird_core::plugin::{ClientDownload, ClientDownloadId, DownloadFigures, DownloadState};
use serde::Deserialize;

/// One entry of `torrent-get`; only the fields Bowerbird reads.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Torrent {
    pub hash_string: String,
    pub name: String,
    pub status: i64,
    /// 3 is Transmission's own fault, such as a full disk; 1 and 2 are a Tracker's.
    pub error: i64,
    pub error_string: String,
    /// Of the files it is to fetch; 0 for a magnet without its file list.
    pub percent_done: f32,
    /// Below 1 for a magnet without its file list.
    pub metadata_percent_complete: f64,
    /// The files it is to fetch.
    pub size_when_done: u64,
    pub total_size: u64,
    pub left_until_done: u64,
    pub rate_download: u64,
    pub rate_upload: u64,
    /// Seconds; negative when Transmission cannot tell.
    pub eta: i64,
    pub is_stalled: bool,
    pub peers: Vec<Peer>,
    /// Both since the torrent was added, across restarts.
    pub downloaded_ever: u64,
    pub uploaded_ever: u64,
    /// -1 with nothing to divide, -2 for infinity.
    pub upload_ratio: f64,
}

/// The fields [`Torrent`] reads.
pub(crate) const TORRENT_FIELDS: &[&str] = &[
    "hashString",
    "name",
    "status",
    "error",
    "errorString",
    "percentDone",
    "metadataPercentComplete",
    "sizeWhenDone",
    "totalSize",
    "leftUntilDone",
    "rateDownload",
    "rateUpload",
    "eta",
    "isStalled",
    "peers",
    "downloadedEver",
    "uploadedEver",
    "uploadRatio",
];

/// A connected peer.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Peer {
    /// 1 when it has every piece.
    pub progress: f64,
}

/// A torrent's own mark: which it is, and whose.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Labeled {
    pub hash_string: String,
    pub labels: Vec<String>,
}

/// Where a torrent's files are, and what they are.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Contents {
    pub hash_string: String,
    /// Where it is saved once finished.
    pub download_dir: PathBuf,
    pub status: i64,
    pub left_until_done: u64,
    pub metadata_percent_complete: f64,
    pub files: Vec<FileEntry>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct FileEntry {
    /// Relative, `/`-separated, starting with the torrent's folder if it has one.
    pub name: String,
    pub length: u64,
}

/// The fields [`Contents`] reads.
pub(crate) const CONTENTS_FIELDS: &[&str] = &[
    "hashString",
    "downloadDir",
    "status",
    "leftUntilDone",
    "metadataPercentComplete",
    "files",
];

impl Contents {
    pub fn finished(&self) -> bool {
        finished(
            self.status,
            self.metadata_percent_complete,
            self.left_until_done,
        )
    }
}

/// Whether every byte is there and the files are where they stay. Transmission moves them out
/// of its incomplete folder in the one step that takes it from downloading (4) to seeding (5, 6);
/// nothing left while it still says 4 is before that step.
fn finished(status: i64, metadata: f64, left: u64) -> bool {
    matches!(status, 5 | 6) || (status == 0 && metadata >= 1.0 && left == 0)
}

/// The ratio Bowerbird reports for infinity, qBittorrent's own top.
const MAX_RATIO: f64 = 9999.0;

impl Torrent {
    pub fn client_download(self) -> ClientDownload {
        let (state, message) = self.state();
        let seeders = self.peers.iter().filter(|peer| peer.progress >= 1.0);
        let seeders = u32::try_from(seeders.count()).ok();
        let peers = u32::try_from(self.peers.len()).ok();
        let figures = DownloadFigures {
            reported_state: Some(status_word(self.status)),
            bytes: Some(self.size_when_done),
            bytes_done: Some(self.size_when_done.saturating_sub(self.left_until_done)),
            total_bytes: Some(self.total_size).filter(|size| *size > 0),
            bytes_per_second: Some(self.rate_download),
            upload_bytes_per_second: Some(self.rate_upload),
            seconds_left: u64::try_from(self.eta).ok(),
            seeders,
            leechers: (peers.zip(seeders)).map(|(peers, seeders)| peers - seeders),
            bytes_downloaded: Some(self.downloaded_ever),
            bytes_uploaded: Some(self.uploaded_ever),
            ratio: match self.upload_ratio {
                ratio if ratio >= 0.0 => Some(ratio.min(MAX_RATIO)),
                ratio if ratio <= -2.0 => Some(MAX_RATIO),
                _ => Some(0.0),
            },
        };
        ClientDownload {
            client_download_id: ClientDownloadId::new(self.hash_string),
            name: self.name,
            state,
            progress: self.percent_done,
            message,
            figures,
        }
    }

    /// The state, and what Transmission says beyond it.
    fn state(&self) -> (DownloadState, Option<String>) {
        if self.error == 3 {
            // Its own words, such as `No space left on device`.
            let said = self.error_string.trim();
            return (DownloadState::Error, printable(said).map(str::to_owned));
        }
        let word = |state, word: &str| (state, Some(word.to_owned()));
        let left = self.left_until_done;
        match self.status {
            status if finished(status, self.metadata_percent_complete, left) => {
                (DownloadState::Completed, None)
            }
            0 => (DownloadState::Paused, None),
            1 | 2 => word(DownloadState::Queued, "checking"),
            3 => (DownloadState::Queued, None),
            4 if self.is_stalled => word(DownloadState::Downloading, "stalled"),
            4 => (DownloadState::Downloading, None),
            // A state from a newer Transmission: keep waiting rather than give up on it.
            other => word(
                DownloadState::Queued,
                &format!("Transmission state {other}"),
            ),
        }
    }
}

/// The words its documents use for `status`.
fn status_word(status: i64) -> String {
    let word = match status {
        0 => "stopped",
        1 => "queued to verify",
        2 => "verifying",
        3 => "queued to download",
        4 => "downloading",
        5 => "queued to seed",
        6 => "seeding",
        other => return other.to_string(),
    };
    word.to_owned()
}

/// `said`, unless it is empty or quotes a URL, which could carry a passkey.
fn printable(said: &str) -> Option<&str> {
    (!said.is_empty() && !said.contains("://")).then_some(said)
}

/// One Tracker of a torrent. Its address carries a private Tracker's passkey, so it is not read.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TrackerStats {
    pub has_announced: bool,
    pub last_announce_succeeded: bool,
    pub last_announce_result: String,
    pub last_announce_timed_out: bool,
    /// Seeders the Tracker last reported; -1 when it has not said.
    pub seeder_count: i64,
}

/// Why a torrent gets no bytes, from its Trackers: the first one failing with its own message,
/// or, when every one answering reports no seeder, that. One not asked yet says nothing.
pub(crate) fn why_stuck(trackers: &[TrackerStats]) -> Option<String> {
    let asked = || trackers.iter().filter(|tracker| tracker.has_announced);
    let answering: Vec<&TrackerStats> = asked()
        .filter(|tracker| tracker.last_announce_succeeded)
        .collect();
    if !answering.is_empty() {
        let no_seeder = answering.iter().all(|tracker| tracker.seeder_count <= 0)
            && answering.iter().any(|tracker| tracker.seeder_count == 0);
        return no_seeder.then(|| "Tracker: no seeders".to_owned());
    }
    let failing = asked().next()?;
    let said = printable(failing.last_announce_result.trim()).unwrap_or(
        match failing.last_announce_timed_out {
            true => "unreachable",
            false => "not working",
        },
    );
    Some(format!("Tracker: {said}"))
}
