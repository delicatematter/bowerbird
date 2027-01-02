//! Cross-seeding, BEHAVIORS 5.51: the same Release on another Tracker, added over the files a
//! Download brought. `home` lists the one Bowerbird takes, `away` the other.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use bowerbird_core::fake::{FakeFeed, torrent_of};
use bowerbird_core::id::{TitleId, TrackerId};
use bowerbird_core::plugin::{
    ClientDownloadId, ClientState, DownloadFigures, DownloadFile, DownloadState, TorrentFile,
};
use bowerbird_core::{
    ErrorKind, Mode, OperationError, PartState, Release, RemoveWhen, SeedingRule, TorrentHashes,
    WarningKind,
};
use bowerbird_engine::CrossSeedTo;
use serde_json::{Value, json};

use crate::common::{self, DAY, Rig, World, levels, managed};

const NAME: &str = "Heron.2020.1080p.WEB-DL-GROUP";
const FILE: &str = "Heron.2020.1080p.WEB-DL-GROUP.mkv";
/// As another Tracker writes it.
const AWAY_NAME: &str = "Heron 2020 1080p WEB-DL-GROUP";

const MINUTE: i64 = 60;
const HOUR: i64 = 3600;

fn film() -> Vec<u8> {
    (0..40_000_u32).map(|at| (at % 251) as u8).collect()
}

/// `name.utf-8` says another name than `name`.
fn two_names(torrent: TorrentFile) -> TorrentFile {
    let mut torrent = torrent.0;
    let at = (torrent.windows(6).position(|bytes| bytes == b"4:name")).unwrap();
    torrent.splice(at..at, *b"10:name.utf-85:b.mkv");
    TorrentFile(torrent)
}

fn listed(tracker: &str, name: &str, bytes: usize, seeders: u32) -> Release {
    Release {
        bytes: Some(bytes as u64),
        seeders: Some(seeders),
        ..common::release_from(tracker, name)
    }
}

fn download(number: u32) -> ClientDownloadId {
    ClientDownloadId::new(format!("fake-{number}"))
}

/// The film downloading from `home`.
struct Seeds {
    rig: Rig,
    home: Arc<FakeFeed>,
    away: Arc<FakeFeed>,
    /// The Trackers that are cross-seeded to.
    on: Arc<Mutex<HashSet<TrackerId>>>,
    start: i64,
}

/// `away` seeds two days, `home` one.
fn rule_of(tracker: &TrackerId) -> SeedingRule {
    let days = if tracker.as_str() == "away" { 2 } else { 1 };
    managed(None, Some(days), RemoveWhen::Any)
}

impl Seeds {
    /// `away` lists the film as `on_away`, its torrent holding `torrent`.
    async fn with(on_away: Vec<Release>, torrent: TorrentFile) -> Self {
        let on_home = vec![listed("home", NAME, film().len(), 90)];
        let seeds = Self::unwanted(on_home, on_away, torrent).await;
        let search = seeds.rig.engine.search_title(seeds.wanted().await);
        search.await.unwrap();
        seeds.at(0).await;
        assert_eq!(seeds.rig.taken(), [NAME], "taken from home");
        seeds
    }

    /// The same with nothing wanted yet.
    async fn unwanted(on_home: Vec<Release>, on_away: Vec<Release>, torrent: TorrentFile) -> Self {
        let home = FakeFeed::finding(on_home);
        let away = FakeFeed::finding(on_away);
        (away.torrents.lock().unwrap()).insert(AWAY_NAME.into(), torrent);
        let on = Arc::new(Mutex::new(HashSet::from([TrackerId::new("away")])));
        let profile = json!({ "up": levels(&["1080p"]) });
        let mut world = World::new();
        world.storage.allow_unchecked_files = true;
        let rig = Rig::with(world, profile, |plugins| {
            plugins.trackers =
                common::trackers(vec![("home", home.clone()), ("away", away.clone())]);
            plugins.seeding_rules = Arc::new(rule_of);
            let on = Arc::clone(&on);
            plugins.cross_seeding = Arc::new(move |tracker| {
                let on = on.lock().unwrap().contains(tracker);
                on.then_some(CrossSeedTo::Strict)
            });
        });
        let start = common::now();
        Self {
            rig,
            home,
            away,
            on,
            start,
        }
    }

