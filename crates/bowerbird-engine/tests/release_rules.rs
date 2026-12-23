//! BEHAVIORS.md 4.1, 4.2 and 4.3 (#996): what a search's Job keeps of its choice, and the
//! facts Decide is given: the film's own language and the other Titles of its name. The rules
//! themselves are tested in `src/decide/choice.rs`.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{ProfileId, TitleId};
use bowerbird_core::plugin::{PartMetadata, ReleaseDates, TitleFacts, TitleMetadata};
use bowerbird_core::store::event_log;
use bowerbird_core::{ExternalIds, Kind, Language, PartState, Release, Scope};
use bowerbird_wants::want::{self, NewWant};
use common::Rig;
use serde_json::{Value, json};

fn release(name: &str, seeders: u32) -> Release {
    Release {
        seeders: Some(seeders),
        ..common::release_from("tracker", name)
    }
}

/// A 2160p Level above 1080p, any size, and a Tracker that finds `releases`.
fn rig(releases: Vec<Release>) -> Rig {
    let profiles = json!({ "hd": common::levels(&["2160p", "1080p"]) });
    Rig::new(profiles, &FakeFeed::finding(releases))
}

/// The steps of one search for the Title.
async fn search(rig: &Rig, title_id: TitleId) -> Vec<Value> {
    let jobs = rig.engine.search_title(title_id).await.unwrap();
    rig.engine.tick_at(common::now()).await.unwrap();
    let output = rig.job_output(&rig.engine, &jobs[0]).await;
    output["steps"].as_array().unwrap().clone()
}

/// The Judged detail of the Release `name`.
fn judged<'a>(steps: &'a [Value], name: &str) -> &'a Value {
    let step = (steps.iter())
        .find(|step| step["release_name"] == name && step["detail"]["name"] == "judged")
        .unwrap_or_else(|| panic!("{name} not judged: {steps:#?}"));
    &step["detail"]
}

/// `rule`'s verdict and reason on `name`.
fn rule(steps: &[Value], name: &str, rule: &str) -> (String, String) {
    let judged = judged(steps, name);
    let decision = (judged["rules"].as_array().unwrap().iter())
        .find(|decision| decision["rule"] == rule)
        .unwrap_or_else(|| panic!("no {rule} on {name}: {judged}"));
    let text = |key: &str| decision[key].as_str().unwrap().to_owned();
    (text("verdict"), text("reason"))
}

/// #2755: the `release_chosen` event carries the Chosen step's constant and count, so a page
/// reads them without the Job.
#[tokio::test]
async fn the_release_chosen_event_carries_the_chosen_steps_reason() {
    let few = release("Dune.2021.1080p.WEB-DL-AAA", 9);
    let many = release("Dune.2021.1080p.WEB-DL-BBB", 10);
    for (found, why) in [
        (
            vec![few.clone(), many],
            json!({"decided_by": "seeders", "acceptable": 2}),
        ),
        (vec![few], json!({"decided_by": "only", "acceptable": 1})),
    ] {
        let rig = rig(found);
        let (want, _) = rig
            .matched_film("Dune", 2021, "hd", PartState::Missing, None)
            .await;
        let steps = search(&rig, want.title.id).await;
        let step = (steps.iter())
            .find(|step| step["detail"]["name"] == "chosen")
            .unwrap();
        for key in ["decided_by", "acceptable"] {
            assert_eq!(step["detail"][key], why[key], "the step's {key}");
        }
        let logged = rig.store.call(|c| event_log::after(c, None, 1000)).await;
        let chosen = (logged.unwrap().into_iter())
            .map(|logged| serde_json::to_value(logged.event).unwrap())
            .find(|event| event["name"] == "release_chosen")
            .unwrap();
        assert_eq!(chosen["why"], why, "the event's");
    }
}

