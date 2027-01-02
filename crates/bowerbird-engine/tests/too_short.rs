//! A video is too short only with no doubt in it: its container says more bytes
//! should be there, or a film runs under half of what the Metadata source lists. An empty one out
//! of an unpack is a failed unpack. A refused one raises a `file_incomplete` Warning, and so
//! does one a scan finds in the Library, where a Part a Want covers is searched again.
//! Videos are real Matroska headers read by `HeaderReader`.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out their own download and library files"
)]

use crate::common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeProcessor};
use bowerbird_core::id::{MediaPathId, PartId};
use bowerbird_core::plugin::{
    ClientDownloadId, Container, ContainerReader, DownloadFigures, DownloadFile, DownloadState,
    ReadFailure,
};
use bowerbird_core::{
    Mode, PartState, Release, Want, WantState, Warning, WarningCause, WarningKind,
};
use bowerbird_files::placer::FilePlacer;
use bowerbird_wants::want;
use bowerbird_wants::warning::{self, NewWarning, Subject};
use common::{GB, Rig, World, hd, levels, release_gb};
use futures::FutureExt as _;
use futures::future::BoxFuture;
use serde_json::{Value, json};

/// A 1920x1080 Matroska header running `seconds`: the recorded sample with its Duration and
/// picture rewritten.
fn mkv(seconds: u32) -> Vec<u8> {
    mkv_of(seconds, 1920, 1080)
}

fn mkv_of(seconds: u32, width: u16, height: u16) -> Vec<u8> {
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
    write(&[0xb0, 0x82], &width.to_be_bytes());
    write(&[0xba, 0x82], &height.to_be_bytes());
    bytes
}

const MINUTE: u32 = 60;

/// A Rig in `mode` that reads real headers and places real files; its Tracker finds `found`.
fn reading(mode: Mode, profile: Value, found: Vec<Release>) -> Rig {
    let mut world = World::new();
    world.mode = mode;
    Rig::with(world, profile, |plugins| {
        plugins.indexers = common::indexers(vec![("tracker", FakeFeed::finding(found))]);
        plugins.container_reader = Arc::new(bowerbird_files::process::HeaderReader);
        plugins.placer = Arc::new(FilePlacer);
    })
}

/// `bytes` written at `relative` under the World's folder.
fn write(rig: &Rig, relative: &str, bytes: &[u8]) -> PathBuf {
    let path = rig.path(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, bytes).unwrap();
    path
}

/// The `n`th Download completes with `bytes`, named for its Release.
fn complete(rig: &Rig, n: usize, bytes: &[u8]) -> String {
    let taken = rig.client.added()[n - 1].clone();
    let file = format!("{}.mkv", taken.name);
    let path = write(rig, &format!("downloads/{}/{file}", taken.name), bytes);
    let bytes = taken.bytes.unwrap();
    let id = ClientDownloadId::new(format!("fake-{n}"));
    rig.client.complete(&id, vec![DownloadFile { path, bytes }]);
    file
}

async fn scan(rig: &Rig) {
    let scanned = rig.engine.scan_library().await.unwrap().unwrap();
    let films = &scanned.media_paths[&MediaPathId::new("films")];
    assert_eq!(films.refused, None, "{scanned:#?}");
}

/// The Metadata source now lists `minutes` for the film.
async fn list_minutes(rig: &Rig, part_id: &PartId, minutes: u32) {
    let part_id = part_id.clone();
    rig.store
        .call(move |c| {
            c.execute(
                "UPDATE part SET body = json_set(body, '$.running_minutes', ?2) WHERE id = ?1",
                (&part_id, minutes),
            )?;
            Ok(())
        })
        .await
        .unwrap();
}

/// The film's Want and Part states.
async fn states(rig: &Rig, want: &Want, part_id: &PartId) -> (WantState, PartState) {
    let (title_id, part_id) = (want.title.id.clone(), part_id.clone());
    rig.store
        .call(move |c| {
            let state = want::of_title(c, &title_id)?.unwrap().state;
            Ok((state, want::part(c, &part_id)?.state))
        })
        .await
        .unwrap()
}

