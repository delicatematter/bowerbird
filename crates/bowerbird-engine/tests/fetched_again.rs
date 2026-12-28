//! A held file that never finished, on a Title nobody wants and an Import set never to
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

use crate::common;

use std::ops::Deref;
use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{MediaPathId, TitleId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile, ShowStatus};
use bowerbird_core::{
    CallContext, Caller, ExternalIds, Kind, OperationError, PartState, Release, WarningKind,
};
use bowerbird_files::placer::FilePlacer;
use bowerbird_wants::want;
use common::{Rig, World, levels, release_gb};
use serde_json::{Value, json};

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

struct Library {
    rig: Rig,
    /// The person who answers, their New Want Profile `hd`.
    owner: Caller,
}

impl Deref for Library {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Library {
    /// `films` holds `files` (relative path, bytes); a Tracker finds `releases`.
    async fn new(files: &[(&str, Vec<u8>)], releases: Vec<Release>) -> Self {
        let world = World::new();
        // A held 1080p file has something to upgrade to.
        let profile = json!({ "hd": levels(&["2160p", "1080p"]) });
        let rig = Rig::with(world, profile, |plugins| {
            plugins.indexers = common::indexers(vec![("tracker", FakeFeed::finding(releases))]);
            plugins.container_reader = Arc::new(bowerbird_files::process::HeaderReader);
            plugins.placer = Arc::new(FilePlacer);
        });
        for (relative, bytes) in files {
            let path = rig.path("films").join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, bytes).unwrap();
        }
        let owner = rig.person("Owner").await;
        let Caller::User(user_id) = owner.clone() else {
            unreachable!("a person is a User")
        };
        rig.store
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
        let library = Self { rig, owner };
        library.scan().await;
        library
    }

    /// The film whose download never finished, and one Release of it.
    async fn broken_film() -> Self {
        let files = [(SHORT_FILM, cut_short(98 * MINUTE))];
        Self::new(&files, vec![release_gb(FILM, 4)]).await
    }

    /// [`Self::broken_film`] as an Import leaves it.
    async fn imported_film(profile: Option<&str>) -> (Self, TitleId) {
        let library = Self::broken_film().await;
        let title_id = library
            .imported(Kind::Film, "Paper Lantern", 2011, profile)
            .await;
        (library, title_id)
    }

    /// The film's Download completes whole: the new file alone is held, and the Warning closed.
    async fn film_arrives(&self) {
        self.download(0, &format!("{FILM}.mkv"), mkv(98 * MINUTE))
            .await;
        assert_eq!(
            self.live().await,
            ["films:Paper Lantern (2011)/Paper Lantern (2011) [WEBDL-1080p].mkv"],
            "the new file alone"
        );
        let short = self.path("films").join(SHORT_FILM);
        assert!(!short.exists(), "replaced once the new file was placed");
        assert!(self.closed().await, "the placement closed it");
    }

