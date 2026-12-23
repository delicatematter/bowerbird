//! #2250: a held file's HDR, as `title_get` serves it. A scan takes it from the file's
//! headers where they say, else from its name; a placed file keeps its Release's, and its
//! name says it. Videos are Matroska and MP4 heads built by `bowerbird_files::process::testing`
//! and read from disk by `HeaderReader`.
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
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile, Parser as _, Unchecked};
use bowerbird_core::{LibraryPath, PartState, Release};
use bowerbird_files::process::testing::{self, FrameColor, Video, sequence_header::Hevc};
use bowerbird_library::media_file::{self, NewMediaFile};
use bowerbird_profiles::parser::FilmParser;
use bowerbird_wants::want;
use common::{Rig, World, levels, release_gb};
use serde_json::{Value, json};

/// 2160p wanted, its Tracker finding `found`, files read with `HeaderReader`.
fn rig(found: Vec<Release>) -> Rig {
    let profile = json!({ "uhd": levels(&["2160p"]) });
    Rig::with(World::new(), profile, |plugins| {
        plugins.indexers = common::indexers(vec![("tracker", FakeFeed::finding(found))]);
        plugins.container_reader = Arc::new(bowerbird_files::process::HeaderReader);
    })
}

/// Each held file of `title` as `title_get` serves it.
async fn held(rig: &Rig, title: &TitleId) -> Vec<Value> {
    let input = json!({ "title_id": title, "held_or_wanted": true });
    let got = rig.call("title_get", input).await;
    got["media_files"].as_array().unwrap().clone()
}

