//! A Media path whose disk hangs holds back no other.
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::OperationError;
use bowerbird_core::fake::FakePlacer;
use bowerbird_core::id::JobId;
use bowerbird_core::plugin::{
    DestinationPath, Placed, PlacedAs, PlacementMethod, Placer, Retire, SourcePath, StorageProbe,
};
use common::{Rig, World};
use futures::future::BoxFuture;
use serde_json::json;
use tokio::sync::{mpsc, watch};

/// The fake Placer, on whose `films` nothing answers while `hangs`.
struct Hanging {
    placer: FakePlacer,
    hangs: watch::Receiver<bool>,
    asked: mpsc::UnboundedSender<String>,
}

impl Hanging {
    async fn asks(&self, what: &str, media_path: &Path) {
        let name = media_path.file_name().unwrap().to_str().unwrap();
        self.asked.send(format!("{what} {name}")).unwrap();
        if name == "films" {
            let _ = self.hangs.clone().wait_for(|hangs| !hangs).await;
        }
    }
}

impl Placer for Hanging {
    fn place_file(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
        retire: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        self.placer
            .place_file(source, destination, job, methods, retire)
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        Box::pin(async move {
            self.asks("probe", &dir).await;
            self.placer.probe(dir).await
        })
    }

    fn check_copy(
        &self,
        from: PathBuf,
        into: PathBuf,
    ) -> BoxFuture<'_, Result<PlacedAs, OperationError>> {
        Box::pin(async move {
            self.asks("copy", &into).await;
            self.placer.check_copy(from, into).await
        })
    }
}

/// `films`, which hangs, and `tv`; what is asked of each.
fn rig() -> (Rig, watch::Sender<bool>, mpsc::UnboundedReceiver<String>) {
    let world =
        World::with_media_paths(|dir| ["films", "tv"].map(|id| (id, dir.join(id))).to_vec());
    let (hang, hangs) = watch::channel(true);
    let (sender, asked) = mpsc::unbounded_channel();
    let rig = Rig::with(world, json!({}), |plugins| {
        plugins.placer = Arc::new(Hanging {
            placer: FakePlacer::default(),
            hangs,
            asked: sender,
        });
    });
    (rig, hang, asked)
}

/// What `waited` gives, or a failure where the hung disk holds it.
async fn ends<T>(waited: impl Future<Output = T>) -> T {
    (tokio::time::timeout(Duration::from_secs(3600), waited).await).unwrap()
}

/// 5.6 and 5.48: `films` hangs at the start. `tv` is probed and checked, and `films` once its
/// disk answers.
#[tokio::test(start_paused = true)]
async fn a_disk_that_hangs_at_the_start_holds_back_no_other() {
    let (rig, hang, mut asked) = rig();
    rig.engine.start();
    for next in ["probe films", "probe tv", "copy tv"] {
        assert_eq!(ends(asked.recv()).await.unwrap(), next, "hangs");
    }
    hang.send_replace(false);
    for next in ["probe films", "copy films"] {
        assert_eq!(ends(asked.recv()).await.unwrap(), next, "answers");
    }
}

/// A disk that hangs is not asked again until it answers, and nothing is removed from it: the
/// removal could come once a Job writes there again. The other's leftovers go.
#[tokio::test(start_paused = true)]
async fn a_hung_disk_is_left_alone_until_it_answers() {
    let (rig, hang, mut asked) = rig();
    let [films, tv] = ["films", "tv"].map(|id| rig.path(id));
    let job = JobId::generate();
    let unpack = format!(".bowerbird-unpack-{job}");
    let placing = format!(".Dune.mkv.bowerbird-{job}");
    for media_path in [&films, &tv] {
        std::fs::create_dir(media_path.join(&unpack)).unwrap();
        let file = media_path.join(&placing);
        std::fs::write(&file, b"partial").unwrap();
        let (path, job) = (file.to_str().unwrap().to_owned(), job.clone());
        (rig.store)
            .call(move |c| {
                let sql = "INSERT INTO placing (path, job_id) VALUES (CAST(?1 AS BLOB), ?2)";
                c.execute(sql, (path, job))?;
                Ok(())
            })
            .await
            .unwrap();
    }
    let left =
        |media_path: &Path| [&unpack, &placing].map(|leftover| media_path.join(leftover).exists());
    let remove = async || {
        rig.engine.remove_placing_leftovers(None).await;
        rig.engine.remove_unpack_folders().await;
    };

    ends(rig.engine.check_copies(true)).await.unwrap();
    assert_eq!(asked.try_recv().unwrap(), "copy films");
    assert_eq!(asked.try_recv().unwrap(), "copy tv");
    rig.engine.check_copies(false).await.unwrap();
    assert!(asked.try_recv().is_err(), "asked again while it hangs");
    remove().await;
    assert_eq!(left(&films), [true, true], "hangs");
    assert_eq!(left(&tv), [false, false], "the other");

    hang.send_replace(false);
    while asked.is_empty() {
        tokio::task::yield_now().await;
        rig.engine.check_copies(false).await.unwrap();
    }
    assert_eq!(asked.try_recv().unwrap(), "copy films", "answers");
    remove().await;
    assert_eq!(left(&films), [false, false], "answers");
}
