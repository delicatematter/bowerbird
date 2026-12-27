//! What rTorrent tells of a torrent, and how that maps onto a Download state.

use std::path::PathBuf;

use bowerbird_core::plugin::{
    CHECKING, ClientDownload, ClientDownloadId, DownloadFigures, DownloadState,
};
use serde::Deserialize;
use serde_json::Value;

use crate::client_text::printable;

/// One torrent; each field is the command that answers it.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Torrent {
    #[serde(rename = "d.name")]
    pub name: String,
    /// 1 once started, paused or not.
    #[serde(rename = "d.state")]
    pub started: u8,
    /// 1 while it downloads or seeds.
    #[serde(rename = "d.is_active")]
    pub active: u8,
    #[serde(rename = "d.complete")]
    pub complete: u8,
    /// Not 0 while its files are checked or wait to be.
    #[serde(rename = "d.hashing")]
    pub hashing: u8,
    /// A magnet without its file list, of which the sizes are then not known.
    #[serde(rename = "d.is_meta")]
    pub magnet: u8,
    /// Its own trouble, or in `Tracker: […]` a Tracker's.
    #[serde(rename = "d.message")]
    pub message: String,
    #[serde(rename = "d.size_bytes")]
    pub size: u64,
    #[serde(rename = "d.completed_bytes")]
    pub done: u64,
    #[serde(rename = "d.down.rate")]
    pub down_rate: u64,
    #[serde(rename = "d.up.rate")]
    pub up_rate: u64,
    #[serde(rename = "d.down.total")]
    pub downloaded: u64,
    #[serde(rename = "d.up.total")]
    pub uploaded: u64,
    /// In thousandths.
    #[serde(rename = "d.ratio")]
    pub ratio: u32,
    #[serde(rename = "d.peers_connected")]
    pub peers: u32,
    /// Of the connected ones, those that have every piece.
    #[serde(rename = "d.peers_complete")]
    pub seeders: u32,
}

/// The commands [`Torrent`] reads.
pub(crate) const TORRENT_FIELDS: &[&str] = &[
    "d.name",
    "d.state",
    "d.is_active",
    "d.complete",
    "d.hashing",
    "d.is_meta",
    "d.message",
    "d.size_bytes",
    "d.completed_bytes",
    "d.down.rate",
    "d.up.rate",
    "d.down.total",
    "d.up.total",
    "d.ratio",
    "d.peers_connected",
    "d.peers_complete",
];

impl Torrent {
    pub fn client_download(self, id: ClientDownloadId) -> ClientDownload {
        let (state, message) = self.state();
        let (size, done) = match self.magnet {
            0 => (self.size, self.done.min(self.size)),
            _ => (0, 0),
        };
        let figures = DownloadFigures {
            reported_state: Some(self.word().to_owned()),
            bytes: Some(size),
            bytes_done: Some(done),
            total_bytes: Some(size).filter(|size| *size > 0),
            bytes_per_second: Some(self.down_rate),
            upload_bytes_per_second: Some(self.up_rate),
            seconds_left: (size - done)
                .checked_div(self.down_rate)
                .filter(|_| state == DownloadState::Downloading && size > 0),
            seeders: Some(self.seeders),
            leechers: Some(self.peers.saturating_sub(self.seeders)),
            bytes_downloaded: Some(self.downloaded),
            bytes_uploaded: Some(self.uploaded),
            ratio: Some(f64::from(self.ratio) / 1000.0),
        };
        ClientDownload {
            client_download_id: id,
            name: self.name,
            state,
            #[allow(
                clippy::cast_precision_loss,
                clippy::cast_possible_truncation,
                reason = "a share of the whole for a bar"
            )]
            progress: match size {
                0 => 0.0,
                size => (done as f64 / size as f64) as f32,
            },
            message,
            figures,
        }
    }

    /// The state, and what rTorrent says beyond it.
    fn state(&self) -> (DownloadState, Option<String>) {
        let word = |state, word: &str| (state, Some(word.to_owned()));
        let said = self.message.trim();
        match self.word() {
            "hashing" => word(DownloadState::Queued, CHECKING),
            _ if self.complete != 0 => (DownloadState::Completed, None),
            "active" if self.down_rate == 0 => word(DownloadState::Downloading, "stalled"),
            "active" => (DownloadState::Downloading, None),
            // It stopped by itself, such as with no room or no folder.
            _ if !said.is_empty() && tracker_said(said).is_none() => {
                (DownloadState::Error, printable(said).map(str::to_owned))
            }
            _ => (DownloadState::Paused, None),
        }
    }

    /// rTorrent has no one word for it; these are of its own views.
    fn word(&self) -> &'static str {
        match self {
            Self { hashing: 1.., .. } => "hashing",
            Self { active: 1.., .. } => "active",
            Self { started: 1.., .. } => "paused",
            _ => "stopped",
        }
    }
}

