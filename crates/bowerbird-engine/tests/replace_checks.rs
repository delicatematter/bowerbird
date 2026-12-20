//! #2915: a downloaded file is checked for length and audio before it is placed. A 95-minute film can pass by its name for a held 60-minute special and replace it. `matching.refuse_replacement_of_other_length`
//! refuses a file far from both the held file and the listed time; `matching.refuse_video_without_audio` refuses a
//! video with no audio or only commentary. A refused Release leaves the held file as it was,
//! and the next Release is taken. #2917: each `matching` switch saved off turns its check
//! off. Videos are Matroska heads read by `HeaderReader`.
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
use bowerbird_core::id::{MediaPathId, PartId, TitleId, UserId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile};
use bowerbird_core::{
    CallContext, Caller, LibraryPath, PartState, Release, Revision, Tag, TagOrigin,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_library::media_file::{self, Header, NewMediaFile};
use bowerbird_process::testing::{self, Track, Video};
use bowerbird_wants::tag;
use common::{Saving, World};
use serde_json::{Value, json};

const GB: u64 = 1_000_000_000;

/// Its name, year, folder and the stem of its Releases' names.
type Film = (&'static str, u16, &'static str, &'static str);

const PAPER_HARBOR: Film = (
    "Nora Quill: Paper Harbor",
    2018,
    "Nora Quill - Paper Harbor (2018)",
    "Nora.Quill.Paper.Harbor.2018",
);

/// The 720p file held in `folder`.
fn held(folder: &str) -> String {
    format!("{folder}/{folder} [WEBDL-720p].mkv")
}

/// The file placed in `folder` when a 2160p Release is taken.
fn placed(folder: &str) -> String {
    format!("{folder}/{folder} [WEBDL-2160p].mkv")
}

/// A mislabeled Release: the right name, another film's file. It ranks first.
const WRONG: &str = "Nora.Quill.Paper.Harbor.2018.2160p.WEB-DL.H.265-WRONG";
const RIGHT: &str = "Nora.Quill.Paper.Harbor.2018.2160p.WEB-DL.H.265-RIGHT";

fn uhd() -> Value {
    json!({"uhd": { "levels": [{ "resolution": "2160p" }], "choose_after": "0s" }})
}

fn sound() -> Track {
    Track {
        codec: "A_EAC3",
        language: Some("eng"),
        channels: Some(6),
        ..Track::default()
    }
}

fn commentary() -> Track {
    Track {
        commentary: Some(true),
        channels: Some(2),
        ..sound()
    }
}

/// A 4K video of `seconds` with `audio`.
fn video(seconds: u32, audio: &[Track]) -> Vec<u8> {
    let video = Video {
        seconds,
        ..Video::uhd()
    };
    testing::matroska_tracks(video, None, audio)
}

/// `seeders` ranks the Releases: the most first.
fn listed(name: &str, seeders: u32) -> Release {
    Release {
        bytes: Some(20 * GB),
        seeders: Some(seeders),
        ..common::release_from("tracker", name)
    }
}

struct Library {
    world: World,
    folder: &'static str,
    engine: Engine,
    saving: Saving,
    title: TitleId,
    part: PartId,
}

struct Ran {
    added: Vec<String>,
    /// `(cause, reason)` of each `release_refused`.
    refused: Vec<(String, String)>,
    /// Each live file's path.
    live: Vec<String>,
}

/// The film, listed `listed` minutes long, wanted under `uhd`, whose Tracker lists a `WRONG`
/// then a `RIGHT` Release. With `held` seconds, a 720p file is held whose headers gave that
/// running time (`None`: they gave none).
async fn film(
    (name, year, folder, stem): Film,
    listed: Option<u32>,
    held: Option<Option<u32>>,
) -> Library {
    let world = World::new();
    let releases = vec![
        self::listed(&format!("{stem}.2160p.WEB-DL.H.265-WRONG"), 50),
        self::listed(&format!("{stem}.2160p.WEB-DL.H.265-RIGHT"), 10),
    ];
    let (engine, saving) = world.saving_engine(Plugins {
        indexers: common::indexers(vec![("tracker", FakeFeed::finding(releases))]),
        profiles: common::profiles(uhd()),
        container_reader: Arc::new(bowerbird_process::HeaderReader),
        ..world.plugins()
    });
    let state = match held {
        Some(_) => PartState::Available,
        None => PartState::Missing,
    };
    let (want, part) = world.matched_film(name, year, "uhd", state, listed).await;
    if let Some(running_seconds) = held {
        let file = world.path("films").join(self::held(folder));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"the held film").unwrap();
        let part = part.clone();
        world
            .store
            .call(move |c| {
                let quality = r#"{"source": "web_dl", "resolution": "720p"}"#;
                media_file::record(
                    c,
                    &NewMediaFile {
                        part_id: part,
                        media_path_id: MediaPathId::new("films"),
                        path: LibraryPath::new(self::held(folder)),
                        bytes: 2 * GB,
                        quality: serde_json::from_str(quality)?,
                        revision: Revision::default(),
                        unchecked: None,
                        judged_bytes: None,
                        header: Header {
                            running_seconds,
                            ..Header::default()
                        },
                        tracks: None,
                        piece: None,
                    },
                )?;
                Ok(())
            })
            .await
            .unwrap();
    }
    Library {
        world,
        folder,
        engine,
        saving,
        title: want.title.id,
        part,
    }
}

/// Nora Quill: Paper Harbor (2018), listed at 60 minutes, its file held.
async fn paper_harbor(held: Option<u32>) -> Library {
    film(PAPER_HARBOR, Some(57), Some(held)).await
}

impl Library {
    async fn search(&self) {
        let want_id = self
            .world
            .store
            .call(|c| Ok(c.query_row("SELECT id FROM want", [], |row| row.get(0))?))
            .await
            .unwrap();
        self.engine.search(want_id).await.unwrap();
    }

    /// The `index`th Download the client was sent completes with `video`.
    async fn deliver(&self, index: usize, video: Vec<u8>) -> Ran {
        self.deliver_as(index, "", video).await
    }

    /// [`Library::deliver`], `mark` after the Release's name in the video's file name.
    async fn deliver_as(&self, index: usize, mark: &str, video: Vec<u8>) -> Ran {
        tick(&self.engine).await;
        let taken = self.world.client.added()[index].clone();
        let path = (self.world.path("downloads"))
            .join(&taken.name)
            .join(format!("{}{mark}.mkv", taken.name));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, video).unwrap();
        let bytes = taken.bytes.unwrap();
        let id = ClientDownloadId::new(format!("fake-{}", index + 1));
        self.world
            .client
            .complete(&id, vec![DownloadFile { path, bytes }]);
        tick(&self.engine).await;
        // A refused Release is never sent again; the next is.
        tick(&self.engine).await;
        self.ran().await
    }

    async fn ran(&self) -> Ran {
        let added = (self.world.client.added().into_iter())
            .map(|added| added.name)
            .collect();
        let part = self.part.clone();
        let (refused, live) = self
            .world
            .store
            .call(move |c| {
                let mut statement = c.prepare(
                    "SELECT json_extract(payload, '$.cause'), json_extract(payload, '$.reason')
                     FROM event WHERE name = 'release_refused' ORDER BY seq",
                )?;
                let refused = statement
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<Result<Vec<(String, String)>, _>>()?;
                let live = media_file::on_disk(c, &part)?.map(|file| file.path.to_string());
                Ok((refused, live.into_iter().collect()))
            })
            .await
            .unwrap();
        Ran {
            added,
            refused,
            live,
        }
    }

    fn held(&self) -> Vec<String> {
        vec![held(self.folder)]
    }

    fn placed(&self) -> Vec<String> {
        vec![placed(self.folder)]
    }

    fn held_bytes(&self) -> Vec<u8> {
        common::read(&self.world.path("films").join(held(self.folder)))
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        let registry = self
            .world
            .registry_with(&common::profiles(uhd()), &self.engine);
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        registry.call(context, name, input).await.unwrap()
    }
}

