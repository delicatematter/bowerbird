//! A downloaded file is checked for length and audio before it is placed. A
//! 95-minute film can pass by its name for a held 60-minute special and replace it.
//! `matching.refuse_replacement_of_other_length` refuses a file far from both the held file and
//! the listed time; a video with no audio or only commentary is always refused. A refused Release
//! leaves the held file as it was, and the next Release is taken. Each `matching` switch
//! saved off turns its check off. Videos are Matroska heads read by `HeaderReader`.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out their own download and library files"
)]

use crate::common;

use std::ops::Deref;
use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{MediaPathId, PartId, TitleId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile};
use bowerbird_core::{LibraryPath, PartState, Release, Tag, TagOrigin};
use bowerbird_files::process::testing::{self, Track, Video};
use bowerbird_library::media_file::{self, Header, NewMediaFile};
use bowerbird_wants::tag;
use common::{GB, Rig, Saving, World, levels, release_gb};
use serde_json::{Value, json};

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

fn sound() -> Track {
    Track {
        codec: "A_EAC3",
        language: Some("eng"),
        channels: Some(6),
        ..Track::default()
    }
}

fn hungarian() -> Track {
    Track {
        language: Some("hun"),
        ..sound()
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
        seeders: Some(seeders),
        ..release_gb(name, 20)
    }
}

struct Library {
    rig: Rig,
    folder: &'static str,
    saving: Saving,
    title: TitleId,
    part: PartId,
}

impl Deref for Library {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

struct Ran {
    /// `(cause, reason)` of each `title.refused`.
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
    let releases = vec![
        self::listed(&format!("{stem}.2160p.WEB-DL.H.265-WRONG"), 500),
        self::listed(&format!("{stem}.2160p.WEB-DL.H.265-RIGHT"), 10),
    ];
    let profile = json!({ "uhd": levels(&["2160p"]) });
    let mut rig = Rig::with(World::new(), profile, |plugins| {
        plugins.indexers = common::indexers(vec![("tracker", FakeFeed::finding(releases))]);
        plugins.container_reader = Arc::new(bowerbird_files::process::HeaderReader);
    });
    let (engine, saving) = rig.saving_engine(rig.plugins.clone());
    rig.engine = engine;
    let state = match held {
        Some(_) => PartState::Available,
        None => PartState::Missing,
    };
    let (want, part) = rig.matched_film(name, year, "uhd", state, listed).await;
    if let Some(running_seconds) = held {
        let file = rig.path("films").join(self::held(folder));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"the held film").unwrap();
        let part = part.clone();
        rig.store
            .call(move |c| {
                let quality = r#"{"source": "web_dl", "resolution": "720p", "three_d": false, "interlaced": false}"#;
                media_file::record(
                    c,
                    &NewMediaFile {
                        quality: serde_json::from_str(quality)?,
                        header: Header {
                            running_seconds,
                            ..Header::default()
                        },
                        ..NewMediaFile::new(
                            part,
                            MediaPathId::new("films"),
                            LibraryPath::new(self::held(folder)),
                            2 * GB,
                        )
                    },
                )?;
                Ok(())
            })
            .await
            .unwrap();
    }
    Library {
        rig,
        folder,
        saving,
        title: want.title.id,
        part,
    }
}

/// Nora Quill: Paper Harbor (2018), listed 60 minutes, its file held.
async fn paper_harbor(held: Option<u32>) -> Library {
    film(PAPER_HARBOR, Some(60), Some(held)).await
}

/// The same film, nothing held.
async fn missing() -> Library {
    film(PAPER_HARBOR, Some(60), None).await
}

/// [`paper_harbor`], wanted in English.
async fn english() -> Library {
    let library = paper_harbor(Some(3_525)).await;
    let id = library.title.clone();
    (library.store)
        .call(move |c| {
            tag::set(c, &id, &Tag::new("english").unwrap(), TagOrigin::Added)?;
            Ok(())
        })
        .await
        .unwrap();
    library
}

/// `mark` is what follows [`WRONG`] in the video's file name.
fn refused(cause: &str, mark: &str, reason: &str) -> Vec<(String, String)> {
    vec![(cause.to_owned(), format!("{WRONG}{mark}.mkv: {reason}"))]
}

