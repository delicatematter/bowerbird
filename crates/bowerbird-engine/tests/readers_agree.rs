//! BEHAVIORS.md 4.52: a search, the pick list, `release_explain` and a Profile's
//! Check give one verdict and one reason for the same name, size and film. 7.14:
//! History, `job_get` and the Want give one outcome for a search.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::{JobId, TitleId};
use bowerbird_core::plugin::{MetadataSource, TrackerProtocol};
use bowerbird_core::{ExternalIds, Language, PartState, Release, RuledOut, Tag, TagOrigin, Want};
use bowerbird_profiles::{LANGUAGES, NAME_RULES};
use bowerbird_titles::{tag, want};
use common::{GB, Rig, Uncached, World, hd, levels, release_gb};
use serde_json::{Value, json};

/// Name, its Tracker category's language, and whether a language is named at all. `MULTi`
/// or Dual Audio alone names none.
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
    // As "Obsession 2025 COMPLETE UHD BLURAY-SURCODE", at 1080p to meet the Level.
    ("Glass.Orchard.2019.1080p.COMPLETE.BLURAY-GRP", None, false),
];

const BYTES: u64 = 4 * GB;

/// `name` of [`BYTES`].
fn sized(name: &str) -> Release {
    release_gb(name, 4)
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

/// The Title searched once: its Job's steps.
async fn search(rig: &Rig, title_id: &TitleId) -> Value {
    let jobs = rig.engine.search_title(title_id.clone()).await.unwrap();
    rig.engine.tick_at(common::now()).await.unwrap();
    rig.job_output(&rig.engine, &jobs[0]).await["steps"].clone()
}

/// The step of `steps` that judged `name`.
fn judged<'a>(steps: &'a Value, name: &str) -> &'a Value {
    (steps.as_array().unwrap().iter())
        .find(|step| step["release_name"] == name && step["detail"]["name"] == "judged")
        .unwrap_or_else(|| panic!("{name} not judged: {steps:#}"))
}

/// The pick list's row for `name`.
fn row<'a>(list: &'a Value, name: &str) -> &'a Value {
    (list["releases"].as_array().unwrap().iter())
        .find(|listed| listed["name"] == name)
        .unwrap_or_else(|| panic!("{name} not listed: {list:#}"))
}

/// `release_explain`'s answer for the one Release `input` holds.
async fn explain(rig: &Rig, input: Value) -> Value {
    rig.call("release_explain", input).await["releases"][0].clone()
}

/// A missing film wanted under `hd`.
async fn film(rig: &Rig, name: &str) -> TitleId {
    let (want, _) = rig
        .matched_film(name, 2019, "hd", PartState::Missing, Some(120))
        .await;
    want.title.id
}

/// Glass Orchard (2019), an English film.
async fn glass_orchard(rig: &Rig) -> TitleId {
    let title_id = film(rig, "Glass Orchard").await;
    let id = title_id.clone();
    rig.store
        .call(move |c| {
            tag::set(c, &id, &Tag::new("english").unwrap(), TagOrigin::Added)?;
            Ok(())
        })
        .await
        .unwrap();
    title_id
}

