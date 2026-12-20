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
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile, Parser as _, Unchecked};
use bowerbird_core::{CallContext, Caller, LibraryPath, PartState, Release, Revision};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_library::media_file::{self, Header, NewMediaFile};
use bowerbird_parser::FilmParser;
use bowerbird_process::testing::{self, Video};
use bowerbird_wants::want;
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

/// #2410: a signal in the first frame wins over the name; where the frame shows none, the
/// name's HDR10+ and Dolby Vision stay.
#[tokio::test(start_paused = true)]
async fn a_scan_takes_the_first_frames_hdr_and_keeps_the_names_where_it_shows_none() {
    use testing::FrameColor;
    use testing::sequence_header::Hevc;

    let world = World::new();
    let plugins = Plugins {
        profiles: common::profiles(uhd()),
        container_reader: Arc::new(bowerbird_process::HeaderReader),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let episodes = [(1, 1), (1, 2), (1, 3), (1, 4), (1, 5), (1, 6)];
    let want = world
        .matched_show("Copper Kettle", 2024, "uhd", &episodes, Some(50))
        .await;
    let video = |transfer, sps: Hevc, dolby_vision, frame| Video {
        seconds: 50 * 60,
        transfer,
        dolby_vision,
        hevc: Some(sps),
        frame,
        ..Video::uhd()
    };
    let hlg_over_bt2020 = Hevc {
        transfer: Some(14),
        ..Hevc::pq()
    };
    let unstated = Hevc {
        transfer: None,
        ..Hevc::pq()
    };
    let plus = FrameColor {
        hdr10_plus: true,
        ..FrameColor::default()
    };
    let nothing = FrameColor::default();
    let files = [
        (
            "S01E01 WEBDL-2160p.mkv",
            testing::matroska(video(Some(16), Hevc::pq(), Some(1), plus)),
        ),
        (
            "S01E02 WEBDL-2160p HDR10.mkv",
            testing::matroska(video(Some(16), Hevc::pq(), None, plus)),
        ),
        (
            "S01E03 WEBDL-2160p.mkv",
            testing::matroska(video(
                Some(14),
                hlg_over_bt2020,
                None,
                FrameColor {
                    alternative_transfer: Some(18),
                    ..nothing
                },
            )),
        ),
        (
            "S01E04 WEBDL-2160p.mp4",
            testing::mp4(video(
                None,
                unstated,
                None,
                FrameColor {
                    dolby_vision: true,
                    ..nothing
                },
            )),
        ),
        (
            "S01E05 WEBDL-2160p HDR10+.mkv",
            testing::matroska(video(Some(16), Hevc::pq(), None, nothing)),
        ),
        (
            "S01E06 WEBDL-2160p DV.mp4",
            testing::mp4(video(Some(16), Hevc::pq(), None, nothing)),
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
        ("S01E01 WEBDL-2160p.mkv", json!("dolby_vision_hdr10_plus")),
        ("S01E02 WEBDL-2160p HDR10.mkv", json!("hdr10_plus")),
        ("S01E03 WEBDL-2160p.mkv", json!("hlg")),
        ("S01E04 WEBDL-2160p.mp4", json!("dolby_vision")),
        ("S01E05 WEBDL-2160p HDR10+.mkv", json!("hdr10_plus")),
        ("S01E06 WEBDL-2160p DV.mp4", json!("dolby_vision_hdr10")),
    ]
    .map(|(name, hdr)| (format!("Copper Kettle - {name}"), hdr));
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
    let sound = testing::Track {
        codec: "A_EAC3",
        ..testing::Track::default()
    };
    let film = testing::matroska_tracks(Video::uhd(), None, &[sound]);
    std::fs::write(&path, film).unwrap();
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

/// #2408: one held episode named `S01E01 {named}.mkv` whose Matroska headers state
/// `transfer`, after a scan: its HDR and `hdr_unread` as `title_get` serves them. With
/// `stored_before`, that scan's record is then left as stored before #2408 and scanned
/// again.
async fn scanned_reading(
    named: &str,
    transfer: Option<u16>,
    stored_before: bool,
) -> (Value, Value) {
    let video = Video {
        seconds: 50 * 60,
        transfer,
        ..Video::uhd()
    };
    let file = scanned(named, testing::matroska(video), stored_before).await;
    (file["quality"]["hdr"].clone(), file["hdr_unread"].clone())
}

/// The one held episode `S01E01 {named}.mkv` of `bytes`, as `title_get` serves it after a
/// scan, read again as `scanned_reading` says.
async fn scanned(named: &str, bytes: Vec<u8>, stored_before: bool) -> Value {
    let world = World::new();
    let plugins = Plugins {
        profiles: common::profiles(uhd()),
        container_reader: Arc::new(bowerbird_process::HeaderReader),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let want = world
        .matched_show("Copper Kettle", 2024, "uhd", &[(1, 1)], Some(50))
        .await;
    let path = world.path("films").join(format!(
        "Copper Kettle (2024)/Season 01/Copper Kettle - S01E01 {named}.mkv"
    ));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, bytes).unwrap();
    scan(&engine).await;
    if stored_before {
        world
            .store
            .call(|c| {
                c.execute(
                    "UPDATE media_file SET body = json_remove(body, '$.headers_read.color_stated')",
                    [],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        scan(&engine).await;
    }
    let registry = world.registry_with(&common::profiles(uhd()), &engine);
    let context = CallContext {
        caller: Caller::User(UserId::generate()),
    };
    let got = registry
        .call(
            context,
            "title_get",
            json!({ "title_id": want.title.id, "held_or_wanted": true }),
        )
        .await
        .unwrap();
    got["media_files"][0].clone()
}

/// #2494: a held file that never finished still states the Dolby Vision record at its start
/// (no compatible base, as profile 5 writes): it reads Dolby Vision, and cut short.
///
/// Mutation: `fill_read` taking no color from a cut-short read: reads not known.
#[tokio::test(start_paused = true)]
async fn a_cut_short_file_reads_the_dolby_vision_its_record_states() {
    let video = Video {
        seconds: 50 * 60,
        dolby_vision: Some(0),
        ..Video::uhd()
    };
    let bytes = testing::cut_short_matroska(testing::matroska(video));
    let file = scanned("WEBDL-2160p", bytes, false).await;
    assert_eq!(file["quality"]["hdr"], json!("dolby_vision"));
    assert_eq!(file["hdr_unread"], json!(false));
    assert_eq!(file["unchecked"], json!("cut_short"));
}

/// #2408: headers read that state no color fact prove nothing; with no HDR word in the name
/// the file's HDR is not known, never SDR.
///
/// Mutation: `fill_read` setting `color_stated` on every read that works: reads SDR.
#[tokio::test(start_paused = true)]
async fn headers_stating_no_color_and_a_name_with_no_hdr_word_read_not_known() {
    let reading = scanned_reading("WEBDL-2160p", None, false).await;
    assert_eq!(reading, (Value::Null, json!(true)));
}

/// #2408: the same headers leave the name's HDR word standing.
///
/// Mutation: `fill_read` reading no stated color as not HDR: reads null, not hdr10.
#[tokio::test(start_paused = true)]
async fn headers_stating_no_color_leave_the_names_hdr_word() {
    let reading = scanned_reading("WEBDL-2160p HDR10", None, false).await;
    assert_eq!(reading, (json!("hdr10"), json!(false)));
}

/// #2408: a stated transfer that is not an HDR one (BT.709) proves the file is not HDR.
///
/// Mutation: `fill_read` never setting `color_stated`: reads not known.
#[tokio::test(start_paused = true)]
async fn a_stated_transfer_that_is_not_hdr_reads_not_hdr() {
    let reading = scanned_reading("WEBDL-2160p", Some(1), false).await;
    assert_eq!(reading, (Value::Null, json!(false)));
}

/// #2625: a 10-bit HEVC Matroska file whose container, sequence header and first frame
/// state no color is not HDR.
/// builder's caution); a player shows it as SDR.
///
/// Mutation: `color` without the silence rule: reads not known.
#[tokio::test(start_paused = true)]
async fn a_fully_read_10_bit_file_stating_no_color_reads_not_hdr() {
    let file = scanned("WEBDL-2160p", testing::matroska(silent_10_bit()), false).await;
    assert_eq!(file["quality"]["hdr"], Value::Null);
    assert_eq!(file["hdr_unread"], json!(false));
}

/// #2625: the same file named with `HDR10` keeps HDR10: a name's HDR word stands over
/// silent headers (8.1).
///
/// Mutation: `Color::over` taking a silent read as a stated one: reads null.
#[tokio::test(start_paused = true)]
async fn a_fully_read_10_bit_file_stating_no_color_keeps_its_names_hdr10() {
    let file = scanned(
        "WEBDL-2160p HDR10",
        testing::matroska(silent_10_bit()),
        false,
    )
    .await;
    assert_eq!(file["quality"]["hdr"], json!("hdr10"));
    assert_eq!(file["hdr_unread"], json!(false));
}

/// An episode's 10-bit HEVC whose record and first frame state no color.
fn silent_10_bit() -> Video {
    Video {
        seconds: 50 * 60,
        hevc: Some(testing::sequence_header::Hevc {
            transfer: None,
            ..testing::sequence_header::Hevc::pq()
        }),
        ..Video::uhd()
    }
}

/// #2408: a file this version read before `color_stated` was stored is read again at the
/// next scan, so its stated BT.709 proves it is not HDR.
///
/// Mutation: `to_read` taking a read with no `color_stated` as read: reads not known.
#[tokio::test(start_paused = true)]
async fn a_file_read_before_color_was_stated_is_read_again_and_reads_not_hdr() {
    let reading = scanned_reading("WEBDL-2160p", Some(1), true).await;
    assert_eq!(reading, (Value::Null, json!(false)));
}

async fn tick(engine: &Engine) {
    for _ in 0..3 {
        engine.tick().await.unwrap();
    }
}

/// #2583: a UHD disc's stream placed on its size alone, its name silent on HDR, holds HDR10
/// from its source until a scan reads its headers. Headers stating BT.709 then make it SDR:
/// a read Verify never made does not leave the Release's reading standing. A Matroska head
/// stands in for the stream.
///
/// Mutation: `fill_read` skipping every placed file, as before #2583: it still reads HDR10
/// after the scan.
#[tokio::test(start_paused = true)]
async fn a_placed_disc_stream_takes_its_headers_hdr_at_the_first_scan_that_reads_them() {
    let world = World::new();
    let plugins = Plugins {
        profiles: common::profiles(uhd()),
        container_reader: Arc::new(bowerbird_process::HeaderReader),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, part_id) = world
        .matched_film("Glass Orchard", 2019, "uhd", PartState::Missing, Some(120))
        .await;
    let relative = "Glass Orchard (2019)/Glass Orchard (2019) [Bluray-2160p].mkv";
    let video = Video {
        transfer: Some(1),
        ..Video::uhd()
    };
    let bytes = testing::matroska(video);
    let path = world.path("films").join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, &bytes).unwrap();
    let release = common::release_from("fake", "Glass.Orchard.2019.COMPLETE.UHD.BLURAY-GRP");
    let size = u64::try_from(bytes.len()).unwrap();
    world
        .store
        .call(move |c| {
            want::set_part_state(c, &part_id, PartState::Available)?;
            let file = NewMediaFile {
                part_id,
                media_path_id: MediaPathId::new("films"),
                path: LibraryPath::new(relative),
                bytes: size,
                quality: FilmParser.parse_release(&release).quality,
                revision: Revision::default(),
                unchecked: Some(Unchecked::Disc),
                judged_bytes: None,
                header: Header::default(),
                tracks: None,
                piece: None,
            };
            media_file::record_placed(c, &file, &release)?;
            Ok(())
        })
        .await
        .unwrap();
    let hdr = async || served(&world, &engine, &want.title.id).await[0].1.clone();
    assert_eq!(hdr().await, json!("hdr10"));
    scan(&engine).await;
    assert_eq!(hdr().await, Value::Null);
}