impl Library {
    async fn search(&self) {
        let searched = self.engine.search_title(self.title.clone()).await;
        searched.unwrap();
    }

    /// Picks the Release that ranks first.
    async fn pick(&self) {
        let input = json!({ "title_id": self.title, "release_name": WRONG });
        self.call("title_set_pick", input).await;
    }

    /// The `index`th Download the client was sent completes with `video`.
    async fn deliver(&self, index: usize, video: Vec<u8>) -> Ran {
        self.deliver_as(index, "", video).await
    }

    /// [`Library::deliver`], `mark` after the Release's name in the video's file name.
    async fn deliver_as(&self, index: usize, mark: &str, video: Vec<u8>) -> Ran {
        self.tick().await;
        let taken = self.client.added()[index].clone();
        let path = (self.path("downloads"))
            .join(&taken.name)
            .join(format!("{}{mark}.mkv", taken.name));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, video).unwrap();
        let bytes = taken.bytes.unwrap();
        let id = ClientDownloadId::new(format!("fake-{}", index + 1));
        self.client
            .complete(&id, vec![DownloadFile { path, bytes }]);
        self.tick().await;
        // A refused Release is never sent again; the next is.
        self.tick().await;

        let part = self.part.clone();
        let (refused, live) = self
            .store
            .call(move |c| {
                let mut statement = c.prepare(
                    "SELECT json_extract(payload, '$.cause'), json_extract(payload, '$.reason')
                     FROM event WHERE name = 'title.refused' ORDER BY seq",
                )?;
                let refused = statement
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<Result<Vec<(String, String)>, _>>()?;
                let live = media_file::on_disk(c, &part)?.map(|file| file.path.to_string());
                Ok((refused, live.into_iter().collect()))
            })
            .await
            .unwrap();
        Ran { refused, live }
    }

    fn held(&self) -> Vec<String> {
        vec![held(self.folder)]
    }

    fn placed(&self) -> Vec<String> {
        vec![placed(self.folder)]
    }

    fn held_bytes(&self) -> Vec<u8> {
        common::read(&self.path("films").join(held(self.folder)))
    }

    /// The `compared` of the one Refusal, which the Job's refuse step repeats.
    async fn compared(&self) -> Value {
        let listed = (self.call("title_list_refusals", json!({ "title_id": self.title }))).await;
        let refusal = &listed["refusals"][0];
        let job_id = &refusal["job_id"];
        let job = self.call("job_get", json!({ "job_id": job_id })).await;
        let refuse = (job["steps"].as_array().unwrap().iter())
            .find(|step| step["step"] == "refuse")
            .unwrap();
        assert_eq!(refuse["detail"]["name"], "file_compared", "{refuse}");
        assert_eq!(
            refusal["compared"], refuse["detail"]["compared"],
            "{refuse}"
        );
        refusal["compared"].clone()
    }
}

/// The 60-minute special is held, and a 95-minute film comes under its name. Refused by the
/// held file alone when no time is listed; the held file is untouched; the next Release is
/// taken and placed. The Refusal shows the held 720p file beside the new one, the
/// running time deciding.
#[tokio::test(start_paused = true)]
async fn paper_harbor_replaced_by_a_95_minute_film_is_refused_and_the_next_tried() {
    for (listed, said) in [(Some(60), "1 hr"), (None, "none")] {
        let library = film(PAPER_HARBOR, listed, Some(Some(3_525))).await;
        library.search().await;
        let ran = library.deliver(0, video(5_700, &[sound()])).await;
        let reason =
            format!("other_length · held 58 mins 45 secs · new 1 hr 35 mins · listed {said}");
        assert_eq!(ran.refused, refused("other_length", "", &reason));
        assert_eq!(ran.live, library.held(), "listed {said}: refused");
        assert_eq!(library.held_bytes(), b"the held film", "listed {said}");
        let taken = library.taken();
        assert_eq!(taken, [WRONG, RIGHT], "listed {said}: the next is taken");

        let compared = library.compared().await;
        let case = format!("listed {said}: {compared}");
        assert_eq!(compared["decided"], "running", "{case}");
        let held = &compared["held"];
        assert_eq!(held["running_seconds"], 3_525, "{case}");
        assert_eq!(held["resolution"], "720p", "{case}");
        assert_eq!(held["audio"], Value::Null, "{case}");
        assert_eq!(held["bytes_per_hour"], 2 * GB * 3600 / 3_525, "{case}");
        let new = &compared["new"];
        assert_eq!(new["running_seconds"], 5_700, "{case}");
        assert_eq!(new["resolution"], "2160p", "{case}");
        assert_eq!(new["audio"].as_array().unwrap().len(), 1, "{case}");
        assert_eq!(new["audio"][0]["language"], "en", "{case}");
        assert_eq!(new["bytes_per_hour"], 20 * GB * 3600 / 5_700, "{case}");

        let ran = library.deliver(1, video(3_525, &[sound()])).await;
        assert_eq!(ran.live, library.placed(), "listed {said}: the next");
    }
}

