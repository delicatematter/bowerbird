//! #2910: a held film that runs 50% or more over its listed time raises a `file_longer`
//! Warning naming both times. The file stays, holds its Part, and nothing is searched.
//! Videos are real Matroska headers read by `HeaderReader`.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out their own Download and Library files"
)]

use crate::common;

use std::ops::Deref;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{MediaPathId, PartId};
use bowerbird_core::plugin::{
    ClientDownloadId, Container, ContainerReader, DownloadFile, ReadFailure,
};
use bowerbird_core::{PartState, Want, WantState, WarningKind};
use bowerbird_files::placer::FilePlacer;
use bowerbird_wants::want;
use common::{Rig, World, hd, release_gb};
use futures::future::BoxFuture;
use serde_json::json;

const MINUTE: u32 = 60;

/// A 1920x1080 Matroska header running `seconds`: the recorded sample with its Duration
/// rewritten.
fn mkv(seconds: u32) -> Vec<u8> {
    let mut bytes = include_bytes!("fixtures/recorded/sample-1m00s-1280x720.mkv").to_vec();
    let mut write = |id: &[u8], value: &[u8]| {
        let at = bytes.windows(id.len()).position(|w| w == id).unwrap() + id.len();
        bytes[at..at + value.len()].copy_from_slice(value);
    };
    // Duration (0x4489, a 4-byte float) in milliseconds: TimecodeScale is 1 ms.
    write(
        &[0x44, 0x89, 0x84],
        &(seconds as f32 * 1000.0).to_be_bytes(),
    );
    write(&[0xb0, 0x82], &1920u16.to_be_bytes());
    write(&[0xba, 0x82], &1080u16.to_be_bytes());
    bytes
}

/// `HeaderReader`, counting its reads.
#[derive(Default)]
struct Counted(AtomicUsize);

impl ContainerReader for Counted {
    fn read<'a>(&'a self, path: &'a Path) -> BoxFuture<'a, Result<Option<Container>, ReadFailure>> {
        self.0.fetch_add(1, Ordering::SeqCst);
        bowerbird_files::process::HeaderReader.read(path)
    }
}

/// One film, wanted and `listed` minutes long, its files read with [`Counted`] and placed for
/// real.
struct Library {
    rig: Rig,
    reader: Arc<Counted>,
    want: Want,
    part_id: PartId,
}

impl Deref for Library {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

/// A `file_longer`: its paths, expected and found, and whether dismissed.
type Longer = (Vec<String>, Option<String>, bool);

impl Library {
    async fn new(name: &str, year: u16, listed: u32) -> Self {
        let reader = Arc::new(Counted::default());
        let found = release_gb("Nora.Quill.Paper.Harbor.2018.1080p.WEB-DL-GROUP", 4);
        let rig = Rig::with(World::new(), hd(), |plugins| {
            plugins.indexers = common::indexers(vec![("tracker", FakeFeed::finding(vec![found]))]);
            plugins.container_reader = reader.clone();
            plugins.placer = Arc::new(FilePlacer);
        });
        let (want, part_id) = rig
            .matched_film(name, year, "hd", PartState::Missing, Some(listed))
            .await;
        Self {
            rig,
            reader,
            want,
            part_id,
        }
    }

    /// Nora Quill: Paper Harbor (2018), 60 minutes listed.
    async fn paper_harbor() -> Self {
        Self::new("Nora Quill: Paper Harbor", 2018, 60).await
    }

    fn write(&self, relative: &str, video: Vec<u8>) {
        let path = self.path("films").join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, video).unwrap();
    }

    async fn scan(&self) {
        let scanned = self.engine.scan_library().await.unwrap().unwrap();
        let films = &scanned.media_paths[&MediaPathId::new("films")];
        assert_eq!(films.refused, None, "{scanned:#?}");
        self.tick().await;
    }

    /// Each open `file_longer`, all the film's.
    async fn longer(&self) -> Vec<Longer> {
        (self.open_warnings(WarningKind::FileLonger).await)
            .into_iter()
            .map(|w| {
                let title = w.title.unwrap().name;
                assert_eq!(title, self.want.title.name, "whose Warning");
                (w.paths, w.reason, w.dismissed.is_some())
            })
            .collect()
    }

    /// The film's Want and Part states.
    async fn states(&self) -> (WantState, PartState) {
        let (title_id, part_id) = (self.want.title.id.clone(), self.part_id.clone());
        self.store
            .call(move |c| {
                let state = want::of_title(c, &title_id)?.unwrap().state;
                Ok((state, want::part(c, &part_id)?.state))
            })
            .await
            .unwrap()
    }
}

/// 95 minutes at `path`, against 60 listed.
fn warned(path: &str, dismissed: bool) -> [Longer; 1] {
    let said = "60 min listed, 95 min found".to_owned();
    [(vec![path.to_owned()], Some(said), dismissed)]
}

