//! Partial cross-seeding, BEHAVIORS 5.51: a Release with the same video and other small files, from
//! a folder of its own with hard links to the video. Each test ends with every held file as it was
//! ([`Partials::held_as_before`]).
#![allow(clippy::disallowed_methods, reason = "tests set up their own files")]
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use std::fs;
use std::os::unix::fs::{FileExt as _, MetadataExt as _, symlink};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use bowerbird_core::fake::{FakeDownloadClient, FakeFeed, FakePlacer, torrent_of_files};
use bowerbird_core::id::{IndexerId, JobId};
use bowerbird_core::plugin::{
    ClientDownloadId, DestinationPath, DownloadClient as _, DownloadClientKind, DownloadFigures,
    DownloadFile, DownloadState, Placed, PlacedAs, PlacementMethod, Placer, Retire, SourcePath,
    StorageProbe, TorrentFile,
};
use bowerbird_core::{
    ErrorKind, Mode, OperationError, PartState, Release, RemoveWhen, Size, TorrentHashes, date,
};
use bowerbird_engine::CrossSeedTo;
use bowerbird_files::placer::FilePlacer;
use futures::FutureExt as _;
use futures::future::{self, BoxFuture};
use serde_json::{Value, json};

use crate::common::{self, DAY, Rig, Saving, World, levels, managed};

const NAME: &str = "Heron.2020.1080p.WEB-DL-GROUP";
/// As another Tracker writes it.
const AWAY_NAME: &str = "Heron 2020 1080p WEB-DL-GROUP";
const VIDEO: &str = "Heron.2020.1080p.WEB-DL-GROUP.mkv";
const NFO: &str = "Heron.2020.1080p.WEB-DL-GROUP.nfo";
const PIECE: usize = 1000;
/// The nfo of the other Tracker comes first, so its last piece is an edge piece.
const NFO_BYTES: usize = 1500;
const TO_FETCH: u64 = 2000;
const MAX_DOWNLOAD: &str = "security.max_partial_download";
const MAX_PIECE: &str = "security.max_partial_piece_size";
const PROGRAMS: &str = "security.refuse_programs.enabled";

fn size(bytes: u64) -> String {
    Size::from_bytes(bytes).to_string()
}
const WHOLE: u64 = 41_500;

const MINUTE: i64 = 60;
const HOUR: i64 = 3600;

fn film() -> Vec<u8> {
    (0..40_000_u32).map(|at| (at % 251) as u8).collect()
}

fn torrent() -> TorrentFile {
    torrent_of_files(NAME, &[(NFO, &[b'n'; NFO_BYTES]), (VIDEO, &film())], PIECE)
}

fn hash() -> String {
    match TorrentHashes::of(&torrent().0) {
        Some(TorrentHashes::V1(hash)) => hash.as_str().to_owned(),
        other => panic!("{other:?}"),
    }
}

fn first() -> ClientDownloadId {
    ClientDownloadId::new("fake-1")
}

fn second() -> ClientDownloadId {
    ClientDownloadId::new("fake-2")
}

fn no_answer() -> OperationError {
    OperationError::new(ErrorKind::Unavailable, "no answer")
}

/// How the disk takes a hard link into a cross-seed's folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Disk {
    Links,
    CannotLink,
    /// It says it linked.
    Copies,
    /// The second one fails.
    LinksOne,
}

/// A link into a cross-seed's folder is the real Placer's, every other placement [`FakePlacer`]'s.
struct LinkPlacer {
    disk: Mutex<Disk>,
    links: Mutex<usize>,
    other: FakePlacer,
}

impl Placer for LinkPlacer {
    fn place_file(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
        retire: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        let (from, to) = (
            source.as_path().to_owned(),
            destination.as_path().to_owned(),
        );
        if !to.to_str().unwrap().contains(".bowerbird-seed") {
            return self
                .other
                .place_file(source, destination, job, methods, retire);
        }
        assert_eq!(methods, [PlacementMethod::Hardlink], "never a copy");
        let disk = *self.disk.lock().unwrap();
        if disk == Disk::Links {
            *self.links.lock().unwrap() += 1;
            return FilePlacer.place_file(source, destination, job, methods, retire);
        }
        *self.links.lock().unwrap() += 1;
        if disk == Disk::CannotLink {
            return future::ready(Err(no_answer())).boxed();
        }
        if disk == Disk::LinksOne && *self.links.lock().unwrap() > 1 {
            let error = OperationError::new(ErrorKind::Internal, "disk full");
            return future::ready(Err(error)).boxed();
        }
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        match disk {
            Disk::Copies => fs::write(&to, fs::read(from).unwrap()).unwrap(),
            _ => fs::hard_link(from, &to).unwrap(),
        }
        let placed = Placed {
            method: PlacementMethod::Hardlink,
            placed_as: PlacedAs::HardLink,
            bytes: fs::metadata(to).unwrap().len(),
            fell_back: Vec::new(),
        };
        future::ready(Ok(placed)).boxed()
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        self.other.probe(dir)
    }
}

/// The film from `home`, in a folder with its nfo. `away` has it with another nfo.
struct Partials {
    rig: Rig,
    away: Arc<FakeFeed>,
    /// What is cross-seeded to `away`.
    to: Arc<Mutex<Option<CrossSeedTo>>>,
    saving: Saving,
    placer: Arc<LinkPlacer>,
    start: i64,
    /// Each held file's path, inode and bytes.
    held: Vec<(PathBuf, u64, Vec<u8>)>,
}