#[tokio::test(start_paused = true)]
async fn a_running_time_near_the_listed_one_or_a_longer_cut_with_film_audio_is_placed() {
    let glass = (
        "Harbor of Glass",
        2019,
        "Harbor of Glass (2019)",
        "Harbor.of.Glass.2019",
    );
    let kingdom = (
        "Kingdom of Heaven",
        2005,
        "Kingdom of Heaven (2005)",
        "Kingdom.of.Heaven.2005",
    );
    for (library, runs, audio) in [
        // The right file coming back over the wrong one: far from the held file, near the
        // listed time.
        (paper_harbor(Some(5_700)).await, 3_525, vec![sound()]),
        // Headers that gave no running time decide nothing.
        (paper_harbor(None).await, 5_700, vec![sound()]),
        // A 20-minute disc segment is held under a 120-minute film: the whole film replaces it.
        (
            film(glass, Some(120), Some(Some(1_200))).await,
            7_200,
            vec![sound()],
        ),
        // Kingdom of Heaven's Director's Cut runs 35% over the theatrical cut held.
        (
            film(kingdom, Some(144), Some(Some(8_640))).await,
            11_640,
            vec![sound()],
        ),
        // A commentary track beside the film's.
        (missing().await, 3_525, vec![sound(), commentary()]),
    ] {
        library.search().await;
        let ran = library.deliver(0, video(runs, &audio)).await;
        assert_eq!(ran.refused, [], "{}: {runs}", library.folder);
        assert_eq!(ran.live, library.placed(), "{}: {runs}", library.folder);
    }
}

/// A pick is placed anyway (4.8).
#[tokio::test(start_paused = true)]
async fn a_picked_file_of_another_length_or_with_only_commentary_is_placed() {
    for (library, runs, audio) in [
        (paper_harbor(Some(3_525)).await, 5_700, sound()),
        (missing().await, 3_525, commentary()),
    ] {
        library.pick().await;
        let ran = library.deliver(0, video(runs, &[audio])).await;
        assert_eq!(ran.refused, [], "{runs}");
        assert_eq!(library.taken(), [WRONG], "{runs}");
        assert_eq!(ran.live, library.placed(), "{runs}");
    }
}

/// What Bowerbird refused by itself for a check a pick skips is taken and placed once picked. A
/// film under half its length is refused for a pick too, so it stays refused (4.8).
#[tokio::test(start_paused = true)]
async fn a_pick_takes_a_release_refused_before_for_what_it_overrules() {
    let hd = Video {
        seconds: 3_525,
        width: 1920,
        height: 1080,
        ..Video::uhd()
    };
    let hd = testing::matroska_tracks(hd, None, &[sound()]);
    for (cause, library, file, placed) in [
        (
            "other_length",
            paper_harbor(Some(3_525)).await,
            video(5_700, &[sound()]),
            Some("2160p"),
        ),
        (
            "no_audio",
            missing().await,
            video(3_525, &[commentary()]),
            Some("2160p"),
        ),
        (
            "wrong_language",
            english().await,
            video(3_525, &[hungarian()]),
            Some("2160p"),
        ),
        // It meets no Level.
        ("below_claim", missing().await, hd, Some("1080p")),
        ("verify", missing().await, video(1_500, &[sound()]), None),
    ] {
        library.search().await;
        let ran = library.deliver(0, file).await;
        assert_eq!(ran.refused.len(), 1, "{cause}: {:?}", ran.refused);
        assert_eq!(ran.refused[0].0, cause);
        assert_eq!(library.taken(), [WRONG, RIGHT], "{cause}");

        let input = json!({ "title_id": library.title });
        let listed = library.call("title_list_releases", input).await;
        let row = (listed["releases"].as_array().unwrap().iter())
            .find(|row| row["name"] == WRONG)
            .unwrap();
        assert_eq!(row["ruled_out"], "Refused", "{cause}: {row}");
        assert_eq!(row["pickable"], placed.is_some(), "{cause}: {row}");
        let Some(resolution) = placed else { continue };
        library.pick().await;
        // The next Release's Download goes, then the one the client still holds is placed.
        for _ in 0..3 {
            library.tick().await;
        }
        let folder = library.folder;
        let placed = format!("films:{folder}/{folder} [WEBDL-{resolution}].mkv");
        assert_eq!(library.live().await, [placed], "{cause}: picked");
    }
}

