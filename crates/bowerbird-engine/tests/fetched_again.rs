//! #2251: a held file that never finished, on a Title nobody wants and an Import set never to
//! upgrade, is fetched again when a person answers its `file_incomplete` with `want`. Real
//! scans, real Matroska headers and the real Placer over a temp folder.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out their own Download and Library files"
)]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{MediaPathId, TitleId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile};
use bowerbird_core::{CallContext, Caller, ExternalIds, Kind, PartState, Release, WarningKind};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_files::placer::FilePlacer;
use bowerbird_library::LibraryConfig;
use bowerbird_rules::Profiles;
use bowerbird_wants::want;
use common::World;
use serde_json::{Value, json};
use tokio::sync::watch;

const GB: u64 = 1_000_000_000;
const MINUTE: u32 = 60;

/// A 1920x1080 Matroska header running `seconds`: the recorded sample with its Duration and
/// picture rewritten.
fn mkv(seconds: u32) -> Vec<u8> {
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
    write(&[0xb0, 0x82], &1920_u16.to_be_bytes());
    write(&[0xba, 0x82], &1080_u16.to_be_bytes());
    bytes
}

/// [`mkv`] cut to a third: its container says more bytes should be there.
fn cut_short(seconds: u32) -> Vec<u8> {
    let mut bytes = mkv(seconds);
    bytes.truncate(bytes.len() / 3);
    bytes
}

fn release(name: &str) -> Release {
    Release {
        bytes: Some(4 * GB),
        ..common::release_from("tracker", name)
    }
}

/// One 1080p Level and a 2160p one above it: a held 1080p file has something to upgrade to.
fn profiles() -> Profiles {
    common::profiles(json!({"hd": {
        "levels": [{ "resolution": "2160p" }, { "resolution": "1080p" }],
        "choose_after": "0s",
    }}))
}

struct Library {
    world: World,
    engine: Engine,
    /// The person who answers, their New Want Profile `hd`.
    owner: Caller,
}