impl Partials {
    /// The Download is under way. `home` seeds `home_days`, `away` two.
    async fn new(home_days: u32) -> Self {
        let listed = |tracker: &str, name: &str, bytes: u64| Release {
            bytes: Some(bytes),
            seeders: Some(if tracker == "home" { 90 } else { 5 }),
            ..common::release_from(tracker, name)
        };
        let home = FakeFeed::finding(vec![listed("home", NAME, 40_300)]);
        let away = FakeFeed::finding(vec![listed("away", AWAY_NAME, 40_300)]);
        let to = Arc::new(Mutex::new(Some(CrossSeedTo::Partial)));
        let placer = Arc::new(LinkPlacer {
            disk: Mutex::new(Disk::Links),
            links: Mutex::default(),
            other: FakePlacer::default(),
        });
        let profile = json!({ "up": levels(&["1080p"]) });
        let mut rig = Rig::with(World::new(), profile, |plugins| {
            plugins.indexers = common::indexers(vec![("home", home), ("away", away.clone())]);
            plugins.seeding_rules = Arc::new(move |tracker| {
                let (ratio, days) = match tracker.as_str() {
                    "away" => (Some(1.0), 2),
                    _ => (None, home_days),
                };
                managed(ratio, Some(days), RemoveWhen::Any)
            });
            let to = Arc::clone(&to);
            plugins.cross_seeding = Arc::new(move |tracker: &IndexerId| {
                (*to.lock().unwrap()).filter(|_| tracker.as_str() == "away")
            });
            plugins.placer = placer.clone();
        });
        let (engine, saving) = rig.saving_engine(rig.plugins.clone());
        rig.engine = engine;
        saving.save("storage.allow_unchecked_files", json!(true));
        saving.save(MAX_DOWNLOAD, json!(size(TO_FETCH)));
        let wanted = rig.matched_film("Heron", 2020, "up", PartState::Missing, None);
        let title_id = wanted.await.0.title.id;
        rig.engine.search_title(title_id).await.unwrap();
        let start = common::now();
        rig.engine.tick_at(start).await.unwrap();
        assert_eq!(rig.taken(), [NAME], "taken from home");
        let folder = rig.client.added_to()[0].join(NAME);
        fs::create_dir_all(&folder).unwrap();
        let held = [(VIDEO, film()), (NFO, vec![b'h'; 300])].map(|(name, bytes)| {
            let path = folder.join(name);
            fs::write(&path, &bytes).unwrap();
            let inode = fs::metadata(&path).unwrap().ino();
            (path, inode, bytes)
        });
        let partials = Self {
            rig,
            away,
            to,
            saving,
            placer,
            start,
            held: held.to_vec(),
        };
        partials.away_has(torrent());
        partials
    }

    fn away_has(&self, torrent: TorrentFile) {
        (self.away.torrents.lock().unwrap()).insert(AWAY_NAME.into(), torrent);
    }

    fn client(&self) -> &FakeDownloadClient {
        &self.rig.client
    }

    async fn at(&self, seconds: i64) {
        let now = self.start + seconds;
        self.rig.engine.tick_at(now).await.unwrap();
    }

    /// The Download completes and is placed; its cross-seed is looked at in the same round.
    async fn placed(&self) {
        let files = self.held.iter().map(|(path, _, bytes)| DownloadFile {
            path: path.clone(),
            bytes: bytes.len() as u64,
        });
        self.client().complete(&first(), files.collect());
        (self.client()).set_save_path(&first(), self.client().added_to()[0].clone());
        self.at(0).await;
    }

    /// The same, with a client that takes no add: the folder is made and linked.
    async fn not_added(&self) {
        self.client().fail_adds(Some(no_answer()));
        self.placed().await;
        assert_eq!(self.client().over_files(), [], "no add taken");
        let link = self.own_folder().join(NAME).join(VIDEO);
        assert!(link.exists(), "linked");
        self.client().fail_adds(None);
    }

    /// The cross-seed is in the client, its files being checked.
    async fn checking() -> Self {
        let partials = Self::new(1).await;
        partials.placed().await;
        assert_eq!(partials.client().over_files(), [second()], "added");
        partials
    }

    /// The client checked it an hour later, and downloads its nfo from then on.
    async fn fetching() -> Self {
        let partials = Self::checking().await;
        partials.lacks(DownloadState::Paused, TO_FETCH);
        partials.at(HOUR).await;
        assert_eq!(partials.client().started(), [second()], "started");
        partials
    }

    /// The client says this of the cross-seed.
    fn lacks(&self, state: DownloadState, bytes: u64) {
        let figures = DownloadFigures {
            bytes: Some(WHOLE),
            bytes_done: Some(WHOLE - bytes),
            ..DownloadFigures::default()
        };
        let progress = (WHOLE - bytes) as f32 / WHOLE as f32;
        (self.client()).set_status(&second(), state, progress, figures);
    }

    /// The folder that holds every own folder.
    fn seed_folders(&self) -> PathBuf {
        self.rig.path("downloads/.bowerbird-seed")
    }

    fn own_folder(&self) -> PathBuf {
        self.seed_folders().join(hash())
    }

    /// The same path, inode, size and bytes.
    fn held_as_before(&self, case: &str) {
        for (path, inode, bytes) in &self.held {
            let at = path.display();
            assert_eq!(fs::metadata(path).unwrap().ino(), *inode, "{case}: {at}");
            assert!(fs::read(path).unwrap() == *bytes, "{case}: {at}");
        }
    }

    /// No own folder is on disk or on record, and the held files are as before.
    async fn nothing_left(&self, case: &str) {
        assert!(!self.seed_folders().exists(), "{case}: its folder is gone");
        assert_eq!(self.on_record().await, 0, "{case}: off the record");
        self.held_as_before(case);
    }

    async fn on_record(&self) -> i64 {
        let read = |c: &mut rusqlite::Connection| {
            let count =
                "SELECT coalesce(sum(json_array_length(body, '$.seed_folders')), 0) FROM job";
            Ok(c.query_row(count, [], |row| row.get(0))?)
        };
        self.rig.store.call(read).await.unwrap()
    }

    /// The Job's record as stored.
    async fn stored(&self) -> String {
        let read = |c: &mut rusqlite::Connection| {
            Ok(c.query_row("SELECT body FROM job", [], |row| row.get(0))?)
        };
        self.rig.store.call(read).await.unwrap()
    }

    async fn change(&self, sql: &'static str, body: String) {
        let change = move |c: &mut rusqlite::Connection| Ok(c.execute(sql, [body])?);
        let changed = self.rig.store.call(change).await.unwrap();
        assert_eq!(changed, 1, "{sql}");
    }

    /// What the Job says of its cross-seeds.
    async fn said(&self) -> String {
        let read = |c: &mut rusqlite::Connection| {
            let reasons = "SELECT coalesce(group_concat(json_extract(body, '$.reason'), '; '), '')
                 FROM step_result WHERE json_extract(body, '$.step') = 'cross-seed'";
            Ok(c.query_row(reasons, [], |row| row.get(0))?)
        };
        self.rig.store.call(read).await.unwrap()
    }

    async fn cancel(&self, plan: bool) -> Result<Value, OperationError> {
        self.cancel_of("fake-2", plan).await
    }