/// The open `file_incomplete`s.
async fn incomplete(rig: &Rig) -> Vec<Warning> {
    rig.open_warnings(WarningKind::FileIncomplete).await
}

/// What a run left: the Releases taken and their videos' names, the refusals `(cause,
/// reason)`, how many files were placed, and every `file_incomplete` raised.
struct Ran {
    rig: Rig,
    taken: Vec<String>,
    files: Vec<String>,
    refused: Vec<(String, String)>,
    placed: i64,
    raised: Vec<Warning>,
}

/// Paper Lantern (2011), `running` minutes by the Metadata source when listed. Each
/// Download brings the next of `videos`, named for its Release, through an unpack when
/// `unpacked`.
async fn run(running: Option<u32>, videos: &[Vec<u8>], unpacked: bool) -> Ran {
    let releases = (0..videos.len())
        .map(|n| release_gb(&format!("Paper.Lantern.2011.1080p.WEB-DL-{n}"), 4))
        .collect();
    let rig = Rig::with(World::new(), hd(), |plugins| {
        plugins.indexers = common::indexers(vec![("tracker", FakeFeed::finding(releases))]);
        plugins.container_reader = Arc::new(bowerbird_files::process::HeaderReader);
        if unpacked {
            plugins.processor = Some(Arc::new(FakeProcessor::default()));
        }
    });
    let (want, _) = rig
        .matched_film("Paper Lantern", 2011, "hd", PartState::Missing, running)
        .await;
    rig.engine.search(want.id).await.unwrap();
    let mut files = Vec::new();
    for (index, bytes) in videos.iter().enumerate() {
        rig.tick().await;
        if rig.taken().len() <= index {
            break;
        }
        files.push(complete(&rig, index + 1, bytes));
        rig.tick().await;
    }
    let (refused, raised) = rig
        .store
        .call(|c| {
            let rows = |sql: &str| -> Result<Vec<(String, String)>, rusqlite::Error> {
                let mut statement = c.prepare(sql)?;
                let rows = statement.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
                rows.collect()
            };
            let refused = rows(
                "SELECT json_extract(payload, '$.cause'), json_extract(payload, '$.reason')
                 FROM event WHERE name = 'title.refused' ORDER BY seq",
            )?;
            let raised = rows(
                "SELECT json_extract(payload, '$.warning'), '' FROM event
                 WHERE name = 'warning.raised' ORDER BY seq",
            )?;
            Ok((refused, raised))
        })
        .await
        .unwrap();
    Ran {
        taken: rig.taken(),
        files,
        refused,
        placed: rig.count("SELECT count(*) FROM media_file").await,
        raised: raised
            .iter()
            .map(|(warning, _)| serde_json::from_str::<Warning>(warning).unwrap())
            .filter(|warning| warning.kind == WarningKind::FileIncomplete)
            .collect(),
        rig,
    }
}

/// `(file, expected and found, Release)` of each Warning.
fn said(warnings: &[Warning]) -> Vec<(String, String, String)> {
    warnings
        .iter()
        .map(|w| {
            assert_eq!(
                w.title.as_ref().unwrap().name,
                "Paper Lantern",
                "names the title"
            );
            (
                w.paths.join(", "),
                w.reason.clone().unwrap_or_default(),
                w.release_name.clone().unwrap_or_default(),
            )
        })
        .collect()
}

/// [`mkv`] cut to a third.
fn cut_short(seconds: u32) -> Vec<u8> {
    let mut bytes = mkv(seconds);
    bytes.truncate(bytes.len() / 3);
    bytes
}

