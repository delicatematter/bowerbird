//! #1214: a video is too short only with no doubt in it: its container says more bytes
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
    reason = "tests lay out their own Download and Library files"
)]

mod common;

use std::path::Path;
use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeProcessor};
use bowerbird_core::id::{MediaPathId, UserId};
use bowerbird_core::plugin::{
    ClientDownloadId, Container, ContainerReader, DownloadFigures, DownloadFile, DownloadState,
    Processor, ReadFailure,
};
use bowerbird_core::{CallContext, Caller, PartState, Release, WantState, Warning, WarningKind};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_placer::FilePlacer;
use bowerbird_wants::want;
use bowerbird_wants::warning::{self, NewWarning, Subject};
use common::World;
use futures::FutureExt as _;
use futures::future::BoxFuture;
use serde_json::json;

const GB: u64 = 1_000_000_000;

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

fn release(name: &str) -> Release {
    Release {
        bytes: Some(4 * GB),
        ..common::release_from("tracker", name)
    }
}

/// What a run left: the Releases taken and their videos' names, the refusals `(cause,
/// reason)`, the placed paths, every `file_incomplete` raised and those still open.
struct Ran {
    taken: Vec<String>,
    files: Vec<String>,
    refused: Vec<(String, String)>,
    placed: Vec<String>,
    raised: Vec<Warning>,
    open: Vec<Warning>,
}

