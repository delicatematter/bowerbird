//! A long unpack runs apart from the worker's round: other Jobs move meanwhile, and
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

use crate::common;

use std::io::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::WantId;
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile, Processed, Processor, UnpackLimits};
use bowerbird_core::{OperationError, PartState};
use bowerbird_engine::{Job, JobState, Stage};
use bowerbird_library::OwnFolders;
use bowerbird_library::Unpack;
use bowerbird_library::placer::FilePlacer;
use bowerbird_media_reader::HeaderReader;
use bowerbird_titles::want;
use common::{Rig, World, levels};
use futures::FutureExt as _;
use futures::future::BoxFuture;
use serde_json::json;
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
        limits: UnpackLimits,
    ) -> BoxFuture<'a, Result<Processed, OperationError>> {
        async move {
            // On the paused clock: it ends only when the test's clock passes `UNPACK`.
            tokio::time::sleep_until(Instant::now() + UNPACK).await;
            Unpack.process(taken, into, limits).await
        }
        .boxed()
    }
}

struct Films(Rig);

impl std::ops::Deref for Films {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.0
    }
}

fn films() -> Films {
    let mut world = World::new();
    let own_folders =
        OwnFolders::config(world.dir.path()).with("the cache folder", world.path("cache"));
    world.live_library = world.live_library.clone().with_own_folders(own_folders);
    world.storage.allow_unchecked_files = false;
    let found = [PACKED, LOOSE].map(|name| common::release_from("fake", name));
    Films(Rig::with(
        world,
        json!({ "hd": levels(&["any"]) }),
        |plugins| {
            plugins.indexers = common::indexers(vec![("fake", FakeFeed::finding(found.to_vec()))]);
            plugins.processor = Some(Arc::new(SlowUnpack));
            plugins.container_reader = Arc::new(HeaderReader);
            plugins.placer = Arc::new(FilePlacer);
        },
    ))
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

    async fn job_now(&self, job: &Job) -> (Stage, JobState) {
        let job = self.job(&self.engine, job).await.0;
        (job.stage, job.state)
    }

    async fn cancel(&self, want_id: WantId) {
        let bus = self.bus.clone();
        self.store
            .call(move |c| want::cancel(c, &bus, &want_id, "local"))
            .await
            .unwrap();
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

const COPPER_VALLEY: &str = "Copper Valley (2021)/Copper Valley (2021) [WEBDL-1080p].avi";
const PAPER_KITE: &str = "Paper Kite (2019)/Paper Kite (2019) [WEBDL-1080p].avi";

/// A second Job moves on while the first unpacks, and waits in line behind it. Canceled there,
/// it stops at once; the unpack goes on and places either way.
#[tokio::test(start_paused = true)]
async fn another_job_moves_on_or_is_canceled_while_one_unpacks() {
    for canceled in [false, true] {
        let case = format!("canceled in line: {canceled}");
        let f = films();
        let (_, packed) = f.wanted("Copper Valley", 2021).await;
        let (loose_want, loose) = f.wanted("Paper Kite", 2019).await;
        let packed_download = f.packed();
        f.complete(1, &packed_download);
        let started = Instant::now();
        f.round().await;
        let unpacking = (Stage::Process, JobState::Running);
        assert_eq!(f.job_now(&packed).await, unpacking, "{case}: one unpacks");

        let loose_download = f.loose();
        f.complete(2, &loose_download);
        f.round().await;
        assert!(started.elapsed() < UNPACK, "the round waited on the unpack");
        assert_eq!(
            f.job_now(&loose).await,
            unpacking,
            "{case}: past Fetch, in line behind the unpack"
        );
        assert_eq!(f.in_films(), Vec::<String>::new(), "{case}: in line");

        if canceled {
            f.cancel(loose_want).await;
            f.round().await;
            let state = f.job_now(&loose).await.1;
            assert_eq!(state, JobState::Canceled, "stopped at once");
            let state = f.job_now(&packed).await.1;
            assert_eq!(state, JobState::Running, "the unpack goes on");
        }

        f.engine.tick().await.unwrap();
        assert!(started.elapsed() >= UNPACK, "{case}: unpacked");
        let state = f.job_now(&packed).await.1;
        assert_eq!(state, JobState::Succeeded, "{case}: unpacked");
        let state = f.job_now(&loose).await.1;
        if canceled {
            assert_eq!(state, JobState::Canceled, "{case}: unpacked");
            assert_eq!(f.in_films(), [COPPER_VALLEY], "{case}: unpacked");
        } else {
            assert_eq!(state, JobState::Succeeded, "{case}: unpacked");
            assert_eq!(
                f.in_films(),
                [COPPER_VALLEY, PAPER_KITE],
                "{case}: unpacked"
            );
        }
    }
}

/// Whether the unpack then works or fails, the Job ends canceled: nothing is placed, and the
/// Release is not refused.
#[tokio::test(start_paused = true)]
async fn a_cancel_mid_unpack_waits_for_it_and_places_nothing() {
    for damaged in [false, true] {
        let case = format!("damaged: {damaged}");
        let f = films();
        let (want_id, packed) = f.wanted("Copper Valley", 2021).await;
        let download = f.packed();
        if damaged {
            std::fs::write(f.path(&download), b"not a zip").unwrap();
        }
        f.complete(1, &download);
        f.round().await;
        f.cancel(want_id).await;

        f.round().await;
        assert_eq!(
            f.job_now(&packed).await,
            (Stage::Process, JobState::Running),
            "{case}: the download's files are in use until the unpack ends"
        );

        f.engine.tick().await.unwrap();
        let (job, steps) = f.job(&f.engine, &packed).await;
        assert_eq!(job.state, JobState::Canceled, "{case}: unpack over");
        assert!(
            steps.iter().all(|step| step.step != "refuse"),
            "{case}: the release is not refused"
        );
        assert_eq!(
            f.in_films(),
            Vec::<String>::new(),
            "{case}: no file, no unpack folder"
        );
        assert!(f.live().await.is_empty(), "{case}: nothing recorded");
        assert!(
            f.path(&download).exists(),
            "{case}: the download is left as it was"
        );
    }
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
    f.cancel(want_id).await;

    f.engine.tick().await.unwrap();
    assert_eq!(f.job_now(&packed).await.1, JobState::Succeeded);
    assert_eq!(
        f.live().await,
        ["films:Copper Valley (2021)/Copper Valley (2021) [WEBDL-1080p].avi"]
    );
}
