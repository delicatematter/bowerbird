//! #2541: every reader compares a Release against the held file as Decide does: its stored
//! quality, its headers' HDR reading, its size per hour and its languages, never its name
//! alone.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{MediaPathId, PartId, TitleId, UserId};
use bowerbird_core::plugin::{Parser as _, Unchecked};
use bowerbird_core::{CallContext, Caller, LibraryPath, PartState, Release, Revision};
use bowerbird_engine::Plugins;
use bowerbird_library::media_file::{self, Header, NewMediaFile};
use bowerbird_parser::FilmParser;
use bowerbird_wants::want;
use common::World;
use serde_json::{Value, json};

const GB: u64 = 1_000_000_000;

/// A held file: its path in the Library, its stored quality and size.
struct HeldFile {
    path: &'static str,
    quality: Value,
    bytes: u64,
}

/// The comparison each reader serves: the Job's judged step, the pick list and
/// `release_explain`.
struct Served {
    step: Value,
    listed: Value,
    explained: Value,
}

async fn hold(world: &World, part_id: PartId, held: HeldFile) {
    world
        .store
        .call(move |c| {
            want::set_part_state(c, &part_id, PartState::Available)?;
            let quality = held.quality.to_string();
            let id = common::hold(c, &part_id, "films", held.path, held.bytes, &quality)?;
            c.execute(
                "UPDATE media_file SET body = json_set(body,
                     '$.headers_read', json_object('version', '0.1.0', 'color_stated', json('true')))
                 WHERE id = ?1",
                [&id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
}

async fn served(
    world: &World,
    engine: &bowerbird_engine::Engine,
    profiles: &bowerbird_rules::Profiles,
    (title_id, list_input): (TitleId, Value),
    offered: &Release,
    explain_input: Value,
) -> Served {
    let mut registry = world.registry_with(profiles, engine);
    bowerbird_rules::register(
        &mut registry,
        profiles,
        (
            bowerbird_wants::testing::default_languages(),
            engine.place_unchecked_of(),
        ),
        want::title_of(world.store.clone()),
        engine.decide_of(),
    )
    .unwrap();
    let context = || CallContext {
        caller: Caller::User(UserId::generate()),
    };
    let call = async |operation: &str, input: Value| {
        (registry.call(context(), operation, input).await)
            .unwrap_or_else(|error| panic!("{operation}: {}", error.message))
    };
    let list = call("release_list", list_input).await;
    let jobs = engine.search_title(title_id).await.unwrap();
    engine.tick_at(common::now()).await.unwrap();
    let steps = world.job_output(engine, &jobs[0]).await["steps"].clone();
    let name = offered.name.as_str();
    let step = (steps.as_array().unwrap().iter())
        .find(|step| step["release_name"] == name && step["detail"]["name"] == "judged")
        .unwrap_or_else(|| panic!("{name} not judged: {steps:#}"));
    let listed = (list["releases"].as_array().unwrap().iter())
        .find(|row| row["name"] == name)
        .unwrap_or_else(|| panic!("{name} not listed: {list:#}"));
    let explained = call("release_explain", explain_input).await;
    Served {
        step: step["detail"]["compared"][0].clone(),
        listed: listed["compared"][0].clone(),
        explained: explained["releases"][0]["upgrade"].clone(),
    }
}

impl Served {
    fn each(&self) -> [(&'static str, &Value); 3] {
        [
            ("the Job's step", &self.step),
            ("the pick list", &self.listed),
            ("release_explain", &self.explained),
        ]
    }

    /// Every reader serves `reason` and the same held facts.
    fn agree(&self, reason: &str) {
        for (reader, compared) in self.each() {
            assert_eq!(compared["reason"], reason, "{reader}: {compared:#}");
            assert_eq!(
                compared["held"], self.step["held"],
                "{reader}'s held side: {compared:#}"
            );
        }
    }
}

/// A film held under a name that states no quality, stored as 1080p SDR: a 2160p Release
/// is a Level up in every reader, not `held_no_level`.
///
/// Mutation: `held_files` serving each file with no quality: `release_explain` reads
/// `held_no_level`.
#[tokio::test]
async fn a_held_file_named_without_quality_is_compared_at_its_stored_level_by_every_reader() {
    let world = World::new();
    let offered = Release {
        bytes: Some(20 * GB),
        ..common::release_from("fake", "Glass.Orchard.2019.2160p.WEB-DL-GRP")
    };
    let tracker = FakeFeed::finding(vec![offered.clone()]);
    let profiles = common::profiles(json!({"hd": {
        "levels": [{ "resolution": "2160p" }, { "resolution": "1080p" }],
        "choose_after": "0s",
    }}));
    let plugins = Plugins {
        indexers: common::indexers(vec![("fake", tracker)]),
        profiles: profiles.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, part_id) = world
        .matched_film("Glass Orchard", 2019, "hd", PartState::Missing, Some(120))
        .await;
    let held = HeldFile {
        path: "Glass Orchard (2019)/Glass Orchard (2019).mkv",
        quality: json!({"source": "web_dl", "resolution": "1080p"}),
        bytes: 8 * GB,
    };
    let id = part_id.clone();
    world
        .store
        .call(move |c| {
            c.execute(
                "UPDATE part SET body = json_set(body, '$.release_dates.digital', '2019-06-01')
                 WHERE id = ?1",
                [&id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    hold(&world, part_id, held).await;
    let title_id = want.title.id.clone();
    let served = served(
        &world,
        &engine,
        &profiles,
        (title_id.clone(), json!({ "title_id": title_id })),
        &offered,
        json!({
            "profile_id": "hd", "title_id": title_id,
            "releases": [{ "name": offered.name, "bytes": offered.bytes }],
        }),
    )
    .await;
    served.agree("level_up");
}

/// An episode held at 2160p off target whose headers proved it SDR, against an HDR copy at a
/// Level that prefers HDR: every reader serves `score_up`, 1200 over 500, and holds it SDR.
///
/// Mutation: `held_files` serving each file's HDR as not read: `release_explain`'s held
/// side reads `unread`.
#[tokio::test]
async fn a_held_episode_proven_sdr_by_its_headers_loses_to_hdr_in_every_reader() {
    let world = World::new();
    let offered = Release {
        bytes: Some(18 * GB),
        ..common::release_from("fake", "Copper.Kettle.S01E01.2160p.WEB-DL.HDR10.x265-GRP")
    };
    let tracker = FakeFeed::finding(vec![offered.clone()]);
    let profiles = common::profiles(json!({"uhd": {
        "levels": [{ "resolution": "2160p", "min": "4GB/h", "max": "45GB/h", "target": "9GB/h",
                     "prefer_hdr": true }],
        "choose_after": "0s",
    }}));
    let plugins = Plugins {
        indexers: common::indexers(vec![("fake", tracker)]),
        profiles: profiles.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let want = world
        .matched_show("Copper Kettle", 2024, "uhd", &[(1, 1)], Some(120))
        .await;
    let title_id = want.title.id.clone();
    let id = title_id.clone();
    let part_id = world
        .store
        .call(move |c| Ok(want::parts(c, &id)?.remove(0).id))
        .await
        .unwrap();
    let held = HeldFile {
        path: "Copper Kettle/Season 01/Copper Kettle S01E01 WEBDL-2160p.mkv",
        quality: json!({"source": "web_dl", "resolution": "2160p"}),
        bytes: 13 * GB,
    };
    hold(&world, part_id, held).await;
    let served = served(
        &world,
        &engine,
        &profiles,
        (
            title_id.clone(),
            json!({ "title_id": title_id, "season": 1 }),
        ),
        &offered,
        json!({
            "profile_id": "uhd", "title_id": title_id,
            "releases": [{ "name": offered.name, "bytes": offered.bytes }],
        }),
    )
    .await;
    served.agree("score_up");
}

/// #2565: a film held under a name that states no language, whose audio tracks state
/// Hungarian: every reader holds it as Hungarian, and the original betters it.
///
/// Mutation: `held_file` taking the name's languages over the tracks': the step and the pick
/// list read `score_short`.
#[tokio::test]
async fn a_held_film_whose_audio_tracks_state_a_dub_is_judged_by_them_in_every_reader() {
    let world = World::new();
    let offered = Release {
        bytes: Some(8 * GB),
        ..common::release_from("fake", "Glass.Orchard.2019.1080p.WEB-DL-GRP")
    };
    let tracker = FakeFeed::finding(vec![offered.clone()]);
    let profiles = common::profiles(json!({"hd": {
        "levels": [{ "resolution": "2160p" }, { "resolution": "1080p" }],
        "choose_after": "0s",
    }}));
    let plugins = Plugins {
        indexers: common::indexers(vec![("fake", tracker)]),
        profiles: profiles.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, part_id) = world
        .matched_film("Glass Orchard", 2019, "hd", PartState::Missing, Some(120))
        .await;
    let held = HeldFile {
        path: "Glass Orchard (2019)/Glass Orchard (2019) WEBDL-1080p.mkv",
        quality: json!({"source": "web_dl", "resolution": "1080p"}),
        bytes: 8 * GB,
    };
    hold(&world, part_id, held).await;
    world
        .store
        .call(|c| {
            c.execute(
                r#"UPDATE media_file SET body = json_set(body, '$.tracks',
                     json('{"audio": [{"codec": "ac3", "language": "hu"}]}'))"#,
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let title_id = want.title.id.clone();
    let served = served(
        &world,
        &engine,
        &profiles,
        (title_id.clone(), json!({ "title_id": title_id })),
        &offered,
        json!({
            "profile_id": "hd", "title_id": title_id,
            "releases": [{ "name": offered.name, "bytes": offered.bytes }],
        }),
    )
    .await;
    // release_explain judges this Want as done, so by Level alone: #2544.
    for (reader, compared) in [
        ("the Job's step", &served.step),
        ("the pick list", &served.listed),
    ] {
        assert_eq!(compared["reason"], "language_up", "{reader}: {compared:#}");
    }
    for compared in [&served.step, &served.listed, &served.explained] {
        assert_eq!(compared["held"]["language"], "hungarian", "{compared:#}");
    }
}

/// #2562: a held Dolby Vision over HDR10 episode against a 2160p Blu-ray copy whose name
/// states no HDR. The copy reads HDR10 from its source in every reader, so it is no
/// `hdr_loss`: two HDR copies are judged by score, and the HDR10 copy on target, 1200, is
/// 117 above the Dolby Vision file at 15 GB/h, 1083: past the minimum increase of 100, it
/// is taken.
///
/// Mutation: the parser's source reading removed: the copy scores no HDR, 1000, and every
/// reader serves `score_short`.
#[tokio::test]
async fn a_held_dolby_vision_file_is_no_hdr_loss_against_a_2160p_disc_silent_on_hdr() {
    let world = World::new();
    let offered = Release {
        bytes: Some(18 * GB),
        ..common::release_from("fake", "Copper.Kettle.S01E01.2160p.BluRay.x265-GRP")
    };
    let tracker = FakeFeed::finding(vec![offered.clone()]);
    let profiles = common::profiles(json!({"uhd": {
        "levels": [{ "resolution": "2160p", "min": "4GB/h", "max": "45GB/h", "target": "9GB/h",
                     "prefer_hdr": true }],
        "choose_after": "0s",
    }}));
    let plugins = Plugins {
        indexers: common::indexers(vec![("fake", tracker)]),
        profiles: profiles.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let want = world
        .matched_show("Copper Kettle", 2024, "uhd", &[(1, 1)], Some(120))
        .await;
    let title_id = want.title.id.clone();
    let id = title_id.clone();
    let part_id = world
        .store
        .call(move |c| Ok(want::parts(c, &id)?.remove(0).id))
        .await
        .unwrap();
    let held = HeldFile {
        path: "Copper Kettle/Season 01/Copper Kettle S01E01 WEBDL-2160p.mkv",
        quality: json!({"source": "web_dl", "resolution": "2160p",
                        "hdr": "dolby_vision_hdr10"}),
        bytes: 30 * GB,
    };
    hold(&world, part_id, held).await;
    let served = served(
        &world,
        &engine,
        &profiles,
        (
            title_id.clone(),
            json!({ "title_id": title_id, "season": 1 }),
        ),
        &offered,
        json!({
            "profile_id": "uhd", "title_id": title_id,
            "releases": [{ "name": offered.name, "bytes": offered.bytes }],
        }),
    )
    .await;
    served.agree("score_up");
    for compared in [&served.step, &served.listed, &served.explained] {
        let release = &compared["release"];
        assert_eq!(
            (&release["hdr"], &release["hdr_from"]),
            (&json!("hdr10"), &json!("source")),
            "{compared:#}"
        );
    }
    let taken: Vec<String> = (world.client.added().into_iter())
        .map(|release| release.name)
        .collect();
    assert_eq!(taken, [offered.name], "{taken:?}");
}

/// #2583: a film a Job placed from `release` as the file at `path`, recorded as placing
/// records it: the Release's quality as the parser reads it, `unchecked` when Verify could
/// not read its headers.
async fn place(
    world: &World,
    part_id: PartId,
    (path, bytes): (&'static str, u64),
    release: &Release,
    unchecked: Option<Unchecked>,
) {
    let release = release.clone();
    world
        .store
        .call(move |c| {
            want::set_part_state(c, &part_id, PartState::Available)?;
            let file = NewMediaFile {
                part_id,
                media_path_id: MediaPathId::new("films"),
                path: LibraryPath::new(path),
                bytes,
                quality: FilmParser.parse_release(&release).quality,
                revision: Revision::default(),
                unchecked,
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
}

/// A film of 120 minutes wanted at `levels`, a Release `offered` on the Tracker, and a
/// file placed from `held`: what each reader makes of `offered` against it.
async fn placed_against(
    levels: Value,
    (held, path, unchecked): (Release, &'static str, Option<Unchecked>),
    offered: &Release,
) -> (Served, Vec<String>) {
    let world = World::new();
    let tracker = FakeFeed::finding(vec![offered.clone()]);
    let profiles = common::profiles(json!({"uhd": { "levels": levels, "choose_after": "0s" }}));
    let plugins = Plugins {
        indexers: common::indexers(vec![("fake", tracker)]),
        profiles: profiles.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, part_id) = world
        .matched_film("Glass Orchard", 2019, "uhd", PartState::Missing, Some(120))
        .await;
    let held_bytes = held.bytes.unwrap();
    place(&world, part_id, (path, held_bytes), &held, unchecked).await;
    let title_id = want.title.id.clone();
    let served = served(
        &world,
        &engine,
        &profiles,
        (title_id.clone(), json!({ "title_id": title_id })),
        offered,
        json!({
            "profile_id": "uhd", "title_id": title_id,
            "releases": [{ "name": offered.name, "bytes": offered.bytes }],
        }),
    )
    .await;
    let taken = (world.client.added().into_iter())
        .map(|release| release.name)
        .collect();
    (served, taken)
}

fn release(name: &str, gb: u64) -> Release {
    Release {
        bytes: Some(gb * GB),
        ..common::release_from("fake", name)
    }
}

/// #2583: a full UHD disc image placed, so its headers are never read, against an HDR10
/// remux of the same disc. The held disc reads HDR10 from its source as its Release did
/// (BEHAVIORS 2.1), so the two are judged by score: the remux, 478, is short of the disc,
/// 617, and nothing is taken.
///
/// Mutation: `Quality::as_file` dropping a disc image's source reading: the held side
/// reads `unread`. On main before #2583 it read `sdr` and `hdr_gain` took the remux.
#[tokio::test]
async fn a_held_uhd_disc_image_is_no_hdr_gain_for_an_hdr_release_of_the_same_disc() {
    let offered = release(
        "Glass.Orchard.2019.2160p.UHD.BluRay.REMUX.HDR.HEVC.TrueHD.7.1-GRP",
        70,
    );
    let held = release("Glass.Orchard.2019.COMPLETE.UHD.BLURAY-GRP", 60);
    let (served, taken) = placed_against(
        json!([{ "resolution": "2160p", "min": "4GB/h", "max": "45GB/h", "target": "9GB/h",
                 "prefer_hdr": true }]),
        (
            held,
            "Glass Orchard (2019)/Glass Orchard (2019) [Bluray-2160p].iso",
            Some(Unchecked::Disc),
        ),
        &offered,
    )
    .await;
    for (reader, compared) in served.each() {
        assert_eq!(compared["reason"], "score_short", "{reader}: {compared:#}");
        assert_eq!(
            (&compared["held"]["hdr"], &compared["held"]["hdr_from"]),
            (&json!("hdr10"), &json!("source")),
            "{reader}: {compared:#}"
        );
    }
    assert!(taken.is_empty(), "{taken:?}");
}

/// #2583: a 1080p disc image placed, its headers never read and its name silent on HDR:
/// its HDR is not known, and a 2160p HDR Release is still a Level up.
///
/// Mutation: `MediaFile::verified` ignoring `unchecked`: the held side reads `sdr`.
#[tokio::test]
async fn a_held_1080p_disc_image_reads_hdr_unread_and_a_level_up_still_replaces_it() {
    let offered = release(
        "Glass.Orchard.2019.2160p.UHD.BluRay.REMUX.HDR.HEVC.TrueHD.7.1-GRP",
        50,
    );
    let held = release("Glass.Orchard.2019.1080p.COMPLETE.BLURAY-GRP", 40);
    let (served, taken) = placed_against(
        json!([{ "resolution": "2160p", "prefer_hdr": true },
               { "resolution": "1080p", "prefer_hdr": true }]),
        (
            held,
            "Glass Orchard (2019)/Glass Orchard (2019) [Bluray-1080p].iso",
            Some(Unchecked::Disc),
        ),
        &offered,
    )
    .await;
    for (reader, compared) in served.each() {
        assert_eq!(compared["reason"], "level_up", "{reader}: {compared:#}");
        assert_eq!(compared["held"]["hdr"], "unread", "{reader}: {compared:#}");
    }
    assert_eq!(taken, [offered.name]);
}

/// #2583: an ordinary file placed and read by Verify, its name silent on HDR: it reads SDR
/// as before, and an HDR Release on target, 1200, is `score_up` over it off target, 500, in
/// every reader.
///
/// Mutation: `hdr_unread` ignoring `verified`: the held side reads `unread`.
#[tokio::test]
async fn a_placed_file_verify_read_as_sdr_still_loses_to_hdr() {
    let offered = release("Glass.Orchard.2019.2160p.WEB-DL.HDR10.x265-GRP", 18);
    let held = release("Glass.Orchard.2019.2160p.WEB-DL.x265-GRP", 13);
    let (served, taken) = placed_against(
        json!([{ "resolution": "2160p", "min": "4GB/h", "max": "45GB/h", "target": "9GB/h",
                 "prefer_hdr": true }]),
        (
            held,
            "Glass Orchard (2019)/Glass Orchard (2019) [WEBDL-2160p].mkv",
            None,
        ),
        &offered,
    )
    .await;
    for (reader, compared) in served.each() {
        assert_eq!(compared["reason"], "score_up", "{reader}: {compared:#}");
        assert_eq!(compared["held"]["hdr"], "sdr", "{reader}: {compared:#}");
    }
    assert_eq!(taken, [offered.name]);
}

/// #2648: `4k-web`'s 1080p Level, 1 to 10 GB/h near 3: `on_target` falls from 1000 at 3 to 0
/// at 1 below and at 10 above. A two-hour film held at `held` GB/h against a Release of `offered`, in
/// hundredths: every reader serves `reason`, and the Release is taken exactly when it is better.
async fn judged_across_the_target(held: u64, offered: u64, reason: &str) {
    // Two hours: a hundredth of a GB/h is 20 MB.
    let sized = |name: &str, hundredths: u64| Release {
        bytes: Some(hundredths * 20_000_000),
        ..common::release_from("fake", name)
    };
    let (served, taken) = placed_against(
        json!([{ "resolution": "2160p", "min": "4GB/h", "max": "45GB/h", "target": "10GB/h",
                 "prefer_hdr": true },
               { "resolution": "1080p", "min": "1GB/h", "max": "10GB/h", "target": "3GB/h" }]),
        (
            sized("Glass.Orchard.2019.1080p.WEB-DL-GRP", held),
            "Glass Orchard (2019)/Glass Orchard (2019) [WEBDL-1080p].mkv",
            None,
        ),
        &sized(
            "Glass.Orchard.2019.1080p.AMZN.WEB-DL.DDP5.1.H.264-KyoGo",
            offered,
        ),
    )
    .await;
    served.agree(reason);
    for (reader, compared) in served.each() {
        for side in ["held", "release"] {
            assert_eq!(
                compared[side]["target"]["rate"], "3GB/h",
                "{reader}: {compared:#}"
            );
        }
    }
    let better = served.step["better"].as_bool().unwrap();
    assert_eq!(!taken.is_empty(), better, "{reason}: {taken:?}");
}

/// #2648: the file at 1.01 GB/h, 5, against the Release at 4.58, 774. The
/// Release replaces it (#2657).
///
/// Mutation: `MinIncrease::DEFAULT` 800: nothing is taken.
#[tokio::test]
async fn a_release_above_the_target_outscores_a_file_far_below() {
    judged_across_the_target(100, 460, "score_up").await;
}

/// #2648: the file at 1.01 GB/h, 5, against the Release at 3.8, 886: it replaces the file.
///
/// Mutation: a Fit's distance counting only sizes above the target: the file reads
/// `on_target` and nothing is taken.
#[tokio::test]
async fn a_release_above_the_target_replaces_a_file_below_by_score() {
    judged_across_the_target(100, 380, "score_up").await;
}

/// #2648: the file at 8 GB/h, 286, against the Release at 2.2, 600: it replaces the file.
/// The Release at 1.4, 200, against the file at 5, 714, does not.
#[tokio::test]
async fn a_release_below_the_target_against_a_file_above_is_judged_by_score() {
    judged_across_the_target(800, 220, "score_up").await;
    judged_across_the_target(500, 140, "score_short").await;
}

/// #2648: both below the target. 2.0 GB/h, 500, replaces 1.1, 50; 1.2, 100, does not replace
/// 1.5, 250.
#[tokio::test]
async fn on_one_side_of_the_target_the_higher_score_replaces_and_a_lower_does_not() {
    judged_across_the_target(110, 200, "score_up").await;
    judged_across_the_target(150, 120, "score_short").await;
}

/// #2657: 2 GB/h and 4 GB/h are each 1 from the target, but the Level's max is farther than
/// its min: 4 GB/h, 857, replaces 2, 500.
#[tokio::test]
async fn a_release_as_far_above_the_target_as_the_file_below_outscores_it() {
    judged_across_the_target(200, 400, "score_up").await;
}
