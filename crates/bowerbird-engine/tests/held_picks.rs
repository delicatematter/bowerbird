//! BEHAVIORS.md 1.13 and 4.8, Pick release on a Title's page (#1533): a person picks a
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
use bowerbird_core::id::{IndexerId, MediaPathId, PartId, TitleId, UserId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, ExternalIds, Kind, LibraryPath, OperationError, PartState,
    Registry, Revision,
};
use bowerbird_engine::{Engine, EngineSettings, Plugins};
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
        "choose_after": "0s",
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
/// from disk and set never to upgrade. The Tracker lists [`HELD`] and [`LOW`].
async fn lib(wanted: bool) -> Lib {
    let mut world = World::with_media_paths(|dir| vec![("media", dir.join("media"))]);
    let own_folders =
        OwnFolders::state(world.dir.path()).with("engine.workspace_dir", world.path("workspaces"));
    world.library_config = world.library_config.clone().with_own_folders(own_folders);
    let tracker = FakeFeed::new(true);
    tracker.find(vec![
        release_from("tracker", HELD),
        release_from("tracker", LOW),
    ]);
    let plugins = Plugins {
        indexers: common::indexers(vec![("tracker", tracker.clone())]),
        profiles: profiles(),
        processor: Some(Arc::new(bowerbird_process::Unpack)),
        container_reader: Arc::new(bowerbird_process::HeaderReader),
        placer: Arc::new(bowerbird_placer::FilePlacer),
        ..world.plugins()
    };
    let settings = EngineSettings {
        place_unchecked: false,
        ..world.settings()
    };
    let engine = world.engine(settings, plugins);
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
                part_id: held,
                media_path_id: MediaPathId::new("media"),
                path: LibraryPath::new(OLD_PATH),
                bytes: OLD.len() as u64,
                quality: serde_json::from_str(
                    r#"{"source":"web_dl","resolution":"1080p","modifier":null}"#,
                )?,
                revision: Revision::default(),
                unchecked: None,
                judged_bytes: None,
                header: Default::default(),
                piece: None,
            };
            media_file::record_placed(c, &file, HELD, &IndexerId::new("tracker"))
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
        let set = json!({"title_id": lib.title, "never_upgrade": true});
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
        let path = self.path("downloads").join(LOW).join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        let video = DownloadFile {
            path,
            bytes: bytes.len() as u64,
        };
        self.client
            .complete(&ClientDownloadId::new("fake-1"), vec![video]);
        for _ in 0..3 {
            self.engine.tick().await.unwrap();
        }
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

/// Mutation: Decide's picked guard and the `picked!` filter off: the Feed's 1080p replaces
/// the pick before Search now.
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
/// Mutation: Place takes a file Verify refuses: the sample replaces the held file.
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

/// Mutation: `job::settle` ignores the live file: the held Part reads needs help.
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

/// Mutation: `want::ask_pick` writes no Want when the Title has none: `title_get` has none.
/// Mutation: `want::ask_pick` calls `fulfill` on the new Want: `want_fulfilled` at the pick.
/// Mutation: Place retires only under a Profile: the held file stays.
#[tokio::test(start_paused = true)]
async fn a_pick_on_a_title_with_no_want_makes_one_and_it_stays_never_upgrade() {
    let lib = lib(false).await;
    let listed = lib.list().await;
    // Judged under the caller's New Want Profile, whose size ranges rule out both.
    let row = (listed["releases"].as_array().unwrap().iter())
        .find(|row| row["name"] == HELD)
        .unwrap();
    assert_eq!(row["held"], true, "{listed:#}");
    assert_eq!(row["ruled_out"], "Too small", "{listed:#}");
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
    assert_eq!(got["title"]["never_upgrade"], true, "{got:#}");
    assert_eq!(got["title"]["profile_id"], Value::Null);
    assert!(got["want"].is_object(), "a pick is an ask: {got:#}");
}

#[tokio::test]
async fn an_agent_picks_again_on_a_never_upgrade_title_a_pick_gave_a_want() {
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