impl Library {
    /// `films` holds `files` (relative path, bytes); a Tracker finds `releases`.
    async fn new(files: &[(&str, Vec<u8>)], releases: Vec<Release>) -> Self {
        let mut world = World::new();
        // A scan may find the one broken file gone.
        let mut libraries = (*common::library(&[("films", world.path("films"))])).clone();
        for library in libraries.values_mut() {
            library.ask_before_dropping_more_than = bowerbird_core::Percent::whole(100);
        }
        world.library_config = LibraryConfig::new(watch::channel(Arc::new(libraries)).1);
        let plugins = Plugins {
            indexers: common::indexers(vec![("tracker", FakeFeed::finding(releases))]),
            profiles: profiles(),
            container_reader: Arc::new(bowerbird_files::process::HeaderReader),
            placer: Arc::new(FilePlacer),
            ..world.plugins()
        };
        let engine = world.engine(world.settings(), plugins);
        for (relative, bytes) in files {
            let path = world.path("films").join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, bytes).unwrap();
        }
        let owner = world.person("Owner").await;
        let Caller::User(user_id) = owner.clone() else {
            unreachable!("a person is a User")
        };
        world
            .store
            .call(move |c| {
                c.execute(
                    "UPDATE user SET body = json_set(body, '$.new_want_profile_id', 'hd')
                     WHERE id = ?1",
                    [&user_id],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let library = Self {
            world,
            engine,
            owner,
        };
        library.scan().await;
        library
    }

    async fn scan(&self) {
        let scanned = self.engine.scan_library().await.unwrap().unwrap();
        let films = &scanned.media_paths[&MediaPathId::new("films")];
        assert_eq!(films.refused, None, "{scanned:#?}");
    }

    /// The Title the scan adopted, matched as an Import leaves it: no Want, Locked,
    /// with `profile` when given.
    async fn imported(&self, kind: Kind, name: &str, year: u16, profile: Option<&str>) -> TitleId {
        let (name, profile) = (name.to_owned(), profile.map(str::to_owned));
        self.world
            .store
            .call(move |c| {
                let ids = ExternalIds::default();
                let (title_id, _) = want::title_for(c, kind, &name, Some(year), &ids)?.unwrap();
                c.execute(
                    "UPDATE title SET body = json_set(body,
                         '$.metadata_at', '2026-01-01T00:00:00Z', '$.never_upgrade', json('true'),
                         '$.profile_id', ?2, '$.ids.tmdb_id', json(?3))
                     WHERE id = ?1",
                    (&title_id, &profile, common::matched_id().to_string()),
                )?;
                assert!(want::of_title(c, &title_id)?.is_none(), "no Want");
                Ok(title_id)
            })
            .await
            .unwrap()
    }

    async fn call(&self, operation: &str, input: Value) -> Value {
        let registry = self.world.registry_with(&profiles(), &self.engine);
        let context = CallContext {
            caller: self.owner.clone(),
        };
        registry.call(context, operation, input).await.unwrap()
    }

    /// The one open `file_incomplete`, as `warning_list` serves it.
    async fn incomplete(&self) -> Value {
        let listed = self.call("warning_list", json!({})).await;
        let open: Vec<&Value> = (listed["items"].as_array().unwrap().iter())
            .filter(|warning| warning["kind"] == "file_incomplete")
            .collect();
        assert_eq!(open.len(), 1, "{listed:#}");
        open[0].clone()
    }

    /// Cancels the Want the answer made, as a person does on its page.
    async fn cancel(&self, answered: &Value) {
        let input = json!({ "want_id": answered["want_id"] });
        self.call("want_cancel", input).await;
    }

    /// The open `file_incomplete`'s answers, its own Want and its Title's Want's state.
    async fn offered(&self) -> (Value, Value, Value) {
        let warning = self.incomplete().await;
        (
            warning["answers"].clone(),
            warning["want_id"].clone(),
            warning["title_want"]["state"].clone(),
        )
    }

    /// Answers the open `file_incomplete` with `want`, which adds the Title's Want.
    async fn want_it_again(&self) -> Value {
        self.answer_want("want_added").await
    }

    /// Answers the open `file_incomplete` with `want`, logging `want_event` for the Want.
    async fn answer_want(&self, want_event: &str) -> Value {
        let warning = self.incomplete().await;
        assert_eq!(warning["answers"], json!(["want"]), "{warning:#}");
        let before = self.event_names().await.len();
        let input = json!({ "warning_id": warning["id"], "answer": "want" });
        let answered = self.call("warning_answer", input).await;
        let logged = self.event_names().await.split_off(before);
        assert_eq!(logged[..2], ["warning_answered", want_event], "{logged:?}");
        assert!(
            !logged.iter().any(|name| name == "want_fulfilled"),
            "nothing is fulfilled yet: {logged:?}"
        );
        answered
    }

    async fn event_names(&self) -> Vec<String> {
        self.world
            .store
            .call(|c| {
                let mut statement = c.prepare("SELECT name FROM event ORDER BY seq")?;
                let names = statement.query_map([], |row| row.get(0))?;
                Ok(names.collect::<Result<_, _>>()?)
            })
            .await
            .unwrap()
    }

    /// The Download of the `index`th Release taken completes with `video` as `file`.
    async fn download(&self, index: usize, file: &str, video: Vec<u8>) {
        tick(&self.engine).await;
        let taken = self.world.client.added()[index].clone();
        let path = self.world.path("downloads").join(&taken.name).join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, video).unwrap();
        let bytes = taken.bytes.unwrap();
        let id = ClientDownloadId::new(format!("fake-{}", index + 1));
        self.world
            .client
            .complete(&id, vec![DownloadFile { path, bytes }]);
        tick(&self.engine).await;
    }

    fn taken(&self) -> Vec<String> {
        (self.world.client.added().into_iter())
            .map(|release| release.name)
            .collect()
    }

    /// Its Locked and Profile, as `title_get` serves them.
    async fn title(&self, title_id: &TitleId) -> (bool, Value) {
        let got = self
            .call("title_get", json!({ "title_id": title_id }))
            .await;
        (
            got["title"]["locked"].as_bool().unwrap(),
            got["title"]["profile_id"].clone(),
        )
    }
}

async fn tick(engine: &Engine) {
    for _ in 0..3 {
        engine.tick().await.unwrap();
    }
}

const SHORT_FILM: &str = "Paper Lantern (2011)/Paper Lantern (2011) 1080p WEB-DL.mkv";

