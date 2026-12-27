//! qBittorrent's JSON, and how its states map onto a Download state.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use bowerbird_core::plugin::{
    CHECKING, ClientDownload, ClientDownloadId, DownloadFigures, DownloadState,
};
use serde::Deserialize;

use crate::client_paths::ClientPaths;

/// One entry of `/api/v2/torrents/info`; only the fields Bowerbird reads.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct TorrentInfo {
    pub hash: String,
    pub name: String,
    pub state: String,
    pub progress: f32,
    /// The selected files.
    pub size: u64,
    /// The whole torrent; -1 for a magnet without its file list.
    #[serde(default)]
    pub total_size: Option<i64>,
    #[serde(default)]
    pub amount_left: Option<u64>,
    #[serde(default)]
    pub dlspeed: Option<u64>,
    #[serde(default)]
    pub upspeed: Option<u64>,
    /// Connected seeders and leechers.
    #[serde(default)]
    pub num_seeds: Option<u32>,
    #[serde(default)]
    pub num_leechs: Option<u32>,
    /// Since the torrent was added, across restarts; `*_session` count since start.
    #[serde(default)]
    pub downloaded: Option<u64>,
    #[serde(default)]
    pub uploaded: Option<u64>,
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

    pub fn client_download(self) -> ClientDownload {
        let (state, message) = download_state(&self.state);
        let figures = DownloadFigures {
            bytes: Some(self.size),
            bytes_done: self.amount_left.map(|left| self.size.saturating_sub(left)),
            total_bytes: (self.total_size.and_then(|size| u64::try_from(size).ok()))
                .filter(|size| *size > 0),
            bytes_per_second: self.dlspeed,
            upload_bytes_per_second: self.upspeed,
            seconds_left: self
                .eta
                .filter(|eta| (0..NO_ETA).contains(eta))
                .and_then(|eta| u64::try_from(eta).ok()),
            seeders: self.num_seeds,
            leechers: self.num_leechs,
            bytes_downloaded: self.downloaded,
            bytes_uploaded: self.uploaded,
            ratio: self.ratio(),
            reported_state: Some(self.state),
        };
        ClientDownload {
            client_download_id: ClientDownloadId::new(self.hash),
            name: self.name,
            state,
            progress: self.progress,
            message,
            figures,
        }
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

/// Where one entry of `/api/v2/torrents/info` keeps its files. Read of every torrent the client
/// has, so it holds no more than that.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Kept {
    pub hash: String,
    progress: f32,
    save_path: PathBuf,
    /// As [`TorrentInfo::download_path`].
    #[serde(default)]
    download_path: PathBuf,
    /// The torrent's one file, or the folder all of them are in. Missing before Web API 2.6.1.
    #[serde(default)]
    content_path: PathBuf,
}

impl Kept {
    /// The folders its file names may be relative to: both while unfinished, since a finished
    /// torrent reads so too while qBittorrent checks it again.
    pub fn roots(&self) -> Vec<&Path> {
        let unfinished = self.progress < 1.0 && !self.download_path.as_os_str().is_empty();
        let mut roots = vec![self.save_path.as_path()];
        roots.extend(unfinished.then_some(self.download_path.as_path()));
        roots
    }

    /// Whether one of its files can be at one of `places`: saves asking for the files of most
    /// torrents. An unfinished file can have a suffix in `content_path`, so it says nothing then.
    pub fn may_hold(&self, places: &HashSet<PathBuf>, paths: ClientPaths<'_>) -> bool {
        // qBittorrent on Windows has `\` in its folders and `/` in its file names.
        let plain = |path: &Path| path.to_string_lossy().replace('\\', "/");
        let within = [
            plain(&self.content_path),
            plain(&paths.map(&self.content_path)),
        ];
        self.progress < 1.0
            || (places.iter().map(|place| plain(place)))
                .any(|place| within.iter().any(|folder| place.starts_with(folder)))
    }
}