/// The first video's refusal and what its Warning says, if it is refused, and how many files
/// are placed. The Warning is open until a good file is placed.
#[tokio::test(start_paused = true)]
async fn a_downloaded_video_is_refused_with_a_warning_only_when_certainly_short() {
    for (case, running, videos, unpacked, refused, placed) in [
        (
            "under half, then 80%",
            Some(100),
            vec![mkv(45 * MINUTE), mkv(80 * MINUTE)],
            false,
            Some((
                "verify",
                "runs 45 mins, under half the film's 1 hr 40 mins",
                "100 min listed, 45 min found",
                WarningCause::Shorter,
            )),
            1,
        ),
        (
            "a longer edition",
            Some(100),
            vec![mkv(240 * MINUTE)],
            false,
            None,
            1,
        ),
        (
            "whole, unlisted",
            None,
            vec![mkv(112 * MINUTE)],
            false,
            None,
            1,
        ),
        (
            "truncated",
            Some(100),
            vec![cut_short(100 * MINUTE)],
            false,
            Some((
                "verify",
                "cut short: 1.85KB of 5.56KB",
                "5.56KB expected, 1.85KB found",
                WarningCause::CutShort,
            )),
            0,
        ),
        (
            "empty out of an unpack",
            Some(100),
            vec![Vec::new()],
            true,
            Some((
                "processor",
                "unpack failed: 0 bytes",
                "unpack failed: 0 bytes",
                WarningCause::UnpackFailed,
            )),
            0,
        ),
    ] {
        let ran = run(running, &videos, unpacked).await;
        let (mut refusals, mut warnings) = (Vec::new(), Vec::new());
        if let Some((cause, reason, warned, _)) = refused {
            let file = &ran.files[0];
            refusals.push((cause.to_owned(), format!("{file}: {reason}")));
            warnings.push((file.clone(), warned.to_owned(), ran.taken[0].clone()));
        }
        assert_eq!(ran.refused, refusals, "{case}: refused");
        assert_eq!(ran.placed, placed, "{case}: placed");
        assert_eq!(said(&ran.raised), warnings, "{case}: raised");
        let causes: Vec<_> = ran.raised.iter().map(|warning| warning.cause).collect();
        let found = refused.map(|(.., found)| Some(found));
        assert_eq!(causes, Vec::from_iter(found), "{case}: its cause");
        let open = incomplete(&ran.rig).await;
        if placed == 0 {
            assert_eq!(said(&open), warnings, "{case}: open until a file is placed");
        } else {
            assert!(open.is_empty(), "{case}: the good file placed closes it");
        }
    }
}

/// A show of shorts listed at 15 minutes an episode, S01E01's file `video` scanned.
/// With `warned_before`, a `file_incomplete` is open for it first. Returns the open ones'
/// reasons and the Part's state.
async fn scan_short_episode(video: Vec<u8>, warned_before: bool) -> (Vec<String>, PartState) {
    let rig = reading(Mode::Active, hd(), Vec::new());
    let want = rig
        .matched_show("Copper Kettle", 2024, "hd", &[(1, 1)], Some(15))
        .await;
    let relative = "Copper Kettle (2024)/Season 01/Copper Kettle - S01E01 WEB-DL.mkv";
    write(&rig, &format!("films/{relative}"), &video);
    scan(&rig).await;
    let title_id = want.title.id.clone();
    let part_id = rig
        .store
        .call(move |c| Ok(want::parts(c, &title_id)?.remove(0).id))
        .await
        .unwrap();
    if warned_before {
        // As an earlier version's scan left it: open, and the Part missing.
        let (title_id, part_id, want_id) =
            (want.title.id.clone(), part_id.clone(), want.id.clone());
        rig.store
            .call(move |c| {
                want::set_part_state(c, &part_id, PartState::Missing)?;
                warning::raise(
                    c,
                    &NewWarning {
                        want_id: Some(want_id),
                        part_ids: vec![part_id],
                        paths: vec![relative.to_owned()],
                        reason: Some("15 min listed, 7 min found".to_owned()),
                        ..NewWarning::new(
                            WarningKind::FileIncomplete,
                            Subject::Title(title_id),
                            format!("Copper Kettle: {relative} · 15 min listed, 7 min found"),
                        )
                    },
                )?;
                Ok(())
            })
            .await
            .unwrap();
        scan(&rig).await;
    }
    let state = states(&rig, &want, &part_id).await.1;
    let open = incomplete(&rig).await;
    (open.into_iter().filter_map(|w| w.reason).collect(), state)
}

