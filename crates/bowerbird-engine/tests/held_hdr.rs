//! #2250: a held file's HDR, as `title_get` serves it. A scan takes it from the file's
//! headers where they say, else from its name; a placed file keeps its Release's, and its
//! name says it. Videos are Matroska and MP4 heads built by `bowerbird_process::testing`
//! and read from disk by `HeaderReader`.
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
use bowerbird_core::id::{MediaPathId, TitleId, UserId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile};
use bowerbird_core::{CallContext, Caller, PartState, Release};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_process::testing::{self, Video};
use common::World;
use serde_json::{Value, json};

const GB: u64 = 1_000_000_000;

fn uhd() -> serde_json::Value {
    json!({"uhd": { "levels": [{ "resolution": "2160p" }], "choose_after": "0s" }})
}

/// Each held file of `title` as `title_get` serves it: its path and HDR.
async fn served(world: &World, engine: &Engine, title: &TitleId) -> Vec<(String, Value)> {
    let registry = world.registry_with(&common::profiles(uhd()), engine);
    let context = CallContext {
        caller: Caller::User(UserId::generate()),
    };
    let got = registry
        .call(
            context,
            "title_get",
            json!({ "title_id": title, "held_or_wanted": true }),
        )
        .await
        .unwrap();
    let mut files: Vec<(String, Value)> = got["media_files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| {
            let path = file["path"].as_str().unwrap();
            let name = path.rsplit('/').next().unwrap().to_owned();
            (name, file["quality"]["hdr"].clone())
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files
}

async fn scan(engine: &Engine) {
    let scanned = engine.scan_library().await.unwrap().unwrap();
    let films = &scanned.media_paths[&MediaPathId::new("films")];
    assert_eq!(films.refused, None, "{scanned:#?}");
}

/// A streaming drama's 4K episodes, some named by an earlier tool with only the source and
/// resolution. Each records the HDR its headers give; where they give none, its name's.
#[tokio::test(start_paused = true)]
async fn a_scan_takes_an_episodes_hdr_from_its_headers_else_from_its_name() {
    let world = World::new();
    let plugins = Plugins {
        profiles: common::profiles(uhd()),
        container_reader: Arc::new(bowerbird_process::HeaderReader),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let episodes = [(1, 1), (1, 2), (1, 3), (1, 4), (1, 5), (1, 6), (1, 7)];
    let want = world
        .matched_show("Copper Kettle", 2024, "uhd", &episodes, Some(50))
        .await;
    let video = |transfer, dolby_vision| Video {
        seconds: 50 * 60,
        transfer,
        dolby_vision,
        ..Video::uhd()
    };
    let files = [
        // Named by an earlier tool; the headers say HDR10.
        (
            "S01E01 WEBDL-2160p.mkv",
            testing::matroska(video(Some(16), None)),
        ),
        // Named the same; Dolby Vision over an HDR10 base, in MP4.
        (
            "S01E02 WEBDL-2160p.mp4",
            testing::mp4(video(Some(16), Some(1))),
        ),
        // Its name has the HDR words; its headers carry no color.
        (
            "S01E03 WEBDL-2160p DV HDR10.mkv",
            testing::matroska(video(None, None)),
        ),
        // A name that says HDR on a picture whose headers say SDR: the headers win.
        (
            "S01E04 WEBDL-2160p HDR.mkv",
            testing::matroska(video(Some(1), None)),
        ),
        // HDR10+ lives in the frames: on a PQ picture the name's word stays.
        (
            "S01E05 WEBDL-2160p HDR10+.mkv",
            testing::matroska(video(Some(16), None)),
        ),
        // Nothing says: unknown, never guessed.
        (
            "S01E06 WEBDL-2160p.mkv",
            testing::matroska(video(None, None)),
        ),
        // Dolby Vision muxed before Matroska's mapping: only the frames carry it, the
        // headers say PQ. The name's DV stays.
        (
            "S01E07 WEBDL-2160p DV.mkv",
            testing::matroska(video(Some(16), None)),
        ),
    ];
    for (name, bytes) in &files {
        let path = world.path("films").join(format!(
            "Copper Kettle (2024)/Season 01/Copper Kettle - {name}"
        ));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
    }
    scan(&engine).await;
    let want_served = [
        ("S01E01 WEBDL-2160p.mkv", json!("hdr10")),
        ("S01E02 WEBDL-2160p.mp4", json!("dolby_vision_hdr10")),
        (
            "S01E03 WEBDL-2160p DV HDR10.mkv",
            json!("dolby_vision_hdr10"),
        ),
        ("S01E04 WEBDL-2160p HDR.mkv", Value::Null),
        ("S01E05 WEBDL-2160p HDR10+.mkv", json!("hdr10_plus")),
        ("S01E06 WEBDL-2160p.mkv", Value::Null),
        ("S01E07 WEBDL-2160p DV.mkv", json!("dolby_vision_hdr10")),
    ]
    .map(|(name, hdr)| (format!("Copper Kettle - {name}"), hdr));
    assert_eq!(served(&world, &engine, &want.title.id).await, want_served);
    // A later scan reads none of them again and changes nothing.
    scan(&engine).await;
    assert_eq!(served(&world, &engine, &want.title.id).await, want_served);
}

/// #2267: episodes held before scans read HDR, named with none, gain their headers' HDR at
/// the next scan.
#[tokio::test(start_paused = true)]
async fn episodes_held_before_scans_read_hdr_gain_it_at_the_next_scan() {
    let world = World::new();
    let plugins = Plugins {
        profiles: common::profiles(uhd()),
        container_reader: Arc::new(bowerbird_process::HeaderReader),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let want = world
        .matched_show("Copper Kettle", 2024, "uhd", &[(1, 1), (1, 2)], Some(50))
        .await;
    let video = |transfer, dolby_vision| Video {
        seconds: 50 * 60,
        transfer,
        dolby_vision,
        ..Video::uhd()
    };
    let files = [
        (
            "S01E01 WEBDL-2160p.mkv",
            testing::matroska(video(Some(16), None)),
        ),
        (
            "S01E02 WEBDL-2160p.mp4",
            testing::mp4(video(Some(16), Some(1))),
        ),
    ];
    for (name, bytes) in &files {
        let path = world.path("films").join(format!(
            "Copper Kettle (2024)/Season 01/Copper Kettle - {name}"
        ));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
    }
    scan(&engine).await;
    // As held before #2250: a Header, the name's HDR, no mark of an HDR read.
    world
        .store
        .call(|c| {
            c.execute(
                "UPDATE media_file SET body = json_remove(body, '$.headers_read', '$.quality.hdr')",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let names = |hdr: [Value; 2]| {
        let names = ["S01E01 WEBDL-2160p.mkv", "S01E02 WEBDL-2160p.mp4"];
        let named = names.map(|name| format!("Copper Kettle - {name}"));
        named.into_iter().zip(hdr).collect::<Vec<_>>()
    };
    let before = names([Value::Null, Value::Null]);
    assert_eq!(served(&world, &engine, &want.title.id).await, before);
    scan(&engine).await;
    let after = names([json!("hdr10"), json!("dolby_vision_hdr10")]);
    assert_eq!(served(&world, &engine, &want.title.id).await, after);
}

/// A film taken as a Dolby Vision web Release, whose headers carry no color: it is placed
/// under a name that says DV, records Dolby Vision, and still does after a scan.
#[tokio::test(start_paused = true)]
async fn a_placed_dolby_vision_release_keeps_dolby_vision_in_its_name_and_record() {
    let world = World::new();
    let name = "Paper.Lantern.2011.2160p.WEB-DL.DV.H.265-GROUP";
    let release = Release {
        bytes: Some(20 * GB),
        ..common::release_from("tracker", name)
    };
    let plugins = Plugins {
        indexers: common::indexers(vec![("tracker", FakeFeed::finding(vec![release]))]),
        profiles: common::profiles(uhd()),
        container_reader: Arc::new(bowerbird_process::HeaderReader),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, _) = world
        .matched_film("Paper Lantern", 2011, "uhd", PartState::Missing, Some(120))
        .await;
    engine.search(want.id).await.unwrap();
    tick(&engine).await;
    let taken = world.client.added()[0].clone();
    let path = world
        .path("downloads")
        .join(&taken.name)
        .join(format!("{}.mkv", taken.name));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, testing::matroska(Video::uhd())).unwrap();
    let bytes = taken.bytes.unwrap();
    world.client.complete(
        &ClientDownloadId::new("fake-1"),
        vec![DownloadFile { path, bytes }],
    );
    tick(&engine).await;
    let placed = vec![(
        "Paper Lantern (2011) [WEBDL-2160p][DV].mkv".to_owned(),
        json!("dolby_vision"),
    )];
    assert_eq!(served(&world, &engine, &want.title.id).await, placed);
    scan(&engine).await;
    assert_eq!(served(&world, &engine, &want.title.id).await, placed);
}

async fn tick(engine: &Engine) {
    for _ in 0..3 {
        engine.tick().await.unwrap();
    }
}