/// A Tracker's words out of `d.message`.
fn tracker_said(message: &str) -> Option<&str> {
    message.strip_prefix("Tracker: [")?.strip_suffix(']')
}

/// Where a torrent's files are.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Place {
    /// Its own folder when it has one, else the one its file is in.
    #[serde(rename = "d.directory")]
    pub directory: PathBuf,
    #[serde(rename = "d.is_multi_file")]
    pub has_folder: u8,
    /// A magnet without its file list, whose one file is what rTorrent fetches that into.
    #[serde(rename = "d.is_meta")]
    pub magnet: u8,
}

/// The commands [`Place`] reads.
pub(crate) const PLACE_FIELDS: &[&str] = &["d.directory", "d.is_multi_file", "d.is_meta"];

impl Place {
    /// The folder it is saved in, and `files` under that.
    pub fn saved(self, files: Vec<(String, u64)>) -> (PathBuf, Vec<(String, u64)>) {
        let own =
            (self.directory.parent()).zip(self.directory.file_name().and_then(|n| n.to_str()));
        let Some((folder, name)) = own.filter(|_| self.has_folder != 0) else {
            return (self.directory, files);
        };
        let files = (files.into_iter())
            .map(|(file, size)| (format!("{name}/{file}"), size))
            .collect();
        (folder.to_owned(), files)
    }
}

/// A Tracker's figures, from `t.multicall`. Its address carries a private Tracker's passkey, so
/// it is not read.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Tracker {
    pub enabled: u8,
    /// 3 is the search with no Tracker, whose failures say nothing of a torrent.
    pub kind: u8,
    pub answered: u64,
    /// Since it last answered.
    pub failed: u64,
    /// Seeders it last reported.
    pub seeders: u64,
}

/// The commands [`Tracker`] reads, in its order.
pub(crate) const TRACKER_FIELDS: &[&str] = &[
    "t.is_enabled=",
    "t.type=",
    "t.success_counter=",
    "t.failed_counter=",
    "t.scrape_complete=",
];

/// Why a torrent gets no bytes, from its Trackers and `d.message`: with none of them answering
/// what one said, or, when none of those answering reports a seeder, that. One not asked yet
/// says nothing.
pub(crate) fn why_stuck(trackers: &[Tracker], errors: &[String], message: &str) -> Option<String> {
    let asked = || {
        let one = |tracker: &&Tracker| tracker.enabled != 0 && tracker.kind != 3;
        trackers
            .iter()
            .enumerate()
            .filter(move |(_, tracker)| one(tracker))
    };
    let mut answering = asked()
        .filter(|(_, tracker)| tracker.answered > 0 && tracker.failed == 0)
        .peekable();
    if answering.peek().is_some() {
        let no_seeder = answering.all(|(_, tracker)| tracker.seeders == 0);
        return no_seeder.then(|| "Tracker: no seeders".to_owned());
    }
    let (at, _) = asked().find(|(_, tracker)| tracker.failed > 0)?;
    // One before 0.16 keeps only the last failure of any, in `message`.
    let said = match errors.get(at) {
        Some(error) => own_words(error),
        None => own_words(tracker_said(message).unwrap_or_default()),
    };
    Some(format!(
        "Tracker: {}",
        printable(said).unwrap_or("not working")
    ))
}

/// The Tracker's words out of rTorrent's: `v4 : Failure reason "unregistered torrent"`.
fn own_words(said: &str) -> &str {
    let said = (said
        .strip_prefix("v4 : ")
        .or_else(|| said.strip_prefix("v6 : ")))
    .unwrap_or(said);
    let quoted = said
        .strip_prefix("Failure reason \"")
        .and_then(|said| said.strip_suffix('"'));
    quoted.unwrap_or(said).trim()
}

/// One object of `fields` and what each answered.
pub(crate) fn object(fields: &[&str], values: Vec<Value>) -> Value {
    let named = fields.iter().map(|field| (*field).to_owned());
    Value::Object(named.zip(values).collect())
}

/// `command` with `value`, for an add. rTorrent reads `,`, `;`, `(` and `$` as its own unless quoted.
pub(crate) fn quoted(command: &str, value: &str) -> String {
    let value = value.replace('\\', "\\\\").replace('"', "\\\"");
    format!("{command}=\"{value}\"")
}
