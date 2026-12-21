//! A long unpack runs apart from the worker's round (#1465): other Jobs move meanwhile, and
//! a cancel waits for it, then places nothing. The real Unpack, HeaderReader and Placer on a
//! temp folder; the unpack takes clock time on the paused clock.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests set up and read their own files"
)]

mod common;

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, WantId};
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFile, IndexerProtocol, Processed, Processor,
};
use bowerbird_core::{OperationError, PartState};
use bowerbird_engine::{Engine, EngineSettings, Job, JobState, Plugins, Stage};
use bowerbird_files::placer::FilePlacer;
use bowerbird_files::process::{HeaderReader, Unpack};
use bowerbird_library::OwnFolders;
use bowerbird_wants::want;
use common::World;
use futures::FutureExt as _;
use futures::future::BoxFuture;
use tokio::time::Instant;

/// How long the stand-in unpack takes.
const UNPACK: Duration = Duration::from_secs(3600);
/// An AVI header, 1h 52m at 1920x800.
const VIDEO: &[u8] = include_bytes!("fixtures/ffmpeg/film-1h52m-1920x800.avi");
const PACKED: &str = "Copper.Valley.2021.1080p.WEB-DL-GROUP";
const LOOSE: &str = "Paper.Kite.2019.1080p.WEB-DL-GROUP";

/// The real Unpack, after `UNPACK` of clock time.
struct SlowUnpack;

impl Processor for SlowUnpack {
    fn takes(&self, file: &DownloadFile) -> bool {
        Unpack.takes(file)
    }

    fn process<'a>(
        &'a self,
        taken: &'a [DownloadFile],
        into: &'a Path,
    ) -> BoxFuture<'a, Result<Processed, OperationError>> {
        async move {
            // On the paused clock: it ends only when the test's clock passes `UNPACK`.
            tokio::time::sleep_until(Instant::now() + UNPACK).await;
            Unpack.process(taken, into).await
        }
        .boxed()
    }
}

struct Films {
    world: World,
    engine: Engine,
}

impl std::ops::Deref for Films {
    type Target = World;

    fn deref(&self) -> &World {
        &self.world
    }
}

fn films() -> Films {
    let mut world = World::new();
    let own_folders =
        OwnFolders::state(world.dir.path()).with("the cache folder", world.path("cache"));
    world.library_config = world.library_config.clone().with_own_folders(own_folders);
    let indexer: Arc<dyn IndexerProtocol> = FakeFeed::finding(vec![
        common::release_from("fake", PACKED),
        common::release_from("fake", LOOSE),
    ]);
    let indexers = BTreeMap::from([(IndexerId::new("fake"), indexer)]);
    let plugins = Plugins {
        indexers: Arc::new(move || indexers.clone()),
        profiles: common::profiles(serde_json::json!({"hd": {
            "levels": [{ "resolution": "any" }],
            "choose_after": "0s",
        }})),
        processor: Some(Arc::new(SlowUnpack)),
        container_reader: Arc::new(HeaderReader),
        placer: Arc::new(FilePlacer),
        ..world.plugins()
    };
    let settings = EngineSettings {
        take_files_it_cannot_check: false,
        ..world.settings()
    };
    let engine = world.engine(settings, plugins);
    Films { world, engine }
}

impl Films {
    /// A missing film's Want, searched, its Download added: the Job waits in Fetch.
    async fn wanted(&self, name: &str, year: u16) -> (WantId, Job) {
        let missing = PartState::Missing;
        let (want, _) = self.matched_film(name, year, "hd", missing, None).await;
        let mut jobs = self.engine.search(want.id.clone()).await.unwrap();
        assert_eq!(jobs.len(), 1, "{name}");
        self.engine.tick().await.unwrap();
        (want.id, jobs.remove(0))
    }

    /// Download `n` finished with `file` at `relative`.
    fn complete(&self, n: usize, relative: &str) {
        let path = self.path(relative);
        let bytes = std::fs::metadata(&path).unwrap().len();
        let id = ClientDownloadId::new(format!("fake-{n}"));
        self.client
            .complete(&id, vec![DownloadFile { path, bytes }]);
    }

    /// `PACKED`'s Download: the film in a zip, as a scene release packs it.
    fn packed(&self) -> String {
        let relative = format!("downloads/{PACKED}/copper.valley.2021.zip");
        let zip = self.path(&relative);
        std::fs::create_dir_all(zip.parent().unwrap()).unwrap();
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&zip).unwrap());
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        writer.start_file(format!("{PACKED}.avi"), stored).unwrap();
        writer.write_all(VIDEO).unwrap();
        writer.finish().unwrap();
        relative
    }

    /// `LOOSE`'s Download: the film as it is.
    fn loose(&self) -> String {
        let relative = format!("downloads/{LOOSE}/{LOOSE}.avi");
        let path = self.path(&relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, VIDEO).unwrap();
        relative
    }

    /// One worker round, which waits on no file task.
    async fn round(&self) {
        self.engine.round_at(common::now()).await.unwrap();
    }

    async fn job(&self, job: &Job) -> Job {
        self.world.job(&self.engine, job).await.0
    }

    /// Every file under `films`, as paths below it, hidden folders included.
    fn in_films(&self) -> Vec<String> {
        fn walk(root: &Path, dir: &Path, found: &mut Vec<String>) {
            // Read while the file work may remove its Unpack folder.
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(root, &path, found);
                } else {
                    let below = path.strip_prefix(root).unwrap();
                    found.push(below.to_string_lossy().into_owned());
                }
            }
        }
        let root = self.path("films");
        let mut found = Vec::new();
        walk(&root, &root, &mut found);
        found.sort();
        found
    }
}

