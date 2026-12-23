//! #2566: a downloaded video is judged by the languages its audio tracks state, not by its
//! Release's name. When every track states one and none is taken, the Release is refused
//! as `wrong_language` and the next is taken. Videos are Matroska heads built by
//! `bowerbird_files::process::testing`, read from disk by `HeaderReader`.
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
use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile, TitleFacts};
use bowerbird_core::{Language, PartState, Release, Tag, TagOrigin};
use bowerbird_files::process::testing::{self, Track, Video};
use bowerbird_wants::tag;
use common::{GB, Rig, World, levels};
use serde_json::json;

/// 23.976 frames a second.
const FRAME_NANOS: Option<u64> = Some(41_708_333);

const DUB: &str = "Paper.Lantern.2011.2160p.WEB-DL.H.265-DUB";
const GROUP: &str = "Paper.Lantern.2011.2160p.WEB-DL.H.265-GROUP";

const HUN: &str = "Paper.Lantern.2011.2160p.WEB-DL.H.265.HUN-DUB";

fn audio(language: &'static str) -> Track {
    Track {
        codec: "A_EAC3",
        language: Some(language),
        channels: Some(6),
        ..Track::default()
    }
}

/// A two-hour 4K film with `audio`.
fn film(audio: &[Track]) -> Vec<u8> {
    testing::matroska_tracks(Video::uhd(), FRAME_NANOS, audio)
}

/// A 50-minute 4K episode with `audio`.
fn episode(audio: &[Track]) -> Vec<u8> {
    let video = Video {
        seconds: 50 * 60,
        ..Video::uhd()
    };
    testing::matroska_tracks(video, FRAME_NANOS, audio)
}

/// `seeders` ranks the Releases: the most first.
fn listed(name: &str, seeders: u32, bytes: u64) -> Release {
    Release {
        bytes: Some(bytes),
        seeders: Some(seeders),
        ..common::release_from("tracker", name)
    }
}

/// `name` as Tracker Three's Adapter lists it: there `HUN` marks a dub added to the original.
fn added_dub(name: &str, seeders: u32) -> Release {
    Release {
        added_dub: Some(Language::Hungarian),
        ..listed(name, seeders, 20 * GB)
    }
}

struct Ran {
    /// The Releases sent to the client, in order.
    added: Vec<String>,
    /// `(cause, reason)` of each `release_refused`.
    refused: Vec<(String, String)>,
    placed: Vec<String>,
}

struct Library {
    rig: Rig,
    title: TitleId,
}

impl Deref for Library {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

/// A Tracker listing `releases`, and Downloads read for the audio they hold.
fn rig(releases: Vec<Release>) -> Rig {
    let uhd = json!({ "uhd": levels(&["2160p"]) });
    Rig::with(World::new(), uhd, |plugins| {
        plugins.indexers = common::indexers(vec![("tracker", FakeFeed::finding(releases))]);
        plugins.container_reader = Arc::new(bowerbird_files::process::HeaderReader);
    })
}

/// Paper Lantern (2011), an English film of 120 minutes, wanted under the default
/// `engine.languages` (`original`), whose Tracker lists `releases`.
async fn english_film(releases: Vec<Release>) -> Library {
    let rig = rig(releases);
    let (want, _) = rig
        .matched_film("Paper Lantern", 2011, "uhd", PartState::Missing, Some(120))
        .await;
    let id = want.title.id.clone();
    rig.store
        .call(move |c| {
            tag::set(c, &id, &Tag::new("english").unwrap(), TagOrigin::Added)?;
            Ok(())
        })
        .await
        .unwrap();
    Library {
        rig,
        title: want.title.id,
    }
}

impl Library {
    /// Each Download the client is sent in turn brings the next of `downloads`, its videos
    /// by name in the Download's folder.
    async fn deliver(&self, downloads: Vec<Vec<(&str, Vec<u8>)>>) -> Ran {
        for (index, videos) in downloads.into_iter().enumerate() {
            self.tick().await;
            let Some(taken) = self.client.added().get(index).cloned() else {
                break;
            };
            let files = videos
                .into_iter()
                .map(|(name, bytes)| {
                    let path = self.path("downloads").join(&taken.name).join(name);
                    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                    std::fs::write(&path, bytes).unwrap();
                    let share = taken.bytes.unwrap();
                    DownloadFile { path, bytes: share }
                })
                .collect();
            let id = ClientDownloadId::new(format!("fake-{}", index + 1));
            self.client.complete(&id, files);
            self.tick().await;
        }
        // Rounds past the last placement: a refused Release is never sent again.
        self.tick().await;
        self.ran().await
    }