    async fn cancel_of(&self, id: &str, plan: bool) -> Result<Value, OperationError> {
        let job_id = self.row().await["job_id"].clone();
        let input = json!({ "job_id": job_id, "cross_seed": id, "plan": plan });
        self.rig.try_call("title_cancel_download", input).await
    }

    async fn row(&self) -> Value {
        let listed = self.rig.call("download_list", json!({})).await;
        let rows = listed["items"].as_array().unwrap();
        let row = (rows.iter()).find(|row| row["client_download_id"] == "fake-2");
        row.unwrap().clone()
    }
}

/// The whole of it. The client is pointed at the own folder alone, and gets nothing that was not
/// counted. It writes the edge piece through the link and renames and cuts what is its own; the held
/// files stay as they are. Each download goes with its own names, whichever goes first.
#[tokio::test]
async fn a_release_with_another_nfo_seeds_from_a_folder_of_its_own() {
    let seeded = 2 * DAY + 2 * HOUR;
    for (home_days, goes) in [
        (1, [(DAY, first()), (seeded, second())]),
        (4, [(seeded, second()), (4 * DAY, first())]),
    ] {
        let partials = Partials::new(home_days).await;
        partials.placed().await;
        let (client, own) = (partials.client(), partials.own_folder());
        assert_eq!(client.over_files(), [second()]);
        assert_eq!(client.added_to().last(), Some(&own));
        let (link, nfo) = (own.join(NAME).join(VIDEO), own.join(NAME).join(NFO));
        assert_eq!(fs::metadata(&link).unwrap().ino(), partials.held[0].1);
        assert!(!nfo.exists(), "left to the client");
        assert_eq!(client.started(), [], "not before its check");
        assert_eq!(partials.row().await["checking"], true);

        partials.lacks(DownloadState::Paused, TO_FETCH);
        partials.at(HOUR).await;
        assert_eq!(client.started(), [second()]);
        let row = partials.row().await;
        assert_eq!(row["checking"], false, "{row}");
        assert_eq!(row["seeding_since"], Value::Null, "{row}");
        assert_eq!(row["cross_seed"], true, "{row}");

        let named = client.files(&second()).await.unwrap().files;
        assert!(named.iter().all(|file| file.path.starts_with(&own)));
        let part = link.with_extension("part");
        fs::rename(&link, &part).unwrap();
        let open = fs::File::options().write(true).open(&part).unwrap();
        open.write_all_at(&film()[..500], 0).unwrap();
        fs::rename(&part, &link).unwrap();
        fs::write(&nfo, [b'n'; NFO_BYTES]).unwrap();
        partials.held_as_before("downloading");

        let uploaded = DownloadFigures {
            ratio: Some(9.0),
            ..DownloadFigures::default()
        };
        client.set_status(&second(), DownloadState::Downloading, 0.97, uploaded);
        partials.at(HOUR + MINUTE).await;
        assert_eq!(client.removed(), [], "its rule counts once it is complete");

        partials.lacks(DownloadState::Completed, 0);
        partials.at(2 * HOUR).await;
        let row = partials.row().await;
        assert_eq!(row["remove_seeded"]["seed_time"], "2d", "{row}");

        for (number, (at, id)) in goes.into_iter().enumerate() {
            partials.at(at - 1).await;
            assert_eq!(client.removed().len(), number, "by its own rule");
            partials.at(at).await;
            assert_eq!(client.removed().last(), Some(&id));
            partials.held_as_before("removed");
            partials.at(at + MINUTE).await;
            let left = number == 0 && id == first();
            assert_eq!(own.exists(), left, "{home_days}: gone with its torrent");
        }
        assert_eq!(client.kept_files(), [second()], "Bowerbird deletes them");
        assert_eq!(client.over_files().len(), 1, "once");
        partials.nothing_left("the end").await;
    }
}

/// Refused before anything is made.
#[tokio::test]
async fn nothing_is_made_for_a_release_that_is_refused() {
    let partial = Some(CrossSeedTo::Partial);
    let nfo = [b'n'; NFO_BYTES];
    let mut damaged = film();
    damaged[20_000] ^= 1;
    let damaged = torrent_of_files(NAME, &[(NFO, &nfo), (VIDEO, &damaged)], PIECE);
    let longer = [&film()[..], b"x"].concat();
    let longer = torrent_of_files(NAME, &[(NFO, &nfo), (VIDEO, &longer)], PIECE);
    let download = |bytes| (MAX_DOWNLOAD, bytes);
    for (case, to, (key, limit), torrent) in [
        (
            "Strict",
            Some(CrossSeedTo::Strict),
            download(TO_FETCH),
            torrent(),
        ),
        (
            "pieces a byte too large",
            partial,
            (MAX_PIECE, PIECE as u64 - 1),
            torrent(),
        ),
        (
            "a byte too much",
            partial,
            download(TO_FETCH - 1),
            torrent(),
        ),
        (
            "a wrong byte in the video",
            partial,
            download(TO_FETCH),
            damaged,
        ),
        (
            "a byte more in the video",
            partial,
            download(TO_FETCH),
            longer,
        ),
    ] {
        let partials = Partials::new(1).await;
        *partials.to.lock().unwrap() = to;
        partials.saving.save(key, json!(size(limit)));
        partials.away_has(torrent);
        partials.placed().await;
        partials.at(HOUR).await;
        assert_eq!(*partials.placer.links.lock().unwrap(), 0, "{case}");
        assert_eq!(partials.client().over_files(), [], "{case}");
        assert_eq!(partials.away.fetched.lock().unwrap().len(), 1, "{case}");
        partials.nothing_left(case).await;
    }
}