/// #2814: a judged Release keeps the Tracker category it was listed under, beside its
/// languages verdict; one listed under none, and a step stored before categories were kept,
/// read with none.
#[tokio::test]
async fn a_judged_release_keeps_its_tracker_category_and_an_older_step_reads_without() {
    let bare = "Dune.2021.1080p.WEB-DL-DUB";
    let plain = "Dune.2021.1080p.BluRay-GRP";
    let listed = Release {
        category: Some("film_hun".into()),
        category_language: Some(Language::Hungarian),
        ..release(bare, 5)
    };
    let rig = rig(vec![listed, release(plain, 5)]);
    let (want, _) = rig
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    let jobs = rig.engine.search_title(want.title.id).await.unwrap();
    rig.engine.tick_at(common::now()).await.unwrap();
    let read = async |name: &str| {
        let output = rig.job_output(&rig.engine, &jobs[0]).await;
        let steps = output["steps"].as_array().unwrap();
        let category = judged(steps, name)["category"].clone();
        (category, rule(steps, name, "languages").0)
    };
    assert_eq!(read(bare).await, (json!("film_hun"), "reject".into()));
    assert_eq!(read(plain).await, (Value::Null, "accept".into()));

    rig.store
        .call(|c| {
            c.execute(
                "UPDATE step_result SET body = json_remove(body, '$.detail.category')",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(read(bare).await, (Value::Null, "reject".into()), "older");
}

/// Quiet Harbor (2019), matched to metadata whose original language is `code`.
async fn in_own_language(rig: &Rig, code: &str) -> TitleId {
    let (bus, code) = (rig.bus.clone(), code.to_owned());
    let matched = rig.store.call(move |c| {
        let new = NewWant {
            kind: Kind::Film,
            name: "Quiet Harbor".into(),
            year: Some(2019),
            ids: ExternalIds::default(),
            scope: Scope::default(),
            profile_id: ProfileId::new("hd"),
        };
        let want = want::add(c, &bus, new, "local")?;
        let metadata = TitleMetadata {
            ids: ExternalIds {
                tmdb_id: Some(7_000_001),
                ..ExternalIds::default()
            },
            parts: vec![PartMetadata {
                release_dates: ReleaseDates {
                    digital: Some("2020-01-01".into()),
                    ..ReleaseDates::default()
                },
                ..PartMetadata::default()
            }],
            facts: TitleFacts {
                original_language: Some(code),
                ..TitleFacts::default()
            },
            ..TitleMetadata::new(Kind::Film, "Quiet Harbor", Some(2019))
        };
        want::match_title(
            c,
            &bus,
            &want.id,
            &metadata,
            None,
            &bowerbird_core::date::today(),
            bowerbird_core::date::now_seconds(),
            &want::adopts_nothing(),
            None,
        )
    });
    matched.await.unwrap().title.id
}

/// A film's own language is the metadata source's original language, kept as a Tag (#1449):
/// a Release in it is the original, and a Category saying only "not English" is a dub of an
/// English film alone (4.50, #1795).
#[tokio::test]
async fn a_release_in_the_films_own_language_is_the_original() {
    let korean = "Quiet.Harbor.2019.KOREAN.1080p.BluRay.x264-GRP";
    let german = "Quiet.Harbor.2019.GERMAN.1080p.BluRay.x264-GRP";
    let foreign = "Quiet.Harbor.2019.1080p.WEB-DL.H264-GRP";
    let plain = "Quiet.Harbor.2019.1080p.BluRay.x264-GRP";
    let not_english = || Release {
        category_language: Some(Language::NotEnglish),
        ..release(foreign, 500)
    };
    for (code, found, taken) in [
        (
            "ko",
            vec![release(german, 500), release(korean, 20)],
            korean,
        ),
        ("ko", vec![not_english(), release(plain, 20)], foreign),
        ("en", vec![not_english(), release(plain, 20)], plain),
    ] {
        let rig = rig(found);
        let title_id = in_own_language(&rig, code).await;
        let steps = search(&rig, title_id).await;
        assert_eq!(rig.taken(), [taken], "{code}: {steps:#?}");
    }
}

/// #1459: with a same-named film known, a Release naming no year could be either film, and
/// a search takes it for neither, whatever its Level (#2021). A year in the name, or an id
/// the Tracker gives, settles it.
#[tokio::test]
async fn a_release_naming_no_year_is_refused_beside_a_same_named_film() {
    let yearless = "Glass.Harbor.1080p.BluRay-BARE";
    let no_level = "Glass.Harbor.720p.BluRay-BARE";
    let named = "Glass.Harbor.2021.1080p.BluRay-YEAR";
    let by_id = Release {
        ids: ExternalIds {
            tmdb_id: Some(77),
            ..Default::default()
        },
        ..release(yearless, 50)
    };
    let bare = || release(yearless, 50);
    let old = (Kind::Film, "Glass Harbor", 1984);
    let older = (Kind::Film, "Glass Harbor", 1999);
    let tower = (Kind::Film, "Glass Tower", 1984);
    let show = (Kind::Show, "Glass Harbor", 1984);
    let two = Some("fits 2 films of this name");
    let three = Some("fits 3 films of this name");
    for (beside, found, taken, refused) in [
        (vec![old], vec![bare()], None, two),
        (vec![old], vec![release(no_level, 50)], None, two),
        (vec![old], vec![bare(), release(named, 5)], Some(named), two),
        (vec![old], vec![by_id], Some(yearless), None),
        (vec![old, older], vec![bare()], None, three),
        // Another name, or a show of the same name, is no same-named Title of a film.
        (vec![tower], vec![bare()], Some(yearless), None),
        (vec![show], vec![bare()], Some(yearless), None),
    ] {
        let first = found[0].name.clone();
        let case = format!("beside {beside:?}: {first}");
        let rig = rig(found);
        for (kind, name, year) in beside {
            if kind == Kind::Film {
                rig.matched_film(name, year, "hd", PartState::Missing, None)
                    .await;
            } else {
                rig.matched_show(name, year, "hd", &[(1, 1)], None).await;
            }
        }
        let (want, _) = rig
            .matched_film("Glass Harbor", 2021, "hd", PartState::Missing, None)
            .await;
        let id = want.title.id.clone();
        rig.store
            .call(move |c| {
                c.execute(
                    "UPDATE title SET body = json_set(body, '$.ids.tmdb_id', 77) WHERE id = ?1",
                    [&id],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let steps = search(&rig, want.title.id).await;
        assert_eq!(rig.taken(), Vec::from_iter(taken), "{case}");
        let (verdict, reason) = rule(&steps, &first, "same_named");
        if let Some(refused) = refused {
            assert_eq!(
                (verdict.as_str(), reason.as_str()),
                ("reject", refused),
                "{case}"
            );
        } else {
            assert_eq!(verdict, "accept", "{case}");
        }
    }
}

/// #2460: a Job that ruled out every Release it saw serves one judged step per Release, each
/// with its reason, so a page lists each once.
#[tokio::test]
async fn a_job_that_ruled_out_three_releases_serves_each_once() {
    let names = [
        "Quiet.Orchard.2021.1080p.WEB-DL-DEAD",
        "Quiet.Orchard.2021.1080p.BluRay-DEAD",
        "Quiet.Orchard.2021.1080p.HDTV-DEAD",
    ];
    let rig = rig(names.iter().map(|name| release(name, 0)).collect());
    let (want, _) = rig
        .matched_film("Quiet Orchard", 2021, "hd", PartState::Missing, None)
        .await;
    let steps = search(&rig, want.title.id).await;
    assert!(rig.taken().is_empty(), "{:?}", rig.taken());
    let judged: Vec<&str> = (steps.iter())
        .filter(|step| step["detail"]["name"] == "judged")
        .map(|step| step["release_name"].as_str().unwrap())
        .collect();
    assert_eq!(judged, names, "{steps:#?}");
    for name in names {
        assert_eq!(rule(&steps, name, "min_seeders").0, "reject");
    }
}
