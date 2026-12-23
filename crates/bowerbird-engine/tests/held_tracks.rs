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

use crate::common;

use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{MediaPathId, TitleId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile};
use bowerbird_core::{PartState, Release};
use bowerbird_files::process::testing::{self, Track, Video};
use common::{Rig, World, levels, release_gb};
use serde_json::{Value, json};

/// Paper Lantern (2011) wanted at 2160p, its Tracker finding `found`, files read with
/// `HeaderReader`.
async fn film_wanted(found: Vec<Release>) -> (Rig, TitleId) {
    let profile = json!({ "uhd": levels(&["2160p"]) });
    let rig = Rig::with(World::new(), profile, |plugins| {
        plugins.indexers = common::indexers(vec![("tracker", FakeFeed::finding(found))]);
        plugins.container_reader = Arc::new(bowerbird_files::process::HeaderReader);
    });
    let (want, _) = rig
        .matched_film("Paper Lantern", 2011, "uhd", PartState::Missing, Some(120))
        .await;
    (rig, want.title.id)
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
        "video": { "frame_rate": 23976 },
        "audio": [{ "codec": "truehd", "channels": 8, "language": "en", "default": true,
                    "name": "Main" }],
        "subtitles": [{ "format": "pgs", "language": "en", "forced": true, "default": false }],
    })
}

/// The first held file of `title` as `title_get` serves it.
async fn served(rig: &Rig, title: &TitleId) -> Value {
    let got = rig.call("title_get", json!({ "title_id": title })).await;
    got["media_files"][0].clone()
}

/// `bytes` held as the film's file, and scanned.
async fn hold(rig: &Rig, bytes: Vec<u8>) {
    let folder = rig.path("films/Paper Lantern (2011)");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("Paper Lantern (2011) Remux-2160p.mkv"), bytes).unwrap();
    scan(rig).await;
}

async fn scan(rig: &Rig) {
    let scanned = rig.engine.scan_library().await.unwrap().unwrap();
    let films = &scanned.media_paths[&MediaPathId::new("films")];
    assert_eq!(films.refused, None, "{scanned:#?}");
}

/// A download Bowerbird places records its tracks as it is placed, before any scan.
#[tokio::test(start_paused = true)]
async fn an_imported_film_serves_its_tracks_through_title_get() {
    let release = release_gb("Paper.Lantern.2011.2160p.WEB-DL.H.265-GROUP", 20);
    let (rig, title) = film_wanted(vec![release]).await;
    rig.engine.search_title(title.clone()).await.unwrap();
    rig.tick().await;
    let taken = rig.client.added()[0].clone();
    let path = rig
        .path("downloads")
        .join(&taken.name)
        .join(format!("{}.mkv", taken.name));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, film()).unwrap();
    let bytes = taken.bytes.unwrap();
    rig.client.complete(
        &ClientDownloadId::new("fake-1"),
        vec![DownloadFile { path, bytes }],
    );
    rig.tick().await;
    let file = served(&rig, &title).await;
    assert_eq!(file["tracks"], film_tracks(), "{file:#}");
}

/// A record stored before tracks were read, by an earlier build, still reads; the next
/// scan reads its headers again and it gains them.
#[tokio::test(start_paused = true)]
async fn a_record_written_before_tracks_reads_and_gains_them_at_the_next_scan() {
    let (rig, title) = film_wanted(Vec::new()).await;
    hold(&rig, film()).await;
    rig.store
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
    let before = served(&rig, &title).await;
    assert_eq!(before["tracks"], Value::Null, "{before:#}");
    assert_eq!(before["width"], 3840, "the rest of the record reads");
    scan(&rig).await;
    let after = served(&rig, &title).await;
    assert_eq!(after["tracks"], film_tracks(), "{after:#}");
}

/// #2625: a scanned remux serves what its first frames state: TrueHD Atmos with its 7.1,
/// and the DTS:X Matroska names only `A_DTS`. A PGS track named "English (Forced)" whose
/// forced flag is not set reads forced; one named "English SDH" reads hearing impaired.
#[tokio::test(start_paused = true)]
async fn a_scanned_remux_serves_its_tracks_by_their_first_frames_and_names() {
    use testing::audio_frame as frame;
    let named = |name| Track {
        subtitles: true,
        codec: "S_HDMV/PGS",
        default: Some(false),
        name: Some(name),
        ..Track::default()
    };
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
        named("English (Forced)"),
        named("English SDH"),
    ];
    let video = Video {
        hevc: Some(testing::sequence_header::Hevc::pq()),
        ..Video::uhd()
    };
    let (rig, title) = film_wanted(Vec::new()).await;
    hold(&rig, testing::matroska_tracks(video, None, &tracks)).await;
    let tracks = served(&rig, &title).await["tracks"].clone();
    assert_eq!(
        tracks["audio"],
        json!([
            { "codec": "truehd", "channels": 8, "language": "en", "atmos": true,
              "default": true },
            { "codec": "dts_x", "channels": 8, "language": "en", "default": true },
        ]),
        "{tracks:#}"
    );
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
