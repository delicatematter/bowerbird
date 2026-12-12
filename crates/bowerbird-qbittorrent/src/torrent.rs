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
    /// Seconds; [`NO_ETA`] when qBittorrent cannot tell, negative once a share-ratio
    /// limit is passed.
    #[serde(default)]
    pub eta: Option<i64>,
    /// -1 at or above [`MAX_RATIO`]; read through [`TorrentInfo::ratio`].
    #[serde(default, rename = "ratio")]
    pub raw_ratio: Option<f64>,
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
pub(crate) const NO_ETA: i64 = 8_640_000;

/// The ratio qBittorrent reports as -1.
const MAX_RATIO: f64 = 9999.0;

impl TorrentInfo {
    pub fn ratio(&self) -> Option<f64> {
        self.raw_ratio
            .map(|ratio| if ratio < 0.0 { MAX_RATIO } else { ratio })
    }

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
                Some("stalled · qBittorrent stalledDL".to_owned()),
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
                Some("failed · qBittorrent error".to_owned()),
            );
        }
        "missingFiles" => {
            return (
                DownloadState::Failed,
                Some("files missing · qBittorrent missingFiles".to_owned()),
            );
        }
        // A state from a newer qBittorrent: keep waiting rather than give up on it.
        other => {
            return (
                DownloadState::Queued,
                Some(format!("qBittorrent state {other}")),
            );
        }
    };
    (mapped, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hand-written in qBittorrent 5.0.0's shape: tests/fixtures/README.md.
    fn fixture(name: &str) -> Vec<TorrentInfo> {
        let path = format!(
            "{}/tests/fixtures/written-5.0/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn every_state_qbittorrent_5_emits_maps() {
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
            ("stoppedDL", DownloadState::Paused, false),
            ("uploading", DownloadState::Completed, false),
            ("stalledUP", DownloadState::Completed, false),
            ("queuedUP", DownloadState::Completed, false),
            ("forcedUP", DownloadState::Completed, false),
            ("stoppedUP", DownloadState::Completed, false),
            ("checkingUP", DownloadState::Queued, false),
            ("error", DownloadState::Failed, true),
            ("missingFiles", DownloadState::Failed, true),
            ("unknown", DownloadState::Queued, true),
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
    fn states_before_qbittorrent_5_and_after_map() {
        let expected = [
            ("allocating", DownloadState::Queued, false),
            ("pausedDL", DownloadState::Paused, false),
            ("pausedUP", DownloadState::Completed, false),
            ("someFutureState", DownloadState::Queued, true),
        ];
        for (state, mapped, has_message) in expected {
            let (got, message) = download_state(state);
            assert_eq!(got, mapped, "{state}");
            assert_eq!(message.is_some(), has_message, "{state}: {message:?}");
        }
    }

    #[test]
    fn unfinished_files_live_in_the_incomplete_folder() {
        let torrents = fixture("torrents_info_states.json");
        let downloading = &torrents[0];
        assert_eq!(downloading.files_root(), Path::new("/incomplete"));
        let finished = &torrents[10];
        assert_eq!(finished.files_root(), Path::new("/downloads/bowerbird"));
    }

    #[test]
    fn a_magnet_without_metadata_and_a_passed_ratio_limit_read() {
        let torrents = fixture("torrents_info_states.json");
        let fetching = &torrents[2];
        assert_eq!(fetching.size, 0, "no metadata yet");
        assert_eq!(fetching.content_path, Path::new(""));
        let seeding = &torrents[10];
        assert_eq!(seeding.eta, Some(-1200), "negative past the ratio limit");
        assert_eq!(seeding.ratio(), Some(1.5));
        let mut unbounded = seeding.clone();
        unbounded.raw_ratio = Some(-1.0);
        assert_eq!(unbounded.ratio(), Some(MAX_RATIO));
    }
}
