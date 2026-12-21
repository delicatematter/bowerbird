//! BEHAVIORS.md 4.52 (#2015): a search, the pick list, `release_explain` and a Profile's
//! Check give one verdict and one reason for the same name, size and film. 7.14 (#2104):
//! History, `job_get` and the Want give one outcome for a search.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::UserId;
use bowerbird_core::plugin::{IndexerProtocol, MetadataSource};
use bowerbird_core::{CallContext, Caller, Language, PartState, Release, RuledOut, Tag, TagOrigin};
use bowerbird_engine::Plugins;
use bowerbird_rules::{LANGUAGES, NAME_RULES};
use bowerbird_wants::{tag, want};
use common::{Uncached, World};
use serde_json::{Value, json};

/// Name, its Tracker category's language, and whether a language is named at all. `MULTi`
/// or Dual Audio alone names none (#2135).
const NAMES: [(&str, Option<Language>, bool); 14] = [
    ("Glass.Orchard.2019.1080p.WEB-DL-GRP", None, false),
    ("Glass.Orchard.2019.1080p.WEB-DL.ENG-GRP", None, true),
    ("Glass.Orchard.2019.1080p.WEB-DL.ITA-GRP", None, true),
    ("Glass.Orchard.2019.1080p.WEB-DL.ITA.GER-GRP", None, true),
    ("Glass.Orchard.2019.1080p.WEB-DL.MULTi-GRP", None, false),
    (
        "Glass.Orchard.2019.1080p.WEB-DL.Dual.Audio-GRP",
        None,
        false,
    ),
    ("Glass.Orchard.2019.1080p.WEB-DL.MULTi.ITA-GRP", None, true),
    (
        "Glass.Orchard.2019.1080p.WEB-DL.ITA.ENG-GRP",
        Some(Language::Italian),
        true,
    ),
    (
        "Glass.Orchard.2019.1080p.WEBRip-GRP",
        Some(Language::Italian),
        true,
    ),
    (
        "Glass.Orchard.2019.1080p.HDTV-GRP",
        Some(Language::NotEnglish),
        true,
    ),
    ("Glass.Orchard.2019.3D.1080p.BluRay-GRP", None, false),
    ("Glass.Orchard.2019.1080p.WEB-DL.HC-GRP", None, false),
    ("Glass.Orchard.2019.EXTRAS.1080p.BluRay-GRP", None, false),
    // #2887: as "Obsession 2025 COMPLETE UHD BLURAY-SURCODE", at 1080p to meet the Level.
    ("Glass.Orchard.2019.1080p.COMPLETE.BLURAY-GRP", None, false),
];

const BYTES: u64 = 4_000_000_000;

fn listed((name, category, _): (&str, Option<Language>, bool)) -> Release {
    Release {
        bytes: Some(BYTES),
        category_language: category,
        ..common::release_from("fake", name)
    }
}

fn context() -> CallContext {
    CallContext {
        caller: Caller::User(UserId::generate()),
    }
}

/// A Rule-chain answer: accepted, else the first name Rule's reason, as `(rule, reason)`.
type Verdict = Option<(String, String)>;

/// The first reject among the name Rules of `rules`, a list of `{rule, verdict, reason}`.
fn first_reject(rules: &Value) -> Verdict {
    (rules.as_array().unwrap().iter())
        .filter(|rule| NAME_RULES.contains(&rule["rule"].as_str().unwrap()))
        .find(|rule| rule["verdict"] == "reject")
        .map(|rule| {
            let text = |key: &str| rule[key].as_str().unwrap().to_owned();
            (text("rule"), text("reason"))
        })
}

/// Whether the pick list's pill says the same as a name Rule's reject: for the language
/// Rule, its reason up to `, not in languages` (`Italian, German audio`); else the Rule's own
/// pill word.
fn same_pill(pill: Option<&str>, verdict: &Verdict) -> bool {
    match (pill, verdict) {
        (None, None) => true,
        (Some(pill), Some((rule, reason))) if rule == LANGUAGES => {
            reason.strip_suffix(", not in languages") == Some(pill)
        }
        (Some(pill), Some((rule, _))) => pill == RuledOut::Rules.short(Some(rule)),
        _ => false,
    }
}

