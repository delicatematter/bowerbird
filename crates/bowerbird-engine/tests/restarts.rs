//! A show episode's Job cut short by a crash, then picked up by a fresh Engine over the same
//! store and download client, with the real Unpack, HeaderReader and Placer (BEHAVIORS.md 7.4).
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
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use bowerbird_core::fake::{FakeDownloadClient, FakeFeed, FakeMetadataSource};
use bowerbird_core::id::{JobId, MediaPathId, ProfileId};
use bowerbird_core::plugin::{
    ClientDownload, ClientDownloadId, Container, ContainerReader, DestinationPath, DownloadClient,
    DownloadClientKind, DownloadFile, DownloadFiles, FetchedLink, PartMetadata, Placed,
    PlacementMethod, Placer, Processed, Processor, ReadFailure, ReleaseDates, RemoveFiles, Retire,
    SourcePath, StorageProbe, TitleMetadata, TorrentFile, UnpackLimits,
};
use bowerbird_core::{ExternalIds, Kind, OperationError, Release, Scope};
use bowerbird_engine::{Engine, Job, JobState, Plugins, Stage};
use bowerbird_files::placer::FilePlacer;
use bowerbird_files::process::{HeaderReader, Unpack};
use bowerbird_library::OwnFolders;
use bowerbird_wants::want::{self, NewWant};
use common::{Rig, World, levels, release_from};
use futures::FutureExt as _;
use futures::future::BoxFuture;
use tokio::sync::Notify;

const CHOSEN: &str = "Gravel.Harbor.S01E01.1080p.WEB-DL-GROUP";
const PLACED: &str = "Gravel Harbor (2024)/Season 01/Gravel Harbor - S01E01 [WEBDL-1080p].avi";
/// An AVI header, 1h 52m at 1920x800: HeaderReader passes it as an episode.
const VIDEO: &[u8] = include_bytes!("fixtures/ffmpeg/film-1h52m-1920x800.avi");

/// `Moving` is between the move's two renames, the video at its placing name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Point {
    Added,
    Unpacked,
    Verifying,
    Moving,
    Placed,
}

/// The one crash a test arms; the plugin that reaches it never returns.
#[derive(Default)]
struct Crash {
    armed: Mutex<Option<Point>>,
    hit: Notify,
}

impl Crash {
    fn arm(&self, point: Point) {
        *self.armed.lock().unwrap() = Some(point);
    }

    fn here(&self, point: Point) -> bool {
        let mut armed = self.armed.lock().unwrap();
        let here = *armed == Some(point);
        if here {
            *armed = None;
        }
        here
    }

    async fn die(&self) {
        self.hit.notify_one();
        std::future::pending::<()>().await;
    }
}

/// The World's FakeDownloadClient, crashing at Added.
struct Client(Arc<FakeDownloadClient>, Arc<Crash>);

impl DownloadClient for Client {
    fn kind(&self) -> DownloadClientKind {
        self.0.kind()
    }

    fn address(&self) -> String {
        self.0.address()
    }

    fn ids_of(&self, release: &Release, fetched: &FetchedLink) -> Vec<ClientDownloadId> {
        self.0.ids_of(release, fetched)
    }

    fn takes_folder<'a>(&'a self, folder: &'a Path) -> BoxFuture<'a, Result<(), OperationError>> {
        self.0.takes_folder(folder)
    }

