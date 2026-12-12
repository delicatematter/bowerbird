//! qBittorrent's JSON, and how its states map onto a Download state.

use std::path::{Path, PathBuf};

use bowerbird_core::plugin::DownloadState;
use serde::Deserialize;

/// One entry of `/api/v2/torrents/info`; only the fields Bowerbird reads.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct TorrentInfo {
    pub hash: String,
    pub name: String,
    pub state: String,
    pub progress: f32,
    pub size: u64,
    #[serde(default)]
    pub amount_left: Option<u64>,
    #[serde(default)]
    pub dlspeed: Option<u64>,
    /// Seconds; [`NO_ETA`] when qBittorrent cannot tell.
    #[serde(default)]
    pub eta: Option<u64>,
    #[serde(default)]
    pub ratio: Option<f64>,
    pub save_path: PathBuf,
    #[serde(default)]
    pub category: String,
    /// Where an unfinished torrent sits when the incomplete folder is on; empty otherwise.
    /// Missing before Web API 2.8.4.
    #[serde(default)]
    pub download_path: PathBuf,
    /// Missing before Web API 2.6.1.
    #[serde(default)]
    pub content_path: PathBuf,
}

/// qBittorrent's "infinity": 100 days.
pub(crate) const NO_ETA: u64 = 8_640_000;

impl TorrentInfo {
    /// What `/torrents/files` names are relative to right now.
    pub fn files_root(&self) -> &Path {
        let unfinished = self.progress < 1.0;
        if unfinished && !self.download_path.as_os_str().is_empty() {
            &self.download_path
        } else {
            &self.save_path
        }
    }
}

/// One entry of `/api/v2/torrents/files`.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct TorrentContentEntry {
    /// Relative, `/`-separated, starting with the torrent's folder if it has one.
    pub name: String,
    pub size: u64,
}

/// The state, and a message when qBittorrent's own word says more than ours.
pub(crate) fn download_state(state: &str) -> (DownloadState, Option<String>) {
    let mapped = match state {
        // Every byte is there; the rest is seeding or paused.
        "uploading" | "stalledUP" | "queuedUP" | "forcedUP" | "pausedUP" | "stoppedUP" => {
            DownloadState::Completed
        }
        "downloading" | "forcedDL" | "metaDL" | "forcedMetaDL" | "moving" => {
            DownloadState::Downloading
        }
        "stalledDL" => {
            return (
                DownloadState::Downloading,
                Some("qBittorrent: stalled, no peers are sending".to_owned()),
            );
        }
        // A recheck of a finished torrent may yet find pieces missing.
        "queuedDL" | "checkingDL" | "checkingUP" | "checkingResumeData" | "allocating" => {
            DownloadState::Queued
        }
        // `paused*` before qBittorrent 5, `stopped*` since.
        "pausedDL" | "stoppedDL" => DownloadState::Paused,
        "error" => {
            return (
                DownloadState::Failed,
                Some(
                    "qBittorrent stopped it in state \"error\" and gives the cause only in its own log"
                        .to_owned(),
                ),
            );
        }
        "missingFiles" => {
            return (
                DownloadState::Failed,
                Some("qBittorrent cannot find its files (state \"missingFiles\")".to_owned()),
            );
        }
        // A state from a newer qBittorrent: keep waiting rather than give up on it.
        other => {
            return (
                DownloadState::Queued,
                Some(format!("qBittorrent: unknown state {other}")),
            );
        }
    };
    (mapped, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Vec<TorrentInfo> {
        let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn every_state_in_the_fixture_maps() {
        let expected = [
            ("downloading", DownloadState::Downloading, false),
            ("forcedDL", DownloadState::Downloading, false),
            ("metaDL", DownloadState::Downloading, false),
            ("forcedMetaDL", DownloadState::Downloading, false),
            ("moving", DownloadState::Downloading, false),
            ("stalledDL", DownloadState::Downloading, true),
            ("queuedDL", DownloadState::Queued, false),
            ("checkingDL", DownloadState::Queued, false),
            ("checkingResumeData", DownloadState::Queued, false),
            ("allocating", DownloadState::Queued, false),
            ("pausedDL", DownloadState::Paused, false),
            ("stoppedDL", DownloadState::Paused, false),
            ("uploading", DownloadState::Completed, false),
            ("stalledUP", DownloadState::Completed, false),
            ("queuedUP", DownloadState::Completed, false),
            ("forcedUP", DownloadState::Completed, false),
            ("pausedUP", DownloadState::Completed, false),
            ("stoppedUP", DownloadState::Completed, false),
            ("checkingUP", DownloadState::Queued, false),
            ("error", DownloadState::Failed, true),
            ("missingFiles", DownloadState::Failed, true),
            ("unknown", DownloadState::Queued, true),
            ("someFutureState", DownloadState::Queued, true),
        ];
        let torrents = fixture("torrents_info_states.json");
        assert_eq!(
            torrents.len(),
            expected.len(),
            "one fixture entry per state"
        );
        for (torrent, (state, mapped, has_message)) in torrents.iter().zip(expected) {
            assert_eq!(torrent.state, state, "fixture order");
            let (got, message) = download_state(&torrent.state);
            assert_eq!(got, mapped, "{state}");
            assert_eq!(message.is_some(), has_message, "{state}: {message:?}");
        }
    }

    #[test]
    fn unfinished_files_live_in_the_incomplete_folder() {
        let torrents = fixture("torrents_info_states.json");
        let downloading = &torrents[0];
        assert_eq!(downloading.files_root(), Path::new("/incomplete"));
        let finished = &torrents[12];
        assert_eq!(finished.files_root(), Path::new("/downloads/bowerbird"));
    }
}
