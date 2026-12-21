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

mod common;

use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{TitleId, UserId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile, TitleFacts};
use bowerbird_core::{CallContext, Caller, Language, PartState, Release, Tag, TagOrigin};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_files::process::testing::{self, Track, Video};
use bowerbird_wants::tag;
use common::World;
use serde_json::{Value, json};

const GB: u64 = 1_000_000_000;
/// 23.976 frames a second.
const FRAME_NANOS: Option<u64> = Some(41_708_333);

const DUB: &str = "Paper.Lantern.2011.2160p.WEB-DL.H.265-DUB";
const GROUP: &str = "Paper.Lantern.2011.2160p.WEB-DL.H.265-GROUP";

fn uhd() -> Value {
    json!({"uhd": { "levels": [{ "resolution": "2160p" }] }})
}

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

struct Ran {
    /// The Releases sent to the client, in order.
    added: Vec<String>,
    /// `(cause, reason)` of each `release_refused`.
    refused: Vec<(String, String)>,
    placed: Vec<String>,
}

struct Library {
    world: World,
    engine: Engine,
    title: TitleId,
}

/// Paper Lantern (2011), an English film of 120 minutes, wanted under the default
/// `engine.languages` (`original`), whose Tracker lists `releases`.
async fn english_film(releases: Vec<Release>) -> Library {
    let world = World::new();
    let plugins = Plugins {
        indexers: common::indexers(vec![("tracker", FakeFeed::finding(releases))]),
        profiles: common::profiles(uhd()),
        container_reader: Arc::new(bowerbird_files::process::HeaderReader),
        ..world.plugins()
    };
    let config = world.library_config.clone();
    let engine = world.engine_as(world.mode, world.settings(), plugins, config);
    let (want, _) = world
        .matched_film("Paper Lantern", 2011, "uhd", PartState::Missing, Some(120))
        .await;
    let id = want.title.id.clone();
    world
        .store
        .call(move |c| {
            tag::set(c, &id, &Tag::new("english").unwrap(), TagOrigin::Added)?;
            Ok(())
        })
        .await
        .unwrap();
    Library {
        world,
        engine,
        title: want.title.id,
    }
}

impl Library {
    /// Each Download the client is sent in turn brings the next of `downloads`, its videos
    /// by name in the Download's folder.
    async fn deliver(&self, downloads: Vec<Vec<(&str, Vec<u8>)>>) -> Ran {
        for (index, videos) in downloads.into_iter().enumerate() {
            tick(&self.engine).await;
            let Some(taken) = self.world.client.added().get(index).cloned() else {
                break;
            };
            let files = videos
                .into_iter()
                .map(|(name, bytes)| {
                    let path = self.world.path("downloads").join(&taken.name).join(name);
                    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                    std::fs::write(&path, bytes).unwrap();
                    let share = taken.bytes.unwrap();
                    DownloadFile { path, bytes: share }
                })
                .collect();
            let id = ClientDownloadId::new(format!("fake-{}", index + 1));
            self.world.client.complete(&id, files);
            tick(&self.engine).await;
        }
        // Rounds past the last placement: a refused Release is never sent again.
        tick(&self.engine).await;
        self.ran().await
    }