/// Paper Lantern (2011), `running` minutes by the Metadata source when listed. Each
/// Download brings the next of `videos`, named for its Release.
async fn run(
    running: Option<u32>,
    videos: Vec<Vec<u8>>,
    processor: Option<Arc<dyn Processor>>,
) -> Ran {
    let world = World::new();
    let releases = (0..videos.len())
        .map(|n| release(&format!("Paper.Lantern.2011.1080p.WEB-DL-{n}")))
        .collect();
    let plugins = Plugins {
        indexers: common::indexers(vec![("tracker", FakeFeed::finding(releases))]),
        profiles: common::profiles(json!({"hd": {
            "levels": [{ "resolution": "1080p" }],
            "choose_after": "0s",
        }})),
        container_reader: Arc::new(bowerbird_process::HeaderReader),
        processor,
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, _) = world
        .matched_film("Paper Lantern", 2011, "hd", PartState::Missing, running)
        .await;
    engine.search(want.id).await.unwrap();
    let (mut taken_names, mut files) = (Vec::new(), Vec::new());
    for (index, bytes) in videos.iter().enumerate() {
        tick(&engine).await;
        let Some(taken) = world.client.added().get(index).cloned() else {
            break;
        };
        let name = format!("{}.mkv", taken.name);
        let path = world.path("downloads").join(&taken.name).join(&name);
        taken_names.push(taken.name.clone());
        files.push(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        let id = ClientDownloadId::new(format!("fake-{}", index + 1));
        let bytes = taken.bytes.unwrap();
        world
            .client
            .complete(&id, vec![DownloadFile { path, bytes }]);
        tick(&engine).await;
    }
    let (refused, placed, raised) = world
        .store
        .call(|c| {
            let rows = |sql: &str| -> Result<Vec<(String, String)>, rusqlite::Error> {
                let mut statement = c.prepare(sql)?;
                let rows = statement.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
                rows.collect()
            };
            let refused = rows(
                "SELECT json_extract(payload, '$.cause'), json_extract(payload, '$.reason')
                 FROM event WHERE name = 'release_refused' ORDER BY seq",
            )?;
            let placed = rows("SELECT path, '' FROM media_file ORDER BY path")?;
            let raised = rows(
                "SELECT json_extract(payload, '$.warning'), '' FROM event
                 WHERE name = 'warning_raised' ORDER BY seq",
            )?;
            Ok((refused, placed, raised))
        })
        .await
        .unwrap();
    Ran {
        taken: taken_names,
        files,
        refused,
        placed: placed.into_iter().map(|(path, _)| path).collect(),
        raised: raised
            .iter()
            .map(|(warning, _)| serde_json::from_str::<Warning>(warning).unwrap())
            .filter(|warning| warning.kind == WarningKind::FileIncomplete)
            .collect(),
        open: world.open_warnings(WarningKind::FileIncomplete).await,
    }
}

async fn tick(engine: &Engine) {
    for _ in 0..3 {
        engine.tick().await.unwrap();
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
                "names the Title"
            );
            (
                w.paths.join(", "),
                w.reason.clone().unwrap_or_default(),
                w.release_name.clone().unwrap_or_default(),
            )
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn under_half_the_listed_time_is_refused_with_a_warning_and_most_of_it_is_placed() {
    let ran = run(Some(100), vec![mkv(45 * MINUTE), mkv(80 * MINUTE)], None).await;
    assert_eq!(
        ran.refused,
        [(
            "verify".to_owned(),
            format!(
                "{}: runs 45m 0s, under half the film's 1 h 40 min",
                ran.files[0]
            )
        )]
    );
    assert_eq!(ran.placed.len(), 1, "80% is placed");
    assert_eq!(
        said(&ran.raised),
        [(
            ran.files[0].clone(),
            "100 min listed, 45 min found".to_owned(),
            ran.taken[0].clone()
        )]
    );
    assert!(ran.open.is_empty(), "the good file placed closes it");
}

#[tokio::test(start_paused = true)]
async fn a_longer_edition_and_an_unlisted_whole_film_are_placed() {
    for (running, seconds) in [(Some(100), 240 * MINUTE), (None, 112 * MINUTE)] {
        let ran = run(running, vec![mkv(seconds)], None).await;
        assert_eq!(ran.refused, [], "{running:?}");
        assert_eq!(ran.placed.len(), 1, "{running:?}");
        assert!(ran.raised.is_empty(), "{running:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_truncated_file_is_refused_with_a_warning() {
    let mut cut = mkv(100 * MINUTE);
    cut.truncate(cut.len() / 3);
    let ran = run(Some(100), vec![cut], None).await;
    assert_eq!(
        ran.refused,
        [(
            "verify".to_owned(),
            format!("{}: cut short: 1.85KB of 5.56KB", ran.files[0])
        )]
    );
    assert_eq!(ran.placed, Vec::<String>::new());
    assert_eq!(
        said(&ran.open),
        [(
            ran.files[0].clone(),
            "5.56KB expected, 1.85KB found".to_owned(),
            ran.taken[0].clone()
        )],
        "open until a file is placed"
    );
}

#[tokio::test(start_paused = true)]
async fn an_empty_video_out_of_an_unpack_is_a_failed_unpack() {
    let ran = run(
        Some(100),
        vec![Vec::new()],
        Some(Arc::new(FakeProcessor::default())),
    )
    .await;
    assert_eq!(
        ran.refused,
        [(
            "processor".to_owned(),
            format!("{}: unpack failed: 0 bytes", ran.files[0])
        )]
    );
    assert_eq!(
        said(&ran.open),
        [(
            ran.files[0].clone(),
            "unpack failed: 0 bytes".to_owned(),
            ran.taken[0].clone()
        )]
    );
}

/// #1783: a show of shorts listed at 15 minutes an episode, S01E01's file `video` scanned.
/// With `warned_before`, a `file_incomplete` is open for it first. Returns the open ones'
/// reasons and the Part's state.
async fn scan_short_episode(video: Vec<u8>, warned_before: bool) -> (Vec<String>, PartState) {
    let world = World::new();
    let plugins = Plugins {
        container_reader: Arc::new(bowerbird_process::HeaderReader),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let want = world
        .matched_show("Copper Kettle", 2024, "hd", &[(1, 1)], Some(15))
        .await;
    let relative = "Copper Kettle (2024)/Season 01/Copper Kettle - S01E01 WEB-DL.mkv";
    let path = world.path("films").join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, video).unwrap();
    let scan = || async {
        let scanned = engine.scan_library().await.unwrap().unwrap();
        let films = &scanned.media_paths[&MediaPathId::new("films")];
        assert_eq!(films.refused, None, "{scanned:#?}");
    };
    scan().await;
    let title_id = want.title.id.clone();
    let part_id = world
        .store
        .call(move |c| Ok(want::parts(c, &title_id)?.remove(0).id))
        .await
        .unwrap();
    if warned_before {
        // As an earlier version's scan left it: open, and the Part missing.
        let (title_id, part_id, want_id) = (want.title.id.clone(), part_id.clone(), want.id);
        world
            .store
            .call(move |c| {
                want::set_part_state(c, &part_id, PartState::Missing)?;
                warning::raise(
                    c,
                    &NewWarning {
                        kind: WarningKind::FileIncomplete,
                        subject: Subject::Title(title_id),
                        want_id: Some(want_id),
                        part_ids: vec![part_id],
                        paths: vec![relative.to_owned()],
                        reason: Some("15 min listed, 7 min found".to_owned()),
                        client: None,
                        release_id: None,
                        release_name: None,
                        message: format!("Copper Kettle: {relative} · 15 min listed, 7 min found"),
                    },
                )?;
                Ok(())
            })
            .await
            .unwrap();
        scan().await;
    }
    let state = world
        .store
        .call(move |c| Ok(want::part(c, &part_id)?.state))
        .await
        .unwrap();
    let open = world.open_warnings(WarningKind::FileIncomplete).await;
    (open.into_iter().filter_map(|w| w.reason).collect(), state)
}

#[tokio::test(start_paused = true)]
async fn a_whole_episode_under_half_its_listed_time_is_not_incomplete() {
    assert_eq!(
        scan_short_episode(mkv(7 * MINUTE), false).await,
        (Vec::new(), PartState::Available)
    );
}

#[tokio::test(start_paused = true)]
async fn an_open_warning_for_a_whole_short_episode_closes_at_the_next_scan() {
    assert_eq!(
        scan_short_episode(mkv(7 * MINUTE), true).await,
        (Vec::new(), PartState::Available)
    );
}

#[tokio::test(start_paused = true)]
async fn an_episode_cut_short_by_bytes_is_still_incomplete() {
    let mut cut = mkv(7 * MINUTE);
    cut.truncate(cut.len() / 3);
    let (open, _) = scan_short_episode(cut, false).await;
    assert_eq!(open.len(), 1, "{open:?}");
}

/// A Done film whose held file the source now lists at more than twice its length: the
/// scan warns, the Part counts as missing and is searched, and the short file stays until
/// the new one is placed.
#[tokio::test(start_paused = true)]
async fn a_short_file_in_the_library_is_wanted_again_and_replaced_once_placed() {
    let world = World::new();
    let indexer = FakeFeed::finding(vec![release("Arrow.Lake.2019.1080p.WEB-DL-GROUP")]);
    let plugins = Plugins {
        indexers: common::indexers(vec![("tracker", indexer)]),
        profiles: common::profiles(json!({"hd": {
            "levels": [{ "resolution": "1080p" }],
            "choose_after": "0s",
        }})),
        container_reader: Arc::new(bowerbird_process::HeaderReader),
        placer: Arc::new(FilePlacer),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, part_id) = world
        .matched_film("Arrow Lake", 2019, "hd", PartState::Missing, None)
        .await;
    let short = world.path("films/Arrow Lake (2019)/Arrow Lake (2019) 1080p WEB-DL.mkv");
    std::fs::create_dir_all(short.parent().unwrap()).unwrap();
    std::fs::write(&short, mkv(40 * MINUTE)).unwrap();
    let scan = || async {
        let scanned = engine.scan_library().await.unwrap().unwrap();
        let films = &scanned.media_paths[&MediaPathId::new("films")];
        assert_eq!(films.refused, None, "{scanned:#?}");
    };
    let state = || {
        let title_id = want.title.id.clone();
        let part_id = part_id.clone();
        world.store.call(move |c| {
            let state = want::of_title(c, &title_id)?.unwrap().state;
            Ok((state, want::part(c, &part_id)?.state))
        })
    };
    scan().await;
    let (title_id, done) = (want.title.id.clone(), part_id.clone());
    world
        .store
        .call(move |c| {
            want::fulfill(c, &title_id)?;
            c.execute(
                "UPDATE part SET body = json_set(body, '$.running_minutes', 100) WHERE id = ?1",
                [&done],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    assert!(
        world
            .open_warnings(WarningKind::FileIncomplete)
            .await
            .is_empty(),
        "unlisted: no doubt"
    );

    // The source now lists 100 minutes.
    scan().await;
    let open = world.open_warnings(WarningKind::FileIncomplete).await;
    assert_eq!(
        open.iter()
            .map(|w| (w.paths.clone(), w.reason.clone(), w.want_id.clone()))
            .collect::<Vec<_>>(),
        [(
            vec!["Arrow Lake (2019)/Arrow Lake (2019) 1080p WEB-DL.mkv".to_owned()],
            Some("100 min listed, 40 min found".to_owned()),
            Some(want.id.clone())
        )]
    );
    let (want_state, part_state) = state().await.unwrap();
    assert_eq!(part_state, PartState::Missing);
    assert_ne!(want_state, WantState::Available, "the Done Want reopened");
    scan().await;
    assert_eq!(
        world.open_warnings(WarningKind::FileIncomplete).await.len(),
        1,
        "raised once"
    );
    // #1883: its row shows the Want that searches for a whole file.
    let context = CallContext {
        caller: Caller::User(UserId::generate()),
    };
    let listed = world
        .registry(&common::profiles(json!({})))
        .call(context, "warning_list", json!({}))
        .await
        .unwrap();
    let served = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|warning| warning["kind"] == "file_incomplete")
        .map(|warning| warning["title_want"]["id"].clone());
    assert_eq!(served, Some(json!(want.id)), "{listed:#}");
    assert!(short.exists(), "kept until a new file is placed");

    engine.search(want.id.clone()).await.unwrap();
    tick(&engine).await;
    let taken = world.client.added()[0].clone();
    let path = world
        .path("downloads")
        .join(&taken.name)
        .join("Arrow.Lake.2019.1080p.WEB-DL-GROUP.mkv");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, mkv(98 * MINUTE)).unwrap();
    let bytes = taken.bytes.unwrap();
    world.client.complete(
        &ClientDownloadId::new("fake-1"),
        vec![DownloadFile { path, bytes }],
    );
    tick(&engine).await;
    assert_eq!(
        world.live().await,
        ["films:Arrow Lake (2019)/Arrow Lake (2019) [WEBDL-1080p].mkv"]
    );
    assert!(!short.exists(), "replaced once the new file was placed");
    assert!(
        world
            .open_warnings(WarningKind::FileIncomplete)
            .await
            .is_empty()
    );
    assert_eq!(state().await.unwrap().1, PartState::Available);
}

/// #1865: a library film whose file will not parse is not whole. A scan raises one
/// `file_incomplete` for it, and `title_get` serves its `unchecked` as `unreadable`. With no
/// Want that is all; a Part a Want covers is wanted again. A read that works closes the
/// Warning and holds the Part again.
#[tokio::test(start_paused = true)]
async fn an_unreadable_library_file_is_not_whole_until_a_read_works() {
    let world = World::new();
    let profiles = common::profiles(json!({"hd": { "levels": [{ "resolution": "1080p" }] }}));
    let plugins = Plugins {
        profiles: profiles.clone(),
        container_reader: Arc::new(bowerbird_process::HeaderReader),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let registry = world.registry_with(&profiles, &engine);
    let (wanted, _) = world
        .matched_film("Arrow Lake", 2019, "hd", PartState::Missing, None)
        .await;
    let whole = mkv(98 * MINUTE);
    let garbage = vec![b'x'; whole.len()];
    let write = |bytes: &[u8]| {
        for film in [
            "Harbor Lights (2014)/Harbor Lights (2014).mkv",
            "Arrow Lake (2019)/Arrow Lake (2019) 1080p WEB-DL.mkv",
        ] {
            let path = world.path("films").join(film);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, bytes).unwrap();
        }
    };
    let scan = || async {
        let scanned = engine.scan_library().await.unwrap().unwrap();
        let films = &scanned.media_paths[&MediaPathId::new("films")];
        assert_eq!(films.refused, None, "{scanned:#?}");
    };
    // Each Title's name, `unchecked` and film Part's state, as `title_get` serves them.
    let served = || async {
        let call = |operation: &'static str, input| {
            let context = CallContext {
                caller: Caller::User(UserId::generate()),
            };
            registry.call(context, operation, input)
        };
        let listed = call("title_list", json!({ "held": null })).await.unwrap();
        let mut served = Vec::new();
        for item in listed["items"].as_array().unwrap() {
            let id = &item["title"]["id"];
            let got = call("title_get", json!({ "title_id": id })).await.unwrap();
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
        let mut open: Vec<(String, Option<String>)> = world
            .open_warnings(WarningKind::FileIncomplete)
            .await
            .into_iter()
            .map(|w| (w.title.unwrap().name, w.reason))
            .collect();
        open.sort();
        open
    };
    let want_state = || {
        let title_id = wanted.title.id.clone();
        world
            .store
            .call(move |c| Ok(want::of_title(c, &title_id)?.unwrap().state))
    };
    let unreadable = Some("unreadable".to_owned());

    write(&garbage);
    scan().await;
    scan().await;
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
        "no Want: the Warning and the word are all"
    );
    assert_ne!(
        want_state().await.unwrap(),
        WantState::Available,
        "wanted again"
    );

    write(&whole);
    scan().await;
    assert_eq!(open().await, [], "a read that works closes them");
    assert_eq!(
        served().await,
        [
            ("Arrow Lake".to_owned(), json!(null), json!("available")),
            ("Harbor Lights".to_owned(), json!(null), json!("available")),
        ]
    );
}

/// Opens nothing: every read fails as a file that will not open.
struct Unopened;

impl ContainerReader for Unopened {
    fn read<'a>(&'a self, _: &'a Path) -> BoxFuture<'a, Result<Option<Container>, ReadFailure>> {
        async { Err(ReadFailure::cannot_open("permission denied")) }.boxed()
    }
}

/// #2394: a wanted film whose held file will not open at two scans in a row warns
/// `cannot open`, but still holds its Part. A permission or mount change is no broken file:
/// nothing is searched and nothing replaces it.
#[tokio::test(start_paused = true)]
async fn a_held_file_that_will_not_open_warns_and_starts_no_search() {
    let world = World::new();
    let plugins = Plugins {
        indexers: common::indexers(vec![(
            "tracker",
            FakeFeed::finding(vec![release("Arrow.Lake.2019.1080p.WEB-DL-GROUP")]),
        )]),
        profiles: common::profiles(json!({"hd": {
            "levels": [{ "resolution": "1080p" }],
            "choose_after": "0s",
        }})),
        container_reader: Arc::new(Unopened),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, part_id) = world
        .matched_film("Arrow Lake", 2019, "hd", PartState::Missing, None)
        .await;
    let held = world.path("films/Arrow Lake (2019)/Arrow Lake (2019) 1080p WEB-DL.mkv");
    std::fs::create_dir_all(held.parent().unwrap()).unwrap();
    std::fs::write(&held, mkv(98 * MINUTE)).unwrap();
    for _ in 0..2 {
        engine.scan_library().await.unwrap().unwrap();
        tick(&engine).await;
    }
    let open: Vec<_> = (world.open_warnings(WarningKind::FileIncomplete).await)
        .into_iter()
        .map(|w| w.reason)
        .collect();
    assert_eq!(open, [Some("cannot open".to_owned())]);
    let (state, part) = world
        .store
        .call(move |c| {
            let state = want::of_title(c, &want.title.id)?.unwrap().state;
            Ok((state, want::part(c, &part_id)?.state))
        })
        .await
        .unwrap();
    assert_eq!((state, part), (WantState::Available, PartState::Available));
    assert!(world.client.added().is_empty(), "nothing searched or taken");
    assert!(held.exists());
}

/// #2361, BEHAVIORS 5.10: in Shadow, a done film's upgrade takes a Release, and a later scan
/// finds its held file incomplete. The Want reads Shadowed, not Missing, everywhere.
#[tokio::test(start_paused = true)]
async fn a_want_whose_held_file_is_incomplete_reads_shadowed_once_its_search_took_a_release_in_shadow()
 {
    let mut world = World::new();
    world.mode = bowerbird_core::Mode::Shadow;
    let indexer = FakeFeed::finding(vec![release("Arrow.Lake.2019.2160p.WEB-DL-GROUP")]);
    let profiles = common::profiles(json!({"hd": {
        "levels": [{ "resolution": "2160p" }, { "resolution": "1080p" }],
        "choose_after": "0s",
    }}));
    let plugins = Plugins {
        indexers: common::indexers(vec![("tracker", indexer)]),
        profiles: profiles.clone(),
        container_reader: Arc::new(bowerbird_process::HeaderReader),
        placer: Arc::new(FilePlacer),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let registry = world.registry_with(&profiles, &engine);
    let (want, part_id) = world
        .matched_film("Arrow Lake", 2019, "hd", PartState::Missing, None)
        .await;
    let short = world.path("films/Arrow Lake (2019)/Arrow Lake (2019) 1080p WEB-DL.mkv");
    std::fs::create_dir_all(short.parent().unwrap()).unwrap();
    std::fs::write(&short, mkv(40 * MINUTE)).unwrap();
    let scan = || async {
        engine.scan_library().await.unwrap().unwrap();
    };
    let call = |operation: &'static str, input| {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        registry.call(context, operation, input)
    };
    // `want_get`'s word, Shadowed count and Part flag, `want_list`'s word, and its `by_state`.
    let served = || async {
        let got = call("want_get", json!({ "want_id": want.id }))
            .await
            .unwrap();
        let listed = call("want_list", json!({})).await.unwrap();
        (
            got["want"]["state"].clone(),
            got["want"]["progress"]["shadowed"].clone(),
            got["seasons"][0]["parts"][0]["shadowed"].clone(),
            listed["items"][0]["state"].clone(),
            listed["by_state"].clone(),
        )
    };
    scan().await;
    let title_id = want.title.id.clone();
    world
        .store
        .call(move |c| want::fulfill(c, &title_id))
        .await
        .unwrap();
    // The upgrade's Shadow choice leaves the whole file's Part available.
    engine.search(want.id.clone()).await.unwrap();
    tick(&engine).await;
    assert_eq!(served().await.0, json!("available"));

    // The source now lists 100 minutes: the held file is incomplete, the Part missing.
    world
        .store
        .call(move |c| {
            c.execute(
                "UPDATE part SET body = json_set(body, '$.running_minutes', 100) WHERE id = ?1",
                [&part_id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    scan().await;
    tick(&engine).await;
    assert_eq!(
        world.open_warnings(WarningKind::FileIncomplete).await.len(),
        1
    );
    assert_eq!(
        served().await,
        (
            json!("shadowed"),
            json!(1),
            json!(true),
            json!("shadowed"),
            json!([{ "state": "shadowed", "wants": 1 }]),
        )
    );
}

/// #2373, BEHAVIORS 5.32: a done film's upgrade downloads, and a scan finds its held file
/// incomplete. The Want and its Part read the Download's word, not Missing, everywhere.
#[tokio::test(start_paused = true)]
async fn a_want_whose_held_file_is_incomplete_reads_its_running_upgrades_download_word() {
    let world = World::new();
    let indexer = FakeFeed::finding(vec![release("Arrow.Lake.2019.2160p.WEB-DL-GROUP")]);
    let profiles = common::profiles(json!({"hd": {
        "levels": [{ "resolution": "2160p" }, { "resolution": "1080p" }],
        "choose_after": "0s",
    }}));
    let plugins = Plugins {
        indexers: common::indexers(vec![("tracker", indexer)]),
        profiles: profiles.clone(),
        container_reader: Arc::new(bowerbird_process::HeaderReader),
        placer: Arc::new(FilePlacer),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let registry = world.registry_with(&profiles, &engine);
    let (want, part_id) = world
        .matched_film("Arrow Lake", 2019, "hd", PartState::Missing, None)
        .await;
    let short = world.path("films/Arrow Lake (2019)/Arrow Lake (2019) 1080p WEB-DL.mkv");
    std::fs::create_dir_all(short.parent().unwrap()).unwrap();
    std::fs::write(&short, mkv(40 * MINUTE)).unwrap();
    let call = |operation: &'static str, input| {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        registry.call(context, operation, input)
    };
    // `want_get`'s word and Part state, `want_list`'s word, and its `by_state`. Every state
    // asked for: a done Want is not open, so the default leaves it out (#2469).
    let every: Vec<&str> = (WantState::ALL.iter())
        .map(|state| state.as_str())
        .collect();
    let served = || async {
        let got = call("want_get", json!({ "want_id": want.id }))
            .await
            .unwrap();
        let listed = call("want_list", json!({ "states": every })).await.unwrap();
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
    let (client, engine) = (&world.client, &engine);
    let client_reads = |state| async move {
        let id = ClientDownloadId::new("fake-1");
        client.set_status(&id, state, 0.5, DownloadFigures::default());
        tick(engine).await;
    };
    engine.scan_library().await.unwrap().unwrap();
    let title_id = want.title.id.clone();
    world
        .store
        .call(move |c| want::fulfill(c, &title_id))
        .await
        .unwrap();
    engine.search(want.id.clone()).await.unwrap();
    tick(engine).await;
    assert_eq!(world.client.added().len(), 1, "the upgrade is sent");
    client_reads(DownloadState::Downloading).await;
    assert_eq!(served().await, reads("downloading", "available"));

    // The source now lists 100 minutes: the held file is incomplete, the Part missing.
    world
        .store
        .call(move |c| {
            c.execute(
                "UPDATE part SET body = json_set(body, '$.running_minutes', 100) WHERE id = ?1",
                [&part_id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    engine.scan_library().await.unwrap().unwrap();
    // Read before the next poll: the scan itself keeps the progress.
    assert_eq!(
        world.open_warnings(WarningKind::FileIncomplete).await.len(),
        1
    );
    assert_eq!(served().await, reads("downloading", "downloading"));
    client_reads(DownloadState::Paused).await;
    assert_eq!(served().await, reads("paused", "downloading"));

    let taken = world.client.added()[0].clone();
    let path = world
        .path("downloads")
        .join(&taken.name)
        .join("Arrow.Lake.2019.2160p.WEB-DL-GROUP.mkv");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, mkv_of(98 * MINUTE, 3840, 2160)).unwrap();
    let bytes = taken.bytes.unwrap();
    (world.client).complete(
        &ClientDownloadId::new("fake-1"),
        vec![DownloadFile { path, bytes }],
    );
    tick(engine).await;
    let (word, part, _, by_state) = served().await;
    assert_eq!(
        (word, part, by_state),
        (
            json!("available"),
            json!("available"),
            json!([{ "state": "available", "wants": 1 }])
        ),
        "placed: the progress is gone with its Job"
    );
}

/// #2814: in Shadow, a film whose held 1080p file runs 20 of 120 minutes takes a Release at
/// the same Level, as before. Its judged step and `release_explain` hold that file against
/// the Release as `held_incomplete`, marked Incomplete, with its Level. Mutation: `upgrade`
/// answering `Ok(None)` for an incomplete file: no comparison is served.
#[tokio::test(start_paused = true)]
async fn an_incomplete_held_file_is_compared_as_incomplete_and_still_filled() {
    let mut world = World::new();
    world.mode = bowerbird_core::Mode::Shadow;
    let chosen = "Harbor.of.Glass.2019.1080p.WEB-DL-GROUP";
    let indexer = FakeFeed::finding(vec![release(chosen)]);
    let profiles = common::profiles(json!({"hd": {
        "levels": [{ "resolution": "2160p" }, { "resolution": "1080p" }],
        "choose_after": "0s",
    }}));
    let plugins = Plugins {
        indexers: common::indexers(vec![("tracker", indexer)]),
        profiles: profiles.clone(),
        container_reader: Arc::new(bowerbird_process::HeaderReader),
        placer: Arc::new(FilePlacer),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let mut registry = world.registry_with(&profiles, &engine);
    bowerbird_rules::register(
        &mut registry,
        &profiles,
        (
            bowerbird_wants::testing::default_languages(),
            engine.place_unchecked_of(),
        ),
        want::title_of(world.store.clone()),
        engine.decide_of(),
    )
    .unwrap();
    let call = |operation: &'static str, input| {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        registry.call(context, operation, input)
    };
    let (want, part_id) = world
        .matched_film("Harbor of Glass", 2019, "hd", PartState::Missing, None)
        .await;
    world
        .store
        .call(move |c| {
            c.execute(
                "UPDATE part SET body = json_set(body, '$.running_minutes', 147) WHERE id = ?1",
                [&part_id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let short = world.path("films/Harbor of Glass (2019)/Harbor of Glass (2019).mkv");
    std::fs::create_dir_all(short.parent().unwrap()).unwrap();
    std::fs::write(&short, mkv(20 * MINUTE)).unwrap();
    engine.scan_library().await.unwrap().unwrap();
    assert_eq!(
        world.open_warnings(WarningKind::FileIncomplete).await.len(),
        1
    );
    engine.search(want.id.clone()).await.unwrap();
    tick(&engine).await;

    let jobs = call("job_list", json!({})).await.unwrap();
    let job = call("job_get", json!({ "job_id": jobs["items"][0]["id"] }))
        .await
        .unwrap();
    let step = (job["steps"].as_array().unwrap().iter())
        .find(|s| s["release_name"] == chosen && s["detail"]["name"] == "judged")
        .unwrap_or_else(|| panic!("{chosen} not judged: {job:#}"));
    assert_eq!(step["outcome"], "accepted", "{step:#}");
    // The fields a held-against-chosen table reads.
    let table = |compared: &serde_json::Value| {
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
    let shadowed = world.client.added();
    assert!(shadowed.is_empty(), "Shadow adds nothing: {shadowed:?}");

    let explained = call(
        "release_explain",
        json!({
            "profile_id": "hd",
            "title_id": want.title.id,
            "releases": [{ "name": chosen, "bytes": 4 * GB }],
        }),
    )
    .await
    .unwrap();
    let upgrade = &explained["releases"][0]["upgrade"];
    assert_eq!(table(upgrade), expected, "{explained:#}");
}
