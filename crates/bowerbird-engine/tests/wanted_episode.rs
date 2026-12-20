//! Before placing, a downloaded video must plausibly be the wanted episode (#1014): no
//! sample, named for it, and meeting a Level over its real running time. Each wrong file
//! is refused and the next Release tried. Videos are real Matroska headers read by
//! `HeaderReader`.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::{ProfileId, WantId};
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFile, PartMetadata, ReleaseDates, TitleMetadata,
};
use bowerbird_core::{ExternalIds, Kind, Release, Scope};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_wants::want::{self, NewWant};
use common::World;
use serde_json::{Value, json};

const MB: u64 = 1_000_000;

/// A Matroska header running `seconds`, its picture `width`x`height`: the recorded
/// sample with its Duration and PixelWidth/PixelHeight rewritten.
fn mkv(seconds: u32, width: u16, height: u16) -> Vec<u8> {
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

fn release(name: &str, bytes: u64) -> Release {
    Release {
        bytes: Some(bytes),
        ..common::release_from("tracker", name)
    }
}

/// One Download's video: its name in the Download and its header.
struct Video {
    name: &'static str,
    header: Vec<u8>,
}

/// Quiet Acre S01E03, 22 minutes by the metadata source, wanted under `levels`. Every
/// search finds `releases`, best first; each Download brings the next of `videos`, its
/// size the Release's. Returns the refusals, `(cause, reason)`, and the placed paths.
async fn run(
    levels: Value,
    releases: Vec<Release>,
    videos: Vec<Video>,
) -> (Vec<(String, String)>, Vec<String>) {
    let world = World::with_media_paths(|dir| vec![("shows", dir.join("shows"))]);
    let metadata = TitleMetadata {
        kind: Kind::Show,
        status: None,
        name: "Quiet Acre".into(),
        year: Some(2024),
        ids: ExternalIds {
            tmdb_id: Some(1),
            ..ExternalIds::default()
        },
        parts: vec![PartMetadata {
            absolute: None,
            running_minutes: Some(22),
            season: Some(1),
            number: Some(3),
            name: None,
            release_dates: ReleaseDates {
                air: Some("2024-01-03".into()),
                ..ReleaseDates::default()
            },
            tvdb_id: None,
        }],
        poster: None,
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        facts: Default::default(),
        orders: Vec::new(),
        language_names: Vec::new(),
    };
    let indexer = FakeFeed::finding(releases);
    let plugins = Plugins {
        metadata_source: Arc::new(FakeMetadataSource {
            titles: vec![metadata],
        }),
        indexers: common::indexers(vec![("tracker", indexer)]),
        profiles: common::profiles(json!({"hd": {"levels": levels, "choose_after": "0s"}})),
        container_reader: Arc::new(bowerbird_process::HeaderReader),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let want_id = add_want(&world).await;
    engine.pace_at(bowerbird_core::date::now_seconds()).await;
    tick(&engine).await;
    engine.search(want_id).await.unwrap();
    for (index, video) in videos.iter().enumerate() {
        tick(&engine).await;
        let added = world.client.added();
        let Some(taken) = added.get(index) else {
            break;
        };
        let path = world.path("downloads").join(&taken.name).join(video.name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &video.header).unwrap();
        let id = ClientDownloadId::new(format!("fake-{}", index + 1));
        let bytes = taken.bytes.unwrap();
        world
            .client
            .complete(&id, vec![DownloadFile { path, bytes }]);
        tick(&engine).await;
    }
    let refused = world
        .store
        .call(|c| {
            let mut statement = c.prepare(
                "SELECT json_extract(payload, '$.cause'), json_extract(payload, '$.reason')
                 FROM event WHERE name = 'release_refused' ORDER BY seq",
            )?;
            let rows = statement.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await
        .unwrap();
    let placed = world
        .store
        .call(|c| {
            let mut statement = c.prepare("SELECT path FROM media_file")?;
            let rows = statement.query_map([], |r| r.get(0))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await
        .unwrap();
    (refused, placed)
}

async fn add_want(world: &World) -> WantId {
    let (bus, store) = (world.bus.clone(), world.store.clone());
    store
        .call(move |c| {
            let input = NewWant {
                kind: Kind::Show,
                name: "Quiet Acre".into(),
                year: Some(2024),
                ids: ExternalIds::default(),
                scope: Scope::default(),
                profile_id: ProfileId::new("hd"),
            };
            Ok(want::add(c, &bus, input, "local")?.id)
        })
        .await
        .unwrap()
}

async fn tick(engine: &Engine) {
    for _ in 0..3 {
        engine.tick().await.unwrap();
    }
}

fn any() -> Value {
    json!([{ "resolution": "1080p" }, { "resolution": "720p" }])
}

/// The 1080p Release brings `bad`; the 720p one after it a right 21-minute episode.
async fn refused_then_placed(levels: Value, bad: Video) -> (String, String) {
    let (refused, placed) = run(
        levels,
        vec![
            release("Quiet.Acre.S01E03.1080p.WEB-DL-A", 600 * MB),
            release("Quiet.Acre.S01E03.720p.WEB-DL-B", 400 * MB),
        ],
        vec![
            bad,
            Video {
                name: "Quiet.Acre.S01E03.720p.WEB-DL-B.mkv",
                header: mkv(21 * 60, 1280, 720),
            },
        ],
    )
    .await;
    assert_eq!(
        placed,
        ["Quiet Acre (2024)/Season 01/Quiet Acre - S01E03 [WEBDL-720p].mkv"],
        "the next Release is placed: {refused:?}"
    );
    let [refusal] = <[_; 1]>::try_from(refused).unwrap();
    refusal
}

#[tokio::test]
async fn a_right_episode_is_placed() {
    let (refused, placed) = run(
        any(),
        vec![release("Quiet.Acre.S01E03.1080p.WEB-DL-A", 600 * MB)],
        vec![Video {
            name: "Quiet.Acre.S01E03.1080p.WEB-DL-A.mkv",
            header: mkv(21 * 60, 1920, 1080),
        }],
    )
    .await;
    assert_eq!(refused, []);
    assert_eq!(
        placed,
        ["Quiet Acre (2024)/Season 01/Quiet Acre - S01E03 [WEBDL-1080p].mkv"]
    );
}

#[tokio::test]
async fn a_sample_is_refused() {
    let refusal = refused_then_placed(
        any(),
        Video {
            name: "quiet.acre.mkv",
            header: mkv(2 * 60, 1920, 1080),
        },
    )
    .await;
    assert_eq!(
        refusal,
        (
            "verify".to_owned(),
            "quiet.acre.mkv: runs 2m 0s, too short for an episode: a sample".to_owned()
        )
    );
}

/// #1783: a source may list the show's usual time for an episode of a show of shorts.
#[tokio::test]
async fn an_episode_under_half_its_listed_time_is_placed() {
    let (refused, placed) = run(
        any(),
        vec![release("Quiet.Acre.S01E03.1080p.WEB-DL-A", 300 * MB)],
        vec![Video {
            name: "Quiet.Acre.S01E03.1080p.WEB-DL-A.mkv",
            header: mkv(7 * 60, 1920, 1080),
        }],
    )
    .await;
    assert_eq!(refused, []);
    assert_eq!(
        placed,
        ["Quiet Acre (2024)/Season 01/Quiet Acre - S01E03 [WEBDL-1080p].mkv"]
    );
}

#[tokio::test]
async fn a_video_named_for_another_episode_is_refused() {
    let refusal = refused_then_placed(
        any(),
        Video {
            name: "Quiet.Acre.S01E04.1080p.WEB-DL-A.mkv",
            header: mkv(22 * 60, 1920, 1080),
        },
    )
    .await;
    assert_eq!(
        refusal,
        (
            "wrong_video".to_owned(),
            "Quiet.Acre.S01E04.1080p.WEB-DL-A.mkv: names S01E04, not S01E03".to_owned()
        )
    );
}

#[tokio::test]
async fn a_video_named_for_another_show_is_refused() {
    let refusal = refused_then_placed(
        any(),
        Video {
            name: "Loud.Meadow.S01E03.1080p.WEB-DL-A.mkv",
            header: mkv(22 * 60, 1920, 1080),
        },
    )
    .await;
    assert_eq!(
        refusal,
        (
            "wrong_video".to_owned(),
            "Loud.Meadow.S01E03.1080p.WEB-DL-A.mkv: names the show \"Loud Meadow\", not \"Quiet Acre\""
                .to_owned()
        )
    );
}

/// 600MB over the 22 minutes Decide measured is 1.64GB/h, above 1080p's 1.5GB/h
/// floor; over the 44 minutes the file runs it is 818MB/h.
#[tokio::test]
async fn a_video_under_the_levels_size_over_its_real_running_time_is_refused() {
    let levels = json!([{ "resolution": "1080p", "min": "1.5GB/h" }, { "resolution": "720p" }]);
    let refusal = refused_then_placed(
        levels,
        Video {
            name: "Quiet.Acre.S01E03.1080p.WEB-DL-A.mkv",
            header: mkv(44 * 60, 1920, 1080),
        },
    )
    .await;
    assert_eq!(refusal.0, "verify");
    assert_eq!(
        refusal.1,
        "Quiet.Acre.S01E03.1080p.WEB-DL-A.mkv: 44m 0s, 1920x1080: \
         WEB-DL 1080p, 600MB meets no Level of hd: 818MB/h, min 1.5GB/h"
    );
}

#[tokio::test]
async fn an_unparseable_name_is_taken() {
    let (refused, placed) = run(
        any(),
        vec![release("Quiet.Acre.S01E03.1080p.WEB-DL-A", 600 * MB)],
        vec![Video {
            name: "a1b2c3.mkv",
            header: mkv(22 * 60, 1920, 1080),
        }],
    )
    .await;
    assert_eq!(refused, []);
    assert_eq!(placed.len(), 1);
}