/// A whole episode under half its listed time is not incomplete, and closes a Warning left
/// open; one cut short by bytes is.
#[tokio::test(start_paused = true)]
async fn a_scanned_episode_is_incomplete_by_its_bytes_never_by_its_listed_time() {
    for warned_before in [false, true] {
        assert_eq!(
            scan_short_episode(mkv(7 * MINUTE), warned_before).await,
            (Vec::new(), PartState::Available),
            "whole, warned before: {warned_before}"
        );
    }
    let (open, _) = scan_short_episode(cut_short(7 * MINUTE), false).await;
    assert_eq!(open.len(), 1, "cut short: {open:?}");
}

const SHORT: &str = "Arrow Lake (2019)/Arrow Lake (2019) 1080p WEB-DL.mkv";

/// Arrow Lake (2019), Done with a 40-minute file at [`SHORT`], its running time not listed; the
/// Tracker finds `found`.
async fn arrow_lake(mode: Mode, profile: Value, found: &str) -> (Rig, Want, PartId) {
    let rig = reading(mode, profile, vec![release_gb(found, 4)]);
    let (want, part_id) = rig
        .matched_film("Arrow Lake", 2019, "hd", PartState::Missing, None)
        .await;
    write(&rig, &format!("films/{SHORT}"), &mkv(40 * MINUTE));
    scan(&rig).await;
    let title_id = want.title.id.clone();
    rig.store
        .call(move |c| want::fulfill(c, &title_id))
        .await
        .unwrap();
    assert!(incomplete(&rig).await.is_empty(), "unlisted: no doubt");
    (rig, want, part_id)
}

/// 2160p over 1080p: a held 1080p file has an upgrade.
fn uhd_over_hd() -> Value {
    json!({ "hd": levels(&["2160p", "1080p"]) })
}

/// A Done film whose held file the source now lists at more than twice its length: the
/// scan warns, the Part counts as missing and is searched, and the short file stays until
/// the new one is placed.
#[tokio::test(start_paused = true)]
async fn a_short_file_in_the_library_is_wanted_again_and_replaced_once_placed() {
    let found = "Arrow.Lake.2019.1080p.WEB-DL-GROUP";
    let (rig, want, part_id) = arrow_lake(Mode::Active, hd(), found).await;
    let short = rig.path("films").join(SHORT);

    list_minutes(&rig, &part_id, 100).await;
    scan(&rig).await;
    let open = incomplete(&rig).await;
    assert_eq!(
        open.iter()
            .map(|w| (w.paths.clone(), w.reason.clone(), w.want_id.clone()))
            .collect::<Vec<_>>(),
        [(
            vec![SHORT.to_owned()],
            Some("100 min listed, 40 min found".to_owned()),
            Some(want.id.clone())
        )],
        "listed at 100 minutes"
    );
    let (want_state, part_state) = states(&rig, &want, &part_id).await;
    assert_eq!(part_state, PartState::Missing, "listed at 100 minutes");
    assert_ne!(want_state, WantState::Available, "the Done want reopened");
    scan(&rig).await;
    assert_eq!(
        incomplete(&rig).await.len(),
        1,
        "scanned again: raised once"
    );
    // Its row shows the Want that searches for a whole file.
    let listed = rig.call("warning_list", json!({})).await;
    let served = (listed["items"].as_array().unwrap().iter())
        .find(|warning| warning["kind"] == "file_incomplete")
        .map(|warning| warning["title_want"]["id"].clone());
    assert_eq!(served, Some(json!(want.id)), "{listed:#}");
    assert!(short.exists(), "kept until a new file is placed");

    rig.engine.search(want.id.clone()).await.unwrap();
    rig.tick().await;
    complete(&rig, 1, &mkv(98 * MINUTE));
    rig.tick().await;
    assert_eq!(
        rig.live().await,
        ["films:Arrow Lake (2019)/Arrow Lake (2019) [WEBDL-1080p].mkv"],
        "placed"
    );
    assert!(!short.exists(), "replaced once the new file was placed");
    assert!(incomplete(&rig).await.is_empty(), "placed");
    let (_, part_state) = states(&rig, &want, &part_id).await;
    assert_eq!(part_state, PartState::Available, "placed");
}