    fn add<'a>(
        &'a self,
        release: &'a Release,
        fetched: FetchedLink,
        folder: &'a Path,
    ) -> BoxFuture<'a, Result<ClientDownloadId, OperationError>> {
        async move {
            let added = self.0.add(release, fetched, folder).await;
            if self.1.here(Point::Added) {
                self.1.die().await;
            }
            added
        }
        .boxed()
    }

    fn add_over_files<'a>(
        &'a self,
        release: &'a Release,
        torrent: &'a TorrentFile,
        folder: &'a Path,
    ) -> BoxFuture<'a, Result<ClientDownloadId, OperationError>> {
        self.0.add_over_files(release, torrent, folder)
    }

    fn check_again<'a>(
        &'a self,
        id: &'a ClientDownloadId,
    ) -> BoxFuture<'a, Result<(), OperationError>> {
        self.0.check_again(id)
    }

    fn start<'a>(&'a self, id: &'a ClientDownloadId) -> BoxFuture<'a, Result<(), OperationError>> {
        self.0.start(id)
    }

    fn downloads<'a>(
        &'a self,
        ids: &'a [ClientDownloadId],
    ) -> BoxFuture<'a, Result<Vec<ClientDownload>, OperationError>> {
        self.0.downloads(ids)
    }

    fn files<'a>(
        &'a self,
        id: &'a ClientDownloadId,
    ) -> BoxFuture<'a, Result<DownloadFiles, OperationError>> {
        self.0.files(id)
    }

    fn shares_files<'a>(
        &'a self,
        id: &'a ClientDownloadId,
    ) -> BoxFuture<'a, Result<bool, OperationError>> {
        self.0.shares_files(id)
    }

    fn remove<'a>(
        &'a self,
        id: &'a ClientDownloadId,
        files: RemoveFiles,
    ) -> BoxFuture<'a, Result<(), OperationError>> {
        self.0.remove(id, files)
    }

    fn list(&self) -> BoxFuture<'_, Result<Vec<ClientDownload>, OperationError>> {
        self.0.list()
    }

    fn why_stuck<'a>(
        &'a self,
        id: &'a ClientDownloadId,
    ) -> BoxFuture<'a, Result<Option<String>, OperationError>> {
        self.0.why_stuck(id)
    }
}

struct Unpacking(Arc<Crash>);

impl Processor for Unpacking {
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
            let processed = Unpack.process(taken, into, limits).await;
            if self.0.here(Point::Unpacked) {
                self.0.die().await;
            }
            processed
        }
        .boxed()
    }
}

struct Reading(Arc<Crash>);

impl ContainerReader for Reading {
    fn read<'a>(&'a self, path: &'a Path) -> BoxFuture<'a, Result<Option<Container>, ReadFailure>> {
        async move {
            if self.0.here(Point::Verifying) {
                self.0.die().await;
            }
            HeaderReader.read(path).await
        }
        .boxed()
    }
}

/// FilePlacer, crashing at Moving or Placed when the destination is in the Library.
struct Placing {
    library: PathBuf,
    crash: Arc<Crash>,
}

impl Placer for Placing {
    fn place(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
        retire: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        let job = job.clone();
        let methods = methods.to_vec();
        async move {
            let into_library = destination.as_path().starts_with(&self.library);
            if into_library && self.crash.here(Point::Moving) {
                let temp = destination.placing_path(&job).unwrap();
                std::fs::create_dir_all(temp.parent().unwrap()).unwrap();
                std::fs::rename(source.as_path(), &temp).unwrap();
                self.crash.die().await;
            }
            let placed = FilePlacer
                .place(source, destination, &job, &methods, retire)
                .await;
            if into_library && self.crash.here(Point::Placed) {
                self.crash.die().await;
            }
            placed
        }
        .boxed()
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        FilePlacer.probe(dir)
    }
}

struct Show {
    rig: Rig,
    crash: Arc<Crash>,
}

impl std::ops::Deref for Show {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

/// Gravel Harbor (2024), one aired episode; the Indexer has it at 1080p and 720p.
fn show() -> Show {
    let mut world = World::with_media_paths(|dir| vec![("shows", dir.join("shows"))]);
    let own_folders =
        OwnFolders::config(world.dir.path()).with("the cache folder", world.path("cache"));
    world.library_config = world.library_config.clone().with_own_folders(own_folders);
    let crash = Arc::new(Crash::default());
    let episode = PartMetadata {
        absolute: None,
        running_minutes: None,
        season: Some(1),
        number: Some(1),
        name: None,
        release_dates: ReleaseDates {
            air: Some("2024-03-01".into()),
            ..ReleaseDates::default()
        },
        tvdb_id: None,
    };
    let metadata_source = Arc::new(FakeMetadataSource {
        titles: vec![TitleMetadata {
            ids: ExternalIds {
                tvdb_id: Some(900_001),
                ..ExternalIds::default()
            },
            parts: vec![episode],
            ..TitleMetadata::new(Kind::Show, "Gravel Harbor", Some(2024))
        }],
    });
    let indexer = FakeFeed::finding(vec![
        release_from("fake", "Gravel.Harbor.S01E01.720p.WEB-DL-GROUP"),
        release_from("fake", CHOSEN),
    ]);
    world.storage.allow_unchecked_files = false;
    let client = Client(world.client.clone(), crash.clone());
    let placer = Placing {
        library: world.path("shows"),
        crash: crash.clone(),
    };
    let profiles = serde_json::json!({ "hd": levels(&["any"]) });
    let rig = Rig::with(world, profiles, |plugins| {
        *plugins = Plugins {
            metadata_source,
            indexers: common::indexers(vec![("fake", indexer)]),
            download_client: common::always(Arc::new(client)),
            processor: Some(Arc::new(Unpacking(crash.clone()))),
            container_reader: Arc::new(Reading(crash.clone())),
            placer: Arc::new(placer),
            ..plugins.clone()
        };
    });
    Show { rig, crash }
}

impl Show {
    fn engine(&self) -> Engine {
        (self.world).engine(self.settings.clone(), self.plugins.clone())
    }