    async fn wanted(&self) -> TitleId {
        let film = (self.rig).matched_film("Heron", 2020, "up", PartState::Missing, None);
        film.await.0.title.id
    }

    /// `away` has the very same film.
    async fn same() -> Self {
        let on_away = vec![listed("away", AWAY_NAME, film().len(), 5)];
        Self::with(on_away, torrent_of(FILE, &film())).await
    }

    fn on_disk(&self) -> DownloadFile {
        let path = self.rig.client.added_to()[0].join(FILE);
        let bytes = film().len() as u64;
        DownloadFile { path, bytes }
    }

    async fn at(&self, seconds: i64) {
        let now = self.start + seconds;
        self.rig.engine.tick_at(now).await.unwrap();
    }

    /// The Download completes and is placed.
    async fn placed(&self) {
        let file = self.on_disk();
        std::fs::create_dir_all(file.path.parent().unwrap()).unwrap();
        std::fs::write(&file.path, film()).unwrap();
        self.rig.client.complete(&download(1), vec![file]);
        self.at(0).await;
    }

    /// The client says this of the cross-seed.
    fn says(&self, state: DownloadState, progress: f32) {
        let figures = DownloadFigures::default();
        (self.rig.client).set_status(&download(2), state, progress, figures);
    }

    /// Added to the client over the files, checked and started.
    async fn seeding() -> Self {
        let seeds = Self::same().await;
        seeds.placed().await;
        assert_eq!(seeds.rig.client.over_files(), [download(2)], "added");
        seeds.says(DownloadState::Completed, 1.0);
        seeds.at(MINUTE).await;
        assert_eq!(seeds.rig.client.started(), [download(2)], "started");
        seeds
    }

    async fn rows(&self) -> Vec<Value> {
        let listed = self.rig.call("download_list", json!({})).await;
        listed["items"].as_array().unwrap().clone()
    }

    fn fetched(&self) -> usize {
        self.away.fetched.lock().unwrap().len()
    }

    /// What its Job says of its cross-seeds.
    async fn said(&self) -> Vec<String> {
        (self.rig.store)
            .call(move |c| {
                let mut statement = c.prepare(
                    "SELECT json_extract(step_result.body, '$.reason') FROM step_result
                     WHERE json_extract(step_result.body, '$.step') = 'cross-seed'
                     ORDER BY step_result.id",
                )?;
                let said = statement.query_map([], |row| row.get(0))?;
                Ok(said.collect::<Result<_, _>>()?)
            })
            .await
            .unwrap()
    }
}

/// Added over the Download's own files with no search, it shows as checking, then seeds by its
/// own Tracker's rule.
#[tokio::test]
async fn the_same_release_on_another_tracker_seeds_from_the_same_files() {
    let seeds = Seeds::same().await;
    seeds.on.lock().unwrap().insert(TrackerId::new("home"));
    let searches = (seeds.home.searches(), seeds.away.searches());
    assert_eq!(seeds.fetched(), 0, "nothing before its files are placed");
    seeds.placed().await;
    let client = &seeds.rig.client;
    assert_eq!(client.over_files(), [download(2)]);
    let own = client.added_to()[0].clone();
    assert_eq!(client.added_to().last(), Some(&own), "where its files are");
    assert_eq!(client.started(), [], "not before its check");
    let rows = seeds.rows().await;
    let row = (rows.iter()).find(|row| row["client_download_id"] == "fake-2");
    let row = row.unwrap();
    assert_eq!(row["checking"], true, "{row}");
    assert_eq!(row["tracker_id"], "away", "{row}");
    assert_eq!(row["seeding_since"], Value::Null, "{row}");

    seeds.at(MINUTE).await;
    let fetched = seeds.home.fetched.lock().unwrap().len();
    assert_eq!(fetched, 1, "its own is no other tracker's");

    // Never removed by a rule while it is checked.
    seeds.at(3 * DAY).await;
    assert_eq!(client.removed(), [download(1)]);

    seeds.says(DownloadState::Completed, 1.0);
    seeds.at(4 * DAY).await;
    assert_eq!(client.started(), [download(2)]);
    let rows = seeds.rows().await;
    assert_eq!(rows[0]["checking"], false, "{rows:?}");
    assert_eq!(rows[0]["remove_seeded"]["seed_time"], "2d", "{rows:?}");
    assert_eq!(seeds.said().await, ["seeding from the same files"]);

    seeds.at(6 * DAY - 1).await;
    assert_eq!(
        client.removed(),
        [download(1)],
        "its seed time from the start"
    );
    seeds.at(6 * DAY).await;
    assert_eq!(client.removed(), [download(1), download(2)]);
    assert_eq!(seeds.fetched(), 1);
    assert_eq!(searches, (seeds.home.searches(), seeds.away.searches()));
}