/// One entry of `/api/v2/torrents/files`.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct TorrentContentEntry {
    /// Relative, `/`-separated, starting with the torrent's folder if it has one.
    pub name: String,
    pub size: u64,
}

/// One entry of `/api/v2/torrents/trackers`. `url` carries a private Tracker's passkey, so it
/// is never served.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct TrackerEntry {
    pub url: String,
    pub status: i64,
    #[serde(default)]
    pub msg: String,
    /// Seeders the Tracker last reported; -1 when it has not said.
    #[serde(default = "unknown")]
    pub num_seeds: i64,
}

fn unknown() -> i64 {
    -1
}

/// Why a torrent gets no bytes, from its Trackers: the first one failing with its own
/// message, or, when every one answering reports no seeder, that. qBittorrent's DHT, PeX and
/// LSD rows (`** [DHT] **`) are not Trackers.
pub(crate) fn why_stuck(trackers: &[TrackerEntry]) -> Option<String> {
    let trackers: Vec<&TrackerEntry> = trackers
        .iter()
        .filter(|tracker| !tracker.url.starts_with("** ["))
        .collect();
    // 2 working, 3 announcing now.
    let answering: Vec<&&TrackerEntry> = (trackers.iter())
        .filter(|tracker| matches!(tracker.status, 2 | 3))
        .collect();
    if !answering.is_empty() {
        let no_seeder = answering.iter().all(|tracker| tracker.num_seeds <= 0)
            && answering.iter().any(|tracker| tracker.num_seeds == 0);
        return no_seeder.then(|| "Tracker: no seeders".to_owned());
    }
    // 4 not working; 5.1 split out 5, the Tracker's own error, and 6, unreachable.
    let failing = trackers
        .iter()
        .find(|tracker| matches!(tracker.status, 4..=6))?;
    let said = failing.msg.trim();
    // A message quoting a URL could carry the passkey.
    let said = if said.is_empty() || said.contains("://") {
        match failing.status {
            5 => "error",
            6 => "unreachable",
            _ => "not working",
        }
    } else {
        said
    };
    Some(format!("Tracker: {said}"))
}