/// The Download was taken with a program while the switch was off. A cross-seed with it is looked
/// at again, by the switch as it is then.
#[tokio::test]
async fn a_program_is_cross_seeded_only_with_the_switch_off() {
    const EXE: &str = "setup.exe";
    for to in [CrossSeedTo::Strict, CrossSeedTo::Partial] {
        for refuses in [true, false] {
            let case = format!("{to:?}, {refuses}");
            let mut partials = Partials::new(1).await;
            *partials.to.lock().unwrap() = Some(to);
            let path = partials.held[0].0.with_file_name(EXE);
            fs::write(&path, b"MZ").unwrap();
            let inode = fs::metadata(&path).unwrap().ino();
            partials.held.push((path, inode, b"MZ".to_vec()));
            let nfo = match to {
                CrossSeedTo::Strict => [b'h'; 300],
                CrossSeedTo::Partial => [b'x'; 300],
            };
            let files: [(&str, &[u8]); 3] = [(VIDEO, &film()), (NFO, &nfo), (EXE, b"MZ")];
            partials.away_has(torrent_of_files(NAME, &files, PIECE));
            partials.saving.save(PROGRAMS, json!(false));
            partials.client().fail_adds(Some(no_answer()));
            partials.placed().await;
            partials.client().fail_adds(None);
            partials.saving.save(PROGRAMS, json!(refuses));
            partials.at(HOUR).await;
            let added = partials.client().over_files().len();
            assert_eq!(added, usize::from(!refuses), "{case}");
            assert_eq!(partials.client().removed(), [], "{case}");
            partials.held_as_before(&case);
        }
    }
}

/// The very same files go the way of Strict. When only the nfo has other bytes, Partial takes over.
#[tokio::test]
async fn the_very_same_files_need_no_folder() {
    let partials = Partials::new(1).await;
    let same = torrent_of_files(NAME, &[(VIDEO, &film()), (NFO, &[b'h'; 300])], PIECE);
    partials.away_has(same);
    partials.placed().await;
    let client = partials.client();
    let held_in = client.added_to()[0].clone();
    assert_eq!(client.added_to().last(), Some(&held_in));
    assert_eq!(client.over_files(), [second()]);
    // Over the held files themselves, so never started short of a byte.
    partials.lacks(DownloadState::Paused, 1);
    partials.at(HOUR).await;
    partials.at(2 * HOUR).await;
    let ended = (client.started(), client.removed());
    assert_eq!(ended, (vec![], vec![second()]));
    partials.nothing_left("short").await;

    let partials = Partials::new(1).await;
    let nfo = torrent_of_files(NAME, &[(VIDEO, &film()), (NFO, &[b'x'; 300])], PIECE);
    partials.away_has(nfo);
    partials.placed().await;
    assert_eq!(partials.client().over_files(), [second()]);
    let folder = partials.client().added_to().last().unwrap().clone();
    assert!(folder.starts_with(partials.seed_folders()));
    assert!(
        !folder.join(NAME).join(NFO).exists(),
        "the held one is no link"
    );
    partials.held_as_before("another nfo of one size");
}

/// The limit on the size of a piece is Partial's: the very same files are proved whole.
#[tokio::test]
async fn the_very_same_files_may_have_pieces_of_any_size() {
    for to in [CrossSeedTo::Strict, CrossSeedTo::Partial] {
        let partials = Partials::new(1).await;
        *partials.to.lock().unwrap() = Some(to);
        let files: [(&str, &[u8]); 2] = [(VIDEO, &film()), (NFO, &[b'h'; 300])];
        partials.away_has(torrent_of_files(NAME, &files, 32 << 20));
        partials.placed().await;
        let client = partials.client();
        assert_eq!(client.over_files(), [second()], "{to:?}");
        let held_in = client.added_to()[0].clone();
        assert_eq!(client.added_to().last(), Some(&held_in), "{to:?}");
    }
}

/// A copy takes the size again, so only a link will do, and Bowerbird sees for itself that it is one.
#[tokio::test]
async fn where_no_hard_link_can_be_made_nothing_is_added() {
    for disk in [Disk::CannotLink, Disk::Copies, Disk::LinksOne] {
        let case = format!("{disk:?}");
        let mut partials = Partials::new(1).await;
        *partials.placer.disk.lock().unwrap() = disk;
        if disk == Disk::LinksOne {
            let path = partials.held[0].0.with_file_name("part2.mkv");
            let bytes = vec![b'2'; 5000];
            fs::write(&path, &bytes).unwrap();
            let inode = fs::metadata(&path).unwrap().ino();
            partials.held.push((path, inode, bytes.clone()));
            let files: [(&str, &[u8]); 2] = [(VIDEO, &film()), ("part2.mkv", &bytes)];
            partials.away_has(torrent_of_files(NAME, &files, PIECE));
        }
        partials.placed().await;
        assert!(*partials.placer.links.lock().unwrap() > 0, "{case}");
        for at in [MINUTE, HOUR] {
            partials.at(at).await;
            partials.nothing_left(&case).await;
        }
        assert_eq!(partials.client().over_files(), [], "{case}");
    }
}

/// Each way it can go wrong once it is in the client: the torrent goes, then its own folder.
#[tokio::test]
async fn a_failed_partial_cross_seed_goes_with_its_folder() {
    use DownloadState::{Downloading, Error, Paused, Queued};
    // What the client says of it from an hour on, and when it goes.
    for (case, fetching, state, lacks, goes) in [
        (
            "a byte short twice",
            false,
            Paused,
            TO_FETCH + 1,
            HOUR + MINUTE,
        ),
        ("an error in its check", false, Error, TO_FETCH, HOUR),
        (
            "running before its start",
            false,
            Downloading,
            TO_FETCH,
            HOUR,
        ),
        ("an error as it downloads", true, Error, 500, HOUR + MINUTE),
        ("no nfo in a day", true, Downloading, 500, HOUR + DAY),
        ("never begun", true, Queued, TO_FETCH, HOUR + DAY),
    ] {
        let partials = match fetching {
            false => Partials::checking().await,
            true => Partials::fetching().await,
        };
        let client = partials.client();
        let gone = || client.removed().contains(&second());
        partials.lacks(state, lacks);
        if state != Error && goes != HOUR {
            partials.at(HOUR).await;
            partials.at(goes - 1).await;
            assert!(!gone(), "{case}: too early");
        }
        partials.at(goes).await;
        assert!(gone(), "{case}");
        assert!(client.kept_files().contains(&second()), "{case}");
        assert_eq!(client.started().len(), usize::from(fetching), "{case}");
        partials.at(goes + MINUTE).await;
        partials.nothing_left(case).await;
        partials.at(goes + HOUR).await;
        assert_eq!(client.over_files().len(), 1, "{case}: not again");
    }

    let partials = Partials::fetching().await;
    partials.client().forget(&second());
    partials.at(2 * HOUR).await;
    partials.at(3 * HOUR).await;
    partials.nothing_left("removed in the client").await;
}

