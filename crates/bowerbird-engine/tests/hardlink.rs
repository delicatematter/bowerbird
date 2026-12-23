//! Whether the download client's files can be hard linked: setup's check, and the one Warning a
//! refused link raises. The refusal is given: CI runs as root, which links any file.
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use bowerbird_core::fake::{FakeFeed, magnet_link};
use bowerbird_core::id::JobId;
use bowerbird_core::plugin::{
    ClientDownloadId, DestinationPath, DownloadClient as _, DownloadFile, LinkRefusal, LinkTried,
    Placed, PlacementMethod, Placer, Retire, SourcePath, StorageProbe,
};
use bowerbird_core::{Mode, OperationError, PartState, WarningKind};
use bowerbird_files::placer::FilePlacer;
use common::{Rig, World, hd, release_from};
use futures::FutureExt as _;
use futures::future::BoxFuture;
use serde_json::json;

/// The real Placer, except that the kernel refuses every hard link while `refuses`.
#[derive(Default)]
struct Refusing {
    refuses: AtomicBool,
    tries: AtomicUsize,
}

impl Placer for Refusing {
    fn place(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        _: &[PlacementMethod],
        retire: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        let refused = self.refuses.load(Ordering::SeqCst);
        let method = match refused {
            true => PlacementMethod::Copy,
            false => PlacementMethod::Hardlink,
        };
        let job = job.clone();
        async move {
            let placed = FilePlacer.place(source, destination, &job, &[method], retire);
            Ok(Placed {
                copied_because: refused.then_some(LinkRefusal::Mount),
                ..placed.await?
            })
        }
        .boxed()
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        FilePlacer.probe(dir)
    }

    fn try_hardlink(
        &self,
        file: &Path,
        dir: &Path,
        methods: &[PlacementMethod],
    ) -> std::io::Result<LinkTried> {
        self.tries.fetch_add(1, Ordering::SeqCst);
        match self.refuses.load(Ordering::SeqCst) {
            true => Ok(LinkTried::Refused(LinkRefusal::Mount)),
            false => FilePlacer.try_hardlink(file, dir, methods),
        }
    }
}

const FILMS: [(&str, u16); 6] = [
    ("Dune", 2021),
    ("Heat", 1995),
    ("Arrival", 2016),
    ("Alien", 1979),
    ("Tenet", 2020),
    ("Sicario", 2015),
];

fn file_of(name: &str, year: u16) -> String {
    format!("{name}.{year}.1080p.WEB-DL-GROUP")
}

fn rig(world: World, placer: &Arc<Refusing>) -> Rig {
    let releases = (FILMS.iter())
        .map(|(name, year)| release_from("tracker", &file_of(name, *year)))
        .collect();
    let tracker = FakeFeed::finding(releases);
    Rig::with(world, hd(), |plugins| {
        plugins.indexers = common::indexers(vec![("tracker", tracker)]);
        plugins.placer = placer.clone();
    })
}

/// Sends the film at `at` in [`FILMS`] to the client and finishes it there.
async fn downloaded(rig: &Rig, at: usize) {
    let (name, year) = FILMS[at];
    let (want, _) = rig
        .matched_film(name, year, "hd", PartState::Missing, None)
        .await;
    rig.engine.search(want.id.clone()).await.unwrap();
    rig.engine.tick().await.unwrap();
    finished(rig, at);
}

/// Finishes the client's Download of the film at `at`.
fn finished(rig: &Rig, at: usize) {
    let (name, year) = FILMS[at];
    let path = rig.path(format!("downloads/{}.mkv", file_of(name, year)));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"the film").unwrap();
    let id = ClientDownloadId::new(format!("fake-{}", at + 1));
    rig.client
        .complete(&id, vec![DownloadFile { path, bytes: 8 }]);
}

#[tokio::test]
async fn the_hardlink_check_claims_only_what_it_tried() {
    let placer = Arc::new(Refusing::default());
    let rig = rig(World::new(), &placer);
    let films = rig.path("films");
    let state = async || {
        let input = json!({"path": films, "media_path_id": "films", "hardlink": true});
        rig.call("media_path_check", input).await["hardlink"]["state"].clone()
    };
    assert_eq!(state().await, "not_checked", "no finished download");
    downloaded(&rig, 0).await;
    assert_eq!(state().await, "works");
    let left = std::fs::read_dir(&films).unwrap().count();
    assert_eq!(left, 0, "the link is removed");
    placer.refuses.store(true, Ordering::SeqCst);
    assert_eq!(state().await, "refused");
    let unasked = rig
        .call(
            "media_path_check",
            json!({"path": films, "media_path_id": "films"}),
        )
        .await;
    assert_eq!(unasked.get("hardlink"), None);
}

/// Shadow writes nothing into a Media path, a link included.
#[tokio::test]
async fn in_shadow_no_hardlink_is_tried() {
    let placer = Arc::new(Refusing::default());
    let mut world = World::new();
    world.mode = Mode::Shadow;
    let rig = rig(world, &placer);
    let release = release_from("tracker", &file_of("Dune", 2021));
    let link = magnet_link(&release).await.unwrap();
    rig.client.add(&release, link).await.unwrap();
    finished(&rig, 0);
    let input = json!({"path": rig.path("films"), "media_path_id": "films", "hardlink": true});
    let checked = rig.call("media_path_check", input).await;
    assert_eq!(checked["hardlink"]["state"], "not_checked", "{checked}");
    assert_eq!(placer.tries.load(Ordering::SeqCst), 0);
}

/// One Warning however many files are copied; a link that works closes it; a dismissed one never
/// comes back.
#[tokio::test]
async fn a_refused_hardlink_warns_once_and_never_again_once_dismissed() {
    let placer = Arc::new(Refusing::default());
    let rig = rig(World::new(), &placer);
    let placed = async |at: usize, refused: bool| {
        placer.refuses.store(refused, Ordering::SeqCst);
        downloaded(&rig, at).await;
        rig.engine.tick().await.unwrap();
        assert_eq!(rig.live().await.len(), at + 1, "placed");
        rig.open_warnings(WarningKind::HardlinkRefused).await
    };
    let first = placed(0, true).await;
    assert_eq!(first.len(), 1, "the first copy");
    let second = placed(1, true).await;
    assert_eq!(second.len(), 1, "the second copy");
    assert_eq!(second[0].id, first[0].id);
    assert_eq!(placed(2, false).await, [], "a link worked");

    let again = placed(3, true).await;
    let id = again[0].id.clone();
    rig.call("warning_dismiss", json!({"warning_id": id})).await;
    for (at, refused, case) in [(4, false, "a link worked"), (5, true, "copied again")] {
        let open = placed(at, refused).await;
        assert_eq!(open.len(), 1, "{case}");
        assert_eq!(open[0].id, id, "{case}");
        assert!(open[0].dismissed.is_some(), "{case}");
    }
}