/// A library film whose file will not parse is not whole. A scan raises one
/// `file_incomplete` for it, and `title_read` serves its `unchecked` as `unreadable`. With no
/// Want that is all; a Part a Want covers is wanted again. A read that works closes the
/// Warning and holds the Part again.
#[tokio::test(start_paused = true)]
async fn an_unreadable_library_file_is_not_whole_until_a_read_works() {
    let rig = reading(Mode::Active, hd(), Vec::new());
    let (wanted, part_id) = rig
        .matched_film("Arrow Lake", 2019, "hd", PartState::Missing, None)
        .await;
    let whole = mkv(98 * MINUTE);
    let garbage = vec![b'x'; whole.len()];
    let write_both = |bytes: &[u8]| {
        write(
            &rig,
            "films/Harbor Lights (2014)/Harbor Lights (2014).mkv",
            bytes,
        );
        write(&rig, &format!("films/{SHORT}"), bytes);
    };
    // Each Title's name, `unchecked` and film Part's state, as `title_read` serves them.
    let served = || async {
        let listed = rig.call("title_list", json!({ "held": null })).await;
        let mut served = Vec::new();
        for item in listed["items"].as_array().unwrap() {
            let id = &item["title"]["id"];
            let got = rig.call("title_read", json!({ "title_id": id })).await;
            served.push((
                got["title"]["name"].as_str().unwrap().to_owned(),
                got["unchecked"].clone(),
                got["seasons"][0]["parts"][0]["state"].clone(),
            ));
        }
        served.sort_by(|a, b| a.0.cmp(&b.0));
        served
    };
    let open = || async {
        let mut open: Vec<(String, Option<String>)> = incomplete(&rig)
            .await
            .into_iter()
            .map(|w| (w.title.unwrap().name, w.reason))
            .collect();
        open.sort();
        open
    };
    let unreadable = Some("unreadable".to_owned());

    write_both(&garbage);
    scan(&rig).await;
    scan(&rig).await;
    assert_eq!(
        open().await,
        [
            ("Arrow Lake".to_owned(), unreadable.clone()),
            ("Harbor Lights".to_owned(), unreadable),
        ],
        "one each, at every scan"
    );
    assert_eq!(
        served().await,
        [
            (
                "Arrow Lake".to_owned(),
                json!("unreadable"),
                json!("missing")
            ),
            (
                "Harbor Lights".to_owned(),
                json!("unreadable"),
                json!("available")
            ),
        ],
        "no want: the warning and the word are all"
    );
    assert_ne!(
        states(&rig, &wanted, &part_id).await.0,
        WantState::Available,
        "wanted again"
    );

    write_both(&whole);
    scan(&rig).await;
    assert_eq!(open().await, [], "a read that works closes them");
    assert_eq!(
        served().await,
        [
            ("Arrow Lake".to_owned(), json!(null), json!("available")),
            ("Harbor Lights".to_owned(), json!(null), json!("available")),
        ],
        "a read that works"
    );
}

/// Opens nothing: every read fails as a file that will not open.
struct Unopened;

impl ContainerReader for Unopened {
    fn read<'a>(&'a self, _: &'a Path) -> BoxFuture<'a, Result<Option<Container>, ReadFailure>> {
        async { Err(ReadFailure::cannot_open("permission denied")) }.boxed()
    }
}