async fn tick(engine: &Engine) {
    for _ in 0..3 {
        engine.tick().await.unwrap();
    }
}

fn refused(cause: &str, reason: &str) -> Vec<(String, String)> {
    vec![(cause.to_owned(), format!("{WRONG}.mkv: {reason}"))]
}

/// The 60-minute special is held, and a 95-minute film comes under its
/// name. Refused; the held file is untouched; the next Release is taken and placed.
///
/// Mutation: `other_length` answering `None`: the 95-minute film replaces the held file.
#[tokio::test(start_paused = true)]
async fn paper_harbor_replaced_by_a_91_minute_film_is_refused_and_the_next_tried() {
    let library = paper_harbor(Some(3_453)).await;
    library.search().await;
    let ran = library.deliver(0, video(5_434, &[sound()])).await;
    let reason = "other_length · held 1h 0m · new 1h 35m · listed 1h 0m";
    assert_eq!(ran.refused, refused("other_length", reason));
    assert_eq!(ran.live, library.held());
    assert_eq!(library.held_bytes(), b"the held film");
    assert_eq!(ran.added, [WRONG, RIGHT], "the next Release is taken");

    let ran = library.deliver(1, video(3_453, &[sound()])).await;
    assert_eq!(ran.live, library.placed());
}

/// The right file coming back over the wrong one: far from the held file, near the listed
/// time.
///
/// Mutation: `other_length` refusing on the held file alone: it is refused.
#[tokio::test(start_paused = true)]
async fn the_right_paper_harbor_coming_back_over_the_wrong_file_is_placed() {
    let library = paper_harbor(Some(5_434)).await;
    library.search().await;
    let ran = library.deliver(0, video(3_453, &[sound()])).await;
    assert_eq!(ran.refused, []);
    assert_eq!(ran.live, library.placed());
}