/// An English film under the default `engine.languages`. The Check and `release_explain`
/// add no Tracker or metadata call.
#[tokio::test]
async fn every_reader_gives_one_verdict_and_reason() {
    let listed = NAMES.into_iter().map(|(name, category, _)| Release {
        category_language: category,
        ..sized(name)
    });
    let tracker = FakeFeed::finding(listed.collect());
    let metadata = Arc::new(Uncached::new(Arc::new(FakeMetadataSource::default())));
    let mut world = World::new();
    // A disc image is ruled out only while this is off.
    world.storage.allow_unchecked_files = false;
    let rig = Rig::with(world, hd(), |plugins| {
        plugins.trackers = common::trackers(vec![("tracker", tracker.clone())]);
        plugins.metadata_source = metadata.clone();
    });
    let title_id = glass_orchard(&rig).await;
    rig.store
        .call(|c| {
            c.execute(
                "UPDATE part SET body = json_set(body, '$.release_dates.digital', '2019-06-01')",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();

    // The pick list before the search, so no row reads Running.
    let list = rig
        .call("title_list_releases", json!({ "title_id": title_id }))
        .await;
    let steps = search(&rig, &title_id).await;
    let (searches, metadata_calls) = (tracker.searches(), metadata.requests_sent());

    for (name, category, states) in NAMES {
        let judged = judged(&steps, name);
        let search = first_reject(&judged["detail"]["rules"]);
        assert_eq!(
            judged["detail"]["ruled_out"].is_null(),
            search.is_none(),
            "{name}: the search"
        );

        let input = json!({
            "profile_id": "hd", "name": "Glass Orchard", "year": 2019,
            "own_languages": ["english"],
            "releases": [{ "name": name, "bytes": BYTES, "category_language": category }],
        });
        let explained = explain(&rig, input).await;
        assert_eq!(first_reject(&explained["rules"]), search, "{name}: explain");
        assert_eq!(
            explained["verdict"] == "accept",
            search.is_none(),
            "{name}: explain"
        );

        let listed = row(&list, name);
        assert!(
            same_pill(listed["ruled_out"].as_str(), &search),
            "{name}: the pick list {} for {search:?}",
            listed["ruled_out"]
        );
        let reason = search.as_ref().map(|_| judged["reason"].clone());
        assert_eq!(
            listed["reason"],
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
            rig.call("profile_check", input)
        };
        let reason = |verdict: &Verdict| verdict.as_ref().map(|(_, reason)| reason.clone());
        let told = check(Some(&["english"])).await;
        assert_eq!(told["level"], 1, "{name}: Check");
        assert_eq!(told["language_judged"], true, "{name}: Check");
        assert_eq!(
            told["rule_reason"].as_str(),
            reason(&search).as_deref(),
            "{name}: Check"
        );

        // Not told the film's own languages, a name stating one is not judged by it.
        let untold = check(None).await;
        assert_eq!(untold["language_judged"], !states, "{name}: Check untold");
        let by_language = |(rule, _): &(String, String)| states && rule == LANGUAGES;
        let expected = search.filter(|verdict| !by_language(verdict));
        assert_eq!(
            untold["rule_reason"].as_str(),
            reason(&expected).as_deref(),
            "{name}: Check untold"
        );
    }
    assert_eq!(tracker.searches(), searches, "the Check searched");
    assert_eq!(metadata.requests_sent(), metadata_calls, "the Check asked");
}

/// A stand-in Tracker listing `names`, or answering with an error when `down`.
fn tracker(names: &[&str], down: bool) -> Arc<dyn TrackerProtocol> {
    let feed = FakeFeed::finding(names.iter().map(|name| sized(name)).collect());
    *feed.down.lock().unwrap() = down;
    feed
}

/// What each reader serves for the one Job of `want`'s film: History's row (`job_list`) and
/// its outcome, `job_get`'s outcome, the Want's last attempt and its miss's outcome.
async fn job_outcomes(rig: &Rig, want: &Want, job_id: &JobId) -> (Value, [Value; 4]) {
    let input = json!({ "title_id": want.title.id });
    let listed = rig.call("job_list", input).await;
    let job = listed["items"][0].clone();
    assert_eq!(job["id"], job_id.as_str(), "{listed:#}");
    let got = rig.call("job_get", json!({ "job_id": job_id })).await;
    let detail = rig.call("title_read", json!({ "want_id": want.id })).await;
    let outcomes = [
        job["outcome"].clone(),
        got["outcome"].clone(),
        detail["want"]["last_attempt"]["outcome"].clone(),
        detail["want"]["missed"][0]["outcome"].clone(),
    ];
    (job, outcomes)
}

/// Lantern Field (2019) wanted under `profile` and searched once on `trackers`.
async fn lantern_field(
    trackers: Vec<(&str, Arc<dyn TrackerProtocol>)>,
    profile: &str,
) -> (Rig, Want, JobId) {
    let profiles = json!({ "uhd": levels(&["2160p"]), "hd": levels(&["1080p"]) });
    let rig = Rig::with(World::new(), profiles, |plugins| {
        plugins.trackers = common::trackers(trackers);
    });
    let (want, _) = rig
        .matched_film(
            "Lantern Field",
            2019,
            profile,
            PartState::Missing,
            Some(120),
        )
        .await;
    let title_id = want.title.id.clone();
    let jobs = rig.engine.search_title(title_id).await.unwrap();
    rig.engine.tick_at(common::now()).await.unwrap();
    (rig, want, jobs[0].id.clone())
}

/// BEHAVIORS.md 7.14 and 7.15. The stored state stays `failed`; the outcome tells
/// the cases apart.
#[tokio::test]
async fn every_reader_gives_one_search_outcome() {
    let seen = ["Lantern.Field.2019.720p.WEB-DL-GRP"];
    let one_down = vec![
        ("answers", tracker(&[], false)),
        ("down", tracker(&[], true)),
    ];
    let nothing = ["nothing_found", "nothing_found", "nothing_found_yet"];
    for (case, trackers, [job, missed, attempt]) in [
        (
            "lists nothing",
            vec![("tracker", tracker(&[], false))],
            nothing,
        ),
        (
            "answers with an error",
            vec![("tracker", tracker(&[], true))],
            ["failed"; 3],
        ),
        ("one answers, one down", one_down, nothing),
        (
            "lists none that fit",
            vec![("tracker", tracker(&seen, false))],
            ["none_fit"; 3],
        ),
    ] {
        let (rig, want, job_id) = lantern_field(trackers, "uhd").await;
        let (row, served) = job_outcomes(&rig, &want, &job_id).await;
        assert_eq!(row["state"], "failed", "{case}");
        assert_eq!(served, [job, job, attempt, missed], "{case}");
    }
}

/// BEHAVIORS.md 5.34: a Job ended by a person's Cancel and remove reads
/// canceled on History (`job_list`), `job_get` and the Want's last search, never failed.
#[tokio::test]
async fn every_reader_gives_a_canceled_download_s_job_one_outcome() {
    let found = tracker(&["Lantern.Field.2019.1080p.WEB-DL-GRP"], false);
    let (rig, want, job_id) = lantern_field(vec![("tracker", found)], "hd").await;
    rig.tick().await;
    assert_eq!(rig.taken().len(), 1, "sent");
    rig.call("title_cancel_download", json!({ "job_id": job_id }))
        .await;
    rig.tick().await;
    let (row, served) = job_outcomes(&rig, &want, &job_id).await;
    assert_eq!(row["state"], "failed", "{row:#}");
    assert_eq!(served[..3], ["canceled"; 3], "{row:#}");
    assert!(row["canceled"].is_object(), "who canceled: {row:#}");
}

/// The tolerance: an episode held at 3 GB/h under a target of 5 GB/h and a tolerance of 0.5 GB/h.
/// `(name, GB/h in tenths, replaces the file)`.
const RELEASES: [(&str, u64, bool); 4] = [
    ("Glass.Harbor.S01E01.1080p.WEB-DL-A", 33, false),
    ("Glass.Harbor.S01E01.1080p.WEB-DL-B", 38, true),
    ("Glass.Harbor.S01E01.1080p.WEB-DL-C", 50, true),
    ("Glass.Harbor.S01E01.1080p.WEB-DL-D", 25, false),
];

/// Two hours at `tenths` tenths of a GB/h.
fn two_hours_at(tenths: u64) -> u64 {
    tenths * 2 * GB / 10
}

/// BEHAVIORS.md 2.3: the search, the pick list and `release_explain` give one
/// verdict and one reason constant for a Release nearer the target, and the Check places it at the
/// same Level and on or off target.
#[tokio::test]
async fn every_reader_gives_one_verdict_and_reason_for_the_tolerance() {
    let listed = RELEASES.map(|(name, tenths, _)| Release {
        bytes: Some(two_hours_at(tenths)),
        ..sized(name)
    });
    let profiles = json!({"hd": {
        "levels": [{ "resolution": "1080p", "min": "1.8GB/h", "max": "10GB/h",
                     "target": "5GB/h" }],
        "tolerance": "10%",
    }});
    let rig = Rig::new(profiles, &FakeFeed::finding(listed.into()));
    let want = rig
        .matched_show("Glass Harbor", 2019, "hd", &[(1, 1)], Some(120))
        .await;
    let title_id = want.title.id.clone();
    let id = title_id.clone();
    let on_disk = "Glass.Harbor.S01E01.1080p.WEB-DL-Z.mkv";
    rig.store
        .call(move |c| {
            let part = want::parts(c, &id)?.remove(0).id;
            want::set_part_state(c, &part, PartState::Available)?;
            let quality =
                r#"{"source":"web_dl","resolution":"1080p","three_d":false,"interlaced":false}"#;
            common::hold(c, &part, "shows", on_disk, two_hours_at(30), quality)?;
            Ok(())
        })
        .await
        .unwrap();

    let input = json!({ "title_id": title_id, "season": 1 });
    let list = rig.call("title_list_releases", input).await;
    let steps = search(&rig, &title_id).await;

    for (name, tenths, replaces) in RELEASES {
        let judged = judged(&steps, name);
        let search = judged["reason"].as_str().unwrap();
        assert_eq!(
            judged["detail"]["ruled_out"].is_null(),
            replaces,
            "{name}: the search: {search}"
        );

        let input = json!({
            "profile_id": "hd", "name": "Glass Harbor", "kind": "show", "running": "2h",
            "on_disk_name": on_disk, "on_disk": "6GB",
            "releases": [{ "name": name, "bytes": two_hours_at(tenths) }],
        });
        let explained = explain(&rig, input).await;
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

        let row = row(&list, name);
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

        let input = json!({
            "profile_id": "hd", "release_name": name, "bytes": two_hours_at(tenths),
            "kind": "show", "running": "2h",
        });
        let check = rig.call("profile_check", input).await;
        assert_eq!(check["level"], 1, "{name}: Check");
        assert_eq!(check["on_target"], explained["on_target"], "{name}: Check");
    }

    // A file of unknown size meets no Level with a size range, so any Level replaces it
    // (2.6). Only `release_explain` can be asked this: a held file's size is always known.
    let input = json!({
        "profile_id": "hd", "name": "Glass Harbor", "kind": "show", "running": "2h",
        "on_disk_name": on_disk,
        "releases": [{ "name": RELEASES[0].0, "bytes": two_hours_at(RELEASES[0].1) }],
    });
    let size_unknown = explain(&rig, input).await;
    let upgrade = &size_unknown["upgrade"];
    assert_eq!(upgrade["better"], true, "{upgrade}");
    assert_eq!(upgrade["reason"], "held_no_level", "{upgrade}");
    assert_eq!(upgrade["held"]["bytes_per_hour"], Value::Null, "{upgrade}");
}

/// A fulfilled Want's files that want better are judged by the done rule, a
/// higher Level or, off target, one nearer it (BEHAVIORS 2.9), by every reader. Of three
/// two-hour episodes, one is a Level below the top, one at the top above its tolerance (10 GB/h
/// against 9 ± 10%), one on target.
#[tokio::test]
async fn every_reader_counts_a_done_wants_files_that_want_better_alike() {
    let uhd = json!({"uhd": {
        "levels": [
            { "resolution": "2160p", "min": "4GB/h", "max": "20GB/h", "target": "9GB/h" },
            { "resolution": "1080p" },
        ],
        "tolerance": "10%",
    }});
    let rig = Rig::new(uhd, &FakeFeed::finding(Vec::new()));
    let episodes = [(1, 1), (1, 2), (1, 3)];
    let want = (rig.matched_show("Glass Harbor", 2019, "uhd", &episodes, Some(120))).await;
    let (want_id, title_id) = (want.id.clone(), want.title.id.clone());
    let id = title_id.clone();
    let lower = rig
        .store
        .call(move |c| {
            let held = [("1080p", 30), ("2160p", 100), ("2160p", 90)];
            let parts = want::parts(c, &id)?;
            for (part, (resolution, tenths)) in parts.iter().zip(held) {
                want::set_part_state(c, &part.id, PartState::Available)?;
                let number = part.number.unwrap_or_default();
                let path = format!("Glass.Harbor.S01E0{number}.{resolution}.WEB-DL-Z.mkv");
                let quality = format!(r#"{{"source":"web_dl","resolution":"{resolution}","three_d":false,"interlaced":false}}"#);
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

    let got = rig.call("title_read", json!({ "want_id": want_id })).await;
    assert_eq!(got["want"]["state"], "off_target", "fulfilled");
    assert_eq!(got["want"]["progress"]["wants_better"], 2, "title_read");
    assert_eq!(got["want"]["progress"]["off_target"], 1, "title_read");
    let listed = rig
        .call("title_list_wanted", json!({ "states": ["off_target"] }))
        .await;
    let progress = &listed["items"][0]["progress"];
    assert_eq!(progress["wants_better"], 2, "title_list_wanted");
    assert_eq!(progress["off_target"], 1, "title_list_wanted");
    let input = json!({ "title_id": title_id, "seasons": [1] });
    let title = rig.call("title_read", input).await;
    let flagged: Vec<&Value> = (title["media_files"].as_array().unwrap().iter())
        .filter(|file| file["wants_better"] == true)
        .map(|file| &file["part_id"])
        .collect();
    assert_eq!(flagged, [&json!(lower[0]), &json!(lower[1])], "title_read");
    // A search takes in the one on target too: the points decide.
    let searched = rig
        .call("title_search", json!({ "title_id": title_id }))
        .await;
    let searched = searched["part_ids"].as_array().unwrap().len();
    assert_eq!(searched, 3, "title_search");
}

/// Decide takes a film's Release through the Title's alternative title, or under a
/// foreign title whose Tracker id is the Title's, and `release_explain` given the Title
/// and that id takes it too, with the same `title_match` reason. Without the id, or with another
/// film's, the foreign title is another Title. It holds the Title's name, as an agreeing id needs.
#[tokio::test]
async fn release_explain_matches_a_release_to_a_title_as_decide_does() {
    const ALIAS: &str = "Rock.and.Roll.Harbor.2019.1080p.WEB-DL-GRP";
    const FOREIGN: &str = "Uveg.Gyumolcsos.Glass.Orchard.2019.1080p.WEB-DL-GRP";
    let imdb = |id: &str| ExternalIds {
        imdb_id: Some(id.to_owned()),
        ..ExternalIds::default()
    };
    let title_match = |rules: &Value| {
        (rules.as_array().unwrap().iter())
            .find(|rule| rule["rule"] == "title_match")
            .unwrap()
            .clone()
    };
    for (film_name, name, ids, others) in [
        ("Rock n' Roll Harbor", ALIAS, ExternalIds::default(), vec![]),
        (
            "Glass Orchard",
            FOREIGN,
            imdb("tt0000042"),
            vec![ExternalIds::default(), imdb("tt0000043")],
        ),
    ] {
        let found = Release {
            ids: ids.clone(),
            ..sized(name)
        };
        let rig = Rig::new(hd(), &FakeFeed::finding(vec![found]));
        let title_id = film(&rig, film_name).await;
        let imdb_id = ids.imdb_id.clone();
        rig.store
            .call(move |c| {
                match imdb_id {
                    None => c.execute(
                        "UPDATE title SET body = json_set(body, '$.aliases',
                             json('[\"Rock and Roll Harbor\"]'))",
                        [],
                    )?,
                    Some(id) => c.execute(
                        "UPDATE title SET body = json_set(body, '$.ids.imdb_id', ?1)",
                        [id],
                    )?,
                };
                Ok(())
            })
            .await
            .unwrap();

        let steps = search(&rig, &title_id).await;
        let failed = &judged(&steps, name)["detail"]["rules"];
        assert_eq!(*failed, json!([]), "{name}: Decide: {steps:#}");

        let explained = |ids: ExternalIds| {
            let input = json!({
                "profile_id": "hd", "title_id": title_id,
                "releases": [{ "name": name, "bytes": BYTES, "ids": ids }],
            });
            explain(&rig, input)
        };
        let given = explained(ids).await;
        let matched = title_match(&given["rules"]);
        assert_eq!(matched["verdict"], "accept", "{name}: {given:#}");
        assert_eq!(given["verdict"], "accept", "{name}: {given:#}");
        for ids in others {
            let other = explained(ids.clone()).await;
            let matched = title_match(&other["rules"]);
            assert_eq!(matched["verdict"], "reject", "{name}, {ids:?}: {other:#}");
        }
    }
}

/// An English film under the default `engine.languages` (`[original]`). Given its
/// `title_id`, the Check judges a name's language as Choose and `release_explain`
/// do: one stating Hungarian is turned down for it with the same reason; one stating
/// English, the film's own, or nothing is taken. One stating Hungarian on a Tracker that marks
/// it an added dub is taken by the list, and by the Check given that `added_dub`; without it,
/// as on another Tracker, the Check turns the name down.
#[tokio::test]
async fn profile_check_given_a_title_judges_its_language_as_pick_release_does() {
    const HUN: &str = "Glass.Orchard.2019.1080p.BluRay.DD-EX.5.1.x264.HuN-GRP";
    const NAMES: [(&str, bool); 3] = [
        (HUN, false),
        ("Glass.Orchard.2019.1080p.BluRay.x264.ENG-GRP", true),
        ("Glass.Orchard.2019.1080p.BluRay.x264-GRP", true),
    ];
    const DUB: &str = "Glass.Orchard.2019.1080p.BluRay.x264.HUN-GRP";
    let added_dub = Release {
        added_dub: Some(Language::Hungarian),
        ..sized(DUB)
    };
    let mut found: Vec<Release> = NAMES.iter().map(|(name, _)| sized(name)).collect();
    found.push(added_dub);
    let rig = Rig::new(hd(), &FakeFeed::finding(found));
    let title_id = glass_orchard(&rig).await;

    let list = rig
        .call("title_list_releases", json!({ "title_id": title_id }))
        .await;
    for (name, taken) in NAMES {
        let input = json!({
            "profile_id": "hd", "title_id": title_id,
            "releases": [{ "name": name, "bytes": BYTES }],
        });
        let explained = explain(&rig, input).await;
        let verdict = first_reject(&explained["rules"]);
        assert_eq!(verdict.is_none(), taken, "{name}: explain {explained:#}");
        let row = row(&list, name);
        assert!(
            same_pill(row["ruled_out"].as_str(), &verdict),
            "{name}: the pick list {row}"
        );

        let input = json!({
            "profile_id": "hd", "title_id": title_id, "release_name": name, "bytes": BYTES,
        });
        let check = rig.call("profile_check", input).await;
        assert_eq!(check["language_judged"], true, "{name}: Check");
        assert_eq!(
            check["rule_reason"].as_str(),
            verdict.as_ref().map(|(_, reason)| reason.as_str()),
            "{name}: Check"
        );
    }
    assert_eq!(row(&list, HUN)["ruled_out"], "Hungarian audio", "{HUN}");

    assert_eq!(
        row(&list, DUB)["ruled_out"],
        Value::Null,
        "{DUB}: added dub"
    );
    for (added_dub, reason) in [
        (json!("hungarian"), Value::Null),
        (Value::Null, json!("Hungarian audio, not in languages")),
    ] {
        let input = json!({
            "profile_id": "hd", "title_id": title_id,
            "release_name": DUB, "bytes": BYTES, "added_dub": added_dub,
        });
        let check = rig.call("profile_check", input).await;
        assert_eq!(check["language_judged"], true, "added dub {added_dub}");
        assert_eq!(check["rule_reason"], reason, "added dub {added_dub}");
    }
}