    async fn ran(&self) -> Ran {
        let (refused, placed) = self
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
                Ok((refused, placed))
            })
            .await
            .unwrap();
        Ran {
            added: self.taken(),
            refused,
            placed: placed.into_iter().map(|(path, _)| path).collect(),
        }
    }
}

/// The film searched, its Downloads bringing `downloads`.
async fn searched(releases: Vec<Release>, downloads: Vec<Vec<(&str, Vec<u8>)>>) -> (Library, Ran) {
    let library = english_film(releases).await;
    let input = json!({ "title_id": library.title });
    library.call("want_search", input).await;
    let ran = library.deliver(downloads).await;
    (library, ran)
}

const PLACED: &str = "Paper Lantern (2011)/Paper Lantern (2011) [WEBDL-2160p].mkv";

/// The file wins over the name: a dubbing studio's Release that states no language, one named
/// English, and one whose Tracker adds dubs to the original, which only the file proves
/// (BEHAVIORS.md 4.12, 5.40). Each heard only in Hungarian, it is refused, never taken again,
/// and the next Release taken.
#[tokio::test(start_paused = true)]
async fn a_download_heard_only_in_an_unwanted_language_is_refused_and_another_taken() {
    const NAMED: &str = "Paper.Lantern.2011.2160p.WEB-DL.ENG.H.265-DUB";
    const HUN_NEXT: &str = "Paper.Lantern.2011.2160p.WEB-DL.H.265.HUN-NEXT";
    let plain = |name| [listed(name, 50, 20 * GB), listed(GROUP, 10, 20 * GB)];
    let english = || vec![audio("eng")];
    for (releases, next_audio) in [
        (plain(DUB), english()),
        (plain(NAMED), english()),
        (
            [added_dub(HUN, 500), added_dub(HUN_NEXT, 10)],
            vec![audio("hun"), audio("eng")],
        ),
    ] {
        let [dub, next] = releases.clone().map(|release| release.name);
        let (dub_file, next_file) = (format!("{dub}.mkv"), format!("{next}.mkv"));
        let downloads = vec![
            vec![(&*dub_file, film(&[audio("hun")]))],
            vec![(&*next_file, film(&next_audio))],
        ];
        let (library, ran) = searched(releases.into(), downloads).await;
        let reason = format!("{dub_file}: wrong_language · Hungarian audio · takes English");
        let refused = [("wrong_language".to_owned(), reason.clone())];
        assert_eq!(ran.refused, refused, "{dub}");
        assert_eq!(ran.added, [&*dub, &*next], "{dub}: never taken again");
        assert_eq!(ran.placed, [PLACED], "{dub}");
        let listed = library
            .call("refusal_list", json!({ "title_id": library.title }))
            .await;
        assert_eq!(listed["refusals"][0]["release_name"], dub, "{listed:#}");
        assert_eq!(listed["refusals"][0]["reason"], reason, "{listed:#}");
        assert_eq!(
            listed["seeding"],
            json!(["fake-1"]),
            "it seeds out: {listed:#}"
        );
    }
}

