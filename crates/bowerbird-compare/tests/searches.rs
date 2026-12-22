//! Compare's own search for a grab Bowerbird has no choice for, and the poll's import of
//! what they added. Times are the wall clock's, as the poller reads it. Reading begins at
//! the first poll, so a grab after it is written after that poll (#1835).
#![allow(clippy::unwrap_used, reason = "a failure should be loud")]

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use bowerbird_core::id::{IndexerId, ReleaseId};
use bowerbird_core::{DownloadLink, ExternalIds, Release, date};
use common::{StandIn, World};
use serde_json::{Value, json};

const THEIRS: &str = "Lantern.Bay.2025.2160p.WEB-DL.DDP5.1.H.265-THEM";
const OURS: &str = "Lantern.Bay.2025.2160p.BluRay.REMUX.HEVC.TrueHD.7.1-OURS";

/// A stand-in Radarr and a Library whose one Media path holds the film's file.
struct Setup {
    _dir: tempfile::TempDir,
    stand_in: StandIn,
    radarr: String,
    radarr_answers: PathBuf,
    world: World,
}

/// Radarr's films and its history, for one numbered answer.
type Answer = (Vec<Value>, Vec<Value>);

impl Setup {
    /// Answers 1, 2, ... from `answers`, given the film's file and now.
    async fn new(answers: impl FnOnce(&Path, i64) -> Vec<Answer>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let radarr = dir.path().join("answers/radarr");
        std::fs::create_dir_all(&radarr).unwrap();
        std::fs::write(radarr.join("tag.json"), "[]").unwrap();
        std::fs::write(radarr.join("qualityprofile.json"), "[]").unwrap();
        let folder = dir.path().join("films/Lantern Bay (2025)");
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("Lantern.Bay.2025.mkv");
        std::fs::write(&file, b"a video").unwrap();
        for (n, (films, history)) in answers(&file, date::now_seconds()).iter().enumerate() {
            write(&radarr.join(format!("movie-{}.json", n + 1)), films);
            write(&radarr.join(format!("history-{}.json", n + 1)), history);
        }
        let stand_in = StandIn::default();
        let url = stand_in.serve_from(dir.path().join("answers")).await;
        stand_in.set(1);
        stand_in.since_date();
        let world = World::with_media_path(Some(dir.path().join("films")));
        world.tracker.find(vec![release(OURS)]);
        Self {
            _dir: dir,
            stand_in,
            radarr: format!("{url}/radarr"),
            radarr_answers: radarr,
            world,
        }
    }

    /// Answer `n`'s history becomes their grab of the film now. The stand-in reads history
    /// as each call comes, filtered by its `date`.
    fn grabbed_now(&self, n: usize) {
        let history = self.radarr_answers.join(format!("history-{n}.json"));
        write(&history, &[grab(301, date::now_seconds())]);
    }

    async fn row(&self) -> Value {
        let list = (self.world)
            .compare_list(None, Some(self.radarr.clone()))
            .await;
        let items = list["items"].as_array().unwrap();
        assert_eq!(items.len(), 1, "{list}");
        items[0].clone()
    }
}

/// The film, added there at `added`, holding `file` when given.
fn film(added: i64, file: Option<&Path>) -> Value {
    json!({
        "title": "Lantern Bay", "year": 2025, "tmdbId": 910001, "imdbId": "tt9100001",
        "monitored": true, "hasFile": file.is_some(), "tags": [],
        "movieFile": file.map(|path| json!({"path": path})),
        "added": date::timestamp(added)
    })
}

fn write(path: &Path, values: &[Value]) {
    std::fs::write(path, serde_json::to_vec(values).unwrap()).unwrap();
}

/// Their grab of the film at `at`.
fn grab(id: i64, at: i64) -> Value {
    json!({
        "id": id, "eventType": "grabbed", "date": date::timestamp(at),
        "sourceTitle": THEIRS, "downloadId": format!("DOWNLOAD{id}"),
        "quality": {"quality": {"name": "WEBDL-2160p"}},
        "data": {"indexer": "Their Tracker"},
        "movie": {"title": "Lantern Bay", "year": 2025, "tmdbId": 910001}
    })
}

fn release(name: &str) -> Release {
    let indexer = IndexerId::new("tracker");
    Release {
        id: ReleaseId::of(&indexer, name),
        indexer_id: indexer,
        name: name.into(),
        link: DownloadLink::marked("magnet:?xt=urn:btih:made-up", &Default::default()),
        bytes: Some(60_000_000_000),
        seeders: Some(40),
        peers: None,
        published_at: None,
        ids: ExternalIds::default(),
        info_url: None,
        info_hash: None,
        category_language: None,
        added_dub: None,
        category: None,
        site_id: None,
    }
}

/// #1774: a film added there is grabbed there at once, and its file is there by the next
/// poll. That poll imports it and asks the Trackers once what Bowerbird would have chosen.
#[tokio::test]
async fn a_film_added_and_grabbed_there_reads_both_choices_after_one_poll() {
    let setup = Setup::new(|file, now| {
        let added = (vec![film(now, Some(file))], Vec::new());
        vec![(Vec::new(), Vec::new()), added]
    })
    .await;
    let mut poller = setup.world.poller(None, Some(setup.radarr.clone()));
    poller.round(0).await;
    setup.grabbed_now(2);
    setup.stand_in.set(2);
    poller.round(1).await;
    assert_eq!(setup.world.tracker.searches(), 1, "one search, one Tracker");
    let row = setup.row().await;
    assert_eq!(row["outcome"], "differed", "{row}");
    assert_eq!(row["bowerbird"]["lines"][0]["release"], OURS, "{row}");
    assert_eq!(row["bowerbird"]["lines"][0]["job_id"], Value::Null, "{row}");
    assert_eq!(
        row["theirs"]["lines"][0]["seen"], false,
        "only theirs lists it: {row}"
    );
    assert_eq!(row["first"], Value::Null, "a search is never first: {row}");

    // Past the half hour `release_list` keeps its answers: only the kept search stops a
    // second call.
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(31 * 60)).await;
    tokio::time::resume();
    poller.round(2).await;
    assert_eq!(
        setup.world.tracker.searches(),
        1,
        "a second poll searches nothing"
    );
}

