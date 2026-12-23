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

use crate::common;

use std::ops::Deref;
use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{MediaPathId, PartId, TitleId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile};
use bowerbird_core::{ErrorKind, ExternalIds, Kind, LibraryPath, OperationError, PartState};
use bowerbird_library::OwnFolders;
use bowerbird_library::media_file::{self, NewMediaFile};
use bowerbird_wants::want;
use common::{DAY, Rig, World, levels, now, read, release_from};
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

struct Lib {
    rig: Rig,
    tracker: Arc<FakeFeed>,
    title: TitleId,
    part: PartId,
}

impl Deref for Lib {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

/// Larkspur held at 1080p from [`HELD`], with a Want under `up` (`wanted`) or only adopted
/// from disk and set Locked. The Tracker lists [`HELD`] and [`LOW`].
async fn lib(wanted: bool) -> Lib {
    let mut world = World::with_media_paths(|dir| vec![("media", dir.join("media"))]);
    let own_folders =
        OwnFolders::state(world.dir.path()).with("engine.workspace_dir", world.path("workspaces"));
    world.library_config = world.library_config.clone().with_own_folders(own_folders);
    world.storage.allow_unchecked_files = false;
    let tracker = Arc::new(FakeFeed {
        has_feed: true,
        film_points: 200,
        ..FakeFeed::default()
    });
    tracker.find(vec![
        release_from("tracker", HELD),
        release_from("tracker", LOW),
    ]);
    // 1080p first, 720p after: a 720p file never betters a 1080p one.
    let up = json!({ "up": levels(&["1080p", "720p"]) });
    let rig = Rig::with(world, up, |plugins| {
        plugins.indexers = common::indexers(vec![("tracker", tracker.clone())]);
        plugins.processor = Some(Arc::new(bowerbird_files::process::Unpack));
        plugins.container_reader = Arc::new(bowerbird_files::process::HeaderReader);
        plugins.placer = Arc::new(bowerbird_files::placer::FilePlacer);
    });
    let (title, part) = if wanted {
        let (want, part) = rig
            .matched_film("Larkspur", 2020, "up", PartState::Available, None)
            .await;
        (want.title.id, part)
    } else {
        rig.store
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
    rig.store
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
    let old = rig.path("media").join(OLD_PATH);
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    std::fs::write(&old, OLD).unwrap();
    let lib = Lib {
        rig,
        tracker,
        title,
        part,
    };
    if !wanted {
        lib.set(json!({ "locked": true })).await;
    }
    lib
}

impl Lib {
    /// `title_set` of `change` on the film.
    async fn set(&self, mut change: Value) -> Value {
        change["title_id"] = json!(self.title);
        self.call("title_set", change).await
    }

    async fn title(&self) -> Value {
        self.call("title_get", json!({ "title_id": self.title }))
            .await
    }

    /// Lists the film from its Title's page and picks `name`.
    async fn pick(&self, name: &str) -> Value {
        let listed = self.list().await;
        assert_eq!(row(&listed, name)["pickable"], true, "{listed:#}");
        let input = json!({"title_id": self.title, "release_name": name});
        self.call("want_search", input).await
    }

    /// [`Self::pick`], and its Download is sent.
    async fn take(&self, name: &str) {
        self.pick(name).await;
        self.engine.tick().await.unwrap();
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
        self.call("release_list", input).await
    }

    /// The first Download completes with `bytes` as its one video.
    async fn finish(&self, file: &str, bytes: &[u8]) {
        self.complete(1, LOW, file, bytes);
        self.tick().await;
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
        let jobs = self.call("job_list", json!({ "state": "running" })).await;
        let job_id = jobs["items"][0]["id"].clone();
        self.call("download_cancel", json!({ "job_id": job_id }))
            .await;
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

fn row<'a>(listed: &'a Value, name: &str) -> &'a Value {
    (listed["releases"].as_array().unwrap().iter())
        .find(|row| row["name"] == name)
        .unwrap_or_else(|| panic!("{name} not listed: {listed:#}"))
}

#[tokio::test(start_paused = true)]
async fn a_lower_release_picked_for_a_held_film_replaces_it_and_stays_until_asked() {
    let lib = lib(true).await;
    let listed = lib.list().await;
    assert_eq!(row(&listed, HELD)["held"], true, "listed: {listed:#}");
    let low = row(&listed, LOW);
    assert_eq!(low["held"], false, "listed");
    assert_eq!(low["ruled_out"], "Not better", "listed: {listed:#}");

    lib.take(LOW).await;
    assert_eq!(lib.taken(), [LOW], "picked");
    assert_eq!(read(&lib.old()), OLD, "held while the pick downloads");

    lib.finish(&format!("{LOW}.avi"), FILM).await;
    assert!(!lib.old().exists(), "placed: the held file is retired");
    let live = lib.live().await;
    assert_eq!(live.len(), 1, "placed: {live:?}");
    assert!(live[0].ends_with("[WEBDL-720p].avi"), "placed: {live:?}");
    let of_live = lib.release_of_live().await;
    assert_eq!(of_live, [Some(LOW.to_owned())], "placed");
    assert!(lib.picked().await, "placed");

    // A better Release from the Feed, a day of rounds.
    lib.tracker.publish(vec![release_from("tracker", HELD)]);
    let start = now();
    for at in (0..DAY).step_by(common::LOOK) {
        lib.run(start + at).await;
    }
    assert_eq!(lib.taken(), [LOW], "nothing replaces a pick");

    let input = json!({ "title_id": lib.title });
    lib.call("want_search", input).await;
    lib.run(start + DAY).await;
    assert_eq!(
        lib.taken(),
        [LOW, HELD],
        "Search now asks for the best again"
    );
}

/// The held file goes only after the new one passes Verify, and a pick that ends before then
/// leaves it as it was: Bowerbird's choice, not the person's, so upgrades may still replace it
/// (#1666, #1899).
#[tokio::test(start_paused = true)]
async fn a_pick_that_ends_unplaced_leaves_the_held_file_as_it_was() {
    #[derive(Debug, PartialEq)]
    enum Ends {
        FailsVerify,
        ClientRefuses,
        Canceled,
    }
    for ends in [Ends::FailsVerify, Ends::ClientRefuses, Ends::Canceled] {
        let lib = lib(true).await;
        assert!(!lib.picked().await, "{ends:?}: Bowerbird chose it");
        if ends == Ends::ClientRefuses {
            lib.client.fail_adds_of(
                LOW,
                OperationError::new(ErrorKind::InvalidInput, "not a torrent"),
            );
        }
        lib.take(LOW).await;
        match ends {
            Ends::FailsVerify => lib.finish(&format!("{LOW}.mkv"), SAMPLE).await,
            Ends::ClientRefuses => {}
            Ends::Canceled => lib.cancel_download().await,
        }
        lib.tick().await;
        if ends == Ends::Canceled {
            assert_eq!(lib.client.removed(), [ClientDownloadId::new("fake-1")]);
        }

        assert_eq!(read(&lib.old()), OLD, "{ends:?}: untouched");
        assert_eq!(lib.live().await, [format!("media:{OLD_PATH}")], "{ends:?}");
        let of_live = lib.release_of_live().await;
        assert_eq!(of_live, [Some(HELD.to_owned())], "{ends:?}");
        assert!(!lib.picked().await, "{ends:?}: never picked");
        assert_eq!(lib.taken(), [LOW], "{ends:?}: it does not fall back");

        let part = lib.part.clone();
        let (state, upgradable) = (lib.store)
            .call(move |c| {
                let upgradable = want::available(c)?.len() + want::available_done(c)?.len();
                Ok((want::part(c, &part)?.state, upgradable))
            })
            .await
            .unwrap();
        assert_eq!(state, PartState::Available, "{ends:?}");
        assert_eq!(upgradable, 1, "{ends:?}: a Feed may upgrade it");
        let states = json!({ "states": ["available", "may_return"] });
        let wants = lib.call("want_list", states).await;
        let want = &wants["items"][0];
        assert_eq!(want["state"], "available", "{ends:?}: {wants:#}");
    }
}

/// A pick on a Locked film with no Want places, makes a Want and leaves it Locked; an agent's
/// `want_add` naming another Release then picks again on that Want.
#[tokio::test(start_paused = true)]
async fn a_pick_on_a_locked_title_with_no_want_makes_one_an_agent_picks_on_again() {
    let lib = lib(false).await;
    let listed = lib.list().await;
    let held = row(&listed, HELD);
    assert_eq!(held["held"], true, "listed: {listed:#}");
    assert_eq!(held["ruled_out"], "Same file", "listed: {listed:#}");
    lib.pick(LOW).await;
    assert_eq!(
        lib.events("want_fulfilled").await,
        0,
        "picked: nothing is fetched yet"
    );
    lib.engine.tick().await.unwrap();
    lib.finish(&format!("{LOW}.avi"), FILM).await;
    assert!(!lib.old().exists(), "placed: the held file is retired");
    let of_live = lib.release_of_live().await;
    assert_eq!(of_live, [Some(LOW.to_owned())], "placed");

    let got = lib.title().await;
    assert_eq!(got["title"]["locked"], true, "placed: {got:#}");
    assert_eq!(got["title"]["profile_id"], Value::Null, "placed");
    assert!(got["want"].is_object(), "a pick is an ask: {got:#}");

    let add = json!({
        "kind": "film",
        "name": "Larkspur",
        "year": 2020,
        "ids": { "tmdb_id": TMDB },
        "release_name": HELD,
    });
    let added = lib.call("want_add", add).await;
    assert_eq!(added["existed"], true, "picked again: {added:#}");
    assert_eq!(added["picked"], true, "picked again: {added:#}");
}

/// The dialog sorts by score and draws the held file once: as its listed Release, else as a
/// row of its own.
#[tokio::test]
async fn a_list_scores_each_release_and_the_held_file() {
    let lib = lib(true).await;
    let listed = lib.list().await;
    let score = |name: &str| row(&listed, name)["score"].as_i64().unwrap();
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

/// A 1080p Release not held: a second pick after [`LOW`] was placed.
const OTHER: &str = "Larkspur.2020.1080p.BluRay.x264-GROUP";

/// A canceled pick ends the person's choice of its Release, and a failed one puts nothing on
/// the held file's mark: either way an earlier pick stays the person's.
#[tokio::test(start_paused = true)]
async fn a_canceled_then_a_failed_pick_keep_an_earlier_pick() {
    let lib = lib(true).await;
    lib.tracker.find(vec![
        release_from("tracker", HELD),
        release_from("tracker", LOW),
        release_from("tracker", OTHER),
    ]);
    lib.take(LOW).await;
    lib.finish(&format!("{LOW}.avi"), FILM).await;
    assert!(lib.picked().await, "the first pick was placed");

    lib.take(OTHER).await;
    assert_eq!(lib.taken(), [LOW, OTHER], "the second pick is added");
    lib.cancel_download().await;
    lib.tick().await;
    let first = [Some(LOW.to_owned())];
    assert_eq!(lib.release_of_live().await, first, "canceled");
    assert!(lib.picked().await, "canceled: the earlier pick stays");
    assert_eq!(lib.taken(), [LOW, OTHER], "canceled: nothing replaces it");

    lib.take(OTHER).await;
    assert_eq!(lib.taken(), [LOW, OTHER, OTHER], "picked once more");
    lib.complete(3, OTHER, &format!("{OTHER}.mkv"), SAMPLE);
    lib.tick().await;
    assert_eq!(lib.release_of_live().await, first, "failed");
    assert!(lib.picked().await, "failed: the earlier pick stays");
}

/// BEHAVIORS.md 5.15.
#[tokio::test(start_paused = true)]
async fn a_pick_being_placed_cannot_be_canceled_and_stays_picked() {
    let lib = lib(true).await;
    lib.take(LOW).await;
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
    let jobs = lib.call("job_list", json!({ "state": "running" })).await;
    let input = json!({ "job_id": jobs["items"][0]["id"] });
    let refused = lib.try_call("download_cancel", input).await;
    assert_eq!(refused.unwrap_err().message, want::MOVING);
    lib.tick().await;
    assert_eq!(lib.release_of_live().await, [Some(LOW.to_owned())]);
    assert!(lib.picked().await);
}

/// A Profile picked for a held film with no Want asks for what it holds, a Want done at once,
/// Locked as it was (#1802). None puts it back as it was: its Want canceled, so nothing is
/// looked for, and no Profile. A Profile picked again asks on the same Want (#2619).
#[tokio::test]
async fn a_profile_for_a_held_film_asks_for_it_and_none_puts_it_back() {
    let lib = lib(false).await;
    let asked = lib.set(json!({ "profile_id": "up" })).await;
    assert_eq!(asked["change"], "profile none → up", "asked: {asked:#}");
    let got = lib.title().await;
    assert_eq!(got["title"]["profile_id"], "up", "asked: {got:#}");
    assert_eq!(got["title"]["locked"], true, "asked");
    assert_eq!(got["want"]["state"], "available", "asked: {got:#}");
    assert_eq!(lib.events("want_added").await, 1, "asked");

    let answer = lib.set(json!({ "profile_id": null })).await;
    assert_eq!(answer["change"], "profile up → none", "none: {answer:#}");
    let got = lib.title().await;
    assert_eq!(got["title"]["profile_id"], Value::Null, "none: {got:#}");
    assert_eq!(got["want"]["state"], "canceled", "none: {got:#}");
    assert_eq!(got["want_state"], Value::Null, "reads as never asked for");
    assert_eq!(lib.events("want_canceled").await, 1, "none");

    let again = lib.set(json!({ "profile_id": "up" })).await;
    assert_eq!(
        again["want_added"], asked["want_added"],
        "asked again: {again:#}"
    );
    let got = lib.title().await;
    assert_eq!(got["title"]["profile_id"], "up", "asked again: {got:#}");
    assert_eq!(got["want"]["state"], "available", "asked again: {got:#}");
    assert_eq!(lib.events("want_added").await, 1, "asked again");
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
    let refused = lib.try_call("title_set", none).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict, "{refused:?}");
}

/// #1802: Locked is a switch beside the Profile: on and off, the Profile and the
/// Want stay.
#[tokio::test]
async fn locked_keeps_the_profile_and_the_want() {
    let lib = lib(true).await;
    for on in [true, false] {
        lib.set(json!({ "locked": on })).await;
        let got = lib.title().await;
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
    let jobs = lib.call("job_list", json!({})).await;
    let newest = &jobs["items"][0];
    assert_eq!(newest["state"], "succeeded", "{jobs:#}");
    let got = lib.call("job_get", json!({ "job_id": newest["id"] }));
    let got = got.await;
    let placer: Vec<&str> = (got["steps"].as_array().unwrap().iter())
        .filter(|step| step["step"] == "placer")
        .map(|step| step["reason"].as_str().unwrap())
        .collect();
    assert_eq!(placer.len(), 1, "{got:#}");
    assert!(placer[0].ends_with(", already in place"), "{got:#}");

    let listed = lib.call("download_list", json!({})).await;
    let items = listed["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{listed:#}");
    let since = items[0]["seeding_since"].as_str().unwrap();
    assert_eq!(
        bowerbird_core::date::seconds(since),
        Some(start),
        "{listed:#}"
    );
}