    /// No `file_incomplete` is open.
    async fn closed(&self) -> bool {
        let open = self.open_warnings(WarningKind::FileIncomplete).await;
        open.is_empty()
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
        self.store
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

    /// The show's Want matched to a season of two episodes, both out, and searched, as the
    /// worker does.
    async fn matched(&self, title_id: &TitleId) {
        let id = title_id.clone();
        let want = (self.store)
            .call(move |c| want::of_title(c, &id))
            .await
            .unwrap()
            .unwrap();
        let metadata = common::show(
            "Copper Kettle",
            common::matched_id(),
            ShowStatus::Ended,
            &[(1, 1, "2024-01-01"), (1, 2, "2024-01-08")],
        );
        let both = [(1, 1), (1, 2)];
        self.match_keeping(&want.id, metadata, &both).await;
        self.engine.search_title(title_id.clone()).await.unwrap();
    }

    /// As the owner calls it.
    async fn call(&self, operation: &str, input: Value) -> Value {
        self.try_call(operation, input).await.unwrap()
    }

    async fn try_call(&self, operation: &str, input: Value) -> Result<Value, OperationError> {
        let context = CallContext {
            caller: self.owner.clone(),
        };
        self.registry().call(context, operation, input).await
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
        let want = json!({ "want_id": answered["want_id"] });
        let title = self.call("title_read", want).await["title"]["id"].clone();
        self.call("title_cancel", json!({ "title_id": title }))
            .await;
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
        self.answer_want("title.requested").await
    }

    /// Answers the open `file_incomplete` with `want`, logging `want_event` for the Want.
    async fn answer_want(&self, want_event: &str) -> Value {
        let warning = self.incomplete().await;
        assert_eq!(warning["answers"], json!(["want"]), "{warning:#}");
        let before = self.event_names().await.len();
        let input = json!({ "warning_id": warning["id"], "answer": "want" });
        let answered = self.call("warning_answer", input).await;
        let logged = self.event_names().await.split_off(before);
        assert_eq!(logged[..2], ["warning.answered", want_event], "{logged:?}");
        assert!(
            !logged.iter().any(|name| name == "title.completed"),
            "nothing is fulfilled yet: {logged:?}"
        );
        answered
    }

    async fn event_names(&self) -> Vec<String> {
        self.store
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
        self.download_all(index, vec![(file.to_owned(), video)])
            .await;
    }

    async fn download_all(&self, index: usize, videos: Vec<(String, Vec<u8>)>) {
        self.tick().await;
        let taken = self.client.added()[index].clone();
        let folder = self.path("downloads").join(&taken.name);
        std::fs::create_dir_all(&folder).unwrap();
        let bytes = taken.bytes.unwrap() / videos.len() as u64;
        let files = videos.into_iter().map(|(file, video)| {
            let path = folder.join(file);
            std::fs::write(&path, video).unwrap();
            DownloadFile { path, bytes }
        });
        let id = ClientDownloadId::new(format!("fake-{}", index + 1));
        self.client.complete(&id, files.collect());
        self.tick().await;
    }

    /// Its Locked and Profile, as `title_read` serves them.
    async fn title(&self, title_id: &TitleId) -> (bool, Value) {
        let got = self
            .call("title_read", json!({ "title_id": title_id }))
            .await;
        (
            got["title"]["locked"].as_bool().unwrap(),
            got["title"]["profile_id"].clone(),
        )
    }
}

const SHORT_FILM: &str = "Paper Lantern (2011)/Paper Lantern (2011) 1080p WEB-DL.mkv";
const FILM: &str = "Paper.Lantern.2011.1080p.WEB-DL-GROUP";

/// A film whose download never finished, a small part of its size, Locked by the
/// Import, with no Want. Answering its Warning fetches it under its Profile, or the user's New
/// Want Profile when the Title has none, and replaces the broken file once the new one is in.
#[tokio::test(start_paused = true)]
async fn an_imported_film_that_never_finished_is_fetched_again_under_its_profile_or_the_askers() {
    for profile in [Some("hd"), None] {
        let (library, title_id) = Library::imported_film(profile).await;
        library.scan().await;
        let taken = library.taken();
        assert!(taken.is_empty(), "{profile:?}: nobody wants it: {taken:?}");

        let answered = library.want_it_again().await;
        assert!(answered["want_id"].is_string(), "{answered:#}");
        let jobs = answered["jobs"].as_array().unwrap();
        assert_eq!(jobs.len(), 1, "{profile:?}: answered: {answered:#}");
        let warning = library.incomplete().await;
        assert_eq!(
            (&warning["answers"], &warning["title_want"]["id"]),
            (&json!([]), &answered["want_id"]),
            "{profile:?}: open until the new file is in, its Want shown"
        );

        library.tick().await;
        library.scan().await;
        assert_eq!(library.taken(), [FILM], "{profile:?}: downloading");
        let short = library.path("films").join(SHORT_FILM);
        assert!(
            short.exists(),
            "{profile:?}: kept while the new one downloads"
        );
        assert_eq!(
            library.incomplete().await["answers"],
            json!([]),
            "{profile:?}: a scan meanwhile raises nothing new"
        );

        library.film_arrives().await;
        assert_eq!(library.taken(), [FILM], "{profile:?}: fetched once");
        assert_eq!(
            library.title(&title_id).await,
            (true, json!("hd")),
            "{profile:?}: still Locked"
        );
    }
}

const SHOW: &str = "Copper Kettle (2024)/Season 01";

/// A Locked show whose second episode never finished: only that episode is fetched
/// again. The first, held at 1080p where the Profile would take 2160p, is not searched or
/// replaced.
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
            release_gb("Copper.Kettle.2024.S01E01.2160p.WEB-DL-GROUP", 4),
            release_gb("Copper.Kettle.2024.S01E02.1080p.WEB-DL-GROUP", 4),
        ],
    )
    .await;
    let title_id = library
        .imported(Kind::Show, "Copper Kettle", 2024, Some("hd"))
        .await;
    library.want_it_again().await;
    library.matched(&title_id).await;
    library
        .download(
            0,
            "Copper.Kettle.2024.S01E02.1080p.WEB-DL-GROUP.mkv",
            mkv(24 * MINUTE),
        )
        .await;
    library.tick().await;
    assert_eq!(
        library.taken(),
        ["Copper.Kettle.2024.S01E02.1080p.WEB-DL-GROUP"]
    );
    let live = library.live().await;
    assert_eq!(live.len(), 2, "{live:?}");
    assert!(live.contains(&format!("films:{first}")), "{live:?}");
    assert!(!library.path("films").join(&second).exists());
    assert_eq!(library.title(&title_id).await, (true, json!("hd")));
    let parts = library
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

