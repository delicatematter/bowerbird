//! #2541: every reader compares a Release against the held file as Decide does: its stored
//! quality, its headers' HDR reading, its size per hour and its languages, never its name
//! alone.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{PartId, TitleId, UserId};
use bowerbird_core::{CallContext, Caller, PartState, Release};
use bowerbird_engine::Plugins;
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
        bowerbird_wants::testing::default_languages(),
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
    /// Every reader serves `reason` and the same held facts.
    fn agree(&self, reason: &str) {
        for (reader, compared) in [
            ("the Job's step", &self.step),
            ("the pick list", &self.listed),
            ("release_explain", &self.explained),
        ] {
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

/// An episode held at 2160p whose headers proved it SDR, against an HDR copy at a Level
/// that prefers HDR: every reader serves `hdr_gain`.
///
/// Mutation: `held_files` serving each file's HDR as not read: `release_explain` reads
/// `on_target`.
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
        bytes: 18 * GB,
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
    served.agree("hdr_gain");
}

/// #2565: a film held under a name that states no language, whose audio tracks state
/// Hungarian: every reader holds it as Hungarian, and the original betters it.
///
/// Mutation: `held_file` taking the name's languages over the tracks': the step and the pick list read
/// `in_range`.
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
/// `hdr_loss`: two HDR copies are judged by size, and the copy on target replaces the file
/// off target.
///
/// Mutation: the parser's source reading removed: every reader serves `hdr_loss` and
/// nothing is taken.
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
    served.agree("nearer_target");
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
    assert_eq!(taken, [offered.name]);
}