/// One set of files: the first removed leaves them to the other, the last takes them.
#[tokio::test]
async fn files_stay_until_the_last_download_that_seeds_them_is_removed() {
    let seeds = Seeds::seeding().await;
    let client = &seeds.rig.client;
    seeds.at(DAY).await;
    assert_eq!(client.removed(), [download(1)]);
    assert_eq!(client.kept_files(), [download(1)], "the other seeds them");
    seeds.at(2 * DAY + MINUTE).await;
    assert_eq!(client.removed(), [download(1), download(2)]);
    assert_eq!(client.kept_files(), [download(1)], "the last");
}

/// Another program's torrent over the same files keeps them, whichever download goes last.
#[tokio::test]
async fn files_another_program_seeds_stay_after_the_last_cross_seed() {
    let seeds = Seeds::seeding().await;
    let client = &seeds.rig.client;
    let other = ClientDownloadId::new("other");
    let figures = DownloadFigures::default();
    client.set_status(&other, DownloadState::Completed, 1.0, figures);
    client.set_files(&other, vec![seeds.on_disk()]);
    seeds.at(DAY).await;
    seeds.at(2 * DAY + MINUTE).await;
    assert_eq!(client.removed(), [download(1), download(2)]);
    assert_eq!(client.kept_files(), [download(1), download(2)]);
}

/// Nothing is added unless every name, size and byte is the same.
#[tokio::test]
async fn a_release_with_other_files_is_never_added() {
    let (bytes, mut damaged) = (film(), film());
    damaged[39_999] ^= 1;
    let shorter = &film()[..39_999];
    let named = |name: &str, bytes: usize| listed("away", name, bytes, 5);
    let same = || named(AWAY_NAME, film().len());
    let cases = [
        ("no match", vec![], torrent_of(FILE, &bytes), 0, None),
        (
            "another group",
            vec![named("Heron 2020 1080p WEB-DL-OTHER", bytes.len())],
            torrent_of(FILE, &bytes),
            0,
            None,
        ),
        (
            "another size listed",
            vec![named(AWAY_NAME, bytes.len() / 2)],
            torrent_of(FILE, &bytes),
            0,
            None,
        ),
        (
            "another file name",
            vec![same()],
            torrent_of("heron.mkv", &bytes),
            1,
            Some("not added: its files differ"),
        ),
        (
            "another file size",
            vec![same()],
            torrent_of(FILE, shorter),
            1,
            Some("not added: its files differ"),
        ),
        (
            "another byte",
            vec![same()],
            torrent_of(FILE, &damaged),
            1,
            Some("not added: its files differ"),
        ),
        (
            "two names for the file",
            vec![same()],
            two_names(torrent_of(FILE, &bytes)),
            1,
            Some("not added: its torrent file cannot be compared"),
        ),
    ];
    for (case, on_away, torrent, fetched, said) in cases {
        let seeds = Seeds::with(on_away, torrent).await;
        seeds.placed().await;
        seeds.at(HOUR).await;
        assert_eq!(seeds.rig.client.over_files(), [], "{case}");
        assert_eq!(seeds.fetched(), fetched, "{case}");
        assert_eq!(seeds.said().await, said.as_slice(), "{case}");
    }
}