/// A 20-minute disc segment is held under a 120-minute film: the film fixes it.
///
/// Mutation: `other_length` refusing on the held file alone: it is refused.
#[tokio::test(start_paused = true)]
async fn harbor_of_glass_over_a_20_minute_held_file_is_placed() {
    let library = film(
        (
            "Harbor of Glass",
            2022,
            "Harbor of Glass (2019)",
            "Harbor.of.Glass.2019",
        ),
        Some(147),
        Some(Some(960)),
    )
    .await;
    library.search().await;
    let ran = library.deliver(0, video(8_820, &[sound()])).await;
    assert_eq!(ran.refused, []);
    assert_eq!(ran.live, library.placed());
}

/// Kingdom of Heaven's Director's Cut runs 35% over the theatrical cut held.
///
/// Mutation: `OTHER_LENGTH_PERCENT` at 30: it is refused.
#[tokio::test(start_paused = true)]
async fn a_theatrical_cut_replaced_by_an_extended_cut_33_percent_longer_is_placed() {
    let library = film(
        ("Kingdom of Heaven", 2005, "Kingdom of Heaven (2005)", "Kingdom.of.Heaven.2005"),
        Some(163),
        Some(Some(9_720)),
    )
    .await;
    library.search().await;
    let ran = library.deliver(0, video(12_900, &[sound()])).await;
    assert_eq!(ran.refused, []);
    assert_eq!(ran.live, library.placed());
}