#[tokio::test(start_paused = true)]
async fn another_job_moves_on_while_one_unpacks() {
    let f = films();
    let (_, packed) = f.wanted("Copper Valley", 2021).await;
    let (_, loose) = f.wanted("Paper Kite", 2019).await;
    let packed_download = f.packed();
    f.complete(1, &packed_download);
    let started = Instant::now();
    f.round().await;
    let job = f.job(&packed).await;
    assert_eq!((job.stage, job.state), (Stage::Process, JobState::Running));

    let loose_download = f.loose();
    f.complete(2, &loose_download);
    f.round().await;
    assert!(started.elapsed() < UNPACK, "the round waited on the unpack");
    let job = f.job(&loose).await;
    assert_eq!(
        (job.stage, job.state),
        (Stage::Process, JobState::Running),
        "past Fetch, in line behind the unpack"
    );
    assert_eq!(f.in_films(), Vec::<String>::new());

    f.engine.tick().await.unwrap();
    assert!(started.elapsed() >= UNPACK);
    assert_eq!(f.job(&packed).await.state, JobState::Succeeded);
    assert_eq!(f.job(&loose).await.state, JobState::Succeeded);
    assert_eq!(
        f.in_films(),
        [
            "Copper Valley (2021)/Copper Valley (2021) [WEBDL-1080p].avi",
            "Paper Kite (2019)/Paper Kite (2019) [WEBDL-1080p].avi",
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_cancel_mid_unpack_waits_for_it_and_places_nothing() {
    let f = films();
    let (want_id, packed) = f.wanted("Copper Valley", 2021).await;
    let download = f.packed();
    f.complete(1, &download);
    f.round().await;
    let bus = f.bus.clone();
    f.store
        .call(move |c| want::cancel(c, &bus, &want_id, "local"))
        .await
        .unwrap();

    f.round().await;
    let job = f.job(&packed).await;
    assert_eq!(
        (job.stage, job.state),
        (Stage::Process, JobState::Running),
        "the Download's files are in use until the unpack ends"
    );

    f.engine.tick().await.unwrap();
    assert_eq!(f.job(&packed).await.state, JobState::Canceled);
    assert_eq!(
        f.in_films(),
        Vec::<String>::new(),
        "no file, no Unpack folder"
    );
    assert!(f.live().await.is_empty());
    assert!(f.path(&download).exists(), "the Download is left as it was");
}

/// A cancel the round reads after the task placed the film: the file is recorded, never
/// left in the Library unknown.
#[tokio::test(start_paused = true)]
async fn a_cancel_after_the_film_is_placed_records_it() {
    let f = films();
    let (want_id, packed) = f.wanted("Copper Valley", 2021).await;
    let download = f.packed();
    f.complete(1, &download);
    f.round().await;
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    while f.in_films().iter().all(|file| file.starts_with('.')) {
        assert!(std::time::Instant::now() < deadline, "never placed");
        tokio::time::advance(Duration::from_secs(60)).await;
    }
    let bus = f.bus.clone();
    f.store
        .call(move |c| want::cancel(c, &bus, &want_id, "local"))
        .await
        .unwrap();

    f.engine.tick().await.unwrap();
    assert_eq!(f.job(&packed).await.state, JobState::Succeeded);
    assert_eq!(
        f.live().await,
        ["films:Copper Valley (2021)/Copper Valley (2021) [WEBDL-1080p].avi"]
    );
}

/// A Job waiting behind another's unpack stops at once; the unpack goes on and places.
#[tokio::test(start_paused = true)]
async fn a_cancel_while_waiting_behind_an_unpack_leaves_it_alone() {
    let f = films();
    let (_, packed) = f.wanted("Copper Valley", 2021).await;
    let (loose_want, loose) = f.wanted("Paper Kite", 2019).await;
    let packed_download = f.packed();
    f.complete(1, &packed_download);
    f.round().await;
    let loose_download = f.loose();
    f.complete(2, &loose_download);
    f.round().await;
    let bus = f.bus.clone();
    f.store
        .call(move |c| want::cancel(c, &bus, &loose_want, "local"))
        .await
        .unwrap();

    f.round().await;
    assert_eq!(f.job(&loose).await.state, JobState::Canceled);
    assert_eq!(f.job(&packed).await.state, JobState::Running);

    f.engine.tick().await.unwrap();
    assert_eq!(f.job(&packed).await.state, JobState::Succeeded);
    assert_eq!(
        f.in_films(),
        ["Copper Valley (2021)/Copper Valley (2021) [WEBDL-1080p].avi"]
    );
}

/// An unpack that fails after the cancel: the Job ends canceled and refuses nothing.
#[tokio::test(start_paused = true)]
async fn a_cancel_mid_unpack_that_fails_ends_canceled() {
    let f = films();
    let (want_id, packed) = f.wanted("Copper Valley", 2021).await;
    let relative = format!("downloads/{PACKED}/copper.valley.2021.zip");
    let zip = f.path(&relative);
    std::fs::create_dir_all(zip.parent().unwrap()).unwrap();
    std::fs::write(&zip, b"not a zip").unwrap();
    f.complete(1, &relative);
    f.round().await;
    let bus = f.bus.clone();
    f.store
        .call(move |c| want::cancel(c, &bus, &want_id, "local"))
        .await
        .unwrap();

    f.engine.tick().await.unwrap();
    let (job, steps) = f.world.job(&f.engine, &packed).await;
    assert_eq!(job.state, JobState::Canceled);
    assert!(
        steps.iter().all(|step| step.step != "refuse"),
        "the Release is not refused"
    );
}