/// The Download holds a file more than the other torrent.
#[tokio::test]
async fn a_release_without_every_file_is_never_added() {
    let seeds = Seeds::same().await;
    let file = seeds.on_disk();
    std::fs::create_dir_all(file.path.parent().unwrap()).unwrap();
    std::fs::write(&file.path, film()).unwrap();
    let extra = DownloadFile {
        path: file.path.with_extension("nfo"),
        bytes: 3,
    };
    seeds.rig.client.complete(&download(1), vec![file, extra]);
    seeds.at(0).await;
    seeds.at(HOUR).await;
    assert_eq!(seeds.rig.client.over_files(), []);
    assert_eq!(seeds.said().await, ["not added: its files differ"]);
}

/// A check that ends short is made once more, as a restart of the client can cut one short. Short
/// again, the torrent is removed and the files stay. One not begun yet is waited for. One that ends
/// in an error is not checked again, and one that runs is removed at once: it would write into the
/// files.
#[tokio::test]
async fn a_cross_seed_short_of_a_piece_is_removed_and_its_files_kept() {
    for (state, checks) in [
        (DownloadState::Paused, 1),
        (DownloadState::Error, 0),
        (DownloadState::Downloading, 0),
    ] {
        let seeds = Seeds::same().await;
        seeds.placed().await;
        let client = &seeds.rig.client;
        seeds.says(DownloadState::Queued, 0.4);
        seeds.at(HOUR).await;
        assert_eq!(client.removed(), [], "still checked");
        seeds.says(state, 0.996);
        seeds.at(HOUR + MINUTE).await;
        assert_eq!(client.checked_again().len(), checks, "{state:?}");
        if checks > 0 {
            assert_eq!(seeds.rows().await[0]["checking"], true, "{state:?}");
            seeds.at(HOUR + 2 * MINUTE - 1).await;
            assert_eq!(client.removed(), [], "{state:?}: not begun yet");
            seeds.at(HOUR + 2 * MINUTE).await;
        }
        assert_eq!(client.checked_again().len(), checks, "{state:?}: once");
        assert_eq!(client.removed(), [download(2)], "{state:?}");
        assert_eq!(client.kept_files(), [download(2)], "{state:?}");
        assert_eq!(client.started(), [], "{state:?}");
        let said = "removed: the client found 99% of its files";
        assert_eq!(seeds.said().await, [said], "{state:?}");
        assert_eq!(seeds.rows().await.len(), 1, "{state:?}");
        seeds.at(2 * HOUR).await;
        assert_eq!(client.over_files().len(), 1, "{state:?}: not again");
    }

    for state in [DownloadState::Paused, DownloadState::Error] {
        let seeds = Seeds::same().await;
        seeds.placed().await;
        seeds.says(state, 0.996);
        seeds.at(MINUTE - 1).await;
        let client = &seeds.rig.client;
        assert_eq!(client.checked_again(), [], "{state:?}: not begun yet");
        assert_eq!(client.removed(), [], "{state:?}: not begun yet");
    }
}

/// A client answers an add before it lists the torrent, which then misses the check asked for:
/// after a minute it is asked again. One still not listed then is gone.
#[tokio::test]
async fn a_cross_seed_not_listed_yet_is_waited_for() {
    for listed in [true, false] {
        let seeds = Seeds::same().await;
        let client = &seeds.rig.client;
        client.add_unlisted(true);
        seeds.placed().await;
        seeds.at(MINUTE - 1).await;
        if listed {
            seeds.says(DownloadState::Paused, 0.0);
        }
        seeds.at(MINUTE).await;
        let checked = if listed { vec![download(2)] } else { vec![] };
        assert_eq!(client.checked_again(), checked, "{listed}");
        seeds.says(DownloadState::Completed, 1.0);
        seeds.at(2 * MINUTE).await;
        assert_eq!(client.started(), checked, "{listed}");
    }
}

