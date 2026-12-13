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
    /// Seconds; [`NO_ETA`] when qBittorrent cannot tell. A seeding torrent past its share
    /// limit, not yet stopped, answered 0; its source lets one still uploading go negative.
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

    /// Recorded from qBittorrent 5.3.1: tests/fixtures/README.md.
    fn fixture(name: &str) -> Vec<TorrentInfo> {
        let path = format!(
            "{}/tests/fixtures/recorded-5.3.1/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn every_state_seen_from_qbittorrent_5_3_maps() {
        let expected = [
            ("forcedDL", DownloadState::Downloading, false),
            ("metaDL", DownloadState::Downloading, false),
            ("forcedMetaDL", DownloadState::Downloading, false),
            ("moving", DownloadState::Downloading, false),
            ("stalledDL", DownloadState::Downloading, true),
            ("queuedDL", DownloadState::Queued, false),
            ("checkingDL", DownloadState::Queued, false),
            ("checkingResumeData", DownloadState::Queued, false),
            ("stoppedDL", DownloadState::Paused, false),
            ("stalledUP", DownloadState::Completed, false),
            ("queuedUP", DownloadState::Completed, false),
            ("forcedUP", DownloadState::Completed, false),
            ("stoppedUP", DownloadState::Completed, false),
            ("checkingUP", DownloadState::Queued, false),
            ("error", DownloadState::Failed, true),
            ("missingFiles", DownloadState::Failed, true),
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
            assert_eq!(torrent.eta, Some(NO_ETA), "{state}: no peer, no estimate");
            assert_eq!(torrent.ratio(), Some(0.0), "{state}: nothing uploaded");
        }
    }

    /// Unseen: `downloading` and `uploading` need a peer; `allocating` and `paused*` are
    /// from before qBittorrent 5.
    #[test]
    fn states_not_seen_map() {
        let expected = [
            ("downloading", DownloadState::Downloading, false),
            ("uploading", DownloadState::Completed, false),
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
        let stalled = &torrents[4];
        assert!((stalled.progress - 0.5).abs() < f32::EPSILON, "half there");
        assert_eq!(stalled.files_root(), Path::new("/downloads/incomplete"));
        let finished = &torrents[9];
        assert_eq!(finished.download_path, Path::new("/downloads/incomplete"));
        assert_eq!(finished.files_root(), Path::new("/downloads"));
    }

    #[test]
    fn a_magnet_without_metadata_reads() {
        let fetching = &fixture("torrents_info_states.json")[1];
        assert_eq!(fetching.state, "metaDL", "fixture order");
        assert_eq!(fetching.size, 0, "no metadata yet");
    }

    #[test]
    fn file_names_carry_the_torrent_folder() {
        let read = |name: &str| -> Vec<(String, u64)> {
            let path = format!(
                "{}/tests/fixtures/recorded-5.3.1/{name}",
                env!("CARGO_MANIFEST_DIR")
            );
            let files: Vec<TorrentContentEntry> =
                serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
            files.into_iter().map(|f| (f.name, f.size)).collect()
        };
        let folder = read("torrents_files_folder.json");
        let expected = [
            ("beta/one.bin".to_owned(), 30_000),
            ("beta/two.bin".to_owned(), 20_000),
        ];
        assert_eq!(folder, expected);
        let partial = read("torrents_files_partial.json");
        assert_eq!(partial, [("kappa.bin".to_owned(), 65_536)], "half there");
    }

    /// Unseen from 5.3.1: -1 needs a peer to upload to.
    #[test]
    fn an_unbounded_ratio_reads_as_the_maximum() {
        let mut torrent = fixture("torrents_info_states.json").remove(9);
        torrent.raw_ratio = Some(-1.0);
        assert_eq!(torrent.ratio(), Some(MAX_RATIO));
    }
}