    async fn ran(&self) -> Ran {
        let added = (self.world.client.added().into_iter())
            .map(|added| added.name)
            .collect();
        let (refused, placed) = self
            .world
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
            added,
            refused,
            placed: placed.into_iter().map(|(path, _)| path).collect(),
        }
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

async fn search(library: &Library) {
    let want_id = library
        .world
        .store
        .call(|c| Ok(c.query_row("SELECT id FROM want", [], |row| row.get(0))?))
        .await
        .unwrap();
    library.engine.search(want_id).await.unwrap();
}

/// The dub ranks first; the other Release brings the film's own language.
async fn dub_then_group(dub_name: &str, dub_audio: &[Track]) -> (Library, Ran) {
    let library = english_film(vec![
        listed(dub_name, 50, 20 * GB),
        listed(GROUP, 10, 20 * GB),
    ])
    .await;
    search(&library).await;
    let ran = library
        .deliver(vec![
            vec![(&*format!("{dub_name}.mkv"), film(dub_audio))],
            vec![(&*format!("{GROUP}.mkv"), film(&[audio("eng")]))],
        ])
        .await;
    (library, ran)
}

/// The dub is the only Release: a file kept beside a second language may later be bettered
/// by one in the film's own alone (2.9).
async fn dub_alone(dub_audio: &[Track]) -> Ran {
    let library = english_film(vec![listed(DUB, 50, 20 * GB)]).await;
    search(&library).await;
    library
        .deliver(vec![vec![(&*format!("{DUB}.mkv"), film(dub_audio))]])
        .await
}

const PLACED: &str = "Paper Lantern (2011)/Paper Lantern (2011) [WEBDL-2160p].mkv";

/// A dubbing studio's Release states no language in its name, and its
/// one audio track is a dub.
///
/// Mutation: `wrong_language` answering `None`: the dub is placed and nothing is refused.
#[tokio::test(start_paused = true)]
async fn a_download_heard_only_in_an_unwanted_language_is_refused_and_another_taken() {
    let (library, ran) = dub_then_group(DUB, &[audio("hun")]).await;
    let reason = format!("{DUB}.mkv: wrong_language · Hungarian audio · takes English");
    assert_eq!(ran.refused, [("wrong_language".to_owned(), reason.clone())]);
    assert_eq!(ran.added, [DUB, GROUP], "the dub is never taken again");
    assert_eq!(ran.placed, [PLACED]);
    let listed = library
        .call("refusal_list", json!({ "title_id": library.title }))
        .await;
    assert_eq!(listed["refusals"][0]["release_name"], DUB, "{listed:#}");
    assert_eq!(listed["refusals"][0]["reason"], reason, "{listed:#}");
    assert_eq!(
        listed["seeding"],
        json!(["fake-1"]),
        "it seeds out: {listed:#}"
    );
}

/// Mutation: `takes_none_of` refusing when any heard language is not taken: the film with
/// a Hungarian track beside its English one is refused.
#[tokio::test(start_paused = true)]
async fn a_download_with_a_wanted_track_among_several_is_kept() {
    let ran = dub_alone(&[audio("hun"), audio("eng")]).await;
    assert_eq!(ran.refused, []);
    assert_eq!(ran.added, [DUB]);
    assert_eq!(ran.placed, [PLACED]);
}

/// Not known is not wrong: `und` states no language, so the name's reading stands, here
/// beside a Hungarian track.
///
/// Mutation: `language::heard` skipping a track of no language: the Hungarian track alone
/// refuses it.
#[tokio::test(start_paused = true)]
async fn a_download_with_a_track_of_no_stated_language_is_kept() {
    let ran = dub_alone(&[audio("hun"), audio("und")]).await;
    assert_eq!(ran.refused, []);
    assert_eq!(ran.added, [DUB]);
    assert_eq!(ran.placed, [PLACED]);
}

/// The file wins over the name.
///
/// Mutation: `wrong_language` answering `None`: the dub is placed.
#[tokio::test(start_paused = true)]
async fn a_download_named_english_heard_only_in_hungarian_is_refused() {
    const NAMED: &str = "Paper.Lantern.2011.2160p.WEB-DL.ENG.H.265-DUB";
    let (_, ran) = dub_then_group(NAMED, &[audio("hun")]).await;
    let reason = format!("{NAMED}.mkv: wrong_language · Hungarian audio · takes English");
    assert_eq!(ran.refused, [("wrong_language".to_owned(), reason)]);
    assert_eq!(ran.added, [NAMED, GROUP]);
    assert_eq!(ran.placed, [PLACED]);
}

/// A pick is taken in any language (4.8).
///
/// Mutation: the rule run without a Profile: the picked dub is refused.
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
///
/// Mutation: the rule run only on a Download's first video: the pack is placed with its
/// Hungarian second episode.
#[tokio::test(start_paused = true)]
async fn a_pack_with_one_episode_heard_in_an_unwanted_language_is_refused_whole() {
    const PACK_DUB: &str = "Quiet.Hollow.S01.2160p.WEB-DL.H.265-DUB";
    const PACK: &str = "Quiet.Hollow.S01.2160p.WEB-DL.H.265-GROUP";
    let world = World::new();
    let releases = vec![listed(PACK_DUB, 50, 18 * GB), listed(PACK, 10, 16 * GB)];
    let plugins = Plugins {
        indexers: common::indexers(vec![("tracker", FakeFeed::finding(releases))]),
        profiles: common::profiles(uhd()),
        container_reader: Arc::new(bowerbird_files::process::HeaderReader),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let facts = TitleFacts {
        original_language: Some("en".into()),
        ..TitleFacts::default()
    };
    let want = world
        .matched_show_with(
            "Quiet Hollow",
            2021,
            "uhd",
            &[(1, 1), (1, 2)],
            Some(50),
            facts,
        )
        .await;
    let library = Library {
        world,
        engine,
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

const HUN: &str = "Paper.Lantern.2011.2160p.WEB-DL.H.265.HUN-DUB";
const HUN_NEXT: &str = "Paper.Lantern.2011.2160p.WEB-DL.H.265.HUN-NEXT";

/// [`HUN`] as Tracker Three's Adapter lists it: there `HUN` marks a dub added to the original.
fn added_dub(seeders: u32) -> Release {
    Release {
        added_dub: Some(Language::Hungarian),
        ..listed(HUN, seeders, 20 * GB)
    }
}

async fn searched(releases: Vec<Release>, downloads: Vec<Vec<(&str, Vec<u8>)>>) -> Ran {
    let library = english_film(releases).await;
    search(&library).await;
    library.deliver(downloads).await
}

/// BEHAVIORS.md 4.12: an Tracker Three name stating only Hungarian holds the original too, so
/// `[original]` takes it, and its English track keeps it.
///
/// Mutation: `ReleaseLanguage::of` ignoring `added_dub`: nothing is taken.
#[tokio::test(start_paused = true)]
async fn a_name_stating_only_the_trackers_added_dub_is_taken_as_the_original() {
    let file = format!("{HUN}.mkv");
    let both = film(&[audio("hun"), audio("eng")]);
    let ran = searched(vec![added_dub(50)], vec![vec![(&*file, both)]]).await;
    assert_eq!(ran.added, [HUN]);
    assert_eq!(ran.refused, []);
    assert_eq!(ran.placed, [PLACED]);
}

/// BEHAVIORS.md 4.12: on a Tracker whose Adapter marks no added dub, the same name is
/// Hungarian alone.
#[tokio::test(start_paused = true)]
async fn the_same_name_on_another_tracker_is_refused() {
    let ran = searched(vec![listed(HUN, 50, 20 * GB)], vec![]).await;
    assert_eq!(ran.added, [] as [&str; 0]);
}

/// BEHAVIORS.md 4.12, 5.40: the original an added dub stands for is proven by the file. Heard
/// only in Hungarian, it is refused and the next Release taken.
#[tokio::test(start_paused = true)]
async fn an_added_dub_heard_without_the_original_is_refused_and_another_taken() {
    let (dub, next) = (format!("{HUN}.mkv"), format!("{HUN_NEXT}.mkv"));
    let ran = searched(
        vec![
            added_dub(500),
            Release {
                name: HUN_NEXT.to_owned(),
                id: common::release_from("tracker", HUN_NEXT).id,
                ..added_dub(10)
            },
        ],
        vec![
            vec![(&*dub, film(&[audio("hun")]))],
            vec![(&*next, film(&[audio("hun"), audio("eng")]))],
        ],
    )
    .await;
    let reason = format!("{HUN}.mkv: wrong_language · Hungarian audio · takes English");
    assert_eq!(ran.refused, [("wrong_language".to_owned(), reason)]);
    assert_eq!(ran.added, [HUN, HUN_NEXT]);
    assert_eq!(ran.placed, [PLACED]);
}
