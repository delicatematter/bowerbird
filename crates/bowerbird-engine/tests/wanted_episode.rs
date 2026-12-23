//! Before placing, a downloaded video must plausibly be the wanted episode (#1014): no
//! sample, named for it, and meeting a Level over its real running time. Each wrong file
//! is refused and the next Release tried. Videos are real Matroska headers read by
//! `HeaderReader`.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::{ProfileId, WantId};
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFile, PartMetadata, ReleaseDates, TitleMetadata,
};
use bowerbird_core::{ExternalIds, Kind, Release, Scope};
use bowerbird_wants::want::{self, NewWant};
use common::{Rig, World, levels};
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
        ..TitleMetadata::new(Kind::Show, "Quiet Acre", Some(2024))
    };
    let rig = Rig::with(world, json!({ "hd": levels }), |plugins| {
        plugins.metadata_source = Arc::new(FakeMetadataSource {
            titles: vec![metadata],
        });
        plugins.indexers = common::indexers(vec![("tracker", FakeFeed::finding(releases))]);
        plugins.container_reader = Arc::new(bowerbird_files::process::HeaderReader);
    });
    let want_id = add_want(&rig).await;
    rig.engine.pace_at(common::now()).await;
    rig.tick().await;
    rig.engine.search(want_id).await.unwrap();
    for (index, video) in videos.iter().enumerate() {
        rig.tick().await;
        let added = rig.client.added();
        let Some(taken) = added.get(index) else {
            break;
        };
        let path = rig.path("downloads").join(&taken.name).join(video.name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &video.header).unwrap();
        let id = ClientDownloadId::new(format!("fake-{}", index + 1));
        let bytes = taken.bytes.unwrap();
        rig.client.complete(&id, vec![DownloadFile { path, bytes }]);
        rig.tick().await;
    }
    let refused = rig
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
    let placed = rig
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

fn any() -> Value {
    levels(&["1080p", "720p"])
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

/// #1783: a source may list the show's usual time for an episode of a show of shorts. A name
/// that says nothing is no other episode's.
#[tokio::test]
async fn a_right_episode_is_placed_though_under_half_its_listed_time_or_unnamed() {
    const NAMED: &str = "Quiet.Acre.S01E03.1080p.WEB-DL-A.mkv";
    for (mb, minutes, name) in [(600, 21, NAMED), (300, 7, NAMED), (600, 22, "a1b2c3.mkv")] {
        let (refused, placed) = run(
            any(),
            vec![release("Quiet.Acre.S01E03.1080p.WEB-DL-A", mb * MB)],
            vec![Video {
                name,
                header: mkv(minutes * 60, 1920, 1080),
            }],
        )
        .await;
        assert_eq!(refused, [], "{name}, {minutes} minutes");
        assert_eq!(
            placed,
            ["Quiet Acre (2024)/Season 01/Quiet Acre - S01E03 [WEBDL-1080p].mkv"],
            "{name}, {minutes} minutes"
        );
    }
}

#[tokio::test]
async fn a_sample_another_episode_or_show_or_one_under_its_levels_size_is_refused() {
    let sized = json!({ "levels": [
        { "resolution": "1080p", "min": "1.5GB/h" },
        { "resolution": "720p" },
    ]});
    for (levels, name, minutes, cause, reason) in [
        (
            any(),
            "quiet.acre.mkv",
            2,
            "sample",
            "sample · runs 2 mins · shortest 3 mins",
        ),
        (
            any(),
            "Quiet.Acre.S01E04.1080p.WEB-DL-A.mkv",
            22,
            "wrong_video",
            "names S01E04, not S01E03",
        ),
        (
            any(),
            "Loud.Meadow.S01E03.1080p.WEB-DL-A.mkv",
            22,
            "wrong_video",
            "names the show \"Loud Meadow\", not \"Quiet Acre\"",
        ),
        // 600MB over the 22 minutes Decide measured is 1.64GB/h, above 1080p's floor; over the
        // 44 minutes the file runs it is 818MB/h.
        (
            sized,
            "Quiet.Acre.S01E03.1080p.WEB-DL-A.mkv",
            44,
            "verify",
            "44 mins, 1920x1080: WEB-DL 1080p, 600MB meets no Level of hd: 818MB/h, min 1.5GB/h",
        ),
    ] {
        let header = mkv(minutes * 60, 1920, 1080);
        assert_eq!(
            refused_then_placed(levels, Video { name, header }).await,
            (cause.to_owned(), format!("{name}: {reason}"))
        );
    }
}