/// #1774: the first read goes back 30 days and keeps an older grab, but searches only for
/// grabs since reading began.
#[tokio::test]
async fn a_grab_from_before_reading_began_costs_no_tracker_call() {
    let setup = Setup::new(|file, now| {
        let older = (
            vec![film(now - 3 * 3600, Some(file))],
            vec![grab(301, now - 2 * 3600)],
        );
        vec![older]
    })
    .await;
    let mut poller = setup.world.poller(None, Some(setup.radarr.clone()));
    poller.round(0).await;
    poller.round(1).await;

    assert_eq!(setup.world.tracker.searches(), 0);
    let row = setup.row().await;
    assert_eq!(row["differs"], json!(["bowerbird_nothing"]), "{row}");
    assert_eq!(
        row["theirs"]["lines"][0]["seen"],
        Value::Null,
        "not searched: {row}"
    );
}

/// #1774: a film with no file yet is the engine's own to search for.
#[tokio::test]
async fn a_grab_of_a_film_bowerbird_still_looks_for_costs_no_tracker_call() {
    let setup = Setup::new(|_, now| {
        let wanted = (vec![film(now, None)], Vec::new());
        let grabbed = (vec![film(now, None)], Vec::new());
        vec![wanted, grabbed]
    })
    .await;
    let mut poller = setup.world.poller(None, Some(setup.radarr.clone()));
    poller.round(0).await;
    // The engine's match gives the film its missing Part.
    let store = setup.world.store.clone();
    store
        .call(|c| {
            let title = c.query_row("SELECT title_id FROM want", [], |row| row.get(0))?;
            bowerbird_wants::want::film_part(c, &title).map(drop)
        })
        .await
        .unwrap();
    setup.grabbed_now(2);
    setup.stand_in.set(2);
    poller.round(1).await;
    assert_eq!(setup.world.tracker.searches(), 0);
    let row = setup.row().await;
    assert_eq!(
        row["theirs"]["lines"][0]["seen"],
        Value::Null,
        "not searched: {row}"
    );
}

/// #1774: their Release on Bowerbird's own Tracker, judged as Best Release judges it.
#[tokio::test]
async fn a_search_that_lists_their_release_judges_it() {
    let setup = Setup::new(|file, now| {
        let added = (vec![film(now, Some(file))], Vec::new());
        vec![(Vec::new(), Vec::new()), added]
    })
    .await;
    setup.world.tracker.find(vec![release(THEIRS)]);
    let mut poller = setup.world.poller(None, Some(setup.radarr.clone()));
    poller.round(0).await;
    setup.grabbed_now(2);
    setup.stand_in.set(2);
    poller.round(1).await;
    let row = setup.row().await;
    assert_eq!(row["outcome"], "matched", "{row}");
    assert_eq!(row["theirs"]["lines"][0]["seen"], true, "{row}");
}

/// #1774: a search that would take nothing is why Bowerbird chose nothing.
#[tokio::test]
async fn a_search_that_takes_nothing_says_why() {
    let setup = Setup::new(|file, now| {
        let added = (vec![film(now, Some(file))], Vec::new());
        vec![(Vec::new(), Vec::new()), added]
    })
    .await;
    let tiny = Release {
        bytes: Some(1),
        ..release(THEIRS)
    };
    setup.world.tracker.find(vec![tiny]);
    let mut poller = setup.world.poller(None, Some(setup.radarr.clone()));
    poller.round(0).await;
    setup.grabbed_now(2);
    setup.stand_in.set(2);
    poller.round(1).await;
    let row = setup.row().await;
    assert_eq!(row["differs"], json!(["bowerbird_nothing"]), "{row}");
    assert_eq!(row["bowerbird"]["nothing"]["cause"], "ruled_out", "{row}");
    assert_eq!(row["bowerbird"]["nothing"]["by"]["kind"], "search", "{row}");
    assert_eq!(
        row["bowerbird"]["nothing"]["reason"], "Too small for its Level",
        "{row}"
    );
}

/// #1774: a search no Tracker answered says nothing about what they list: the row keeps
/// its own cause.
#[tokio::test]
async fn a_search_no_tracker_answered_does_not_read_not_seen() {
    let setup = Setup::new(|file, now| {
        let added = (vec![film(now, Some(file))], Vec::new());
        vec![(Vec::new(), Vec::new()), added]
    })
    .await;
    *setup.world.tracker.down.lock().unwrap() = true;
    let mut poller = setup.world.poller(None, Some(setup.radarr.clone()));
    poller.round(0).await;
    setup.grabbed_now(2);
    setup.stand_in.set(2);
    poller.round(1).await;
    assert_eq!(setup.world.tracker.searches(), 1, "the search was made");
    let row = setup.row().await;
    assert_eq!(row["differs"], json!(["bowerbird_nothing"]), "{row}");
    assert_ne!(row["bowerbird"]["nothing"]["cause"], "not_seen", "{row}");
    assert_eq!(row["theirs"]["lines"][0]["seen"], Value::Null, "{row}");
}