/// A scan finds an episode's file damaged while the client still has the season pack it came
/// from, and the Tracker lists that pack again: the episode comes from another Release (5.8).
#[tokio::test(start_paused = true)]
async fn a_damaged_episode_is_not_placed_again_from_the_pack_it_came_from() {
    let pack = "Copper.Kettle.2024.S01.1080p.WEB-DL-GROUP";
    let single = "Copper.Kettle.2024.S01E02.1080p.WEB-DL-NEW";
    for (case, damaged) in [("cut short", cut_short(24 * MINUTE)), ("empty", Vec::new())] {
        let film = (SHORT_FILM, mkv(98 * MINUTE));
        let library = Library::new(&[film], vec![release_gb(pack, 8), release_gb(single, 4)]).await;
        let season = [(1, 1), (1, 2)];
        let show = library
            .matched_show("Copper Kettle", 2024, "hd", &season, None)
            .await;
        let title_id = show.title.id;
        library.engine.search_title(title_id.clone()).await.unwrap();
        let episode = |number| {
            let file = format!("Copper.Kettle.2024.S01E0{number}.1080p.WEB-DL-GROUP.mkv");
            (file, mkv(24 * MINUTE))
        };
        library.download_all(0, vec![episode(1), episode(2)]).await;
        let live = library.live().await;
        let second = live.iter().find_map(|file| {
            let file = file.strip_prefix("films:")?;
            file.contains("S01E02")
                .then(|| library.path("films").join(file))
        });
        let second = second.unwrap_or_else(|| panic!("{case}: not placed: {live:?}"));

        // A new file: a hard link would damage the Download too.
        std::fs::remove_file(&second).unwrap();
        std::fs::write(&second, damaged).unwrap();
        library.scan().await;
        library.engine.search_title(title_id).await.unwrap();
        library.tick().await;
        assert_eq!(library.taken(), [pack, single], "{case}");
        library
            .download(1, &format!("{single}.mkv"), mkv(24 * MINUTE))
            .await;
        assert!(library.closed().await, "{case}: the new file is in");
    }
}

