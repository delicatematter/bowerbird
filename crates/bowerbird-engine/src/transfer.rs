//! What Bowerbird's Downloads move, as `/metrics` shows it: from the Client category, read
//! once a worker round.

use std::collections::{BTreeMap, HashMap};

use bowerbird_core::id::IndexerId;
use bowerbird_core::plugin::{ClientDownload, ClientDownloadId, DownloadState};

/// The `indexer` label of a Download no Job holds.
const NO_INDEXER: &str = "none";

#[derive(Default)]
pub(crate) struct Transfer {
    /// Each listed Download's all-time totals at the last read.
    totals: HashMap<ClientDownloadId, Totals>,
    /// `None` before the first read.
    last: Option<Read>,
}

#[derive(Clone, Copy)]
struct Totals {
    downloaded: Option<u64>,
    uploaded: Option<u64>,
}

enum Read {
    Failed,
    Listed {
        download_speed: u64,
        upload_speed: u64,
        /// Complete Downloads by `indexer` label; a label with a Download listed and none
        /// complete is 0.
        complete: BTreeMap<String, u64>,
    },
}

/// Bytes one read adds to an `indexer` label.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Moved {
    pub downloaded: u64,
    pub uploaded: u64,
}

impl Transfer {
    /// The client did not answer. Totals are kept: what moved meanwhile counts at the next
    /// answer.
    pub(crate) fn failed(&mut self) {
        self.last = Some(Read::Failed);
    }

    /// Whether the last read failed.
    pub(crate) fn failing(&self) -> bool {
        matches!(self.last, Some(Read::Failed))
    }

    /// Takes one listing of the category; `indexers` gives the Indexer of each Download a
    /// Job holds. A Download's first sighting only sets its baseline, a total that went down
    /// sets a new one, and one no longer listed is forgotten.
    pub(crate) fn read(
        &mut self,
        listed: &[ClientDownload],
        indexers: &HashMap<ClientDownloadId, IndexerId>,
    ) -> BTreeMap<String, Moved> {
        let mut moved: BTreeMap<String, Moved> = BTreeMap::new();
        let mut complete: BTreeMap<String, u64> = BTreeMap::new();
        let mut totals = HashMap::with_capacity(listed.len());
        let (mut download_speed, mut upload_speed) = (0_u64, 0_u64);
        for download in listed {
            let id = &download.client_download_id;
            let label = indexers
                .get(id)
                .map_or_else(|| NO_INDEXER.to_owned(), ToString::to_string);
            let figures = &download.figures;
            download_speed = download_speed.saturating_add(figures.bytes_per_second.unwrap_or(0));
            upload_speed =
                upload_speed.saturating_add(figures.upload_bytes_per_second.unwrap_or(0));
            let count = complete.entry(label.clone()).or_default();
            if download.state == DownloadState::Completed {
                *count += 1;
            }
            let now = Totals {
                downloaded: figures.bytes_downloaded,
                uploaded: figures.bytes_uploaded,
            };
            let before = self.totals.get(id);
            let added = moved.entry(label).or_default();
            added.downloaded += grown(before.and_then(|b| b.downloaded), now.downloaded);
            added.uploaded += grown(before.and_then(|b| b.uploaded), now.uploaded);
            totals.insert(id.clone(), now);
        }
        self.totals = totals;
        self.last = Some(Read::Listed {
            download_speed,
            upload_speed,
            complete,
        });
        moved
    }

    /// Sets the last read's gauges into the recorder in scope; none before the first read.
    pub(crate) fn set_gauges(&self) {
        let Some(read) = &self.last else {
            return;
        };
        let failing = matches!(read, Read::Failed);
        metrics::gauge!("bowerbird_download_client_failing").set(f64::from(u8::from(failing)));
        let Read::Listed {
            download_speed,
            upload_speed,
            complete,
        } = read
        else {
            return;
        };
        metrics::gauge!("bowerbird_downloads_speed_bytes", "direction" => "down")
            .set(*download_speed as f64);
        metrics::gauge!("bowerbird_downloads_speed_bytes", "direction" => "up")
            .set(*upload_speed as f64);
        for (indexer, count) in complete {
            metrics::gauge!("bowerbird_downloads_complete", "indexer" => indexer.clone())
                .set(*count as f64);
        }
    }
}