/// With no listed time the held file alone decides.
///
/// Mutation: `other_length` answering `None`: it is placed.
#[tokio::test(start_paused = true)]
async fn no_listed_time_and_59_percent_apart_is_refused() {
    let library = film(PAPER_HARBOR, None, Some(Some(3_453))).await;
    library.search().await;
    let ran = library.deliver(0, video(5_434, &[sound()])).await;
    let reason = "other_length · held 57m 33s · new 1h 30m · listed none";
    assert_eq!(ran.refused, refused("other_length", reason));
    assert_eq!(ran.live, library.held());
}

/// Headers that gave no running time decide nothing.
///
/// Mutation: an unread held time read as zero: it is refused.
#[tokio::test(start_paused = true)]
async fn a_running_time_not_read_is_placed() {
    let library = paper_harbor(None).await;
    library.search().await;
    let ran = library.deliver(0, video(5_434, &[sound()])).await;
    assert_eq!(ran.refused, []);
    assert_eq!(ran.live, library.placed());
}

/// With `matching.refuse_replacement_of_other_length` off the check does not run.
///
/// Mutation: `matching.refuse_replacement_of_other_length` not read: it is refused.
#[tokio::test(start_paused = true)]
async fn the_91_minute_film_is_placed_with_refuse_replacement_of_other_length_off() {
    let library = paper_harbor(Some(3_453)).await;
    library
        .saving
        .save("matching.refuse_replacement_of_other_length", json!(false));
    library.search().await;
    let ran = library.deliver(0, video(5_434, &[sound()])).await;
    assert_eq!(ran.refused, []);
    assert_eq!(ran.live, library.placed());
}

/// A pick is placed anyway (4.8).
///
/// Mutation: the check run without a Profile: the pick is refused.
#[tokio::test(start_paused = true)]
async fn a_picked_91_minute_film_is_placed() {
    let library = paper_harbor(Some(3_453)).await;
    let input = json!({ "title_id": library.title, "release_name": WRONG });
    library.call("want_search", input).await;
    let ran = library.deliver(0, video(5_434, &[sound()])).await;
    assert_eq!(ran.refused, []);
    assert_eq!(ran.added, [WRONG]);
    assert_eq!(ran.live, library.placed());
}

/// Missing films: the audio check runs on a first download too.
async fn missing() -> Library {
    film(PAPER_HARBOR, Some(57), None).await
}

/// Mutation: `no_audio` answering `None` for commentary alone: it is placed.
#[tokio::test(start_paused = true)]
async fn a_file_with_only_a_commentary_track_is_refused() {
    let library = missing().await;
    library.search().await;
    let ran = library.deliver(0, video(3_453, &[commentary()])).await;
    let reason = "no_audio · 1 audio, all commentary";
    assert_eq!(ran.refused, refused("no_audio", reason));
    assert_eq!(ran.live, Vec::<String>::new());
    assert_eq!(ran.added, [WRONG, RIGHT]);
}

/// Mutation: `no_audio` answering `None` for no track: it is placed.
#[tokio::test(start_paused = true)]
async fn a_file_with_no_audio_track_is_refused() {
    let library = missing().await;
    library.search().await;
    let ran = library.deliver(0, video(3_453, &[])).await;
    assert_eq!(
        ran.refused,
        refused("no_audio", "no_audio · no audio track")
    );
    assert_eq!(ran.added, [WRONG, RIGHT]);
}

/// Mutation: `no_audio` refusing on any commentary track: it is refused.
#[tokio::test(start_paused = true)]
async fn a_film_with_a_film_track_and_a_commentary_track_is_placed() {
    let library = missing().await;
    library.search().await;
    let ran = library
        .deliver(0, video(3_453, &[sound(), commentary()]))
        .await;
    assert_eq!(ran.refused, []);
    assert_eq!(ran.live, library.placed());
}

/// With `matching.refuse_video_without_audio` off the check does not run.
///
/// Mutation: `matching.refuse_video_without_audio` not read: it is refused.
#[tokio::test(start_paused = true)]
async fn a_file_with_only_a_commentary_track_is_placed_with_audio_off() {
    let library = missing().await;
    library
        .saving
        .save("matching.refuse_video_without_audio", json!(false));
    library.search().await;
    let ran = library.deliver(0, video(3_453, &[commentary()])).await;
    assert_eq!(ran.refused, []);
    assert_eq!(ran.live, library.placed());
}