/// An animated film whose download never finished: 770 MB of 6 GB, Locked by the
/// Import, with no Want. Answering its Warning fetches it under `profile`, or the owner's New
/// Want Profile when the Title has none, and replaces the broken file once the new one is in.
async fn a_broken_film_is_fetched_again(profile: Option<&str>) {
    let library = Library::new(
        &[(SHORT_FILM, cut_short(98 * MINUTE))],
        vec![release("Paper.Lantern.2011.1080p.WEB-DL-GROUP")],
    )
    .await;
    let title_id = library
        .imported(Kind::Film, "Paper Lantern", 2011, profile)
        .await;
    library.scan().await;
    assert!(
        library.taken().is_empty(),
        "nobody wants it: nothing fetched"
    );

    let answered = library.want_it_again().await;
    assert!(answered["want_id"].is_string(), "{answered:#}");
    assert_eq!(
        answered["jobs"].as_array().unwrap().len(),
        1,
        "{answered:#}"
    );
    let warning = library.incomplete().await;
    assert_eq!(
        (
            warning["answers"].clone(),
            warning["title_want"]["id"].clone()
        ),
        (json!([]), answered["want_id"].clone()),
        "open until the new file is in, its Want shown"
    );
    let short = library.world.path("films").join(SHORT_FILM);
    library
        .download(
            0,
            "Paper.Lantern.2011.1080p.WEB-DL-GROUP.mkv",
            mkv(98 * MINUTE),
        )
        .await;
    assert_eq!(
        library.taken(),
        ["Paper.Lantern.2011.1080p.WEB-DL-GROUP"],
        "fetched once"
    );
    assert_eq!(
        library.world.live().await,
        ["films:Paper Lantern (2011)/Paper Lantern (2011) [WEBDL-1080p].mkv"],
        "the new file alone"
    );
    assert!(!short.exists(), "replaced once the new file was placed");
    assert!(
        library
            .world
            .open_warnings(WarningKind::FileIncomplete)
            .await
            .is_empty(),
        "the placement closed it"
    );
    assert_eq!(
        library.title(&title_id).await,
        (true, json!("hd")),
        "still Locked"
    );
}

/// Mutations: `FileIncomplete` given no answer in `WarningKind::answers` (refused);
/// `job::settle` reading an incomplete file as held (the Job stops: Locked); the
/// answer turning locked off; the Parts made missing after the Want (`want_fulfilled`).
#[tokio::test(start_paused = true)]
async fn an_imported_film_that_never_finished_is_fetched_again_under_its_profile() {
    a_broken_film_is_fetched_again(Some("hd")).await;
}

/// Mutation: the default Profile in place of the asker's New Want Profile (the Title reads
/// `4k-web`).
#[tokio::test(start_paused = true)]
async fn an_imported_film_with_no_profile_is_fetched_again_under_the_askers_default() {
    a_broken_film_is_fetched_again(None).await;
}

/// While the new file downloads, the broken one stays and a scan raises nothing new.
#[tokio::test(start_paused = true)]
async fn the_broken_file_stays_until_the_new_one_is_placed() {
    let library = Library::new(
        &[(SHORT_FILM, cut_short(98 * MINUTE))],
        vec![release("Paper.Lantern.2011.1080p.WEB-DL-GROUP")],
    )
    .await;
    library
        .imported(Kind::Film, "Paper Lantern", 2011, Some("hd"))
        .await;
    library.want_it_again().await;
    tick(&library.engine).await;
    library.scan().await;
    assert_eq!(library.taken().len(), 1);
    assert!(library.world.path("films").join(SHORT_FILM).exists());
    assert_eq!(
        library.incomplete().await["answers"],
        json!([]),
        "a scan meanwhile raises nothing new"
    );
}

const SHOW: &str = "Copper Kettle (2024)/Season 01";

/// A Locked show whose second episode never finished: only that episode is fetched
/// again. The first, held at 1080p where the Profile would take 2160p, is not searched or
/// replaced.
///
/// Mutation: `job::settle` reading an incomplete file as held: nothing is placed.
#[tokio::test(start_paused = true)]
async fn one_broken_episode_of_a_locked_show_is_fetched_again_alone() {
    let first = format!("{SHOW}/Copper Kettle - S01E01 WEB-DL 1080p.mkv");
    let second = format!("{SHOW}/Copper Kettle - S01E02 WEB-DL 1080p.mkv");
    let library = Library::new(
        &[
            (first.as_str(), mkv(24 * MINUTE)),
            (second.as_str(), cut_short(24 * MINUTE)),
        ],
        vec![
            release("Copper.Kettle.2024.S01E01.2160p.WEB-DL-GROUP"),
            release("Copper.Kettle.2024.S01E02.1080p.WEB-DL-GROUP"),
        ],
    )
    .await;
    let title_id = library
        .imported(Kind::Show, "Copper Kettle", 2024, Some("hd"))
        .await;
    library.want_it_again().await;
    library
        .download(
            0,
            "Copper.Kettle.2024.S01E02.1080p.WEB-DL-GROUP.mkv",
            mkv(24 * MINUTE),
        )
        .await;
    tick(&library.engine).await;
    assert_eq!(
        library.taken(),
        ["Copper.Kettle.2024.S01E02.1080p.WEB-DL-GROUP"]
    );
    let live = library.world.live().await;
    assert_eq!(live.len(), 2, "{live:?}");
    assert!(live.contains(&format!("films:{first}")), "{live:?}");
    assert!(!library.world.path("films").join(&second).exists());
    assert_eq!(library.title(&title_id).await, (true, json!("hd")));
    let parts = library
        .world
        .store
        .call(move |c| want::parts(c, &title_id))
        .await
        .unwrap();
    let second_state = parts
        .iter()
        .find(|part| part.number == Some(2))
        .unwrap()
        .state;
    assert_eq!(second_state, PartState::Available, "{parts:?}");
}