    /// The Want, matched, with its Job started: the first Engine's.
    async fn wanted(&self) -> Engine {
        let bus = self.bus.clone();
        self.store
            .call(move |c| {
                let new = NewWant {
                    kind: Kind::Show,
                    name: "Gravel Harbor".into(),
                    year: Some(2024),
                    ids: ExternalIds::default(),
                    scope: Scope::default(),
                    profile_id: ProfileId::new("hd"),
                };
                want::add(c, &bus, new, "local")
            })
            .await
            .unwrap();
        let engine = self.engine();
        engine.pace_at(bowerbird_core::date::now_seconds()).await;
        engine
    }

    /// Runs `engine` until the armed plugin dies, and drops it there.
    async fn crash(&self, engine: Engine, at: Point) {
        self.crash.arm(at);
        tokio::select! {
            ended = engine.tick() => panic!("{at:?}: the run ended without the crash: {ended:?}"),
            () = self.crash.hit.notified() => {}
        }
    }

    /// A fresh Engine over the same store and client, before its worker's first round.
    /// Copies the startup steps of `Engine::start` in engine.rs: keep the two in step.
    async fn started(&self) -> Engine {
        let engine = self.engine();
        engine.remove_placing_leftovers().await;
        engine.remove_unpack_folders(None).await;
        engine.check_client_configured().await;
        engine
    }

    /// [`Self::started`], after one worker round.
    async fn restart(&self) -> Engine {
        let engine = self.started().await;
        engine.tick().await.unwrap();
        engine
    }

    /// The Download finished: the episode in a zip, as a scene release packs it.
    fn complete(&self) {
        let zip = self.path(format!("downloads/{CHOSEN}/gravel.harbor.s01e01.zip"));
        std::fs::create_dir_all(zip.parent().unwrap()).unwrap();
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&zip).unwrap());
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        writer.start_file(format!("{CHOSEN}.avi"), stored).unwrap();
        writer.write_all(VIDEO).unwrap();
        writer.finish().unwrap();
        let bytes = std::fs::metadata(&zip).unwrap().len();
        self.client.complete(
            &ClientDownloadId::new("fake-1"),
            vec![DownloadFile { path: zip, bytes }],
        );
    }

    /// The one Job, through `job_list`.
    async fn job(&self) -> Job {
        let output = self.call("job_list", serde_json::json!({})).await;
        let items = output["items"].as_array().unwrap();
        assert_eq!(items.len(), 1, "{output:#}");
        serde_json::from_value(items[0].clone()).unwrap()
    }

    async fn events_named(&self, name: &'static str) -> u32 {
        self.store
            .call(move |c| {
                Ok(
                    c.query_row("SELECT count(*) FROM event WHERE name = ?1", [name], |r| {
                        r.get(0)
                    })?,
                )
            })
            .await
            .unwrap()
    }

    /// Each media file's path in its Media path.
    async fn media_files(&self) -> Vec<String> {
        self.store
            .call(|c| {
                let mut statement = c.prepare("SELECT path FROM media_file ORDER BY path")?;
                let rows = statement.query_map([], |r| r.get(0))?;
                Ok(rows.collect::<Result<_, _>>()?)
            })
            .await
            .unwrap()
    }

    /// Every file under `relative`, as paths below it.
    fn files_under(&self, relative: &str) -> Vec<String> {
        fn walk(root: &Path, dir: &Path, found: &mut Vec<String>) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(root, &path, found);
                } else {
                    let below = path.strip_prefix(root).unwrap();
                    found.push(below.to_string_lossy().into_owned());
                }
            }
        }
        let root = self.path(relative);
        let mut found = Vec::new();
        walk(&root, &root, &mut found);
        found.sort();
        found
    }

    /// The Job placed the episode exactly once, and left no Unpack folder or placing file.
    async fn placed_once(&self, case: &str) {
        let job = self.job().await;
        assert_eq!(job.state, JobState::Succeeded, "{case}: {job:?}");
        assert_eq!(self.files_under("shows"), [PLACED], "{case}");
        assert_eq!(
            std::fs::read(self.path(format!("shows/{PLACED}"))).unwrap(),
            VIDEO,
            "{case}"
        );
        assert_eq!(self.media_files().await, [PLACED], "{case}");
        assert_eq!(self.events_named("title.placed").await, 1, "{case}");
        assert_eq!(
            self.files_under("downloads"),
            [format!("{CHOSEN}/gravel.harbor.s01e01.zip")],
            "{case}: the download keeps seeding"
        );
    }
}

