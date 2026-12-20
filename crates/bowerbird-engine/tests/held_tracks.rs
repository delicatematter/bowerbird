//! #2565: a held file's record holds every track its headers state, as `title_get` serves
//! it. Videos are Matroska heads built by `bowerbird_files::process::testing`, read from disk by
//! `HeaderReader`.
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
use bowerbird_files::process::testing::{self, Track, Video};
use common::World;
use serde_json::{Value, json};

const GB: u64 = 1_000_000_000;

fn uhd() -> Value {
    json!({"uhd": { "levels": [{ "resolution": "2160p" }], "choose_after": "0s" }})
}

/// A two-hour 4K film at 23.976 frames a second with English 5.1 and a forced subtitle.
fn film() -> Vec<u8> {
    let tracks = [
        Track {
            codec: "A_TRUEHD",
            language: Some("eng"),
            channels: Some(8),
            name: Some("Main"),
            ..Track::default()
        },
        Track {
            subtitles: true,
            codec: "S_HDMV/PGS",
            language: Some("eng"),
            forced: Some(true),
            default: Some(false),
            ..Track::default()
        },
    ];
    testing::matroska_tracks(Video::uhd(), Some(41_708_333), &tracks)
}

fn film_tracks() -> Value {
    json!({
        "audio": [{ "codec": "truehd", "channels": 8, "language": "en", "default": true,
                    "name": "Main" }],
        "subtitles": [{ "format": "pgs", "language": "en", "forced": true, "default": false }],
    })
}

/// The first held file of `title` as `title_get` serves it.
async fn served(world: &World, engine: &Engine, title: &TitleId) -> Value {
    let registry = world.registry_with(&common::profiles(uhd()), engine);
    let context = CallContext {
        caller: Caller::User(UserId::generate()),
    };
    let got = registry
        .call(context, "title_get", json!({ "title_id": title }))
        .await
        .unwrap();
    got["media_files"][0].clone()
}

async fn scan(engine: &Engine) {
    let scanned = engine.scan_library().await.unwrap().unwrap();
    let films = &scanned.media_paths[&MediaPathId::new("films")];
    assert_eq!(films.refused, None, "{scanned:#?}");
}

async fn tick(engine: &Engine) {
    for _ in 0..3 {
        engine.tick().await.unwrap();
    }
}