/// A pick is placed anyway (4.8).
///
/// Mutation: the check run without a Profile: the pick is refused.
#[tokio::test(start_paused = true)]
async fn a_picked_file_with_only_a_commentary_track_is_placed() {
    let library = missing().await;
    let input = json!({ "title_id": library.title, "release_name": WRONG });
    library.call("want_search", input).await;
    let ran = library.deliver(0, video(3_453, &[commentary()])).await;
    assert_eq!(ran.refused, []);
    assert_eq!(ran.live, library.placed());
}

/// #2917: a film 25 minutes long, under half the 57 listed, is refused, and placed with
/// `matching.refuse_film_under_half_length` off.
///
/// Mutation: `matching.refuse_film_under_half_length` not read: the second is refused.
#[tokio::test(start_paused = true)]
async fn a_film_under_half_its_listed_time_is_placed_with_refuse_film_under_half_length_off() {
    let library = missing().await;
    library.search().await;
    let ran = library.deliver(0, video(1_500, &[sound()])).await;
    let reason = "runs 25m 0s, under half the film's 57 min";
    assert_eq!(ran.refused, refused("verify", reason));

    let library = missing().await;
    library
        .saving
        .save("matching.refuse_film_under_half_length", json!(false));
    library.search().await;
    let ran = library.deliver(0, video(1_500, &[sound()])).await;
    assert_eq!(ran.refused, []);
    assert_eq!(ran.live, library.placed());
}

/// #2917: a lone video marked cd1 running 30 of the 57 listed minutes is one disc, and is
/// placed with `matching.refuse_one_disc_of_a_set` off.
///
/// Mutation: `matching.refuse_one_disc_of_a_set` not read: the second is refused.
#[tokio::test(start_paused = true)]
async fn one_disc_of_a_film_is_placed_with_refuse_one_disc_of_a_set_off() {
    let library = missing().await;
    library.search().await;
    let ran = library
        .deliver_as(0, ".cd1", video(1_800, &[sound()]))
        .await;
    let reason = format!("{WRONG}.cd1.mkv: one disc, not the whole film");
    assert_eq!(ran.refused, [("no_video".to_owned(), reason)]);

    let library = missing().await;
    library
        .saving
        .save("matching.refuse_one_disc_of_a_set", json!(false));
    library.search().await;
    let ran = library
        .deliver_as(0, ".cd1", video(1_800, &[sound()]))
        .await;
    assert_eq!(ran.refused, []);
    assert_eq!(ran.live, library.placed());
}

/// #2917: a Release named as the film's extras is never sent; with `matching.refuse_extras` off it
/// is.
///
/// Mutation: `matching.refuse_extras` not read by Decide: nothing is sent with it off.
#[tokio::test(start_paused = true)]
async fn a_release_named_as_extras_is_taken_with_refuse_extras_off() {
    const EXTRAS: Film = (
        "Nora Quill: Paper Harbor",
        2018,
        "Nora Quill - Paper Harbor (2018)",
        "Nora.Quill.Paper.Harbor.2018.EXTRAS",
    );
    let library = film(EXTRAS, Some(57), None).await;
    library.search().await;
    tick(&library.engine).await;
    assert_eq!(library.ran().await.added, Vec::<String>::new());

    let library = film(EXTRAS, Some(57), None).await;
    library.saving.save("matching.refuse_extras", json!(false));
    library.search().await;
    tick(&library.engine).await;
    let wrong = "Nora.Quill.Paper.Harbor.2018.EXTRAS.2160p.WEB-DL.H.265-WRONG";
    assert_eq!(library.ran().await.added, [wrong]);
}