/// #2273: a canceled Want leaves its broken file's Warning open, offering `want` again at
/// once; wanting it again fetches the file, and the placement closes the Warning.
///
/// Mutations: `close_of_want` closing every Warning of the Want (no Warning is open), or
/// keeping its `want_id` (the Warning still names the canceled Want).
#[tokio::test(start_paused = true)]
async fn a_canceled_want_leaves_the_broken_files_warning_to_want_again() {
    let library = Library::new(
        &[(SHORT_FILM, cut_short(98 * MINUTE))],
        vec![release("Paper.Lantern.2011.1080p.WEB-DL-GROUP")],
    )
    .await;
    library
        .imported(Kind::Film, "Paper Lantern", 2011, Some("hd"))
        .await;
    let first = library.want_it_again().await;
    library.cancel(&first).await;
    assert_eq!(
        library.offered().await,
        (json!(["want"]), Value::Null, json!("canceled")),
        "open with no Want, want offered"
    );
    library.scan().await;
    assert_eq!(library.offered().await.0, json!(["want"]), "raised once");

    // The canceled Want reopens.
    library.answer_want("want_changed").await;
    library
        .download(
            0,
            "Paper.Lantern.2011.1080p.WEB-DL-GROUP.mkv",
            mkv(98 * MINUTE),
        )
        .await;
    assert_eq!(
        library.world.live().await,
        ["films:Paper Lantern (2011)/Paper Lantern (2011) [WEBDL-1080p].mkv"]
    );
    assert!(
        library
            .world
            .open_warnings(WarningKind::FileIncomplete)
            .await
            .is_empty(),
        "the placement closed it"
    );
}

/// #2273: after a canceled Want, the Warning closes at the next scan once its file is gone
/// or reads whole.
///
/// Mutation: `close_of_want` closing every Warning of the Want (none is open after the
/// cancel).
#[tokio::test(start_paused = true)]
async fn a_canceled_wants_broken_file_warning_closes_once_the_file_is_gone_or_whole() {
    for gone in [true, false] {
        let library = Library::new(
            &[(SHORT_FILM, cut_short(98 * MINUTE))],
            vec![release("Paper.Lantern.2011.1080p.WEB-DL-GROUP")],
        )
        .await;
        library
            .imported(Kind::Film, "Paper Lantern", 2011, Some("hd"))
            .await;
        let answered = library.want_it_again().await;
        library.cancel(&answered).await;
        library.incomplete().await;
        let short = library.world.path("films").join(SHORT_FILM);
        if gone {
            std::fs::remove_file(&short).unwrap();
        } else {
            std::fs::write(&short, mkv(98 * MINUTE)).unwrap();
        }
        library.scan().await;
        assert!(
            library
                .world
                .open_warnings(WarningKind::FileIncomplete)
                .await
                .is_empty(),
            "gone: {gone}"
        );
    }
}

/// #2619: a broken file on a Title no metadata source matched offers no `want`: with no id
/// there is nothing to search for, and `warning_answer` refuses it.
/// Mutation: `get` without its `unmatched` check: the Warning offers `want`.
#[tokio::test]
async fn a_broken_file_on_a_title_with_no_match_offers_no_want_it_again() {
    let library = Library::new(
        &[(SHORT_FILM, cut_short(98 * MINUTE))],
        vec![release("Paper.Lantern.2011.1080p.WEB-DL-GROUP")],
    )
    .await;
    let warning = library.incomplete().await;
    assert_eq!(warning["answers"], json!([]), "{warning:#}");
    let registry = library.world.registry_with(&profiles(), &library.engine);
    let context = CallContext {
        caller: library.owner.clone(),
    };
    let input = json!({ "warning_id": warning["id"], "answer": "want" });
    let refused = registry.call(context, "warning_answer", input).await;
    assert!(refused.is_err(), "{refused:?}");
    assert!(library.taken().is_empty());
}