/// A download Bowerbird places records its tracks as it is placed, before any scan.
///
/// Mutation: the import's `NewMediaFile` given no tracks: `tracks` is null.
#[tokio::test(start_paused = true)]
async fn an_imported_film_serves_its_tracks_through_title_get() {
    let world = World::new();
    let name = "Paper.Lantern.2011.2160p.WEB-DL.H.265-GROUP";
    let release = Release {
        bytes: Some(20 * GB),
        ..common::release_from("tracker", name)
    };
    let plugins = Plugins {
        indexers: common::indexers(vec![("tracker", FakeFeed::finding(vec![release]))]),
        profiles: common::profiles(uhd()),
        container_reader: Arc::new(bowerbird_files::process::HeaderReader),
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
    std::fs::write(&path, film()).unwrap();
    let bytes = taken.bytes.unwrap();
    world.client.complete(
        &ClientDownloadId::new("fake-1"),
        vec![DownloadFile { path, bytes }],
    );
    tick(&engine).await;
    let file = served(&world, &engine, &want.title.id).await;
    let mut tracks = film_tracks();
    tracks["video"] = json!({ "frame_rate": 23976 });
    assert_eq!(file["tracks"], tracks, "{file:#}");
}

/// A record stored before tracks were read, by an earlier build, still reads; the next
/// scan reads its headers again and it gains them.
///
/// Mutation: `fill_read` leaving `tracks` as stored: they stay null after the scan.
#[tokio::test(start_paused = true)]
async fn a_record_written_before_tracks_reads_and_gains_them_at_the_next_scan() {
    let world = World::new();
    let plugins = Plugins {
        profiles: common::profiles(uhd()),
        container_reader: Arc::new(bowerbird_files::process::HeaderReader),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, _) = world
        .matched_film("Paper Lantern", 2011, "uhd", PartState::Missing, Some(120))
        .await;
    let path = world
        .path("films")
        .join("Paper Lantern (2011)/Paper Lantern (2011) WEBDL-2160p.mkv");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, film()).unwrap();
    scan(&engine).await;
    world
        .store
        .call(|c| {
            c.execute(
                "UPDATE media_file SET body = json_set(json_remove(body, '$.tracks'),
                     '$.headers_read.version', 'an earlier build')",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let before = served(&world, &engine, &want.title.id).await;
    assert_eq!(before["tracks"], Value::Null, "{before:#}");
    assert_eq!(before["width"], 3840, "the rest of the record reads");
    scan(&engine).await;
    let after = served(&world, &engine, &want.title.id).await;
    let mut tracks = film_tracks();
    tracks["video"] = json!({ "frame_rate": 23976 });
    assert_eq!(after["tracks"], tracks, "{after:#}");
}

/// The tracks of `bytes`, held as a film's file, as `title_get` serves them after a scan.
async fn scanned_tracks(bytes: Vec<u8>) -> Value {
    let world = World::new();
    let plugins = Plugins {
        profiles: common::profiles(uhd()),
        container_reader: Arc::new(bowerbird_files::process::HeaderReader),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, _) = world
        .matched_film("Paper Lantern", 2011, "uhd", PartState::Missing, Some(120))
        .await;
    let path = world
        .path("films")
        .join("Paper Lantern (2011)/Paper Lantern (2011) Remux-2160p.mkv");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, bytes).unwrap();
    scan(&engine).await;
    served(&world, &engine, &want.title.id).await["tracks"].clone()
}

/// #2625: a scanned remux serves what its first frames state: TrueHD Atmos with its 7.1,
/// and the DTS:X Matroska names only `A_DTS`.
///
/// Mutation: `matroska::read` reading no audio block: TrueHD reads no Atmos, DTS:X reads dts.
#[tokio::test(start_paused = true)]
async fn a_scanned_remux_serves_truehd_atmos_and_dts_x_from_their_first_frames() {
    use testing::audio_frame as frame;
    let tracks = [
        Track {
            codec: "A_TRUEHD",
            channels: Some(8),
            frame: frame::truehd(0b100_1111, true),
            ..Track::default()
        },
        Track {
            codec: "A_DTS",
            channels: Some(8),
            frame: frame::dts(9, Some((8, &[&frame::xll(true)]))),
            ..Track::default()
        },
    ];
    let video = Video {
        hevc: Some(testing::sequence_header::Hevc::pq()),
        ..Video::uhd()
    };
    let tracks = scanned_tracks(testing::matroska_tracks(video, None, &tracks)).await;
    assert_eq!(
        tracks["audio"],
        json!([
            { "codec": "truehd", "channels": 8, "language": "en", "atmos": true,
              "default": true },
            { "codec": "dts_x", "channels": 8, "language": "en", "default": true },
        ]),
        "{tracks:#}"
    );
}

/// #2625: a PGS track named "English (Forced)" whose forced flag is not set reads forced;
/// one named "English SDH" reads hearing impaired.
///
/// Mutation: `kinds_from_names` not called: neither kind is served.
#[tokio::test(start_paused = true)]
async fn a_subtitle_named_english_forced_with_no_forced_flag_reads_forced() {
    let named = |name| Track {
        subtitles: true,
        codec: "S_HDMV/PGS",
        default: Some(false),
        name: Some(name),
        ..Track::default()
    };
    let tracks = [named("English (Forced)"), named("English SDH")];
    let tracks = scanned_tracks(testing::matroska_tracks(Video::uhd(), None, &tracks)).await;
    assert_eq!(
        tracks["subtitles"],
        json!([
            { "format": "pgs", "language": "en", "forced": true, "default": false,
              "name": "English (Forced)" },
            { "format": "pgs", "language": "en", "forced": false, "hearing_impaired": true,
              "default": false, "name": "English SDH" },
        ]),
        "{tracks:#}"
    );
}