/// The client was restarted in the middle of the first check.
#[tokio::test]
async fn a_cross_seed_whole_at_its_second_check_seeds() {
    let mut seeds = Seeds::same().await;
    seeds.placed().await;
    seeds.says(DownloadState::Paused, 0.996);
    seeds.at(MINUTE).await;
    seeds.rig.restart();
    seeds.says(DownloadState::Queued, 0.1);
    seeds.at(HOUR).await;
    seeds.says(DownloadState::Completed, 1.0);
    seeds.at(HOUR + MINUTE).await;
    let client = &seeds.rig.client;
    assert_eq!(client.checked_again(), [download(2)]);
    assert_eq!(
        (client.started(), client.removed()),
        (vec![download(2)], vec![])
    );
    assert_eq!(seeds.said().await, ["seeding from the same files"]);
}

/// While the client is down, or refuses adds, nothing is lost and the Tracker is not asked again.
#[tokio::test]
async fn a_cross_seed_waits_for_the_client() {
    let down = || OperationError::new(ErrorKind::Unavailable, "no answer");
    let seeds = Seeds::same().await;
    let client = &seeds.rig.client;
    client.fail_adds(Some(down()));
    seeds.placed().await;
    assert_eq!((client.over_files().len(), seeds.fetched()), (0, 1));
    client.set_down(Some(down()));
    seeds.at(HOUR).await;
    client.fail_adds(None);
    client.set_down(None);
    // The round's list finds it back; the next round adds.
    seeds.at(2 * HOUR).await;
    seeds.at(2 * HOUR + MINUTE).await;
    assert_eq!((client.over_files().len(), seeds.fetched()), (1, 1));

    // Down as the check ends.
    let added = client.over_files()[0].clone();
    client.set_status(
        &added,
        DownloadState::Completed,
        1.0,
        DownloadFigures::default(),
    );
    client.set_down(Some(down()));
    seeds.at(3 * HOUR).await;
    assert_eq!(client.started(), []);
    client.set_down(None);
    seeds.at(4 * HOUR).await;
    assert_eq!(client.started(), [added]);
}

/// Only a Tracker with it enabled gets one, and none is added in Shadow. One already added is
/// followed to its end.
#[tokio::test]
async fn only_an_enabled_tracker_is_cross_seeded_to() {
    let seeds = Seeds::same().await;
    seeds.on.lock().unwrap().clear();
    seeds.placed().await;
    seeds.on.lock().unwrap().insert(TrackerId::new("away"));
    seeds.at(HOUR).await;
    assert_eq!(
        (seeds.rig.client.over_files().len(), seeds.fetched()),
        (0, 0)
    );

    let mut seeds = Seeds::same().await;
    let refused = OperationError::new(ErrorKind::Unavailable, "no answer");
    seeds.rig.client.fail_adds(Some(refused));
    seeds.placed().await;
    seeds.rig.client.fail_adds(None);
    seeds.rig.world.mode = Mode::Shadow;
    seeds.rig.restart();
    seeds.at(HOUR).await;
    seeds.at(HOUR + MINUTE).await;
    assert_eq!(
        (seeds.rig.client.over_files().len(), seeds.fetched()),
        (0, 1)
    );

    let mut seeds = Seeds::same().await;
    seeds.placed().await;
    seeds.on.lock().unwrap().clear();
    seeds.rig.world.mode = Mode::Shadow;
    seeds.rig.restart();
    seeds.says(DownloadState::Completed, 1.0);
    seeds.at(HOUR).await;
    assert_eq!(seeds.rig.client.started(), [download(2)]);
}

/// A restart while it is checked: the next start goes on.
#[tokio::test]
async fn a_restart_goes_on_with_a_cross_seed() {
    let mut seeds = Seeds::same().await;
    seeds.placed().await;
    seeds.rig.restart();
    seeds.says(DownloadState::Completed, 1.0);
    seeds.at(HOUR).await;
    let client = &seeds.rig.client;
    assert_eq!(client.over_files(), [download(2)]);
    assert_eq!(client.started(), [download(2)]);
}

/// One a Feed brings while the Download seeds is taken as one the search found.
#[tokio::test]
async fn a_feed_s_release_is_cross_seeded() {
    let seeds = Seeds::with(vec![], torrent_of(FILE, &film())).await;
    seeds.placed().await;
    seeds.rig.engine.follow(seeds.start + HOUR).await;
    seeds.at(HOUR).await;
    assert_eq!(seeds.rig.client.over_files(), []);
    (seeds.away).publish([listed("away", AWAY_NAME, film().len(), 5)]);
    seeds.rig.engine.follow(seeds.start + 2 * HOUR).await;
    seeds.at(2 * HOUR).await;
    assert_eq!(seeds.rig.client.over_files(), [download(2)]);
}