/// The audio check runs on a first download too. With nothing held, the Refusal has no
/// held side; its audio decided.
#[tokio::test(start_paused = true)]
async fn a_file_with_no_audio_but_commentary_is_refused() {
    for (audio, reason) in [
        (vec![commentary()], "no_audio · 1 audio, all commentary"),
        (vec![], "no_audio · no audio track"),
    ] {
        let library = missing().await;
        library.search().await;
        let ran = library.deliver(0, video(3_525, &audio)).await;
        assert_eq!(ran.refused, refused("no_audio", "", reason));
        assert_eq!(ran.live, Vec::<String>::new(), "{reason}");
        assert_eq!(library.taken(), [WRONG, RIGHT], "{reason}");
        if audio.is_empty() {
            continue;
        }
        let compared = library.compared().await;
        assert_eq!(compared["decided"], "audio", "{reason}");
        let held = compared.get("held");
        assert!(held.is_none_or(Value::is_null), "{reason}: {compared}");
        let commentary = &compared["new"]["audio"][0]["commentary"];
        assert_eq!(*commentary, true, "{reason}");
    }
}

/// What each switch refuses while on is placed with it off: the 95-minute film, one
/// of 25 minutes, under half the 60 listed, and a lone video marked cd1 running 30 of them.
#[tokio::test(start_paused = true)]
async fn what_a_switch_refuses_is_placed_with_it_off() {
    for (switch, holds, runs, mark, cause, reason) in [
        (
            "matching.refuse_replacement_of_other_length",
            true,
            5_700,
            "",
            "other_length",
            "other_length · held 58 mins 45 secs · new 1 hr 35 mins · listed 1 hr",
        ),
        (
            "matching.refuse_film_under_half_length",
            false,
            1_500,
            "",
            "verify",
            "runs 25 mins, under half the film's 1 hr",
        ),
        (
            "matching.refuse_one_disc_of_a_set",
            false,
            1_800,
            ".cd1",
            "no_video",
            "one disc, not the whole film",
        ),
    ] {
        for on in [true, false] {
            let library = if holds {
                paper_harbor(Some(3_525)).await
            } else {
                missing().await
            };
            if !on {
                library.saving.save(switch, json!(false));
            }
            library.search().await;
            let video = video(runs, &[sound()]);
            let ran = library.deliver_as(0, mark, video).await;
            if on {
                assert_eq!(ran.refused, refused(cause, mark, reason), "{switch} on");
            } else {
                assert_eq!(ran.refused, [], "{switch} off");
                assert_eq!(ran.live, library.placed(), "{switch} off");
            }
        }
    }
}

/// The English film heard only in Hungarian is refused for its language, the audio
/// row deciding.
#[tokio::test(start_paused = true)]
async fn a_film_in_another_language_is_decided_by_its_audio() {
    let library = english().await;
    library.search().await;
    let ran = library.deliver(0, video(3_525, &[hungarian()])).await;
    assert_eq!(ran.refused[0].0, "wrong_language", "{:?}", ran.refused);
    let compared = library.compared().await;
    assert_eq!(compared["decided"], "audio");
    assert_eq!(compared["new"]["audio"][0]["language"], "hu");
}