/// Each held file's name and HDR, by name.
async fn served(rig: &Rig, title: &TitleId) -> Vec<(String, Value)> {
    let mut files: Vec<(String, Value)> = (held(rig, title).await.iter())
        .map(|file| {
            let path = file["path"].as_str().unwrap();
            let name = path.rsplit('/').next().unwrap().to_owned();
            (name, file["quality"]["hdr"].clone())
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files
}

/// Writes an episode of Copper Kettle, named `S01E01 ...`.
fn write_episode(rig: &Rig, name: &str, bytes: &[u8]) {
    let folder = rig.path("films/Copper Kettle (2024)/Season 01");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(format!("Copper Kettle - {name}")), bytes).unwrap();
}

async fn scan(rig: &Rig) {
    let scanned = rig.engine.scan_library().await.unwrap().unwrap();
    let films = &scanned.media_paths[&MediaPathId::new("films")];
    assert_eq!(films.refused, None, "{scanned:#?}");
}

/// Fifty minutes of 4K whose headers state `transfer` and `dolby_vision`.
fn video(transfer: Option<u16>, dolby_vision: Option<u8>) -> Video {
    Video {
        seconds: 50 * 60,
        transfer,
        dolby_vision,
        ..Video::uhd()
    }
}

/// [`video`] with the sequence header `hevc` and the first frame's color.
fn framed(video: Video, hevc: Hevc, frame: FrameColor) -> Video {
    Video {
        hevc: Some(hevc),
        frame,
        ..video
    }
}

/// A 10-bit sequence header stating no transfer.
fn unstated() -> Hevc {
    Hevc {
        transfer: None,
        ..Hevc::pq()
    }
}

/// A streaming drama's 4K episodes, some named by an earlier tool with only the source and
/// resolution. Each records the HDR its headers or its first frame (#2410) give; where they
/// give none, its name's.
#[tokio::test(start_paused = true)]
async fn a_scan_takes_an_episodes_hdr_from_its_headers_and_first_frame_else_from_its_name() {
    use testing::{matroska, mp4};

    let rig = rig(Vec::new());
    let episodes: Vec<_> = (1..=13).map(|number| (1, number)).collect();
    let want = rig
        .matched_show("Copper Kettle", 2024, "uhd", &episodes, Some(50))
        .await;
    let hlg_over_bt2020 = Hevc {
        transfer: Some(14),
        ..Hevc::pq()
    };
    let nothing = FrameColor::default();
    let plus = FrameColor {
        hdr10_plus: true,
        ..nothing
    };
    let hlg = FrameColor {
        alternative_transfer: Some(18),
        ..nothing
    };
    let dolby_vision = FrameColor {
        dolby_vision: true,
        ..nothing
    };
    let files = [
        // Named by an earlier tool; the headers say HDR10.
        (
            "S01E01 WEBDL-2160p.mkv",
            matroska(video(Some(16), None)),
            json!("hdr10"),
        ),
        // Named the same; Dolby Vision over an HDR10 base, in MP4.
        (
            "S01E02 WEBDL-2160p.mp4",
            mp4(video(Some(16), Some(1))),
            json!("dolby_vision_hdr10"),
        ),
        // Its name has the HDR words; its headers carry no color.
        (
            "S01E03 WEBDL-2160p DV HDR10.mkv",
            matroska(video(None, None)),
            json!("dolby_vision_hdr10"),
        ),
        // A name that says HDR on a picture whose headers say SDR: the headers win.
        (
            "S01E04 WEBDL-2160p HDR.mkv",
            matroska(video(Some(1), None)),
            Value::Null,
        ),
        // HDR10+ lives in the frames: on a PQ picture the name's word stays.
        (
            "S01E05 WEBDL-2160p HDR10+.mkv",
            matroska(video(Some(16), None)),
            json!("hdr10_plus"),
        ),
        // Nothing says: unknown, never guessed.
        (
            "S01E06 WEBDL-2160p.mkv",
            matroska(video(None, None)),
            Value::Null,
        ),
        // Dolby Vision muxed before Matroska's mapping: only the frames carry it, the
        // headers say PQ. The name's DV stays.
        (
            "S01E07 WEBDL-2160p DV.mkv",
            matroska(video(Some(16), None)),
            json!("dolby_vision_hdr10"),
        ),
        // The first frame's signal wins over the name.
        (
            "S01E08 WEBDL-2160p.mkv",
            matroska(framed(video(Some(16), Some(1)), Hevc::pq(), plus)),
            json!("dolby_vision_hdr10_plus"),
        ),
        (
            "S01E09 WEBDL-2160p HDR10.mkv",
            matroska(framed(video(Some(16), None), Hevc::pq(), plus)),
            json!("hdr10_plus"),
        ),
        (
            "S01E10 WEBDL-2160p.mkv",
            matroska(framed(video(Some(14), None), hlg_over_bt2020, hlg)),
            json!("hlg"),
        ),
        (
            "S01E11 WEBDL-2160p.mp4",
            mp4(framed(video(None, None), unstated(), dolby_vision)),
            json!("dolby_vision"),
        ),
        // The first frame shows none: the name's HDR10+ and Dolby Vision stay.
        (
            "S01E12 WEBDL-2160p HDR10+.mkv",
            matroska(framed(video(Some(16), None), Hevc::pq(), nothing)),
            json!("hdr10_plus"),
        ),
        (
            "S01E13 WEBDL-2160p DV.mp4",
            mp4(framed(video(Some(16), None), Hevc::pq(), nothing)),
            json!("dolby_vision_hdr10"),
        ),
    ];
    for (name, bytes, _) in &files {
        write_episode(&rig, name, bytes);
    }
    let read = files.map(|(name, _, hdr)| (format!("Copper Kettle - {name}"), hdr));
    scan(&rig).await;
    assert_eq!(served(&rig, &want.title.id).await, read, "scanned");
    // A later scan reads none of them again.
    scan(&rig).await;
    assert_eq!(served(&rig, &want.title.id).await, read, "scanned again");

    // #2267: the first two as held before scans read HDR: a Header, the name's HDR, no mark
    // of an HDR read.
    rig.store
        .call(|c| {
            c.execute(
                "UPDATE media_file SET body = json_remove(body, '$.headers_read', '$.quality.hdr')
                 WHERE path LIKE '%S01E01 %' OR path LIKE '%S01E02 %'",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let before = served(&rig, &want.title.id).await;
    let hdr = [&before[0].1, &before[1].1];
    assert_eq!(hdr, [&Value::Null; 2], "held before HDR was read");
    scan(&rig).await;
    let after = served(&rig, &want.title.id).await;
    assert_eq!(after, read, "held before HDR was read, scanned");
}

/// A film taken as a Dolby Vision web Release, whose headers carry no color: it is placed
/// under a name that says DV, records Dolby Vision, and still does after a scan.
#[tokio::test(start_paused = true)]
async fn a_placed_dolby_vision_release_keeps_dolby_vision_in_its_name_and_record() {
    let release = release_gb("Paper.Lantern.2011.2160p.WEB-DL.DV.H.265-GROUP", 20);
    let rig = rig(vec![release]);
    let (want, _) = rig
        .matched_film("Paper Lantern", 2011, "uhd", PartState::Missing, Some(120))
        .await;
    rig.engine.search(want.id).await.unwrap();
    rig.tick().await;
    let taken = rig.client.added()[0].clone();
    let path = rig
        .path("downloads")
        .join(&taken.name)
        .join(format!("{}.mkv", taken.name));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let sound = testing::Track {
        codec: "A_EAC3",
        ..testing::Track::default()
    };
    let film = testing::matroska_tracks(Video::uhd(), None, &[sound]);
    std::fs::write(&path, film).unwrap();
    let bytes = taken.bytes.unwrap();
    rig.client.complete(
        &ClientDownloadId::new("fake-1"),
        vec![DownloadFile { path, bytes }],
    );
    rig.tick().await;
    let placed = vec![(
        "Paper Lantern (2011) [WEBDL-2160p][DV].mkv".to_owned(),
        json!("dolby_vision"),
    )];
    assert_eq!(served(&rig, &want.title.id).await, placed, "placed");
    scan(&rig).await;
    assert_eq!(served(&rig, &want.title.id).await, placed, "scanned");
}
/// The one held episode `S01E01 {named}.mkv` of `bytes`, as `title_get` serves it after a
/// scan. With `stored_before`, that scan's record is then left as stored before #2408 and
/// scanned again.
async fn scanned(named: &str, bytes: Vec<u8>, stored_before: bool) -> Value {
    let rig = rig(Vec::new());
    let want = rig
        .matched_show("Copper Kettle", 2024, "uhd", &[(1, 1)], Some(50))
        .await;
    write_episode(&rig, &format!("S01E01 {named}.mkv"), &bytes);
    scan(&rig).await;
    if stored_before {
        rig.store
            .call(|c| {
                c.execute(
                    "UPDATE media_file SET body = json_remove(body, '$.headers_read.color_stated')",
                    [],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        scan(&rig).await;
    }
    held(&rig, &want.title.id).await.remove(0)
}

/// #2408: headers read that state no color fact prove nothing: the name's HDR word stands (8.1),
/// and with none the file's HDR is not known, never SDR. `hdr_unread` says which.
#[tokio::test(start_paused = true)]
async fn headers_that_state_a_color_prove_hdr_and_silent_ones_leave_the_name() {
    use testing::{cut_short_matroska, matroska};

    let silent = || matroska(video(None, None));
    let bt_709 = || matroska(video(Some(1), None));
    // #2625: the container, sequence header and first frame of 10-bit HEVC state no color.
    let silent_10_bit = || matroska(framed(video(None, None), unstated(), FrameColor::default()));
    // #2494: a file that never finished still states the Dolby Vision record at its start (no
    // compatible base, as profile 5 writes).
    let cut_short = cut_short_matroska(matroska(video(None, Some(0))));
    let (plain, hdr10) = ("WEBDL-2160p", "WEBDL-2160p HDR10");
    for (case, named, bytes, stored_before, hdr, unread, unchecked) in [
        ("silent", plain, silent(), false, None, true, None),
        ("silent", hdr10, silent(), false, Some("hdr10"), false, None),
        ("BT.709, not HDR", plain, bt_709(), false, None, false, None),
        // Read before `color_stated` was stored: read again at the next scan.
        ("stored before", plain, bt_709(), true, None, false, None),
        // A player shows it as SDR.
        ("10-bit", plain, silent_10_bit(), false, None, false, None),
        (
            "10-bit",
            hdr10,
            silent_10_bit(),
            false,
            Some("hdr10"),
            false,
            None,
        ),
        (
            "cut short",
            plain,
            cut_short,
            false,
            Some("dolby_vision"),
            false,
            Some("cut_short"),
        ),
    ] {
        let file = scanned(named, bytes, stored_before).await;
        let case = format!("{case}, {named}: {file:#}");
        assert_eq!(file["quality"]["hdr"], json!(hdr), "{case}");
        assert_eq!(file["hdr_unread"], json!(unread), "{case}");
        assert_eq!(file["unchecked"], json!(unchecked), "{case}");
    }
}

/// #2583: a UHD disc's stream placed on its size alone, its name silent on HDR, holds HDR10
/// from its source until a scan reads its headers. Headers stating BT.709 then make it SDR:
/// a read Verify never made does not leave the Release's reading standing. A Matroska head
/// stands in for the stream.
#[tokio::test(start_paused = true)]
async fn a_placed_disc_stream_takes_its_headers_hdr_at_the_first_scan_that_reads_them() {
    let rig = rig(Vec::new());
    let (want, part_id) = rig
        .matched_film("Glass Orchard", 2019, "uhd", PartState::Missing, Some(120))
        .await;
    let relative = "Glass Orchard (2019)/Glass Orchard (2019) [Bluray-2160p].mkv";
    let video = Video {
        transfer: Some(1),
        ..Video::uhd()
    };
    let bytes = testing::matroska(video);
    let path = rig.path("films").join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, &bytes).unwrap();
    let release = common::release_from("fake", "Glass.Orchard.2019.COMPLETE.UHD.BLURAY-GRP");
    let size = u64::try_from(bytes.len()).unwrap();
    rig.store
        .call(move |c| {
            want::set_part_state(c, &part_id, PartState::Available)?;
            let file = NewMediaFile {
                quality: FilmParser.parse_release(&release).quality,
                unchecked: Some(Unchecked::Disc),
                ..NewMediaFile::new(
                    part_id,
                    MediaPathId::new("films"),
                    LibraryPath::new(relative),
                    size,
                )
            };
            media_file::record_placed(c, &file, &release)?;
            Ok(())
        })
        .await
        .unwrap();
    let hdr = async || served(&rig, &want.title.id).await[0].1.clone();
    assert_eq!(hdr().await, json!("hdr10"), "placed");
    scan(&rig).await;
    assert_eq!(hdr().await, Value::Null, "scanned");
}