const PAPER_HARBOR: &str = "Nora Quill - Paper Harbor (2018)/Nora Quill - Paper Harbor (2018).mkv";

/// Quill and Lantern (95 min) placed as Nora Quill: Paper Harbor (60 min listed). The Warning
/// says both times; the file still holds its Part at its Level, Done, and no search starts.
/// `title_get` serves it as `file_longer`. Dismissed, it stays so while its file stays as it
/// is. A file whose headers an older build stored, with no Warning then, warns at the next
/// scan by the stored running time, without a second read.
#[tokio::test(start_paused = true)]
async fn paper_harbor_holding_a_95_minute_film_warns_once_and_keeps_it() {
    let library = Library::paper_harbor().await;
    library.write(PAPER_HARBOR, mkv(95 * MINUTE));
    library.scan().await;
    library.scan().await;
    let raised = library.longer().await;
    assert_eq!(raised, warned(PAPER_HARBOR, false), "scanned: raised once");
    assert_eq!(
        library.states().await,
        (WantState::Available, PartState::Available),
        "scanned"
    );
    assert!(library.taken().is_empty(), "scanned: nothing searched");
    let input = json!({ "title_id": library.want.title.id });
    let got = library.call("title_get", input).await;
    let served = &got["file_longer"][0];
    assert_eq!(served["paths"], json!([PAPER_HARBOR]), "served: {got:#}");
    assert_eq!(served["answers"], json!([]), "served");
    let quality = &got["media_files"][0]["quality"];
    assert_eq!(quality["resolution"], "1080p", "served");

    let id = served["id"].clone();
    let input = json!({ "warning_id": id });
    library.call("warning_dismiss", input).await;
    library.scan().await;
    let open = library.longer().await;
    assert_eq!(open, warned(PAPER_HARBOR, true), "dismissed, scanned again");
    let open = library.open_warnings(WarningKind::FileLonger).await;
    assert_eq!(json!(open[0].id), id, "dismissed: the same Warning");

    library
        .store
        .call(|c| {
            c.execute("DELETE FROM warning", [])?;
            Ok(())
        })
        .await
        .unwrap();
    let reads = library.reader.0.load(Ordering::SeqCst);
    library.scan().await;
    let open = library.longer().await;
    assert_eq!(
        open,
        warned(PAPER_HARBOR, false),
        "stored by an older build"
    );
    let now = library.reader.0.load(Ordering::SeqCst);
    assert_eq!(now, reads, "stored by an older build: not read again");
}

/// Kingdom of Heaven's Director's Cut: 194 minutes against 144 listed, 35% over, is an extended cut.
#[tokio::test(start_paused = true)]
async fn kingdom_of_heaven_directors_cut_35_percent_over_raises_nothing() {
    let library = Library::new("Kingdom of Heaven", 2005, 144).await;
    library.write(
        "Kingdom of Heaven (2005)/Kingdom of Heaven (2005).mkv",
        mkv(194 * MINUTE),
    );
    library.scan().await;
    assert_eq!(library.longer().await, []);
}

/// A film in two pieces runs as both together: 50 and 45 minutes against 60 listed.
#[tokio::test(start_paused = true)]
async fn a_film_in_pieces_is_compared_as_its_pieces_together() {
    let library = Library::paper_harbor().await;
    let stem = PAPER_HARBOR.trim_end_matches(".mkv");
    let cd1 = format!("{stem} CD1.mkv");
    library.write(&cd1, mkv(50 * MINUTE));
    library.write(&format!("{stem} CD2.mkv"), mkv(45 * MINUTE));
    library.scan().await;
    assert_eq!(library.longer().await, warned(&cd1, false));
}

/// A film Bowerbird downloads and places itself, 58% over its listed time: the Warning is
/// raised at placement, before any scan, and the file is placed.
#[tokio::test(start_paused = true)]
async fn a_film_bowerbird_places_58_percent_over_warns_at_placement() {
    let library = Library::paper_harbor().await;
    let want_id = library.want.id.clone();
    library.engine.search(want_id).await.unwrap();
    library.tick().await;
    let taken = library.client.added()[0].clone();
    let path = (library.path("downloads").join(&taken.name)).join(format!("{}.mkv", taken.name));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, mkv(95 * MINUTE)).unwrap();
    let bytes = taken.bytes.unwrap();
    let file = DownloadFile { path, bytes };
    (library.client).complete(&ClientDownloadId::new("fake-1"), vec![file]);
    library.tick().await;
    let placed = library.live().await;
    assert_eq!(placed.len(), 1, "placed");
    let relative = placed[0].trim_start_matches("films:");
    assert_eq!(library.longer().await, warned(relative, false));
}