/// Adds `moved` to the counters on the global recorder.
pub(crate) fn count(moved: BTreeMap<String, Moved>) {
    for (indexer, moved) in moved {
        metrics::counter!(
            "bowerbird_transferred_bytes_total", "direction" => "down", "indexer" => indexer.clone()
        )
        .increment(moved.downloaded);
        metrics::counter!(
            "bowerbird_transferred_bytes_total", "direction" => "up", "indexer" => indexer
        )
        .increment(moved.uploaded);
    }
}

/// From `before` to `now`; nothing on a first sighting or a decrease.
fn grown(before: Option<u64>, now: Option<u64>) -> u64 {
    match (before, now) {
        (Some(before), Some(now)) => now.saturating_sub(before),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::plugin::DownloadFigures;

    use super::*;

    fn listed(id: &str, state: DownloadState, downloaded: u64, uploaded: u64) -> ClientDownload {
        ClientDownload {
            client_download_id: ClientDownloadId::new(id),
            name: id.to_owned(),
            state,
            progress: 0.5,
            message: None,
            figures: DownloadFigures {
                bytes_downloaded: Some(downloaded),
                bytes_uploaded: Some(uploaded),
                ..DownloadFigures::default()
            },
        }
    }

    fn held(id: &str, indexer: &str) -> HashMap<ClientDownloadId, IndexerId> {
        HashMap::from([(ClientDownloadId::new(id), IndexerId::new(indexer))])
    }

    fn moved(downloaded: u64, uploaded: u64) -> Moved {
        Moved {
            downloaded,
            uploaded,
        }
    }

    #[test]
    fn two_reads_add_the_difference_by_indexer() {
        let mut transfer = Transfer::default();
        let indexers = held("a", "alpha");
        let first = transfer.read(
            &[
                listed("a", DownloadState::Downloading, 1_000, 10),
                listed("b", DownloadState::Completed, 50, 500),
            ],
            &indexers,
        );
        assert_eq!(
            first["alpha"],
            moved(0, 0),
            "a first sighting is a baseline"
        );
        assert_eq!(first[NO_INDEXER], moved(0, 0));

        let second = transfer.read(
            &[
                listed("a", DownloadState::Downloading, 4_000, 30),
                listed("b", DownloadState::Completed, 50, 900),
            ],
            &indexers,
        );
        assert_eq!(second["alpha"], moved(3_000, 20));
        assert_eq!(second[NO_INDEXER], moved(0, 400));
    }

    #[test]
    fn a_total_that_went_down_is_a_new_baseline() {
        let mut transfer = Transfer::default();
        let none = HashMap::new();
        transfer.read(
            &[listed("a", DownloadState::Downloading, 1_000, 100)],
            &none,
        );
        let lower = transfer.read(&[listed("a", DownloadState::Downloading, 200, 100)], &none);
        assert_eq!(lower[NO_INDEXER], moved(0, 0));
        let after = transfer.read(&[listed("a", DownloadState::Downloading, 700, 150)], &none);
        assert_eq!(after[NO_INDEXER], moved(500, 50), "from the new baseline");
    }

    #[test]
    fn a_removed_download_is_forgotten() {
        let mut transfer = Transfer::default();
        let none = HashMap::new();
        transfer.read(&[listed("a", DownloadState::Completed, 1_000, 100)], &none);
        let gone = transfer.read(&[], &none);
        assert!(gone.is_empty());
        let back = transfer.read(&[listed("a", DownloadState::Completed, 1_000, 900)], &none);
        assert_eq!(
            back[NO_INDEXER],
            moved(0, 0),
            "added again: a first sighting"
        );
    }

    #[test]
    fn a_failed_read_keeps_the_baselines() {
        let mut transfer = Transfer::default();
        let none = HashMap::new();
        transfer.read(&[listed("a", DownloadState::Downloading, 1_000, 0)], &none);
        transfer.failed();
        assert!(transfer.failing());
        let next = transfer.read(&[listed("a", DownloadState::Downloading, 1_500, 0)], &none);
        assert_eq!(next[NO_INDEXER], moved(500, 0));
        assert!(!transfer.failing());
    }
}