/// An English film under the default `engine.languages`. The Check and `release_explain`
/// add no Tracker or metadata call.
///
/// Mutations: `profile_check` judging no Rule fails on the `ITA` name. Its language judged
/// without `own_languages` fails on the `ENG` name, the film's own. Judged only with them
/// fails on the plain name. The pick list's pill not naming the language, or without
/// `audio`, fails on `ITA`. Its `reason` left null fails on `ITA`. The pill naming only the
/// first language held fails on `ITA.GER`. The Check judging untold only an empty
/// `languages` fails on `MULTi`. `release_explain` reading `storage.allow_unchecked_files` the other way
/// fails on the disc name.
#[tokio::test]
async fn every_reader_gives_one_verdict_and_reason() {
    let mut world = World::new();
    let tracker = FakeFeed::finding(NAMES.into_iter().map(listed).collect());
    let metadata = Arc::new(Uncached::new(Arc::new(FakeMetadataSource::default())));
    let profiles = common::profiles(json!({"hd": {
        "levels": [{ "resolution": "1080p" }],
    }}));
    let plugins = Plugins {
        indexers: common::indexers(vec![("fake", tracker.clone())]),
        profiles: profiles.clone(),
        metadata_source: metadata.clone(),
        ..world.plugins()
    };
    // A disc image is ruled out only while this is off.
    world.storage.allow_unchecked_files = false;
    let engine = world.engine(world.settings(), plugins);
    let (want, part_id) = world
        .matched_film("Glass Orchard", 2019, "hd", PartState::Missing, Some(120))
        .await;
    let title_id = want.title.id.clone();
    let id = title_id.clone();
    world
        .store
        .call(move |c| {
            tag::set(c, &id, &Tag::new("english").unwrap(), TagOrigin::Added)?;
            c.execute(
                "UPDATE part SET body = json_set(body, '$.release_dates.digital', '2019-06-01')
                 WHERE id = ?1",
                [&part_id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let registry = world.registry_with(&profiles, &engine);
    let call = async |operation: &str, input: Value| {
        (registry.call(context(), operation, input).await)
            .unwrap_or_else(|error| panic!("{operation}: {}", error.message))
    };

    // The pick list before the search, so no row reads Running.
    let list = call("release_list", json!({ "title_id": title_id })).await;
    let jobs = engine.search_title(title_id.clone()).await.unwrap();
    engine.tick_at(common::now()).await.unwrap();
    let steps = world.job_output(&engine, &jobs[0]).await["steps"].clone();
    let (searches, metadata_calls) = (tracker.searches(), metadata.requests_sent());

    for row @ (name, category, states) in NAMES {
        let judged = (steps.as_array().unwrap().iter())
            .find(|step| step["release_name"] == name && step["detail"]["name"] == "judged")
            .unwrap_or_else(|| panic!("{name} not judged: {steps:#}"));
        let search = first_reject(&judged["detail"]["rules"]);
        assert_eq!(
            judged["detail"]["ruled_out"].is_null(),
            search.is_none(),
            "{name}: the search"
        );

        let explained = call(
            "release_explain",
            json!({
                "profile_id": "hd", "name": "Glass Orchard", "year": 2019,
                "own_languages": ["english"],
                "releases": [{ "name": name, "bytes": BYTES, "category_language": category }],
            }),
        )
        .await;
        let explained = &explained["releases"][0];
        assert_eq!(first_reject(&explained["rules"]), search, "{name}: explain");
        assert_eq!(
            explained["verdict"] == "accept",
            search.is_none(),
            "{name}: explain"
        );

        let row_of = (list["releases"].as_array().unwrap().iter())
            .find(|listed| listed["name"] == name)
            .unwrap_or_else(|| panic!("{name} not listed: {list:#}"));
        assert!(
            same_pill(row_of["ruled_out"].as_str(), &search),
            "{name}: the pick list {} for {search:?}",
            row_of["ruled_out"]
        );
        let reason = search.as_ref().map(|_| judged["reason"].clone());
        assert_eq!(
            row_of["reason"],
            reason.unwrap_or(Value::Null),
            "{name}: the pick list's reason"
        );

        let check = |own: Option<&[&str]>| {
            let mut input = json!({
                "profile_id": "hd", "release_name": name, "bytes": BYTES,
                "category_language": category,
            });
            if let Some(own) = own {
                input["own_languages"] = json!(own);
            }
            call("profile_check", input)
        };
        let reason = |verdict: &Verdict| verdict.as_ref().map(|(_, reason)| reason.clone());
        let told = check(Some(&["english"])).await;
        assert_eq!(told["level"], 1, "{name}");
        assert_eq!(told["language_judged"], true, "{name}");
        assert_eq!(
            told["rule_reason"].as_str(),
            reason(&search).as_deref(),
            "{name}: Check"
        );

        // Not told the film's own languages, a name stating one is not judged by it.
        let untold = check(None).await;
        assert_eq!(untold["language_judged"], !states, "{name}");
        let unjudged = search
            .clone()
            .filter(|(rule, _)| states && rule == LANGUAGES);
        let expected = if unjudged.is_some() {
            None
        } else {
            reason(&search)
        };
        assert_eq!(
            untold["rule_reason"].as_str(),
            expected.as_deref(),
            "{name}: Check untold {row:?}"
        );
    }
    assert_eq!(tracker.searches(), searches, "the Check searched");
    assert_eq!(metadata.requests_sent(), metadata_calls, "the Check asked");
}

/// A stand-in Tracker listing `names`, or answering with an error when `down`.
fn tracker(names: &[&str], down: bool) -> Arc<dyn IndexerProtocol> {
    let feed = FakeFeed::finding(
        (names.iter())
            .map(|name| common::release_from("fake", name))
            .collect(),
    );
    *feed.down.lock().unwrap() = down;
    feed
}

/// What each reader serves for a film's one search on `trackers`: History's (`job_list`)
/// state and outcome, `job_get`'s outcome, the Want's last attempt and its miss's outcome.
async fn search_outcomes(trackers: Vec<(&str, Arc<dyn IndexerProtocol>)>) -> [Value; 5] {
    let world = World::new();
    let profiles = common::profiles(json!({"uhd": {
        "levels": [{ "resolution": "2160p" }],
    }}));
    let plugins = Plugins {
        indexers: common::indexers(trackers),
        profiles: profiles.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, _) = world
        .matched_film("Lantern Field", 2019, "uhd", PartState::Missing, Some(120))
        .await;
    let registry = world.registry_with(&profiles, &engine);
    let call = async |operation: &str, input: Value| {
        (registry.call(context(), operation, input).await)
            .unwrap_or_else(|error| panic!("{operation}: {}", error.message))
    };
    let jobs = engine.search_title(want.title.id.clone()).await.unwrap();
    engine.tick_at(common::now()).await.unwrap();
    let listed = call("job_list", json!({ "title_id": want.title.id })).await;
    let job = &listed["items"][0];
    assert_eq!(job["id"], jobs[0].id.as_str(), "{listed:#}");
    let got = call("job_get", json!({ "job_id": jobs[0].id })).await;
    let detail = call("want_get", json!({ "want_id": want.id })).await;
    [
        job["state"].clone(),
        job["outcome"].clone(),
        got["outcome"].clone(),
        detail["want"]["last_attempt"]["outcome"].clone(),
        detail["want"]["missed"][0]["outcome"].clone(),
    ]
}

/// BEHAVIORS.md 7.14 and 7.15 (#2104). The stored state stays `failed`; the outcome tells
/// the cases apart.
///
/// Mutations: `Missed::outcome` reading `releases` 0 as failed fails the empty and the
/// mixed rows; reading `asked` 0 as nothing found fails the error row; failing on any
/// `unsearched` fails the mixed row; never reading none fit fails the last row.
/// `ended_outcome` reading the oldest step, or `job_outcome` ignoring `ended`, fails every
/// row but the error one.
#[tokio::test]
async fn every_reader_gives_one_search_outcome() {
    let seen = ["Lantern.Field.2019.720p.WEB-DL-GRP"];
    let rows = [
        ("lists nothing", vec![("fake", tracker(&[], false))]),
        ("answers with an error", vec![("fake", tracker(&[], true))]),
        (
            "one answers, one down",
            vec![
                ("answers", tracker(&[], false)),
                ("down", tracker(&[], true)),
            ],
        ),
        ("lists none that fit", vec![("fake", tracker(&seen, false))]),
    ];
    let expected = [
        ["nothing_found", "nothing_found", "nothing_found_yet"],
        ["failed", "failed", "failed"],
        ["nothing_found", "nothing_found", "nothing_found_yet"],
        ["none_fit", "none_fit", "none_fit"],
    ];
    for ((case, trackers), [job, missed, attempt]) in rows.into_iter().zip(expected) {
        let served = search_outcomes(trackers).await;
        assert_eq!(
            served,
            [
                json!("failed"),
                json!(job),
                json!(job),
                json!(attempt),
                json!(missed),
            ],
            "{case}"
        );
    }
}

/// BEHAVIORS.md 5.34 (#2147): a Job ended by a person's Cancel and remove reads
/// canceled on History (`job_list`), `job_get` and the Want's last search, never failed.
///
/// Mutation: `ended_outcome` ignoring the cancel's detail: every outcome reads failed and
/// `canceled` is null.
#[tokio::test]
async fn every_reader_gives_a_canceled_download_s_job_one_outcome() {
    let world = World::new();
    let profiles = common::profiles(json!({"hd": {
        "levels": [{ "resolution": "1080p" }],
    }}));
    let found = Release {
        bytes: Some(BYTES),
        ..common::release_from("fake", "Lantern.Field.2019.1080p.WEB-DL-GRP")
    };
    let plugins = Plugins {
        indexers: common::indexers(vec![("fake", FakeFeed::finding(vec![found]))]),
        profiles: profiles.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, _) = world
        .matched_film("Lantern Field", 2019, "hd", PartState::Missing, Some(120))
        .await;
    let registry = world.registry_with(&profiles, &engine);
    let call = async |operation: &str, input: Value| {
        (registry.call(context(), operation, input).await)
            .unwrap_or_else(|error| panic!("{operation}: {}", error.message))
    };
    let jobs = engine.search_title(want.title.id.clone()).await.unwrap();
    let job_id = jobs[0].id.clone();
    for _ in 0..3 {
        engine.tick_at(common::now()).await.unwrap();
    }
    assert_eq!(world.client.added().len(), 1, "sent");
    call("download_cancel", json!({ "job_id": job_id })).await;
    for _ in 0..3 {
        engine.tick_at(common::now()).await.unwrap();
    }
    let listed = call("job_list", json!({ "title_id": want.title.id })).await;
    let job = &listed["items"][0];
    let got = call("job_get", json!({ "job_id": job_id })).await;
    let detail = call("want_get", json!({ "want_id": want.id })).await;
    assert_eq!(
        [
            &job["state"],
            &job["outcome"],
            &got["outcome"],
            &detail["want"]["last_attempt"]["outcome"],
        ],
        [
            &json!("failed"),
            &json!("canceled"),
            &json!("canceled"),
            &json!("canceled"),
        ],
        "{listed:#} {detail:#}"
    );
    assert!(job["canceled"].is_object(), "who canceled: {listed:#}");
}

/// #2106's band: an episode held at 3 GB/h under a target of 5 GB/h and a band of 0.5 GB/h.
/// `(name, GB/h in tenths, replaces the file)`.
const BAND: [(&str, u64, bool); 4] = [
    ("Glass.Harbor.S01E01.1080p.WEB-DL-A", 33, false),
    ("Glass.Harbor.S01E01.1080p.WEB-DL-B", 38, true),
    ("Glass.Harbor.S01E01.1080p.WEB-DL-C", 50, true),
    ("Glass.Harbor.S01E01.1080p.WEB-DL-D", 25, false),
];

/// Two hours at `tenths` tenths of a GB/h.
fn two_hours_at(tenths: u64) -> u64 {
    tenths * 2 * GB / 10
}

const GB: u64 = 1_000_000_000;

/// BEHAVIORS.md 2.3 (#2106, #2488): the search, the pick list and `release_explain` give one
/// verdict and one reason constant for a Release nearer the target, and the Check places it at the same Level
/// and on or off target.
///
/// Mutations: `nearer_by_a_band` always false fails on `-B`; always true fails on `-A`.
#[tokio::test]
async fn every_reader_gives_one_verdict_and_reason_for_the_band() {
    let world = World::new();
    let listed: Vec<Release> = (BAND.iter())
        .map(|&(name, tenths, _)| Release {
            bytes: Some(two_hours_at(tenths)),
            ..common::release_from("fake", name)
        })
        .collect();
    let tracker = FakeFeed::finding(listed);
    let profiles = common::profiles(json!({"hd": {
        "levels": [{ "resolution": "1080p", "min": "1.8GB/h", "max": "10GB/h",
                     "target": "5GB/h" }],
        "tolerance": "10%",
    }}));
    let plugins = Plugins {
        indexers: common::indexers(vec![("fake", tracker.clone())]),
        profiles: profiles.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let want = world
        .matched_show("Glass Harbor", 2019, "hd", &[(1, 1)], Some(120))
        .await;
    let title_id = want.title.id.clone();
    let id = title_id.clone();
    let on_disk = "Glass.Harbor.S01E01.1080p.WEB-DL-Z.mkv";
    world
        .store
        .call(move |c| {
            let part = want::parts(c, &id)?.remove(0).id;
            want::set_part_state(c, &part, PartState::Available)?;
            let quality = r#"{"source":"web_dl","resolution":"1080p"}"#;
            common::hold(c, &part, "shows", on_disk, two_hours_at(30), quality)?;
            Ok(())
        })
        .await
        .unwrap();
    let registry = world.registry_with(&profiles, &engine);
    let call = async |operation: &str, input: Value| {
        (registry.call(context(), operation, input).await)
            .unwrap_or_else(|error| panic!("{operation}: {}", error.message))
    };

    let list = call("release_list", json!({ "title_id": title_id, "season": 1 })).await;
    let jobs = engine.search_title(title_id.clone()).await.unwrap();
    engine.tick_at(common::now()).await.unwrap();
    let steps = world.job_output(&engine, &jobs[0]).await["steps"].clone();

    for (name, tenths, replaces) in BAND {
        let judged = (steps.as_array().unwrap().iter())
            .find(|step| step["release_name"] == name && step["detail"]["name"] == "judged")
            .unwrap_or_else(|| panic!("{name} not judged: {steps:#}"));
        let search = judged["reason"].as_str().unwrap();
        assert_eq!(
            judged["detail"]["ruled_out"].is_null(),
            replaces,
            "{name}: {search}"
        );

        let explained = call(
            "release_explain",
            json!({
                "profile_id": "hd", "name": "Glass Harbor", "kind": "show", "running": "2h",
                "on_disk_name": on_disk, "on_disk": "6GB",
                "releases": [{ "name": name, "bytes": two_hours_at(tenths) }],
            }),
        )
        .await;
        let explained = &explained["releases"][0];
        let upgrade = &explained["upgrade"];
        assert_eq!(upgrade["better"], replaces, "{name}: explain {upgrade}");
        let compared = &judged["detail"]["compared"][0];
        for field in ["reason", "better", "decided"] {
            assert_eq!(compared[field], upgrade[field], "{name}: {field}");
        }
        for side in ["held", "candidate"] {
            let rate = |c: &Value| c[side]["bytes_per_hour"].clone();
            assert_eq!(rate(compared), rate(upgrade), "{name}: {side}");
        }
        let line = bowerbird_core::words::comparison_line(
            &serde_json::from_value(compared.clone()).unwrap(),
        );
        if !replaces {
            assert_eq!(search, line, "{name}: the step's reason is the line");
        }

        let row = (list["releases"].as_array().unwrap().iter())
            .find(|listed| listed["name"] == name)
            .unwrap_or_else(|| panic!("{name} not listed: {list:#}"));
        if replaces {
            assert!(row["ruled_out"].is_null(), "{name}: the pick list {row}");
        } else {
            assert_eq!(row["ruled_out"], RuledOut::NotUpgrade.short(None), "{name}");
            assert_eq!(row["reason"], search, "{name}: the pick list's reason");
        }
        assert_eq!(
            &row["compared"][0], compared,
            "{name}: the pick list's comparison"
        );

        let check = call(
            "profile_check",
            json!({
                "profile_id": "hd", "release_name": name, "bytes": two_hours_at(tenths),
                "kind": "show", "running": "2h",
            }),
        )
        .await;
        assert_eq!(check["level"], 1, "{name}");
        assert_eq!(check["on_target"], explained["on_target"], "{name}: Check");
    }

    // A file of unknown size meets no Level with a size range, so any Level replaces it
    // (2.6). Only `release_explain` can be asked this: a held file's size is always known.
    let size_unknown = call(
        "release_explain",
        json!({
            "profile_id": "hd", "name": "Glass Harbor", "kind": "show", "running": "2h",
            "on_disk_name": on_disk,
            "releases": [{ "name": BAND[0].0, "bytes": two_hours_at(BAND[0].1) }],
        }),
    )
    .await;
    let upgrade = &size_unknown["releases"][0]["upgrade"];
    assert_eq!(upgrade["better"], true, "{upgrade}");
    assert_eq!(upgrade["reason"], "held_no_level", "{upgrade}");
    assert_eq!(upgrade["held"]["bytes_per_hour"], Value::Null, "{upgrade}");
}

/// #2183, #2142: a fulfilled Want's files that want better are judged by the done rule, a
/// higher Level or, off target, one nearer it (BEHAVIORS 2.3, 3.3), by every reader. Of three
/// two-hour episodes, one is a Level below the top, one at the top above its band (10 GB/h
/// against 9 ± 10%), one on target.
///
/// Mutation: `judged_of` judging by the open rule: the Want reads `available`.
#[tokio::test]
async fn every_reader_counts_a_done_wants_files_that_want_better_alike() {
    let world = World::new();
    let profiles = common::profiles(json!({"uhd": {
        "levels": [
            { "resolution": "2160p", "min": "4GB/h", "max": "20GB/h", "target": "9GB/h" },
            { "resolution": "1080p" },
        ],
        "tolerance": "10%",
    }}));
    let plugins = Plugins {
        indexers: common::indexers(vec![("fake", FakeFeed::finding(Vec::new()))]),
        profiles: profiles.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let episodes = [(1, 1), (1, 2), (1, 3)];
    let want = (world.matched_show("Glass Harbor", 2019, "uhd", &episodes, Some(120))).await;
    let (want_id, title_id) = (want.id.clone(), want.title.id.clone());
    let id = title_id.clone();
    let lower = world
        .store
        .call(move |c| {
            let held = [("1080p", 30), ("2160p", 100), ("2160p", 90)];
            let parts = want::parts(c, &id)?;
            for (part, (resolution, tenths)) in parts.iter().zip(held) {
                want::set_part_state(c, &part.id, PartState::Available)?;
                let number = part.number.unwrap_or_default();
                let path = format!("Glass.Harbor.S01E0{number}.{resolution}.WEB-DL-Z.mkv");
                let quality = format!(r#"{{"source":"web_dl","resolution":"{resolution}"}}"#);
                common::hold(c, &part.id, "shows", &path, two_hours_at(tenths), &quality)?;
            }
            c.execute(
                "UPDATE want SET body = json_set(body, '$.future', json('false'))",
                [],
            )?;
            want::fulfill(c, &id)?;
            Ok([parts[0].id.clone(), parts[1].id.clone()])
        })
        .await
        .unwrap();
    let registry = world.registry_with(&profiles, &engine);
    let call = async |operation: &str, input: Value| {
        (registry.call(context(), operation, input).await)
            .unwrap_or_else(|error| panic!("{operation}: {}", error.message))
    };

    let got = call("want_get", json!({ "want_id": want_id })).await;
    assert_eq!(got["want"]["state"], "off_target", "fulfilled");
    assert_eq!(got["want"]["progress"]["wants_better"], 2, "want_get");
    assert_eq!(got["want"]["progress"]["off_target"], 1, "want_get");
    let listed = call("want_list", json!({ "states": ["off_target"] })).await;
    let progress = &listed["items"][0]["progress"];
    assert_eq!(progress["wants_better"], 2, "want_list");
    assert_eq!(progress["off_target"], 1, "want_list");
    let title = call("title_get", json!({ "title_id": title_id, "seasons": [1] })).await;
    let flagged: Vec<&Value> = (title["media_files"].as_array().unwrap().iter())
        .filter(|file| file["wants_better"] == true)
        .map(|file| &file["part_id"])
        .collect();
    assert_eq!(flagged, [&json!(lower[0]), &json!(lower[1])], "title_get");
    let searched = call("want_search", json!({ "want_id": want_id })).await;
    assert_eq!(searched["part_ids"], json!(lower), "want_search");
}

/// #2365: Decide takes a film's Release through the Title's alternative title, and
/// `release_explain` given the Title takes it too, with the same `title_match` reason.
///
/// Mutation: `want::title_of` clearing the aliases fails on the reason.
#[tokio::test]
async fn release_explain_takes_a_release_by_an_alternative_title_as_decide_does() {
    const NAME: &str = "Rock.and.Roll.Harbor.2019.1080p.WEB-DL-GRP";
    let world = World::new();
    let tracker = FakeFeed::finding(vec![Release {
        bytes: Some(BYTES),
        ..common::release_from("fake", NAME)
    }]);
    let profiles = common::profiles(json!({"hd": {
        "levels": [{ "resolution": "1080p" }],
    }}));
    let plugins = Plugins {
        indexers: common::indexers(vec![("fake", tracker)]),
        profiles: profiles.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, _) = world
        .matched_film(
            "Rock n' Roll Harbor",
            2019,
            "hd",
            PartState::Missing,
            Some(120),
        )
        .await;
    let title_id = want.title.id.clone();
    let id = title_id.clone();
    world
        .store
        .call(move |c| {
            c.execute(
                "UPDATE title SET body = json_set(body, '$.aliases',
                     json('[\"Rock and Roll Harbor\"]')) WHERE id = ?1",
                [&id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let registry = world.registry_with(&profiles, &engine);

    let jobs = engine.search_title(title_id.clone()).await.unwrap();
    engine.tick_at(common::now()).await.unwrap();
    let steps = world.job_output(&engine, &jobs[0]).await["steps"].clone();
    let judged = (steps.as_array().unwrap().iter())
        .find(|step| step["release_name"] == NAME && step["detail"]["name"] == "judged")
        .unwrap_or_else(|| panic!("not judged: {steps:#}"));
    let title_match = |rules: &Value| {
        (rules.as_array().unwrap().iter())
            .find(|rule| rule["rule"] == "title_match")
            .unwrap()
            .clone()
    };
    let decided = title_match(&judged["detail"]["rules"]);
    assert_eq!(decided["verdict"], "accept", "Decide: {judged:#}");

    let explained = registry
        .call(
            context(),
            "release_explain",
            json!({
                "profile_id": "hd", "title_id": title_id,
                "releases": [{ "name": NAME, "bytes": BYTES }],
            }),
        )
        .await
        .unwrap_or_else(|error| panic!("release_explain: {}", error.message));
    let explained = &explained["releases"][0];
    assert_eq!(title_match(&explained["rules"]), decided, "{explained:#}");
    assert_eq!(explained["verdict"], "accept", "{explained:#}");
}

/// #2439: an English film under the default `engine.languages` (`[original]`). Given its
/// `title_id`, the Check judges a name's language as Pick Release and `release_explain`
/// do: one stating Hungarian is turned down for it with the same reason; one stating
/// English, the film's own, or nothing is taken.
///
/// Mutation: `profile_check` ignoring `title_id` fails on the `HuN` name: Level 1, its
/// language unjudged.
#[tokio::test]
async fn profile_check_given_a_title_judges_its_language_as_pick_release_does() {
    const NAMES: [(&str, bool); 3] = [
        (
            "Glass.Orchard.2019.1080p.BluRay.DD-EX.5.1.x264.HuN-GRP",
            false,
        ),
        ("Glass.Orchard.2019.1080p.BluRay.x264.ENG-GRP", true),
        ("Glass.Orchard.2019.1080p.BluRay.x264-GRP", true),
    ];
    let world = World::new();
    let tracker = FakeFeed::finding(
        (NAMES.iter())
            .map(|(name, _)| Release {
                bytes: Some(BYTES),
                ..common::release_from("fake", name)
            })
            .collect(),
    );
    let profiles = common::profiles(json!({"hd": {
        "levels": [{ "resolution": "1080p" }],
    }}));
    let plugins = Plugins {
        indexers: common::indexers(vec![("fake", tracker)]),
        profiles: profiles.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, _) = world
        .matched_film("Glass Orchard", 2019, "hd", PartState::Missing, Some(120))
        .await;
    let title_id = want.title.id.clone();
    let id = title_id.clone();
    world
        .store
        .call(move |c| {
            tag::set(c, &id, &Tag::new("english").unwrap(), TagOrigin::Added)?;
            Ok(())
        })
        .await
        .unwrap();
    let registry = world.registry_with(&profiles, &engine);
    let call = async |operation: &str, input: Value| {
        (registry.call(context(), operation, input).await)
            .unwrap_or_else(|error| panic!("{operation}: {}", error.message))
    };

    let list = call("release_list", json!({ "title_id": title_id })).await;
    for (name, taken) in NAMES {
        let row = (list["releases"].as_array().unwrap().iter())
            .find(|listed| listed["name"] == name)
            .unwrap_or_else(|| panic!("{name} not listed: {list:#}"));
        let explained = call(
            "release_explain",
            json!({
                "profile_id": "hd", "title_id": title_id,
                "releases": [{ "name": name, "bytes": BYTES }],
            }),
        )
        .await;
        let explained = &explained["releases"][0];
        let verdict = first_reject(&explained["rules"]);
        assert_eq!(verdict.is_none(), taken, "{name}: explain {explained:#}");
        assert!(
            same_pill(row["ruled_out"].as_str(), &verdict),
            "{name}: the pick list {row}"
        );

        let check = call(
            "profile_check",
            json!({
                "profile_id": "hd", "title_id": title_id,
                "release_name": name, "bytes": BYTES,
            }),
        )
        .await;
        assert_eq!(check["language_judged"], true, "{name}");
        assert_eq!(
            check["rule_reason"].as_str(),
            verdict.as_ref().map(|(_, reason)| reason.as_str()),
            "{name}: Check"
        );
    }
    let hun = (list["releases"].as_array().unwrap().iter())
        .find(|listed| listed["name"] == NAMES[0].0)
        .unwrap();
    assert_eq!(hun["ruled_out"], "Hungarian audio", "{hun}");
}

/// A Tracker that marks Hungarian as an added dub lists an English film's Release stating
/// only Hungarian. The search takes it, and the Check given that `added_dub` agrees; without
/// it, as on another Tracker, the Check turns the name down.
///
/// Mutation: `profile_check` passing no `added_dub` to `judge` fails on the first Check.
#[tokio::test]
async fn profile_check_given_an_added_dub_judges_its_language_as_pick_release_does() {
    const NAME: &str = "Glass.Orchard.2019.1080p.BluRay.x264.HUN-GRP";
    let world = World::new();
    let tracker = FakeFeed::finding(vec![Release {
        bytes: Some(BYTES),
        added_dub: Some(Language::Hungarian),
        ..common::release_from("fake", NAME)
    }]);
    let profiles = common::profiles(json!({"hd": {
        "levels": [{ "resolution": "1080p" }],
    }}));
    let plugins = Plugins {
        indexers: common::indexers(vec![("fake", tracker)]),
        profiles: profiles.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, _) = world
        .matched_film("Glass Orchard", 2019, "hd", PartState::Missing, Some(120))
        .await;
    let title_id = want.title.id.clone();
    let id = title_id.clone();
    world
        .store
        .call(move |c| {
            tag::set(c, &id, &Tag::new("english").unwrap(), TagOrigin::Added)?;
            Ok(())
        })
        .await
        .unwrap();
    let registry = world.registry_with(&profiles, &engine);
    let call = async |operation: &str, input: Value| {
        (registry.call(context(), operation, input).await)
            .unwrap_or_else(|error| panic!("{operation}: {}", error.message))
    };

    let list = call("release_list", json!({ "title_id": title_id })).await;
    let row = &list["releases"][0];
    assert_eq!(row["name"], NAME, "{list:#}");
    assert_eq!(row["ruled_out"], Value::Null, "{row:#}");

    for (added_dub, reason) in [
        (json!("hungarian"), Value::Null),
        (Value::Null, json!("Hungarian audio, not in languages")),
    ] {
        let check = call(
            "profile_check",
            json!({
                "profile_id": "hd", "title_id": title_id,
                "release_name": NAME, "bytes": BYTES, "added_dub": added_dub,
            }),
        )
        .await;
        assert_eq!(check["language_judged"], true, "{added_dub}");
        assert_eq!(check["rule_reason"], reason, "{added_dub}");
    }
}

/// #2760: a Release under a foreign title whose Tracker id is the Title's is taken by the
/// search, and `release_explain` given that id gives the same Title match. Without the id,
/// or with another film's, it is another Title. The foreign title holds the Title's name,
/// as an agreeing id needs since #2916.
///
/// Mutations: `release_of` dropping `ids` fails on the id case; `ids` read as an empty
/// default in the input fails the same; the id compared by name only fails on the other
/// film's id.
#[tokio::test]
async fn release_explain_given_a_trackers_id_matches_a_foreign_title_as_the_search_does() {
    const NAME: &str = "Uveg.Gyumolcsos.Glass.Orchard.2019.1080p.WEB-DL-GRP";
    let world = World::new();
    let ids = |imdb: &str| bowerbird_core::ExternalIds {
        imdb_id: Some(imdb.to_owned()),
        ..Default::default()
    };
    let tracker = FakeFeed::finding(vec![Release {
        bytes: Some(BYTES),
        ids: ids("tt0000042"),
        ..common::release_from("fake", NAME)
    }]);
    let profiles = common::profiles(json!({"hd": {
        "levels": [{ "resolution": "1080p" }],
    }}));
    let plugins = Plugins {
        indexers: common::indexers(vec![("fake", tracker)]),
        profiles: profiles.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, _) = world
        .matched_film("Glass Orchard", 2019, "hd", PartState::Missing, Some(120))
        .await;
    let title_id = want.title.id.clone();
    let id = title_id.clone();
    world
        .store
        .call(move |c| {
            c.execute(
                "UPDATE title SET body = json_set(body, '$.ids.imdb_id', 'tt0000042')
                 WHERE id = ?1",
                [&id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let registry = world.registry_with(&profiles, &engine);

    let jobs = engine.search_title(title_id.clone()).await.unwrap();
    engine.tick_at(common::now()).await.unwrap();
    let steps = world.job_output(&engine, &jobs[0]).await["steps"].clone();
    let judged = (steps.as_array().unwrap().iter())
        .find(|step| step["release_name"] == NAME && step["detail"]["name"] == "judged")
        .unwrap_or_else(|| panic!("not judged: {steps:#}"));
    let title_match = |rules: &Value| {
        (rules.as_array().unwrap().iter())
            .find(|rule| rule["rule"] == "title_match")
            .unwrap()
            .clone()
    };
    let decided = title_match(&judged["detail"]["rules"]);
    assert_eq!(decided["verdict"], "accept", "Decide: {judged:#}");

    let explain = async |release: Value| {
        let explained = registry
            .call(
                context(),
                "release_explain",
                json!({ "profile_id": "hd", "title_id": title_id, "releases": [release] }),
            )
            .await
            .unwrap_or_else(|error| panic!("release_explain: {}", error.message));
        explained["releases"][0].clone()
    };
    let given = explain(json!({
        "name": NAME, "bytes": BYTES, "ids": { "imdb_id": "tt0000042" }
    }))
    .await;
    assert_eq!(title_match(&given["rules"]), decided, "{given:#}");
    assert_eq!(given["verdict"], "accept", "{given:#}");

    let bare = explain(json!({ "name": NAME, "bytes": BYTES })).await;
    assert_eq!(title_match(&bare["rules"])["verdict"], "reject", "{bare:#}");
    let other = explain(json!({
        "name": NAME, "bytes": BYTES, "ids": { "imdb_id": "tt0000043" }
    }))
    .await;
    assert_eq!(
        title_match(&other["rules"])["verdict"],
        "reject",
        "{other:#}"
    );
}