/// Its Download seeds on, and neither a Feed's Release nor one that waits is added to it.
#[tokio::test]
async fn a_title_removed_from_the_library_gets_no_new_cross_seed() {
    let listed_away = || listed("away", AWAY_NAME, film().len(), 5);
    for waits in [false, true] {
        let on_away = if waits { vec![listed_away()] } else { vec![] };
        let seeds = Seeds::with(on_away, torrent_of(FILE, &film())).await;
        let silent = OperationError::new(ErrorKind::Unavailable, "no answer");
        *seeds.away.link_error.lock().unwrap() = Some(silent);
        seeds.placed().await;
        seeds.rig.engine.follow(seeds.start + HOUR).await;
        let titles = seeds.rig.call("title_list", json!({})).await;
        let title_id = titles["items"][0]["title"]["id"].clone();
        let input = json!({ "title_id": title_id, "deletes_files": true });
        seeds.rig.call("title_delete", input).await;
        *seeds.away.link_error.lock().unwrap() = None;
        if !waits {
            seeds.away.publish([listed_away()]);
        }
        seeds.rig.engine.follow(seeds.start + 2 * HOUR).await;
        seeds.at(2 * HOUR).await;
        let client = &seeds.rig.client;
        assert_eq!(client.over_files(), [], "waits: {waits}");
        assert_eq!(client.removed(), [], "waits: {waits}, the first seeds on");
    }
}

/// The client has the torrent already. Over files of its own it is left as it is; over these it is
/// an add a restart cut short, and goes on.
#[tokio::test]
async fn a_torrent_the_client_already_has_elsewhere_is_left_alone() {
    let torrent = torrent_of(FILE, &film());
    let Some(TorrentHashes::V1(hash)) = TorrentHashes::of(&torrent.0) else {
        panic!("not v1");
    };
    let id = ClientDownloadId::from(hash);
    for (elsewhere, added) in [(true, 0), (false, 1)] {
        let seeds = Seeds::same().await;
        let client = &seeds.rig.client;
        client.set_status(&id, DownloadState::Paused, 0.0, DownloadFigures::default());
        client.set_name(&id, FILE);
        let mut file = seeds.on_disk();
        if elsewhere {
            file.path = seeds.rig.path("elsewhere").join(FILE);
        }
        client.set_files(&id, vec![file]);
        seeds.placed().await;
        seeds.at(HOUR).await;
        assert_eq!(client.over_files().len(), added, "elsewhere: {elsewhere}");
        assert_eq!(client.removed(), [], "elsewhere: {elsewhere}");
    }
}

/// One Feed's Release starts the Download. Another Tracker's Feed showed the same one before that,
/// in the same poll or while nothing asked for the film.
#[tokio::test]
async fn a_release_another_feed_showed_before_the_download_is_cross_seeded() {
    for together in [true, false] {
        let seeds = Seeds::unwanted(vec![], vec![], torrent_of(FILE, &film())).await;
        let engine = &seeds.rig.engine;
        (seeds.away).publish([listed("away", AWAY_NAME, film().len(), 5)]);
        if together {
            seeds.wanted().await;
        } else {
            engine.follow(seeds.start - HOUR).await;
            seeds.wanted().await;
        }
        (seeds.home).publish([listed("home", NAME, film().len(), 90)]);
        engine.follow(seeds.start).await;
        seeds.at(0).await;
        assert_eq!(seeds.rig.taken(), [NAME], "together: {together}");
        seeds.placed().await;
        let added = seeds.rig.client.over_files();
        assert_eq!(added, [download(2)], "together: {together}");
    }
}

/// What the search found counts however long the Download takes.
#[tokio::test]
async fn a_download_of_days_is_cross_seeded() {
    let mut seeds = Seeds::same().await;
    seeds.start += 3 * DAY;
    seeds.placed().await;
    assert_eq!(seeds.rig.client.over_files(), [download(2)]);
}