/// Not known is not wrong: `und` states no language, so the name's reading stands. An Tracker Three
/// name stating only Hungarian holds the original too, so `[original]` takes it, and its
/// English track keeps it (BEHAVIORS.md 4.12).
#[tokio::test(start_paused = true)]
async fn a_download_with_a_wanted_or_unstated_track_among_several_is_kept() {
    for (release, second) in [
        (listed(DUB, 50, 20 * GB), "eng"),
        (listed(DUB, 50, 20 * GB), "und"),
        (added_dub(HUN, 50), "eng"),
    ] {
        // The only Release: a file kept beside a second language may later be bettered by one
        // in the film's own alone (2.9).
        let name = release.name.clone();
        let file = format!("{name}.mkv");
        let download = vec![(&*file, film(&[audio("hun"), audio(second)]))];
        let (_, ran) = searched(vec![release], vec![download]).await;
        assert_eq!(ran.refused, [], "{name}, {second}");
        assert_eq!(ran.added, [&*name], "{name}, {second}");
        assert_eq!(ran.placed, [PLACED], "{name}, {second}");
    }
}

/// A pick is taken in any language (4.8).
#[tokio::test(start_paused = true)]
async fn a_picked_download_heard_only_in_an_unwanted_language_is_placed() {
    let library = english_film(vec![listed(GROUP, 50, 20 * GB), listed(DUB, 10, 20 * GB)]).await;
    let input = json!({ "title_id": library.title, "release_name": DUB });
    library.call("want_search", input).await;
    let ran = library
        .deliver(vec![vec![(&*format!("{DUB}.mkv"), film(&[audio("hun")]))]])
        .await;
    assert_eq!(ran.refused, []);
    assert_eq!(ran.added, [DUB]);
    assert_eq!(ran.placed, [PLACED]);
}

/// A season pack is judged per episode file as every check after download judges it: one
/// refused file refuses the whole pack, and nothing of it is placed.
#[tokio::test(start_paused = true)]
async fn a_pack_with_one_episode_heard_in_an_unwanted_language_is_refused_whole() {
    const PACK_DUB: &str = "Quiet.Hollow.S01.2160p.WEB-DL.H.265-DUB";
    const PACK: &str = "Quiet.Hollow.S01.2160p.WEB-DL.H.265-GROUP";
    let rig = rig(vec![
        listed(PACK_DUB, 50, 18 * GB),
        listed(PACK, 10, 16 * GB),
    ]);
    let facts = TitleFacts {
        original_language: Some("en".into()),
        ..TitleFacts::default()
    };
    let episodes = [(1, 1), (1, 2)];
    let want = rig
        .matched_show_with("Quiet Hollow", 2021, "uhd", &episodes, Some(50), facts)
        .await;
    let library = Library {
        rig,
        title: want.title.id,
    };
    library.engine.search(want.id).await.unwrap();
    let english = || episode(&[audio("eng")]);
    let ran = library
        .deliver(vec![
            vec![
                ("Quiet.Hollow.S01E01.2160p.WEB-DL.mkv", english()),
                (
                    "Quiet.Hollow.S01E02.2160p.WEB-DL.mkv",
                    episode(&[audio("hun")]),
                ),
            ],
            vec![
                ("Quiet.Hollow.S01E01.2160p.WEB-DL.mkv", english()),
                ("Quiet.Hollow.S01E02.2160p.WEB-DL.mkv", english()),
            ],
        ])
        .await;
    let reason = "Quiet.Hollow.S01E02.2160p.WEB-DL.mkv: wrong_language · Hungarian audio · \
                  takes English";
    assert_eq!(
        ran.refused,
        [("wrong_language".to_owned(), reason.to_owned())]
    );
    assert_eq!(ran.added, [PACK_DUB, PACK]);
    assert_eq!(
        ran.placed,
        [
            "Quiet Hollow (2021)/Season 01/Quiet Hollow - S01E01 [WEBDL-2160p].mkv",
            "Quiet Hollow (2021)/Season 01/Quiet Hollow - S01E02 [WEBDL-2160p].mkv",
        ]
    );
}

/// BEHAVIORS.md 4.12: on a Tracker whose Adapter marks no added dub, the same name is
/// Hungarian alone.
#[tokio::test(start_paused = true)]
async fn the_same_name_on_another_tracker_is_refused() {
    let (_, ran) = searched(vec![listed(HUN, 50, 20 * GB)], vec![]).await;
    assert_eq!(ran.added, [] as [&str; 0]);
}