/// A wanted film whose held file will not open at two scans in a row warns
/// `cannot open`, but still holds its Part. A permission or mount change is no broken file:
/// nothing is searched and nothing replaces it.
#[tokio::test(start_paused = true)]
async fn a_held_file_that_will_not_open_warns_and_starts_no_search() {
    let found = release_gb("Arrow.Lake.2019.1080p.WEB-DL-GROUP", 4);
    let rig = Rig::with(World::new(), hd(), |plugins| {
        plugins.indexers = common::indexers(vec![("tracker", FakeFeed::finding(vec![found]))]);
        plugins.container_reader = Arc::new(Unopened);
    });
    let (want, part_id) = rig
        .matched_film("Arrow Lake", 2019, "hd", PartState::Missing, None)
        .await;
    let held = write(&rig, &format!("films/{SHORT}"), &mkv(98 * MINUTE));
    for _ in 0..2 {
        rig.engine.scan_library().await.unwrap().unwrap();
        rig.tick().await;
    }
    let open: Vec<_> = (incomplete(&rig).await.into_iter())
        .map(|w| w.reason)
        .collect();
    assert_eq!(open, [Some("cannot open".to_owned())]);
    assert_eq!(
        states(&rig, &want, &part_id).await,
        (WantState::Available, PartState::Available)
    );
    assert!(rig.taken().is_empty(), "nothing searched or taken");
    assert!(held.exists());
}

/// BEHAVIORS.md 5.10: in Shadow, a done film's upgrade takes a Release, and a later scan
/// finds its held file incomplete. The Want reads Missing everywhere, as with no Shadow choice.
#[tokio::test(start_paused = true)]
async fn a_want_whose_held_file_is_incomplete_reads_missing_once_its_search_took_a_release_in_shadow()
 {
    let found = "Arrow.Lake.2019.2160p.WEB-DL-GROUP";
    let (rig, want, part_id) = arrow_lake(Mode::Shadow, uhd_over_hd(), found).await;
    // `title_read`'s word, Missing count and Part state, `title_list_wanted`'s word, and its `by_state`.
    let served = || async {
        let got = rig.call("title_read", json!({ "want_id": want.id })).await;
        let listed = rig.call("title_list_wanted", json!({})).await;
        (
            got["want"]["state"].clone(),
            got["want"]["progress"]["missing"].clone(),
            got["seasons"][0]["parts"][0]["state"].clone(),
            listed["items"][0]["state"].clone(),
            listed["by_state"].clone(),
        )
    };
    // The upgrade's Shadow choice leaves the whole file's Part available.
    rig.engine.search(want.id.clone()).await.unwrap();
    rig.tick().await;
    assert_eq!(served().await.0, json!("available"), "an upgrade chosen");

    list_minutes(&rig, &part_id, 100).await;
    scan(&rig).await;
    rig.tick().await;
    assert_eq!(incomplete(&rig).await.len(), 1, "incomplete");
    assert_eq!(
        served().await,
        (
            json!("missing"),
            json!(1),
            json!("missing"),
            json!("missing"),
            json!([{ "state": "missing", "wants": 1 }]),
        ),
        "incomplete"
    );
}