/// The client names a file outside the folder: it is not started, and that file is not touched.
#[tokio::test]
async fn a_client_that_saves_it_elsewhere_never_starts_it() {
    for path in ["other.nfo", ".bowerbird-seed/x/../../other.nfo", "held"] {
        let partials = Partials::checking().await;
        let client = partials.client();
        let other = partials.rig.path("downloads/other.nfo");
        fs::write(&other, b"other").unwrap();
        let outside = match path {
            "held" => partials.held[0].0.clone(),
            path => partials
                .rig
                .path("downloads")
                .join(path.replace('x', &hash())),
        };
        let inside = partials.own_folder().join(NAME).join(VIDEO);
        let files = [inside, outside].map(|path| DownloadFile { path, bytes: 5 });
        client.set_files(&second(), files.to_vec());
        partials.lacks(DownloadState::Paused, TO_FETCH);
        partials.at(HOUR).await;
        assert_eq!(client.started(), [], "{path}");
        assert_eq!(client.removed(), [second()], "{path}");
        assert_eq!(client.kept_files(), client.removed(), "{path}");
        partials.at(2 * HOUR).await;
        assert_eq!(fs::read(&other).unwrap(), b"other", "{path}");
        // One of the first Download's is shared with it, so nothing at all is deleted.
        assert_eq!(partials.own_folder().exists(), path == "held", "{path}");
        partials.held_as_before(path);
    }
}