/// The client answers and does not add the cross-seed: it alone waits, its torrent file kept.
#[tokio::test]
async fn a_cross_seed_the_client_does_not_add_holds_back_nothing_else() {
    let seeds = Seeds::same().await;
    let client = &seeds.rig.client;
    let error = OperationError::new(ErrorKind::Unavailable, "did not add the torrent");
    client.fail_adds_of(AWAY_NAME, error.client_state(ClientState::Error));
    seeds.placed().await;
    seeds.at(MINUTE).await;
    assert_eq!(client.over_files(), []);
    let open = seeds.rig.open_warnings(WarningKind::ClientUnavailable);
    assert_eq!(open.await.len(), 0);

    let other = "Osprey.2021.1080p.WEB-DL-GROUP";
    (seeds.home).find(vec![listed("home", other, film().len(), 9)]);
    let film = (seeds.rig).matched_film("Osprey", 2021, "up", PartState::Missing, None);
    let search = seeds.rig.engine.search_title(film.await.0.title.id);
    search.await.unwrap();
    seeds.at(2 * MINUTE).await;
    assert_eq!(seeds.rig.taken().last().unwrap(), other);

    client.take_adds_of(AWAY_NAME);
    seeds.at(10 * MINUTE - 1).await;
    assert_eq!(client.over_files().len(), 0, "ten minutes after the try");
    seeds.at(10 * MINUTE).await;
    assert_eq!((client.over_files().len(), seeds.fetched()), (1, 1));
    assert_eq!(seeds.said().await, ["waiting: did not add the torrent"]);
}

/// While its Tracker does not answer, each wait is twice the last. A link the Tracker refuses is
/// asked for once, and new downloads from there go on.
#[tokio::test]
async fn a_link_that_fails_waits_or_is_left() {
    let fails = |kind| Some(OperationError::new(kind, "no answer"));
    let seeds = Seeds::same().await;
    *seeds.away.link_error.lock().unwrap() = fails(ErrorKind::Unavailable);
    seeds.placed().await;
    for (minutes, fetched) in [(9, 1), (10, 2), (29, 2), (30, 3), (69, 3)] {
        seeds.at(minutes * MINUTE).await;
        assert_eq!(seeds.fetched(), fetched, "{minutes}");
    }
    *seeds.away.link_error.lock().unwrap() = None;
    seeds.at(70 * MINUTE).await;
    assert_eq!(seeds.rig.client.over_files(), [download(2)]);
    assert_eq!(seeds.said().await, ["waiting: no answer"]);

    let seeds = Seeds::same().await;
    *seeds.away.link_error.lock().unwrap() = fails(ErrorKind::Forbidden);
    seeds.placed().await;
    seeds.at(2 * DAY - 1).await;
    assert_eq!(seeds.fetched(), 1);
    assert_eq!(seeds.said().await, ["not added: no answer"]);
    let open = seeds.rig.open_warnings(WarningKind::TrackerFailing);
    assert_eq!(open.await.len(), 0);
}

/// A Tracker that does not answer is asked for one link a round. The others wait ten minutes, and
/// go on although the first one never works.
#[tokio::test]
async fn a_tracker_that_does_not_answer_is_asked_once_a_round() {
    let again = "Heron.2020.1080p.WEB-DL.GROUP";
    let on_away = [AWAY_NAME, again].map(|name| listed("away", name, film().len(), 5));
    let seeds = Seeds::with(on_away.to_vec(), torrent_of(FILE, &film())).await;
    let silent = OperationError::new(ErrorKind::Unavailable, "no answer");
    *seeds.away.link_error.lock().unwrap() = Some(silent);
    seeds.placed().await;
    let fetched = || seeds.away.fetched.lock().unwrap().clone();
    assert_eq!(fetched().len(), 1);
    seeds.at(9 * MINUTE).await;
    assert_eq!(fetched().len(), 1);
    seeds.at(10 * MINUTE).await;
    let fetched = fetched();
    assert_eq!(fetched.len(), 2);
    assert_ne!(fetched[0], fetched[1], "the other's turn");
}