/// A crash after the client took the torrent but before its id was saved. The restart
/// adds the same Release again, which the client answers with the torrent it holds: one
/// Download, never another Release.
#[tokio::test]
async fn a_restart_between_adding_and_saving_the_id_keeps_one_download() {
    let s = show();
    let first = s.wanted().await;
    s.crash(first, Point::Added).await;
    assert_eq!(s.taken(), [CHOSEN]);
    let job = s.job().await;
    assert_eq!((job.stage, job.client_download_id), (Stage::Fetch, None));

    let restarted = s.restart().await;
    assert_eq!(
        s.taken(),
        [CHOSEN, CHOSEN],
        "added once more, the same release"
    );
    let held = s.client.list().await.unwrap();
    assert_eq!(held.len(), 1, "{held:?}");
    let job = s.job().await;
    assert_eq!(
        job.client_download_id,
        Some(ClientDownloadId::new("fake-1"))
    );
    assert_eq!(s.events_named("title.download_started").await, 1);

    restarted.tick().await.unwrap();
    assert_eq!(s.taken().len(), 2, "never a third add");
    s.complete();
    restarted.tick().await.unwrap();
    s.placed_once("after the restart").await;
}

/// A crash at each point between the finished Download and the recorded file. The
/// restart's Job runs the rest again: the episode is placed once, and nothing of the cut
/// run is left in the Library.
///
/// After the rename, the Job's placer step says the file was placed before a restart, not that
/// a repeat take found it in place. A scan before the Job's next round leaves the
/// unrecorded file to the Job.
#[tokio::test]
async fn a_restart_while_unpacking_verifying_or_placing_places_the_episode_once() {
    for (at, scans) in [
        (Point::Unpacked, false),
        (Point::Verifying, false),
        (Point::Moving, false),
        (Point::Placed, false),
        (Point::Placed, true),
    ] {
        let case = format!("{at:?}, scans {scans}");
        let s = show();
        let first = s.wanted().await;
        first.tick().await.unwrap();
        s.complete();
        s.crash(first, at).await;
        let job = s.job().await;
        assert_eq!(
            (job.stage, job.state),
            (Stage::Process, JobState::Running),
            "{case}: crashed"
        );
        assert!(s.media_files().await.is_empty(), "{case}: crashed");
        if at == Point::Placed {
            assert_eq!(s.files_under("shows"), [PLACED], "{case}: crashed");
        }

        let restarted = s.started().await;
        if scans {
            let scanned = restarted.scan_library().await.unwrap().unwrap();
            let shows = &scanned.media_paths[&MediaPathId::new("shows")];
            assert_eq!(
                (shows.adopted, shows.unmatched),
                (0, 0),
                "{case}: the placed file is the job's: {scanned:#?}"
            );
            assert!(s.media_files().await.is_empty(), "{case}: scanned");
        }
        restarted.tick().await.unwrap();
        s.placed_once(&format!("{case}: first round")).await;
        if at == Point::Placed {
            let (_, steps) = s.world.job(&restarted, &job).await;
            let placer: Vec<&str> = (steps.iter())
                .filter(|step| step.step == "placer")
                .map(|step| step.reason.as_str())
                .collect();
            assert_eq!(placer.len(), 1, "{case}: {steps:#?}");
            assert!(
                placer[0].ends_with(", placed before a restart"),
                "{case}: {steps:#?}"
            );
        }
        restarted.tick().await.unwrap();
        s.placed_once(&format!("{case}: second round")).await;
    }
}