impl Library {
    /// The `compared` of the one Refusal, and of the Job's refuse step.
    async fn compared(&self) -> (Value, Value) {
        let listed = (self.call("refusal_list", json!({ "title_id": self.title }))).await;
        let refusal = &listed["refusals"][0];
        let job_id = &refusal["job_id"];
        let job = self.call("job_get", json!({ "job_id": job_id })).await;
        let refuse = (job["steps"].as_array().unwrap().iter())
            .find(|step| step["step"] == "refuse")
            .unwrap();
        assert_eq!(refuse["detail"]["name"], "file_compared", "{refuse}");
        (
            refusal["compared"].clone(),
            refuse["detail"]["compared"].clone(),
        )
    }
}

/// #2923: the Paper Harbor refusal shows the held 60-minute 720p file beside the 95-minute
/// film, the running time deciding, on the Refusal and the Job's refuse step alike.
///
/// Mutation: `file_compared` answering `None` for `other_length`: no `compared`, and the
/// refuse step has no detail.
#[tokio::test(start_paused = true)]
async fn paper_harbor_refused_for_its_length_holds_the_held_file_against_the_new_one() {
    let library = paper_harbor(Some(3_453)).await;
    library.search().await;
    library.deliver(0, video(5_434, &[sound()])).await;
    let (refusal, step) = library.compared().await;
    assert_eq!(refusal, step);
    assert_eq!(refusal["decided"], "running");
    let held = &refusal["held"];
    assert_eq!(
        (
            &held["running_seconds"],
            &held["resolution"],
            &held["audio"]
        ),
        (&json!(3_453), &json!("720p"), &Value::Null),
        "{refusal}"
    );
    assert_eq!(held["bytes_per_hour"], 2 * GB * 3600 / 3_453);
    let new = &refusal["new"];
    assert_eq!(
        (&new["running_seconds"], &new["resolution"]),
        (&json!(5_434), &json!("2160p")),
        "{refusal}"
    );
    assert_eq!(new["audio"].as_array().unwrap().len(), 1, "{refusal}");
    assert_eq!(new["audio"][0]["language"], "en");
    assert_eq!(new["bytes_per_hour"], 20 * GB * 3600 / 5_434);
}

/// #2923: with nothing held, a commentary-only file has no held side; its audio decided.
///
/// Mutation: `file_compared` serving an empty held side when none is held: `held` is
/// present.
#[tokio::test(start_paused = true)]
async fn a_commentary_only_file_with_nothing_held_has_no_held_side() {
    let library = missing().await;
    library.search().await;
    library.deliver(0, video(3_453, &[commentary()])).await;
    let (refusal, _) = library.compared().await;
    assert_eq!(refusal["decided"], "audio");
    assert!(refusal.get("held").is_none_or(Value::is_null), "{refusal}");
    assert_eq!(refusal["new"]["audio"][0]["commentary"], true);
}

/// #2923: the English film heard only in Hungarian is refused for its language, the audio
/// row deciding.
///
/// Mutation: `file_compared` deciding `wrong_language` on any row but audio.
#[tokio::test(start_paused = true)]
async fn a_film_in_another_language_is_decided_by_its_audio() {
    let library = paper_harbor(Some(3_453)).await;
    let id = library.title.clone();
    (library.world.store)
        .call(move |c| {
            tag::set(c, &id, &Tag::new("english").unwrap(), TagOrigin::Added)?;
            Ok(())
        })
        .await
        .unwrap();
    library.search().await;
    let hungarian = Track {
        language: Some("hun"),
        ..sound()
    };
    let ran = library.deliver(0, video(3_453, &[hungarian])).await;
    assert_eq!(ran.refused[0].0, "wrong_language", "{:?}", ran.refused);
    let (refusal, _) = library.compared().await;
    assert_eq!(refusal["decided"], "audio");
    assert_eq!(refusal["new"]["audio"][0]["language"], "hu");
}
