//! BEHAVIORS.md 1.13 and 4.8, Pick Release on a Title's page (#1533): a person picks a
//! Release for a film already held. It replaces the held file only once it passes Verify,
//! and nothing replaces it until the person asks. Real Placer, Verify and unpacker on a temp
//! folder.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests set up and remove their own files"
)]

mod common;

use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{MediaPathId, PartId, TitleId, UserId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, ExternalIds, Kind, LibraryPath, OperationError, PartState,
    Registry,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_library::OwnFolders;
use bowerbird_library::media_file::{self, NewMediaFile};
use bowerbird_rules::Profiles;
use bowerbird_wants::want;
use common::{World, now, read, release_from};
use serde_json::{Value, json};

/// What Bowerbird placed before: a 1080p file from this Release.
const HELD: &str = "Larkspur.2020.1080p.WEB-DL-GROUP";
/// A lower Level of the Profile: Decide would never take it over the held file.
const LOW: &str = "Larkspur.2020.720p.WEB-DL-GROUP";
const OLD_PATH: &str = "Larkspur (2020)/Larkspur (2020) [WEBDL-1080p].mkv";
const OLD: &[u8] = b"the 1080p copy, held before the pick";
const SAMPLE: &[u8] = include_bytes!("fixtures/recorded/sample-1m00s-1280x720.mkv");
const FILM: &[u8] = include_bytes!("fixtures/ffmpeg/film-1h52m-1280x720.avi");
const TMDB: u64 = 700_002;
const DAY: i64 = 24 * 60 * 60;

/// 1080p first, 720p after: a 720p file never betters a 1080p one.
fn profiles() -> Profiles {
    common::profiles(json!({"up": {
        "levels": [{ "resolution": "1080p" }, { "resolution": "720p" }],
    }}))
}

struct Lib {
    world: World,
    engine: Engine,
    tracker: Arc<FakeFeed>,
    title: TitleId,
    part: PartId,
}

impl std::ops::Deref for Lib {
    type Target = World;

    fn deref(&self) -> &World {
        &self.world
    }
}

/// Larkspur held at 1080p from [`HELD`], with a Want under `up` (`wanted`) or only adopted
/// from disk and set Locked. The Tracker lists [`HELD`] and [`LOW`].
async fn lib(wanted: bool) -> Lib {
    let mut world = World::with_media_paths(|dir| vec![("media", dir.join("media"))]);
    let own_folders =
        OwnFolders::state(world.dir.path()).with("engine.workspace_dir", world.path("workspaces"));
    world.library_config = world.library_config.clone().with_own_folders(own_folders);
    let tracker = Arc::new(FakeFeed {
        has_feed: true,
        film_points: 200,
        ..FakeFeed::default()
    });
    tracker.find(vec![
        release_from("tracker", HELD),
        release_from("tracker", LOW),
    ]);
    let plugins = Plugins {
        indexers: common::indexers(vec![("tracker", tracker.clone())]),
        profiles: profiles(),
        processor: Some(Arc::new(bowerbird_files::process::Unpack)),
        container_reader: Arc::new(bowerbird_files::process::HeaderReader),
        placer: Arc::new(bowerbird_files::placer::FilePlacer),
        ..world.plugins()
    };
    world.storage.allow_unchecked_files = false;
    let engine = world.engine(world.settings(), plugins);
    let (title, part) = if wanted {
        let (want, part) = world
            .matched_film("Larkspur", 2020, "up", PartState::Available, None)
            .await;
        (want.title.id, part)
    } else {
        world
            .store
            .call(|c| {
                let ids = ExternalIds {
                    tmdb_id: Some(TMDB),
                    ..ExternalIds::default()
                };
                let (title_id, _) =
                    want::title_for(c, Kind::Film, "Larkspur", Some(2020), &ids)?.unwrap();
                let part_id = want::film_part(c, &title_id)?;
                want::set_part_state(c, &part_id, PartState::Available)?;
                Ok((title_id, part_id))
            })
            .await
            .unwrap()
    };
    let held = part.clone();
    world
        .store
        .call(move |c| {
            let file = NewMediaFile {
                quality: serde_json::from_str(
                    r#"{"source":"web_dl","resolution":"1080p","modifier":null}"#,
                )?,
                ..NewMediaFile::new(
                    held,
                    MediaPathId::new("media"),
                    LibraryPath::new(OLD_PATH),
                    OLD.len() as u64,
                )
            };
            media_file::record_placed(c, &file, &release_from("tracker", HELD))
        })
        .await
        .unwrap();
    let old = world.path("media").join(OLD_PATH);
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    std::fs::write(&old, OLD).unwrap();
    let lib = Lib {
        world,
        engine,
        tracker,
        title,
        part,
    };
    if !wanted {
        let set = json!({"title_id": lib.title, "locked": true});
        lib.call("title_set", set).await.unwrap();
    }
    lib
}

impl Lib {
    fn registry(&self) -> Registry {
        self.world.registry_with(&profiles(), &self.engine)
    }

    async fn call(&self, name: &str, input: Value) -> Result<Value, OperationError> {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        self.registry().call(context, name, input).await
    }

    /// Lists the film from its Title's page and picks `name`.
    async fn pick(&self, name: &str) -> Value {
        let listed = self.list().await;
        let row = (listed["releases"].as_array().unwrap().iter())
            .find(|row| row["name"] == name)
            .unwrap();
        assert_eq!(row["pickable"], true, "{listed:#}");
        let input = json!({"title_id": self.title, "release_name": name});
        self.call("want_search", input).await.unwrap()
    }

    async fn events(&self, name: &'static str) -> i64 {
        let count = self.store.call(move |c| {
            Ok(c.query_row(
                "SELECT count(*) FROM event WHERE name = ?1",
                [name],
                |row| row.get(0),
            )?)
        });
        count.await.unwrap()
    }

    async fn list(&self) -> Value {
        let input = json!({ "title_id": self.title });
        self.call("release_list", input).await.unwrap()
    }

    async fn run(&self, at: i64) {
        self.engine.follow(at).await;
        self.engine.pace_at(at).await;
        self.engine.tick_at(at).await.unwrap();
    }

    /// The first Download completes with `bytes` as its one video.
    async fn finish(&self, file: &str, bytes: &[u8]) {
        self.complete(1, LOW, file, bytes);
        for _ in 0..3 {
            self.engine.tick().await.unwrap();
        }
    }

    /// The `n`th Download, of `release`, completes with `bytes` as its one video.
    fn complete(&self, n: usize, release: &str, file: &str, bytes: &[u8]) {
        let path = self.path("downloads").join(release).join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        let video = DownloadFile {
            path,
            bytes: bytes.len() as u64,
        };
        self.client
            .complete(&ClientDownloadId::new(format!("fake-{n}")), vec![video]);
    }

    async fn cancel_download(&self) {
        let jobs = self
            .call("job_list", json!({ "state": "running" }))
            .await
            .unwrap();
        let job_id = jobs["items"][0]["id"].clone();
        self.call("download_cancel", json!({ "job_id": job_id }))
            .await
            .unwrap();
    }

    fn added(&self) -> Vec<String> {
        self.client.added().into_iter().map(|r| r.name).collect()
    }

    fn old(&self) -> PathBuf {
        self.path("media").join(OLD_PATH)
    }

    async fn picked(&self) -> bool {
        let part = self.part.clone();
        self.store
            .call(move |c| want::is_picked(c, &part))
            .await
            .unwrap()
    }

    async fn release_of_live(&self) -> Vec<Option<String>> {
        let part = self.part.clone();
        let live = self
            .store
            .call(move |c| media_file::live(c, &part))
            .await
            .unwrap();
        live.into_iter().map(|file| file.release_name).collect()
    }
}

#[tokio::test(start_paused = true)]
async fn a_lower_release_picked_for_a_held_film_replaces_it_and_stays_until_asked() {
    let lib = lib(true).await;
    let listed = lib.list().await;
    let row = |name: &str| {
        (listed["releases"].as_array().unwrap().iter())
            .find(|row| row["name"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(row(HELD)["held"], true, "{listed:#}");
    assert_eq!(row(LOW)["held"], false);
    assert_eq!(row(LOW)["ruled_out"], "Not better", "{listed:#}");

    lib.pick(LOW).await;
    lib.engine.tick().await.unwrap();
    assert_eq!(lib.added(), [LOW]);
    assert_eq!(read(&lib.old()), OLD, "held while the pick downloads");

    lib.finish(&format!("{LOW}.avi"), FILM).await;
    assert!(!lib.old().exists(), "the held file is retired");
    let live = lib.live().await;
    assert_eq!(live.len(), 1, "{live:?}");
    assert!(
        live[0].ends_with("[WEBDL-720p].avi"),
        "the picked file: {live:?}"
    );
    assert_eq!(lib.release_of_live().await, [Some(LOW.to_owned())]);
    assert!(lib.picked().await);

    // A better Release from the Feed, a day of rounds: the pick stays.
    lib.tracker.publish(vec![release_from("tracker", HELD)]);
    let start = now();
    for at in (0..DAY).step_by(15 * 60) {
        lib.run(start + at).await;
    }
    assert_eq!(lib.added(), [LOW], "nothing replaces a pick");

    let input = json!({ "title_id": lib.title });
    lib.call("want_search", input).await.unwrap();
    lib.run(start + DAY).await;
    assert_eq!(
        lib.added(),
        [LOW, HELD],
        "Search now asks for the best again"
    );
}

/// The held file goes only after the new one passes Verify.
#[tokio::test(start_paused = true)]
async fn a_pick_that_fails_verify_keeps_the_held_file() {
    let lib = lib(true).await;
    lib.pick(LOW).await;
    lib.engine.tick().await.unwrap();
    lib.finish(&format!("{LOW}.mkv"), SAMPLE).await;
    assert_eq!(read(&lib.old()), OLD);
    assert_eq!(lib.live().await, [format!("media:{OLD_PATH}")]);
    assert_eq!(lib.release_of_live().await, [Some(HELD.to_owned())]);
    for _ in 0..3 {
        lib.engine.tick().await.unwrap();
    }
    assert_eq!(lib.added(), [LOW], "a failed pick does not fall back");
}

#[tokio::test(start_paused = true)]
async fn a_pick_whose_download_fails_keeps_the_held_file() {
    let lib = lib(true).await;
    lib.client.fail_adds_of(
        LOW,
        OperationError::new(ErrorKind::InvalidInput, "not a torrent"),
    );
    lib.pick(LOW).await;
    for _ in 0..3 {
        lib.engine.tick().await.unwrap();
    }
    assert_eq!(read(&lib.old()), OLD);
    assert_eq!(lib.live().await, [format!("media:{OLD_PATH}")]);
    let part = lib.part.clone();
    let state = lib
        .store
        .call(move |c| Ok(want::part(c, &part)?.state))
        .await
        .unwrap();
    assert_eq!(state, PartState::Available);
    assert_eq!(lib.added(), [LOW], "a failed pick does not fall back");
}

#[tokio::test(start_paused = true)]
async fn a_pick_on_a_title_with_no_want_makes_one_and_it_stays_locked() {
    let lib = lib(false).await;
    let listed = lib.list().await;
    // Judged under the caller's New Want Profile, whose size ranges rule out both.
    let row = (listed["releases"].as_array().unwrap().iter())
        .find(|row| row["name"] == HELD)
        .unwrap();
    assert_eq!(row["held"], true, "{listed:#}");
    assert_eq!(row["ruled_out"], "Too small for its Level", "{listed:#}");
    lib.pick(LOW).await;
    assert_eq!(
        lib.events("want_fulfilled").await,
        0,
        "nothing is fetched yet"
    );
    lib.engine.tick().await.unwrap();
    lib.finish(&format!("{LOW}.avi"), FILM).await;
    assert!(!lib.old().exists(), "the held file is retired");
    assert_eq!(lib.release_of_live().await, [Some(LOW.to_owned())]);

    let got = lib
        .call("title_get", json!({ "title_id": lib.title }))
        .await
        .unwrap();
    assert_eq!(got["title"]["locked"], true, "{got:#}");
    assert_eq!(got["title"]["profile_id"], Value::Null);
    assert!(got["want"].is_object(), "a pick is an ask: {got:#}");
}

#[tokio::test]
async fn an_agent_picks_again_on_a_locked_title_a_pick_gave_a_want() {
    let lib = lib(false).await;
    lib.pick(LOW).await;
    lib.engine.tick().await.unwrap();
    lib.finish(&format!("{LOW}.avi"), FILM).await;
    let add = json!({
        "kind": "film",
        "name": "Larkspur",
        "year": 2020,
        "ids": { "tmdb_id": TMDB },
        "release_name": HELD,
    });
    let added = lib.call("want_add", add).await.unwrap();
    assert_eq!(added["existed"], true, "{added:#}");
    assert_eq!(added["picked"], true, "{added:#}");
}

/// #1666: a failed pick keeps the old file, and that file stays Bowerbird's choice, not the
/// person's: upgrades may still replace it.
#[tokio::test(start_paused = true)]
async fn a_failed_pick_leaves_the_held_file_not_picked() {
    let lib = lib(true).await;
    assert!(!lib.picked().await, "Bowerbird chose the held file");
    lib.pick(LOW).await;
    lib.engine.tick().await.unwrap();
    lib.finish(&format!("{LOW}.mkv"), SAMPLE).await;
    assert_eq!(lib.release_of_live().await, [Some(HELD.to_owned())]);
    assert!(!lib.picked().await, "the held file was never picked");
    let upgradable = lib
        .store
        .call(|c| Ok(want::available(c)?.len() + want::available_done(c)?.len()))
        .await
        .unwrap();
    assert_eq!(upgradable, 1, "a Feed may upgrade it");
}

/// The dialog sorts by score and draws the held file once: as its listed Release, else as a
/// row of its own.
#[tokio::test]
async fn a_list_scores_each_release_and_the_held_file() {
    let lib = lib(true).await;
    let listed = lib.list().await;
    let score = |name: &str| {
        (listed["releases"].as_array().unwrap().iter())
            .find(|row| row["name"] == name)
            .and_then(|row| row["score"].as_i64())
            .unwrap()
    };
    assert!(score(HELD) > score(LOW), "{listed:#}");
    assert_eq!(listed["held_file"], Value::Null, "{listed:#}");

    let lib = self::lib(true).await;
    lib.tracker.find(vec![release_from("tracker", LOW)]);
    let listed = lib.list().await;
    assert_eq!(listed["held_file"]["held"], true, "{listed:#}");
    assert!(listed["held_file"]["score"]["total"].is_i64(), "{listed:#}");
}

/// A held file of no known Tracker leaves the listed Release's Tracker points out of the
/// comparison (2.3), so its row leaves them out too: one score, as the comparison gives it.
#[tokio::test]
async fn a_row_scores_as_its_comparison_with_an_adopted_file() {
    const EQUAL: &str = "Larkspur.2020.1080p.WEB-DL-OTHERGROUP";
    let lib = lib(true).await;
    (lib.store)
        .call(|c| {
            let sql = "UPDATE media_file SET body = json_remove(body, '$.indexer_id')";
            assert_eq!(c.execute(sql, [])?, 1);
            Ok(())
        })
        .await
        .unwrap();
    lib.tracker.find(vec![release_from("tracker", EQUAL)]);
    let listed = lib.list().await;
    let row = &listed["releases"][0];
    let compared = &row["compared"][0];
    assert_eq!(compared["reason"], "score_short", "{listed:#}");
    assert_eq!(
        row["score"], compared["release"]["score"]["total"],
        "{listed:#}"
    );
    assert_eq!(
        listed["held_file"]["score"]["total"], compared["held"]["score"]["total"],
        "{listed:#}"
    );
    assert_eq!(row["score"], listed["held_file"]["score"]["total"]);
}

/// #1774: listed as at a time before the file was recorded, the film reads as holding
/// nothing then, so Best Release takes the 1080p it now holds.
#[tokio::test]
async fn a_list_held_at_a_time_before_the_file_judges_as_none_was_held() {
    let lib = lib(true).await;
    let best = |listed: &Value| {
        (listed["releases"].as_array().unwrap().iter())
            .find(|row| row["best"] == true)
            .map(|row| row["name"].clone())
    };
    assert_eq!(
        best(&lib.list().await),
        None,
        "nothing betters the 1080p held"
    );
    let input = bowerbird_engine::ReleaseListInput {
        title_id: Some(lib.title.clone()),
        kind: None,
        ids: ExternalIds::default(),
        profile_id: None,
        tags: Vec::new(),
        season: None,
        episode: None,
    };
    let then = lib.engine.release_list_held_at(input, now() - DAY).await;
    let then = serde_json::to_value(then.unwrap()).unwrap();
    assert_eq!(best(&then), Some(json!(HELD)), "{then:#}");
}

#[tokio::test(start_paused = true)]
async fn a_pick_the_client_refuses_leaves_the_held_file_not_picked() {
    let lib = lib(true).await;
    lib.client.fail_adds_of(
        LOW,
        OperationError::new(ErrorKind::InvalidInput, "not a torrent"),
    );
    lib.pick(LOW).await;
    for _ in 0..3 {
        lib.engine.tick().await.unwrap();
    }
    assert_eq!(lib.release_of_live().await, [Some(HELD.to_owned())]);
    assert!(!lib.picked().await, "the held file was never picked");
}

/// A 1080p Release not held: a second pick after [`LOW`] was placed.
const OTHER: &str = "Larkspur.2020.1080p.BluRay.x264-GROUP";

/// [`LOW`] picked and placed, then [`OTHER`] picked: the person's earlier pick.
async fn picked_twice() -> Lib {
    let lib = lib(true).await;
    lib.tracker.find(vec![
        release_from("tracker", HELD),
        release_from("tracker", LOW),
        release_from("tracker", OTHER),
    ]);
    lib.pick(LOW).await;
    lib.engine.tick().await.unwrap();
    lib.finish(&format!("{LOW}.avi"), FILM).await;
    assert!(lib.picked().await, "the first pick was placed");
    lib.pick(OTHER).await;
    lib.engine.tick().await.unwrap();
    assert_eq!(lib.added(), [LOW, OTHER], "the second pick is added");
    lib
}

/// A failed pick puts nothing on the held file's mark: an earlier pick stays the person's.
#[tokio::test(start_paused = true)]
async fn a_failed_pick_keeps_an_earlier_pick() {
    let lib = picked_twice().await;
    lib.complete(2, OTHER, &format!("{OTHER}.mkv"), SAMPLE);
    for _ in 0..3 {
        lib.engine.tick().await.unwrap();
    }
    assert_eq!(lib.release_of_live().await, [Some(LOW.to_owned())]);
    assert!(lib.picked().await, "the earlier pick stays");
}

/// A canceled pick ends the person's choice of its Release, not of the file held before.
#[tokio::test(start_paused = true)]
async fn a_canceled_pick_keeps_an_earlier_pick() {
    let lib = picked_twice().await;
    lib.cancel_download().await;
    for _ in 0..3 {
        lib.engine.tick().await.unwrap();
    }
    assert_eq!(lib.release_of_live().await, [Some(LOW.to_owned())]);
    assert!(lib.picked().await, "the earlier pick stays");
    assert_eq!(lib.added(), [LOW, OTHER], "nothing replaces a pick");
}

/// #1899: Cancel and remove on a held film's pick never touches the held file, and a day of
/// Feed rounds takes nothing for it. The Want reads what it holds, not Stopped.
#[tokio::test(start_paused = true)]
async fn cancel_and_remove_on_a_held_film_leaves_its_file() {
    let lib = lib(true).await;
    lib.pick(LOW).await;
    lib.engine.tick().await.unwrap();
    lib.cancel_download().await;
    for _ in 0..3 {
        lib.engine.tick().await.unwrap();
    }
    assert_eq!(lib.client.removed(), [ClientDownloadId::new("fake-1")]);
    assert_eq!(read(&lib.old()), OLD, "the held file is untouched");
    assert_eq!(lib.live().await, [format!("media:{OLD_PATH}")]);
    assert_eq!(lib.release_of_live().await, [Some(HELD.to_owned())]);

    lib.tracker.publish(vec![release_from("tracker", OTHER)]);
    let start = now();
    for at in (0..DAY).step_by(15 * 60) {
        lib.run(start + at).await;
    }
    assert_eq!(lib.added(), [LOW], "nothing in its place");
    let wants = lib.call(
        "want_list",
        json!({ "states": ["available", "may_return", "stopped"] }),
    );
    let wants = wants.await.unwrap();
    let want = &wants["items"][0];
    assert_eq!(want["state"], "available", "{wants:#}");
    assert_eq!(read(&lib.old()), OLD);
}

/// A cancel read after Process placed the pick's file: the file is recorded (5.14), but
/// it is no longer the person's choice.
#[tokio::test(start_paused = true)]
async fn a_cancel_while_the_pick_places_leaves_its_file_not_picked() {
    let lib = lib(true).await;
    lib.pick(LOW).await;
    lib.engine.tick().await.unwrap();
    lib.complete(1, LOW, &format!("{LOW}.avi"), FILM);
    lib.engine.round_at(now()).await.unwrap();
    let new = lib
        .path("media")
        .join("Larkspur (2020)/Larkspur (2020) [WEBDL-720p].avi");
    // Placing runs on blocking threads in real time, so the bound is wall-clock.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !new.exists() {
        assert!(std::time::Instant::now() < deadline, "never placed");
        tokio::time::advance(std::time::Duration::from_secs(60)).await;
    }
    lib.cancel_download().await;
    for _ in 0..3 {
        lib.engine.tick().await.unwrap();
    }
    assert_eq!(lib.release_of_live().await, [Some(LOW.to_owned())]);
    assert!(!lib.picked().await, "the pick was canceled");
}

/// #1802: a Profile picked for a held film with no Want asks for what it holds, a Want done
/// at once; Locked stays as it was.
#[tokio::test]
async fn a_profile_for_a_held_film_with_no_want_asks_for_it() {
    let lib = lib(false).await;
    let set = json!({"title_id": lib.title, "profile_id": "up"});
    let answer = lib.call("title_set", set).await.unwrap();
    assert_eq!(answer["change"], "profile none → up", "{answer:#}");
    let got = lib
        .call("title_get", json!({ "title_id": lib.title }))
        .await
        .unwrap();
    assert_eq!(got["title"]["profile_id"], "up", "{got:#}");
    assert_eq!(got["title"]["locked"], true);
    assert_eq!(got["want"]["state"], "available", "{got:#}");
    assert_eq!(lib.events("want_added").await, 1);
}

/// #2619: None on a held film given a Profile puts it back as it was: its Want canceled, so
/// nothing is looked for, and no Profile. A Profile picked again asks on the same Want.
#[tokio::test]
async fn none_puts_a_held_film_back_with_no_open_want_and_can_be_undone() {
    let lib = lib(false).await;
    let up = json!({"title_id": lib.title, "profile_id": "up"});
    let asked = lib.call("title_set", up.clone()).await.unwrap();
    let want_id = asked["want_added"].clone();
    let none = json!({"title_id": lib.title, "profile_id": null});
    let answer = lib.call("title_set", none).await.unwrap();
    assert_eq!(answer["change"], "profile up → none", "{answer:#}");
    let got = lib
        .call("title_get", json!({ "title_id": lib.title }))
        .await
        .unwrap();
    assert_eq!(got["title"]["profile_id"], Value::Null, "{got:#}");
    assert_eq!(got["want"]["state"], "canceled", "{got:#}");
    assert_eq!(got["want_state"], Value::Null, "reads as never asked for");
    assert_eq!(lib.events("want_canceled").await, 1);

    let again = lib.call("title_set", up).await.unwrap();
    assert_eq!(again["want_added"], want_id, "{again:#}");
    let got = lib
        .call("title_get", json!({ "title_id": lib.title }))
        .await
        .unwrap();
    assert_eq!(got["title"]["profile_id"], "up", "{got:#}");
    assert_eq!(got["want"]["state"], "available", "{got:#}");
    assert_eq!(lib.events("want_added").await, 1);
}

/// #2619: None on a Title that holds no file is refused: there is nothing to put back.
#[tokio::test]
async fn none_on_a_title_holding_no_file_is_refused() {
    let lib = lib(true).await;
    let part = lib.part.clone();
    lib.store
        .call(move |c| want::set_part_state(c, &part, PartState::Missing))
        .await
        .unwrap();
    let none = json!({"title_id": lib.title, "profile_id": null});
    let refused = lib.call("title_set", none).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict, "{refused:?}");
}

/// #1802: Locked is a switch beside the Profile: on and off, the Profile and the
/// Want stay.
#[tokio::test]
async fn locked_keeps_the_profile_and_the_want() {
    let lib = lib(true).await;
    for on in [true, false] {
        let set = json!({"title_id": lib.title, "locked": on});
        lib.call("title_set", set).await.unwrap();
        let got = lib
            .call("title_get", json!({ "title_id": lib.title }))
            .await
            .unwrap();
        assert_eq!(got["title"]["locked"], on, "{got:#}");
        assert_eq!(got["title"]["profile_id"], "up", "{got:#}");
        assert!(got["want"].is_object(), "{got:#}");
    }
}

/// #2781: the Release a held file came from, taken again, shares its Download and places
/// nothing. Its Job ends Done, its step says the file was already in place, and the Download
/// reads seeding since its first Job placed it.
#[tokio::test(start_paused = true)]
async fn taking_the_release_a_held_file_came_from_again_places_nothing() {
    let lib = lib(true).await;
    let start = now();
    lib.pick(LOW).await;
    lib.run(start).await;
    lib.complete(1, LOW, &format!("{LOW}.avi"), FILM);
    for _ in 0..3 {
        lib.run(start).await;
    }
    assert_eq!(lib.release_of_live().await, [Some(LOW.to_owned())]);
    let live = lib.live().await;

    let later = start + 8 * 60;
    lib.pick(LOW).await;
    for _ in 0..3 {
        lib.run(later).await;
    }
    assert_eq!(lib.live().await, live, "nothing new is placed");
    let jobs = lib.call("job_list", json!({})).await.unwrap();
    let newest = &jobs["items"][0];
    assert_eq!(newest["state"], "succeeded", "{jobs:#}");
    let got = lib.call("job_get", json!({ "job_id": newest["id"] }));
    let got = got.await.unwrap();
    let placer: Vec<&str> = (got["steps"].as_array().unwrap().iter())
        .filter(|step| step["step"] == "placer")
        .map(|step| step["reason"].as_str().unwrap())
        .collect();
    assert_eq!(placer.len(), 1, "{got:#}");
    assert!(placer[0].ends_with(", already in place"), "{got:#}");

    let listed = lib.call("download_list", json!({})).await.unwrap();
    let items = listed["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{listed:#}");
    let since = items[0]["seeding_since"].as_str().unwrap();
    assert_eq!(
        bowerbird_core::date::seconds(since),
        Some(start),
        "{listed:#}"
    );
}