/// As [`a_damaged_episode_is_not_placed_again_from_the_pack_it_came_from`], for a film.
#[tokio::test(start_paused = true)]
async fn a_damaged_film_is_not_placed_again_from_the_download_it_came_from() {
    let other = "Paper.Lantern.2011.1080p.WEB-DL-NEW";
    for (case, damaged) in [("cut short", cut_short(98 * MINUTE)), ("empty", Vec::new())] {
        let held = (
            "Still Water (1998)/Still Water (1998).mkv",
            mkv(98 * MINUTE),
        );
        let library = Library::new(&[held], vec![release_gb(FILM, 4), release_gb(other, 3)]).await;
        let (want, _) = library
            .matched_film("Paper Lantern", 2011, "hd", PartState::Missing, Some(98))
            .await;
        library.engine.search(want.id.clone()).await.unwrap();
        library
            .download(0, &format!("{FILM}.mkv"), mkv(98 * MINUTE))
            .await;
        let placed = "Paper Lantern (2011)/Paper Lantern (2011) [WEBDL-1080p].mkv";
        let live = library.live().await;
        assert!(
            live.contains(&format!("films:{placed}")),
            "{case}: {live:?}"
        );

        // A new file: a hard link would damage the Download too.
        let path = library.path("films").join(placed);
        std::fs::remove_file(&path).unwrap();
        std::fs::write(&path, damaged).unwrap();
        library.scan().await;
        library.engine.search_title(want.title.id).await.unwrap();
        library.tick().await;
        assert_eq!(library.taken(), [FILM, other], "{case}");
        library
            .download(1, &format!("{other}.mkv"), mkv(98 * MINUTE))
            .await;
        assert!(library.closed().await, "{case}: the new file is in");
    }
}

/// A canceled Want leaves its broken file's Warning open, offering `want` again at
/// once. It closes when the file is wanted again and placed, or at the next scan once the
/// file is gone or reads whole.
#[tokio::test(start_paused = true)]
async fn a_canceled_want_leaves_the_broken_files_warning_until_fetched_gone_or_whole() {
    for end in ["wanted again", "gone", "whole"] {
        let (library, _) = Library::imported_film(Some("hd")).await;
        let answered = library.want_it_again().await;
        library.cancel(&answered).await;
        assert_eq!(
            library.offered().await,
            (json!(["want"]), Value::Null, json!("canceled")),
            "{end}: canceled: open with no Want, want offered"
        );
        let short = library.path("films").join(SHORT_FILM);
        match end {
            "wanted again" => {
                library.scan().await;
                let offered = library.offered().await.0;
                assert_eq!(offered, json!(["want"]), "scanned: raised once");
                // The canceled Want reopens.
                library.answer_want("title.reopened").await;
                library.film_arrives().await;
                continue;
            }
            "gone" => {
                let other = library.path("films/Still Water (1998)");
                std::fs::create_dir(&other).unwrap();
                std::fs::write(other.join("Still Water (1998).mkv"), mkv(98 * MINUTE)).unwrap();
                library.another_film_stays("films").await;
                std::fs::remove_file(&short).unwrap();
            }
            _ => std::fs::write(&short, mkv(98 * MINUTE)).unwrap(),
        }
        library.scan().await;
        assert!(library.closed().await, "{end}");
    }
}

/// A broken file on a Title no metadata source matched offers no `want`: with no id
/// there is nothing to search for, and `warning_answer` refuses it.
#[tokio::test]
async fn a_broken_file_on_a_title_with_no_match_offers_no_want_it_again() {
    let library = Library::broken_film().await;
    let warning = library.incomplete().await;
    assert_eq!(warning["answers"], json!([]), "{warning:#}");
    let input = json!({ "warning_id": warning["id"], "answer": "want" });
    let refused = library.try_call("warning_answer", input).await;
    assert!(refused.is_err(), "{refused:?}");
    assert!(library.taken().is_empty());
}