/// The state, and a short word when qBittorrent's own says more than ours; the bar shows it as is.
pub(crate) fn download_state(state: &str) -> (DownloadState, Option<String>) {
    let (mapped, word) = match state {
        // Every byte is there; the rest is seeding or paused.
        "uploading" | "stalledUP" | "queuedUP" | "forcedUP" | "pausedUP" | "stoppedUP" => {
            (DownloadState::Completed, None)
        }
        "downloading" | "forcedDL" | "metaDL" | "forcedMetaDL" | "moving" => {
            (DownloadState::Downloading, None)
        }
        "stalledDL" => (DownloadState::Downloading, Some("stalled")),
        // A recheck of a finished torrent may yet find pieces missing.
        "checkingDL" | "checkingUP" | "checkingResumeData" => {
            (DownloadState::Queued, Some(CHECKING))
        }
        "queuedDL" | "allocating" => (DownloadState::Queued, None),
        // `paused*` before qBittorrent 5, `stopped*` since.
        "pausedDL" | "stoppedDL" => (DownloadState::Paused, None),
        // libtorrent's own file errors (a full disk, a save path it cannot write), never
        // the torrent's.
        "error" => (DownloadState::Error, None),
        "missingFiles" => (DownloadState::Error, Some("files missing")),
        // A state from a newer qBittorrent: keep waiting rather than give up on it.
        other => {
            return (
                DownloadState::Queued,
                Some(format!("qBittorrent state {other}")),
            );
        }
    };
    (mapped, word.map(str::to_owned))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Recorded from qBittorrent 5.3.1: tests/fixtures/qbittorrent/README.md.
    fn fixture(name: &str) -> Vec<TorrentInfo> {
        let path = format!(
            "{}/tests/fixtures/qbittorrent/recorded-5.3.1/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn every_state_seen_from_qbittorrent_5_3_maps() {
        let expected = [
            ("forcedDL", DownloadState::Downloading, None),
            ("metaDL", DownloadState::Downloading, None),
            ("forcedMetaDL", DownloadState::Downloading, None),
            ("moving", DownloadState::Downloading, None),
            ("stalledDL", DownloadState::Downloading, Some("stalled")),
            ("queuedDL", DownloadState::Queued, None),
            ("checkingDL", DownloadState::Queued, Some("checking")),
            (
                "checkingResumeData",
                DownloadState::Queued,
                Some("checking"),
            ),
            ("stoppedDL", DownloadState::Paused, None),
            ("stalledUP", DownloadState::Completed, None),
            ("queuedUP", DownloadState::Completed, None),
            ("forcedUP", DownloadState::Completed, None),
            ("stoppedUP", DownloadState::Completed, None),
            ("checkingUP", DownloadState::Queued, Some("checking")),
            ("error", DownloadState::Error, None),
            ("missingFiles", DownloadState::Error, Some("files missing")),
        ];
        let torrents = fixture("torrents_info_states.json");
        assert_eq!(
            torrents.len(),
            expected.len(),
            "one fixture entry per state"
        );
        for (torrent, (state, mapped, word)) in torrents.iter().zip(expected) {
            assert_eq!(torrent.state, state, "fixture order");
            let (got, message) = download_state(&torrent.state);
            assert_eq!(got, mapped, "{state}");
            assert_eq!(message.as_deref(), word, "{state}");
            assert_eq!(torrent.eta, Some(NO_ETA), "{state}: no peer, no estimate");
            assert_eq!(torrent.ratio(), Some(0.0), "{state}: nothing uploaded");
        }
    }

    /// Unseen: `downloading` and `uploading` need a peer; `allocating` and `paused*` are
    /// from before qBittorrent 5.
    #[test]
    fn states_not_seen_map() {
        let expected = [
            ("downloading", DownloadState::Downloading, None),
            ("uploading", DownloadState::Completed, None),
            ("allocating", DownloadState::Queued, None),
            ("pausedDL", DownloadState::Paused, None),
            ("pausedUP", DownloadState::Completed, None),
            (
                "someFutureState",
                DownloadState::Queued,
                Some("qBittorrent state someFutureState"),
            ),
        ];
        for (state, mapped, word) in expected {
            let (got, message) = download_state(state);
            assert_eq!(got, mapped, "{state}");
            assert_eq!(message.as_deref(), word, "{state}");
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

    /// Recorded from the seeding side while a peer fetched it: tests/fixtures/qbittorrent/README.md.
    #[test]
    fn an_uploading_torrent_carries_its_upload_figures() {
        let path = format!(
            "{}/tests/fixtures/qbittorrent/recorded-5.3.1/torrents_info_uploading.json",
            env!("CARGO_MANIFEST_DIR")
        );
        let torrents: Vec<TorrentInfo> =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let download = torrents[0].clone().client_download();
        assert_eq!(download.state, DownloadState::Completed);
        let figures = download.figures;
        assert_eq!(figures.reported_state.as_deref(), Some("uploading"));
        assert_eq!(figures.upload_bytes_per_second, Some(451_925));
        assert_eq!((figures.seeders, figures.leechers), (Some(0), Some(1)));
        assert_eq!(figures.bytes_uploaded, Some(27_486_710));
        assert_eq!(figures.seconds_left, None, "8640000 is no estimate");
        assert!(
            figures
                .ratio
                .is_some_and(|ratio| (ratio - 0.273).abs() < 0.001)
        );
    }

    #[test]
    fn a_magnet_without_metadata_reads() {
        let fetching = &fixture("torrents_info_states.json")[1];
        assert_eq!(fetching.state, "metaDL", "fixture order");
        assert_eq!(fetching.size, 0, "no metadata yet");
        let figures = fetching.clone().client_download().figures;
        assert_eq!(figures.total_bytes, None, "qBittorrent says -1");
    }

    /// qBittorrent on Windows, as its paths read once joined here.
    #[test]
    fn a_content_path_with_backslashes_holds_its_files() {
        let kept: Kept = serde_json::from_value(serde_json::json!({
            "hash": "aa", "progress": 1, "save_path": r"D:\torrents",
            "content_path": r"D:\torrents\Film",
        }))
        .unwrap();
        let paths = ClientPaths {
            client: "qBittorrent",
            section: "qbittorrent",
            mappings: &[],
        };
        for (name, holds) in [("Film/film.mkv", true), ("Other/film.mkv", false)] {
            let places = paths.places(&kept.roots(), [name]);
            assert_eq!(kept.may_hold(&places, paths), holds, "{name}");
        }
    }

    #[test]
    fn file_names_carry_the_torrent_folder() {
        let read = |name: &str| -> Vec<(String, u64)> {
            let path = format!(
                "{}/tests/fixtures/qbittorrent/recorded-5.3.1/{name}",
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

    /// Unseen: written in the shape of qBittorrent 5's `torrents/trackers`, with its DHT, PeX
    /// and LSD rows first.
    fn trackers(entries: &[(&str, i64, &str, i64)]) -> Vec<TrackerEntry> {
        let mut json = vec![
            serde_json::json!({"url": "** [DHT] **", "status": 0, "msg": "This torrent is private", "num_seeds": 0}),
            serde_json::json!({"url": "** [PeX] **", "status": 0, "msg": "This torrent is private", "num_seeds": 0}),
            serde_json::json!({"url": "** [LSD] **", "status": 0, "msg": "This torrent is private", "num_seeds": 0}),
        ];
        for (url, status, msg, num_seeds) in entries {
            json.push(serde_json::json!({
                "url": url, "status": status, "msg": msg, "num_seeds": num_seeds,
                "tier": 0, "num_peers": 0, "num_leeches": 0, "num_downloaded": -1,
            }));
        }
        serde_json::from_value(serde_json::Value::Array(json)).unwrap()
    }

    #[test]
    fn a_failing_tracker_says_why() {
        let one = "https://tracker.example.invalid/a1b2c3/announce";
        let failing = trackers(&[(one, 4, "Host is unreachable", -1)]);
        assert_eq!(
            why_stuck(&failing).as_deref(),
            Some("Tracker: Host is unreachable")
        );
        let silent = trackers(&[(one, 6, "", -1)]);
        assert_eq!(why_stuck(&silent).as_deref(), Some("Tracker: unreachable"));
        let quoting = trackers(&[(one, 5, &format!("redirected to {one}"), -1)]);
        assert_eq!(why_stuck(&quoting).as_deref(), Some("Tracker: error"));
    }

    #[test]
    fn a_working_tracker_says_only_that_no_one_seeds() {
        let one = "https://one.example.invalid/announce";
        let two = "https://two.example.invalid/announce";
        let seeded = trackers(&[(one, 2, "", 4), (two, 4, "Connection refused", -1)]);
        assert_eq!(why_stuck(&seeded), None);
        let unseeded = trackers(&[(one, 2, "", 0), (two, 4, "Connection refused", -1)]);
        assert_eq!(why_stuck(&unseeded).as_deref(), Some("Tracker: no seeders"));
        let not_contacted = trackers(&[(one, 1, "", -1)]);
        assert_eq!(why_stuck(&not_contacted), None);
        assert_eq!(why_stuck(&trackers(&[])), None, "DHT alone");
    }

    /// Unseen from 5.3.1: -1 needs a peer to upload to.
    #[test]
    fn an_unbounded_ratio_reads_as_the_maximum() {
        let mut torrent = fixture("torrents_info_states.json").remove(9);
        torrent.raw_ratio = Some(-1.0);
        assert_eq!(torrent.ratio(), Some(MAX_RATIO));
    }
}