/// BEHAVIORS.md 5.32: a done film's upgrade downloads, and a scan finds its held file
/// incomplete. The Want and its Part read the Download's word, not Missing, everywhere.
#[tokio::test(start_paused = true)]
async fn a_want_whose_held_file_is_incomplete_reads_its_running_upgrades_download_word() {
    let found = "Arrow.Lake.2019.2160p.WEB-DL-GROUP";
    let (rig, want, part_id) = arrow_lake(Mode::Active, uhd_over_hd(), found).await;
    // `title_read`'s word and Part state, `title_list_wanted`'s word, and its `by_state`. Every state
    // asked for: a done Want is not open, so the default leaves it out.
    let every: Vec<&str> = (WantState::ALL.iter())
        .map(|state| state.as_str())
        .collect();
    let served = || async {
        let got = rig.call("title_read", json!({ "want_id": want.id })).await;
        let listed = rig
            .call("title_list_wanted", json!({ "states": every }))
            .await;
        (
            got["want"]["state"].clone(),
            got["seasons"][0]["parts"][0]["state"].clone(),
            listed["items"][0]["state"].clone(),
            listed["by_state"].clone(),
        )
    };
    let reads = |word: &str, part: &str| {
        (
            json!(word),
            json!(part),
            json!(word),
            json!([{ "state": word, "wants": 1 }]),
        )
    };
    let client_reads = async |state| {
        let id = ClientDownloadId::new("fake-1");
        (rig.client).set_status(&id, state, 0.5, DownloadFigures::default());
        rig.tick().await;
    };
    rig.engine.search(want.id.clone()).await.unwrap();
    rig.tick().await;
    assert_eq!(rig.taken().len(), 1, "the upgrade is sent");
    client_reads(DownloadState::Downloading).await;
    let whole = served().await;
    assert_eq!(whole, reads("downloading", "available"), "held whole");

    list_minutes(&rig, &part_id, 100).await;
    scan(&rig).await;
    // Read before the next poll: the scan itself keeps the progress.
    assert_eq!(incomplete(&rig).await.len(), 1, "held incomplete");
    let short = served().await;
    assert_eq!(short, reads("downloading", "downloading"), "incomplete");
    client_reads(DownloadState::Paused).await;
    assert_eq!(served().await, reads("paused", "downloading"), "paused");

    complete(&rig, 1, &mkv_of(98 * MINUTE, 3840, 2160));
    rig.tick().await;
    let (word, part, _, by_state) = served().await;
    assert_eq!(
        (word, part, by_state),
        (
            json!("available"),
            json!("available"),
            json!([{ "state": "available", "wants": 1 }])
        ),
        "placed: the progress is gone with its job"
    );
}

/// In Shadow, a film whose held 1080p file runs 20 of 120 minutes takes a Release at
/// the same Level, as before. Its judged step and `release_explain` hold that file against
/// the Release as `held_incomplete`, marked Incomplete, with its Level.
#[tokio::test(start_paused = true)]
async fn an_incomplete_held_file_is_compared_as_incomplete_and_still_filled() {
    let chosen = "Harbor.of.Glass.2019.1080p.WEB-DL-GROUP";
    let rig = reading(Mode::Shadow, uhd_over_hd(), vec![release_gb(chosen, 4)]);
    let missing = PartState::Missing;
    let (want, _) = rig
        .matched_film("Harbor of Glass", 2019, "hd", missing, Some(120))
        .await;
    let short = "films/Harbor of Glass (2019)/Harbor of Glass (2019).mkv";
    write(&rig, short, &mkv(20 * MINUTE));
    scan(&rig).await;
    assert_eq!(incomplete(&rig).await.len(), 1, "scanned");
    rig.engine.search(want.id.clone()).await.unwrap();
    rig.tick().await;

    let jobs = rig.call("job_list", json!({})).await;
    let input = json!({ "job_id": jobs["items"][0]["id"] });
    let job = rig.call("job_get", input).await;
    let step = (job["steps"].as_array().unwrap().iter())
        .find(|s| s["release_name"] == chosen && s["detail"]["name"] == "judged")
        .unwrap_or_else(|| panic!("{chosen} not judged: {job:#}"));
    assert_eq!(step["outcome"], "accepted", "{step:#}");
    // The fields a held-against-chosen table reads.
    let table = |compared: &Value| {
        (
            compared["reason"].clone(),
            compared["better"].clone(),
            compared["held"]["incomplete"].clone(),
            compared["held"]["level"].clone(),
            compared["held"]["resolution"].clone(),
        )
    };
    let expected = (
        json!("held_incomplete"),
        json!(true),
        json!(true),
        json!(2),
        json!("1080p"),
    );
    assert_eq!(table(&step["detail"]["compared"][0]), expected, "{step:#}");
    let shadowed = rig.taken();
    assert!(shadowed.is_empty(), "Shadow adds nothing: {shadowed:?}");

    let input = json!({
        "profile_id": "hd",
        "title_id": want.title.id,
        "releases": [{ "name": chosen, "bytes": 4 * GB }],
    });
    let explained = rig.call("release_explain", input).await;
    let upgrade = &explained["releases"][0]["upgrade"];
    assert_eq!(table(upgrade), expected, "{explained:#}");
}