/// A restart after each step goes on, or cleans up and starts over, with one folder at the end.
#[tokio::test]
async fn a_restart_at_any_step_leaves_one_folder() {
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Cut {
        /// On record, not made.
        Recorded,
        /// Made, with nothing linked.
        Made,
        Linked,
        /// In the client, not on the Job's record.
        Added,
    }
    for cut in [Cut::Recorded, Cut::Made, Cut::Linked, Cut::Added] {
        let case = format!("{cut:?}");
        let mut partials = Partials::new(1).await;
        partials.not_added().await;
        assert_eq!(partials.on_record().await, 1, "{case}");
        let own = partials.own_folder();
        match cut {
            Cut::Recorded => fs::remove_dir_all(partials.seed_folders()).unwrap(),
            Cut::Made => fs::remove_dir_all(own.join(NAME)).unwrap(),
            Cut::Linked => {}
            Cut::Added => {
                let before = partials.stored().await;
                // The round's list finds the client back.
                partials.at(MINUTE).await;
                partials.at(2 * MINUTE).await;
                let added = partials.client().over_files();
                assert_eq!(added.len(), 1, "{case}");
                // The stand-in's id is no hash.
                let ids = |others: &str| format!(r#""ids":["{}",[{others}]]"#, hash());
                let known = before.replace(&ids(""), &ids(&format!("\"{}\"", added[0])));
                assert_ne!(known, before);
                partials.change("UPDATE job SET body = ?1", known).await;
            }
        }
        partials.rig.restart();
        for minutes in 3..7 {
            partials.at(minutes * MINUTE).await;
        }
        let client = partials.client();
        let again = usize::from(cut == Cut::Added);
        assert_eq!(client.over_files().len(), 1 + again, "{case}");
        assert_eq!(client.removed().len(), again, "{case}");
        assert_eq!(client.kept_files().len(), again, "{case}");
        assert_eq!(partials.on_record().await, 1, "{case}");
        assert!(own.join(NAME).join(VIDEO).exists(), "{case}");
        let folders = fs::read_dir(partials.seed_folders()).unwrap().count();
        assert_eq!(folders, 1, "{case}");
        partials.held_as_before(&case);
    }

    for fetching in [false, true] {
        let mut partials = match fetching {
            false => Partials::checking().await,
            true => Partials::fetching().await,
        };
        partials.rig.restart();
        partials.lacks(DownloadState::Paused, TO_FETCH);
        partials.at(2 * HOUR).await;
        partials.lacks(DownloadState::Completed, 0);
        partials.at(3 * HOUR).await;
        assert_eq!(partials.client().started(), [second()], "{fetching}");
        assert_eq!(partials.row().await["remove_seeded"]["seed_time"], "2d");
        assert!(partials.own_folder().exists(), "{fetching}");
        partials.held_as_before("a restart");
    }
}

/// An add cut short, whose torrent the client since saves elsewhere: it is no longer only
/// Bowerbird's, so neither it nor the folder is touched.
#[tokio::test]
async fn a_cut_short_torrent_saved_elsewhere_is_left() {
    let mut partials = Partials::new(1).await;
    partials.not_added().await;
    let id = ClientDownloadId::new(hash());
    let client = partials.client();
    client.set_status(&id, DownloadState::Paused, 0.0, DownloadFigures::default());
    client.set_name(&id, NAME);
    let path = partials.rig.path("elsewhere").join(VIDEO);
    client.set_files(&id, vec![DownloadFile { path, bytes: 1 }]);
    partials.rig.restart();
    partials.at(HOUR).await;
    partials.at(2 * HOUR).await;
    assert_eq!(partials.client().removed(), []);
    assert_eq!(partials.client().over_files(), [], "not added again");
    assert!(partials.own_folder().exists(), "left");
    assert_eq!(partials.on_record().await, 0);
    partials.held_as_before("saved elsewhere");
}

/// The client goes down with the folder made: it waits, and starts over from a new folder. The
/// Tracker is asked once.
#[tokio::test]
async fn a_partial_cross_seed_waits_for_the_client() {
    let partials = Partials::new(1).await;
    let client = partials.client();
    partials.not_added().await;
    client.set_down(Some(no_answer()));
    partials.at(HOUR).await;
    assert!(partials.own_folder().exists(), "it may be in the client");
    client.set_down(None);
    partials.at(2 * HOUR).await;
    partials.at(2 * HOUR + MINUTE).await;
    assert_eq!(client.over_files().len(), 1);
    assert_eq!(partials.away.fetched.lock().unwrap().len(), 1);
    partials.held_as_before("waiting");
}

/// Switched to Strict or off while it waits, it is not added and its folder goes. In Shadow none is
/// made, and one already added is followed to its end.
#[tokio::test]
async fn a_partial_cross_seed_follows_the_settings() {
    let partial = Some(CrossSeedTo::Partial);
    for (to, max_download) in [
        (None, TO_FETCH),
        (Some(CrossSeedTo::Strict), TO_FETCH),
        (partial, 1),
    ] {
        let partials = Partials::new(1).await;
        partials.not_added().await;
        *partials.to.lock().unwrap() = to;
        partials
            .saving
            .save(MAX_DOWNLOAD, json!(size(max_download)));
        for minutes in 1..4 {
            partials.at(minutes * MINUTE).await;
        }
        assert_eq!(partials.client().over_files(), [], "{to:?}");
        partials.nothing_left("switched").await;
    }

    let mut partials = Partials::new(1).await;
    partials.not_added().await;
    partials.rig.world.mode = Mode::Shadow;
    partials.rig.restart();
    partials.at(MINUTE).await;
    partials.at(HOUR).await;
    assert_eq!(partials.client().over_files(), []);
    partials.nothing_left("Shadow").await;

    let mut partials = Partials::checking().await;
    *partials.to.lock().unwrap() = None;
    partials.rig.world.mode = Mode::Shadow;
    partials.rig.restart();
    partials.lacks(DownloadState::Paused, TO_FETCH);
    partials.at(HOUR).await;
    assert_eq!(partials.client().started(), [second()]);
    partials.held_as_before("followed in shadow");
}

/// What Bowerbird did not make is never deleted, and nothing is while it cannot tell.
#[tokio::test]
async fn only_the_cross_seeds_own_folder_is_ever_deleted() {
    // Something is there already.
    let partials = Partials::new(1).await;
    fs::create_dir_all(partials.own_folder()).unwrap();
    let theirs = partials.own_folder().join("theirs");
    fs::write(&theirs, b"theirs").unwrap();
    partials.placed().await;
    partials.at(HOUR).await;
    assert_eq!(partials.client().over_files(), []);
    assert_eq!(fs::read(&theirs).unwrap(), b"theirs");
    assert_eq!(partials.on_record().await, 0);
    partials.held_as_before("taken");

    // The folder that holds own folders leads elsewhere, before one is made and after.
    let partials = Partials::new(1).await;
    let elsewhere = partials.rig.path("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    symlink(&elsewhere, partials.seed_folders()).unwrap();
    partials.placed().await;
    partials.at(HOUR).await;
    assert_eq!(partials.client().over_files(), []);
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
    partials.held_as_before("a link before");

    let partials = Partials::fetching().await;
    let moved = partials.rig.path("downloads/moved");
    fs::rename(partials.seed_folders(), &moved).unwrap();
    symlink(&moved, partials.seed_folders()).unwrap();
    partials.client().forget(&second());
    partials.at(2 * HOUR).await;
    partials.at(3 * HOUR).await;
    assert!(moved.join(hash()).join(NAME).join(VIDEO).exists());
    partials.held_as_before("a link after");

    // Another file beside it stays, and so does the folder that holds both.
    let partials = Partials::fetching().await;
    let beside = partials.seed_folders().join("beside");
    fs::write(&beside, b"beside").unwrap();
    partials.client().forget(&second());
    partials.at(2 * HOUR).await;
    partials.at(3 * HOUR).await;
    assert!(!partials.own_folder().exists());
    assert_eq!(fs::read(&beside).unwrap(), b"beside");
    partials.held_as_before("beside");

    // A Media path is not loaded.
    let partials = Partials::fetching().await;
    let (films, away) = (partials.rig.path("films"), partials.rig.path("unmounted"));
    fs::rename(&films, &away).unwrap();
    partials.client().forget(&second());
    partials.at(2 * HOUR).await;
    partials.at(3 * HOUR).await;
    assert!(partials.own_folder().exists(), "it may be in the library");
    fs::rename(&away, &films).unwrap();
    partials.at(4 * HOUR).await;
    partials.nothing_left("loaded again").await;
}

/// The Download is saved in a Media path, where a scan would find the folder.
#[tokio::test]
async fn no_folder_is_made_in_a_media_path() {
    let mut partials = Partials::new(1).await;
    partials.not_added().await;
    let world = &mut partials.rig.world;
    let folders = [
        ("films", world.path("films")),
        ("other", world.path("downloads")),
    ];
    world.library_config = common::library_config(&folders);
    partials.rig.restart();
    for minutes in 1..4 {
        partials.at(minutes * MINUTE).await;
    }
    let stored: Value = serde_json::from_str(&partials.stored().await).unwrap();
    assert_eq!(stored["cross_seeds"], json!([]), "refused, not waiting");
    assert_eq!(partials.client().over_files(), []);
    assert_eq!(*partials.placer.links.lock().unwrap(), 1, "the one before");
    assert!(
        partials.own_folder().exists(),
        "nothing is deleted there either"
    );
    partials.held_as_before("a media path");
}

/// What something else still uses stays when it goes: another torrent, or another Job with the same
/// one.
#[tokio::test]
async fn a_folder_something_else_uses_stays() {
    let silent = OperationError::new(ErrorKind::Internal, "no answer");
    for shares in [Ok(true), Err(silent)] {
        let partials = Partials::fetching().await;
        partials.client().set_shares_files(shares);
        partials.lacks(DownloadState::Error, 500);
        partials.at(2 * HOUR).await;
        assert_eq!(partials.client().kept_files(), [second()]);
        partials.client().set_shares_files(Ok(false));
        partials.at(3 * HOUR).await;
        assert!(partials.own_folder().join(NAME).join(VIDEO).exists());
        assert_eq!(partials.on_record().await, 0);
        partials.held_as_before("shared");
    }

    let partials = Partials::fetching().await;
    let hold = "UPDATE job SET body = json_insert(body, '$.seeding_out[#]', json(?1))";
    let since = date::timestamp(partials.start + DAY);
    let out = json!({ "client_download_id": "fake-2", "indexer_id": "home", "since": since });
    partials.change(hold, out.to_string()).await;
    partials.lacks(DownloadState::Error, 500);
    partials.at(2 * HOUR).await;
    partials.at(3 * HOUR).await;
    assert!(!partials.client().removed().contains(&second()));
    assert!(partials.own_folder().exists(), "held");
    partials.at(2 * DAY).await;
    assert!(partials.client().kept_files().contains(&second()));
    partials.at(2 * DAY + MINUTE).await;
    partials.nothing_left("let go").await;
}

/// Another client is chosen: what is in the old one keeps its files.
#[tokio::test]
async fn another_client_leaves_the_folder_to_the_old_one() {
    let partials = Partials::fetching().await;
    let new = Arc::new(FakeDownloadClient::default());
    new.become_kind(DownloadClientKind::Transmission);
    *partials.rig.switched_to.lock().unwrap() = Some(new);
    partials.at(2 * HOUR).await;
    partials.at(3 * HOUR).await;
    assert!(partials.own_folder().join(NAME).join(VIDEO).exists());
    assert_eq!(partials.on_record().await, 0);
    partials.held_as_before("switched");
}

/// The client has the torrent already, given by hand: it is left as it is.
#[tokio::test]
async fn a_torrent_given_by_hand_gets_no_folder() {
    let partials = Partials::new(1).await;
    let (client, id) = (partials.client(), ClientDownloadId::new(hash()));
    client.set_status(&id, DownloadState::Paused, 0.0, DownloadFigures::default());
    client.set_name(&id, NAME);
    let path = partials.rig.path("elsewhere").join(VIDEO);
    client.set_files(&id, vec![DownloadFile { path, bytes: 1 }]);
    partials.placed().await;
    partials.at(HOUR).await;
    assert_eq!((client.over_files(), client.removed()), (vec![], vec![]));
    partials.nothing_left("by hand").await;
}

/// A client that would save it elsewhere: the Release goes the Strict way only, and says what to
/// change. Nothing is made and nothing added.
#[tokio::test]
async fn a_client_that_refuses_partial_takes_only_the_very_same_files() {
    const WHY: &str = "Partial needs it turned off";
    let mut damaged = film();
    damaged[20_000] ^= 1;
    let held_nfo = [b'h'; 300];
    let with = |video: &[u8]| torrent_of_files(NAME, &[(VIDEO, video), (NFO, &held_nfo)], PIECE);
    for (case, torrent, added) in [
        ("another nfo", torrent(), false),
        ("the same names and sizes", with(&damaged), false),
        ("the very same", with(&film()), true),
    ] {
        let partials = Partials::new(1).await;
        partials.client().set_refuses_partial(Some(WHY));
        partials.away_has(torrent);
        partials.placed().await;
        partials.at(HOUR).await;
        assert_eq!(
            partials.client().over_files().len(),
            usize::from(added),
            "{case}"
        );
        let said = partials.said().await;
        assert_eq!(said.contains(WHY), !added, "{case}: {said}");
        assert_eq!(*partials.placer.links.lock().unwrap(), 0, "{case}");
        partials.nothing_left(case).await;
    }
}

/// The client's refusal holds only while its cause does. Until then the Tracker is not asked again
/// and the Job says it once.
#[tokio::test]
async fn a_release_the_client_refused_is_tried_again_once_it_does_not() {
    const WHY: &str = "Partial needs it turned off";
    let same_size = torrent_of_files(NAME, &[(VIDEO, &film()), (NFO, &[b'x'; 300])], PIECE);
    for (case, torrent) in [("another nfo", torrent()), ("one of its size", same_size)] {
        let mut partials = Partials::new(1).await;
        partials.client().set_refuses_partial(Some(WHY));
        partials.away_has(torrent);
        partials.placed().await;
        for at in [MINUTE, HOUR, 2 * HOUR] {
            partials.at(at).await;
        }
        partials.rig.restart();
        partials.at(3 * HOUR).await;
        assert_eq!(partials.client().over_files(), [], "{case}");
        assert_eq!(partials.away.fetched.lock().unwrap().len(), 1, "{case}");
        assert_eq!(partials.said().await.matches(WHY).count(), 1, "{case}");
        partials.nothing_left(case).await;

        partials.client().set_refuses_partial(None);
        partials.at(4 * HOUR).await;
        partials.at(4 * HOUR + MINUTE).await;
        assert_eq!(partials.client().over_files(), [second()], "{case}");
        let folder = partials.client().added_to().last().unwrap().clone();
        assert_eq!(folder.parent(), Some(&*partials.seed_folders()), "{case}");
        partials.held_as_before(case);
    }
}

/// An error of the client says nothing of the Release: it waits longer after each, and is added once
/// the client answers. That holds for each question: whether it takes Partial, which files the first
/// Download has, and whether it has the torrent already.
#[tokio::test]
async fn a_release_waits_while_the_client_answers_with_an_error() {
    let failed = || Some(OperationError::new(ErrorKind::Conflict, "failed"));
    let same_size = torrent_of_files(NAME, &[(VIDEO, &film()), (NFO, &[b'x'; 300])], PIECE);
    for (case, torrent) in [("another nfo", torrent()), ("one of its size", same_size)] {
        let partials = Partials::new(1).await;
        let client = partials.client();
        let fetched = || partials.away.fetched.lock().unwrap().len();
        partials.away_has(torrent);
        client.fail_refuses_partial(failed());
        partials.placed().await;
        partials.at(MINUTE).await;
        client.fail_refuses_partial(None);
        partials.at(9 * MINUTE).await;
        assert_eq!(
            (client.over_files(), fetched()),
            (vec![], 1),
            "{case}: put off"
        );

        client.fail_files(failed());
        partials.at(12 * MINUTE).await;
        client.fail_files(None);
        partials.at(30 * MINUTE).await;
        assert_eq!(
            (client.over_files(), fetched()),
            (vec![], 1),
            "{case}: again"
        );
        partials.nothing_left(case).await;

        client.fail_downloads(failed());
        partials.at(33 * MINUTE).await;
        partials.at(34 * MINUTE).await;
        client.fail_downloads(None);
        partials.at(72 * MINUTE).await;
        assert_eq!(
            (client.over_files(), fetched()),
            (vec![], 2),
            "{case}: read"
        );

        partials.at(75 * MINUTE).await;
        assert_eq!(
            (client.over_files(), fetched()),
            (vec![second()], 2),
            "{case}: added"
        );
        partials.held_as_before(case);
    }
}

/// The client moved it once it was complete. What is its own goes with it from there. When one of
/// the files is a held one, or something else uses them, all of them stay.
#[tokio::test]
async fn a_cross_seed_the_client_moved_goes_from_where_it_is() {
    for (case, deletes) in [
        ("its own", true),
        ("a held one", false),
        ("another torrent's", false),
        ("in a media path", false),
    ] {
        let partials = Partials::fetching().await;
        let client = partials.client();
        let to = match case {
            "in a media path" => partials.rig.path("films/complete"),
            _ => partials.rig.path("complete"),
        };
        fs::create_dir_all(&to).unwrap();
        fs::write(partials.own_folder().join(NAME).join(NFO), [b'n'; 1500]).unwrap();
        fs::rename(partials.own_folder().join(NAME), to.join(NAME)).unwrap();
        partials.lacks(DownloadState::Completed, 0);
        let video = match case {
            "a held one" => partials.held[0].0.clone(),
            _ => to.join(NAME).join(VIDEO),
        };
        let files = [video, to.join(NAME).join(NFO)].map(|path| DownloadFile { path, bytes: 9 });
        client.set_files(&second(), files.to_vec());
        client.set_save_path(&second(), to.clone());
        if case == "another torrent's" {
            client.set_shares_files(Ok(true));
        }
        partials.at(2 * HOUR).await;
        assert_eq!(client.removed(), [], "{case}: it seeds");
        partials.at(2 * DAY + 2 * HOUR).await;
        assert!(client.removed().contains(&second()), "{case}");
        let kept = client.kept_files().contains(&second());
        assert_eq!(kept, !deletes, "{case}");
        partials.at(2 * DAY + 3 * HOUR).await;
        // The stand-in deletes nothing itself.
        assert!(to.join(NAME).join(VIDEO).exists(), "{case}");
        partials.nothing_left(case).await;
    }
}

/// The client's move failed on a folder of that name: it looks in the first Download's folder and
/// began files anew there. The cross-seed ends at once, and of that folder only those empty files
/// go.
#[tokio::test]
async fn a_failed_move_leaves_nothing_in_the_first_downloads_folder() {
    for state in [DownloadState::Paused, DownloadState::Error] {
        let case = format!("{state:?}");
        let partials = Partials::new(1).await;
        let files: [(&str, &[u8]); 5] = [
            (NFO, &[b'n'; 900]),
            ("begun.txt", &[b'b'; 300]),
            ("written.txt", &[b'w'; 200]),
            ("absent.txt", &[b'a'; 100]),
            (VIDEO, &film()),
        ];
        partials.away_has(torrent_of_files(NAME, &files, PIECE));
        partials.placed().await;
        partials.lacks(DownloadState::Paused, TO_FETCH);
        partials.at(HOUR).await;
        let client = partials.client();
        assert_eq!(client.started(), [second()], "{case}");
        if state == DownloadState::Paused {
            partials.lacks(state, 500);
            partials.at(HOUR + MINUTE).await;
            assert_eq!(client.removed(), [], "paused in its own folder");
        }

        let own = client.added_to().last().unwrap().clone();
        let theirs = client.added_to()[0].clone();
        for (name, bytes) in &files[..3] {
            fs::write(own.join(NAME).join(name), bytes).unwrap();
        }
        let there = theirs.join(NAME);
        for (name, bytes) in [("begun.txt", ""), ("written.txt", "w"), ("absent.txt", "")] {
            fs::write(there.join(name), bytes).unwrap();
        }
        let named = files.map(|(name, bytes)| DownloadFile {
            path: there.join(name),
            bytes: bytes.len() as u64,
        });
        client.set_files(&second(), named.to_vec());
        client.set_save_path(&second(), theirs);
        partials.lacks(state, 500);
        partials.at(HOUR + 2 * MINUTE).await;
        assert_eq!(client.removed(), [second()], "{case}: at once");
        assert_eq!(client.kept_files(), [second()], "{case}");
        partials.at(HOUR + 3 * MINUTE).await;
        assert!(!there.join("begun.txt").exists(), "{case}");
        assert!(there.join("written.txt").exists(), "{case}: has bytes");
        assert!(
            there.join("absent.txt").exists(),
            "{case}: not in its own folder"
        );
        partials.nothing_left(&case).await;
        assert_eq!(client.over_files().len(), 1, "{case}: not again");
    }
}

/// Canceled while it is checked, stuck there or not, or while it downloads: the torrent and its own
/// folder go, and the first Download seeds on. While the client does not answer it waits.
#[tokio::test]
async fn a_canceled_cross_seed_goes_with_its_folder() {
    for (case, fetching, state) in [
        ("checking", false, DownloadState::Queued),
        ("checked", false, DownloadState::Paused),
        ("downloading", true, DownloadState::Downloading),
        ("complete", true, DownloadState::Completed),
    ] {
        let partials = match fetching {
            true => Partials::fetching().await,
            false => Partials::checking().await,
        };
        let started = partials.client().started();
        let lacks = if state == DownloadState::Completed {
            0
        } else {
            TO_FETCH
        };
        partials.lacks(state, lacks);
        let planned = partials.cancel(true).await.unwrap();
        assert_eq!(planned["change"], Value::Null, "{case}");
        assert_eq!(
            partials.row().await["stopping"],
            false,
            "{case}: only a plan"
        );
        assert_eq!(
            partials.cancel(false).await.unwrap()["change"],
            "cancel asked"
        );
        assert_eq!(partials.cancel(false).await.unwrap()["change"], Value::Null);
        assert_eq!(partials.row().await["stopping"], true, "{case}");

        partials.client().set_down(Some(no_answer()));
        partials.at(HOUR + MINUTE).await;
        assert_eq!(partials.client().removed(), [], "{case}");
        partials.client().set_down(None);
        partials.at(HOUR + 2 * MINUTE).await;
        partials.at(HOUR + 3 * MINUTE).await;
        assert_eq!(partials.client().started(), started, "{case}: not started");
        assert_eq!(partials.client().removed(), [second()], "{case}");
        assert_eq!(partials.client().kept_files(), [second()], "{case}");
        partials.nothing_left(case).await;
        partials.at(HOUR + 4 * MINUTE).await;
        assert_eq!(
            partials.client().over_files().len(),
            1,
            "{case}: not added again"
        );
    }
}

/// Cancel is for one that does not seed yet, and never reaches the Job's own Download.
#[tokio::test]
async fn only_an_unfinished_cross_seed_is_canceled() {
    let partials = Partials::fetching().await;
    partials.lacks(DownloadState::Completed, 0);
    partials.at(2 * HOUR).await;
    for id in ["fake-1", "fake-2", "fake-3"] {
        let error = partials.cancel_of(id, false).await.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Conflict, "{id}: {error:?}");
    }
    partials.at(2 * HOUR + MINUTE).await;
    assert_eq!(partials.client().removed(), []);
    partials.held_as_before("refused");
}
