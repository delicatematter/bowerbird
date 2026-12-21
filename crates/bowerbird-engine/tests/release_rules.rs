//! BEHAVIORS.md 4.1, 4.2 and 4.3 (#996): the Rules on seeders, languages and a film's year,
//! and seeders and languages in the ranking, through a search for Dune (2021) and the Job's
//! `job_get` steps.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::store::event_log;
use bowerbird_core::{Kind, Language, LanguagePoints, PartState, Release};
use bowerbird_engine::{EngineSettings, Plugins};
use common::World;
use serde_json::{Value, json};

fn release(name: &str, seeders: u32) -> Release {
    Release {
        seeders: Some(seeders),
        ..common::release_from("fake", name)
    }
}

/// What one search for Dune (2021) under a 1080p Profile took, and its Job's steps.
struct Decided {
    taken: Vec<String>,
    steps: Vec<Value>,
    events: Vec<Value>,
}

impl Decided {
    async fn of(releases: Vec<Release>) -> Self {
        Self::in_languages(&[Language::Original.into()], releases).await
    }

    /// One search under `engine.languages` set to `languages`.
    async fn in_languages(languages: &[LanguagePoints], releases: Vec<Release>) -> Self {
        Self::beside(("Dune", 2021, None), &[], languages, releases).await
    }

    /// A search for the film `(name, year, tmdb id)` while the Titles in `same_named` are
    /// wanted too, a 2160p Level above 1080p.
    async fn beside(
        (name, year, tmdb_id): (&str, u16, Option<i64>),
        same_named: &[(Kind, &str, u16)],
        languages: &[LanguagePoints],
        releases: Vec<Release>,
    ) -> Self {
        let world = World::new();
        for (kind, name, year) in same_named {
            match kind {
                Kind::Film => {
                    world
                        .matched_film(name, *year, "hd", PartState::Missing, None)
                        .await;
                }
                Kind::Show => {
                    world.matched_show(name, *year, "hd", &[(1, 1)], None).await;
                }
            }
        }
        let plugins = Plugins {
            indexers: common::indexers(vec![("fake", FakeFeed::finding(releases))]),
            profiles: common::profiles(json!({"hd": {
                "levels": [{ "resolution": "2160p" }, { "resolution": "1080p" }],
            }})),
            ..world.plugins()
        };
        let settings = EngineSettings {
            languages: languages.to_vec(),
            ..world.settings()
        };
        let engine = world.engine(settings, plugins);
        let (want, _) = world
            .matched_film(name, year, "hd", PartState::Missing, None)
            .await;
        let title_id = want.title.id.clone();
        world
            .store
            .call(move |c| {
                // With no TMDB id, an IMDb id keeps its Want matched (#2904).
                c.execute(
                    "UPDATE title SET body = json_set(body, '$.ids.tmdb_id', ?2,
                         '$.ids.imdb_id', CASE WHEN ?2 IS NULL THEN 'tt7000001' END)
                     WHERE id = ?1",
                    (&title_id, tmdb_id),
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let jobs = engine.search_title(want.title.id).await.unwrap();
        engine.tick_at(common::now()).await.unwrap();
        let output = world.job_output(&engine, &jobs[0]).await;
        let taken = world.client.added().into_iter().map(|r| r.name).collect();
        let steps = output["steps"].as_array().unwrap().clone();
        let logged = world.store.call(|c| event_log::after(c, None, 1000));
        let events = (logged.await.unwrap().into_iter())
            .map(|logged| serde_json::to_value(logged.event).unwrap())
            .collect();
        Self {
            taken,
            steps,
            events,
        }
    }

    /// The Judged detail of the Release `name`.
    fn judged(&self, name: &str) -> &Value {
        let step = self
            .steps
            .iter()
            .find(|s| s["release_name"] == name && s["detail"]["name"] == "judged")
            .unwrap_or_else(|| panic!("{name} not judged: {:#?}", self.steps));
        &step["detail"]
    }

    /// `rule`'s verdict and reason on `name`.
    fn rule(&self, name: &str, rule: &str) -> (String, String) {
        let judged = self.judged(name);
        let decision = judged["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["rule"] == rule)
            .unwrap_or_else(|| panic!("no {rule} on {name}: {judged}"));
        let text = |key: &str| decision[key].as_str().unwrap().to_owned();
        (text("verdict"), text("reason"))
    }

    /// The Chosen step.
    fn chosen(&self) -> &Value {
        self.steps
            .iter()
            .find(|s| s["detail"]["name"] == "chosen")
            .unwrap_or_else(|| panic!("nothing chosen: {:#?}", self.steps))
    }

    /// The Chosen detail's `decided_by`.
    fn decided_by(&self) -> &Value {
        &self.chosen()["detail"]["decided_by"]
    }
}

fn unknown_seeders(name: &str) -> Release {
    Release {
        seeders: None,
        ..release(name, 0)
    }
}

/// A dead torrent Release never finishes; Usenet reports no seeders, so unknown passes.
#[tokio::test]
async fn no_seeders_is_refused_and_unknown_seeders_pass() {
    let dead = "Dune.2021.1080p.WEB-DL-DEAD";
    let unknown = "Dune.2021.1080p.WEB-DL-NZB";
    let decided = Decided::of(vec![release(dead, 0), unknown_seeders(unknown)]).await;

    assert_eq!(decided.taken, [unknown]);
    assert_eq!(
        decided.rule(dead, "min_seeders"),
        ("reject".into(), "0 seeders".into())
    );
    assert_eq!(decided.judged(dead)["ruled_out_words"], "too few seeders");
    assert_eq!(
        decided.rule(unknown, "min_seeders"),
        ("accept".into(), "seeders unknown".into())
    );
    assert_eq!(decided.judged(unknown)["ruled_out"], Value::Null);
}

/// Seeders rank by order of magnitude; the cases live in bowerbird-rules' `rank`.
#[tokio::test]
async fn seeders_rank_by_order_of_magnitude() {
    let (a, b) = ("Dune.2021.1080p.WEB-DL-AAA", "Dune.2021.1080p.WEB-DL-BBB");
    let offer = |name, seeders| Release {
        seeders: Some(seeders),
        ..release(name, 0)
    };

    let decided = Decided::of(vec![offer(a, 9), offer(b, 10)]).await;
    assert_eq!(decided.taken, [b]);
    assert_eq!(decided.decided_by(), "seeders");

    // Which of a tie is taken is left unspecified on purpose; only that one is.
    let decided = Decided::of(vec![offer(a, 41), offer(b, 49)]).await;
    assert_eq!(decided.taken.len(), 1, "{:?}", decided.taken);
    assert_eq!(decided.decided_by(), "tie");
}

/// #2755: the `release_chosen` event carries the Chosen step's constant and count, so a page
/// reads them without the Job. Mutation: `why` left None in the Decide path: no `why`.
#[tokio::test]
async fn the_release_chosen_event_carries_the_chosen_steps_reason() {
    let (a, b) = ("Dune.2021.1080p.WEB-DL-AAA", "Dune.2021.1080p.WEB-DL-BBB");
    let offer = |name, seeders| Release {
        seeders: Some(seeders),
        ..release(name, 0)
    };
    let decided = Decided::of(vec![offer(a, 9), offer(b, 10)]).await;
    let chosen = (decided.events.iter())
        .find(|event| event["name"] == "release_chosen")
        .unwrap_or_else(|| panic!("no release_chosen: {:#?}", decided.events));
    assert_eq!(&chosen["why"]["decided_by"], decided.decided_by());
    assert_eq!(chosen["why"]["decided_by"], "seeders");
    assert_eq!(chosen["why"]["acceptable"], 2);
    assert_eq!(
        chosen["why"]["acceptable"],
        decided.chosen()["detail"]["acceptable"]
    );

    let decided = Decided::of(vec![offer(a, 9)]).await;
    let chosen = (decided.events.iter())
        .find(|event| event["name"] == "release_chosen")
        .unwrap();
    assert_eq!(
        chosen["why"],
        json!({"decided_by": "only", "acceptable": 1})
    );
}

const PLAIN: &str = "Dune.2021.1080p.WEB-DL-GRP";
fn at(language: Language, points: i32) -> LanguagePoints {
    LanguagePoints::new(language, points)
}

const HUN: &str = "Dune.2021.1080p.WEB-DL.HUN-GRP";
const HUN_ENG: &str = "Dune.2021.1080p.WEB-DL.HUN.ENG-GRP";

/// Larger and with more seeders than [`PLAIN`]: the language outranks both.
fn hungarian(name: &str) -> Release {
    Release {
        bytes: Some(9_000_000_000),
        ..release(name, 500)
    }
}

fn plain() -> Release {
    Release {
        bytes: Some(4_000_000_000),
        ..release(PLAIN, 5)
    }
}

/// #1516, the default `[original]`: a plain Release is taken, a `HUN` or `HUN.ENG` one
/// never. Dune has no language Tag, so `ENG` is no original (#2049).
#[tokio::test]
async fn by_default_only_the_original_is_taken() {
    let decided = Decided::of(vec![plain(), hungarian(HUN), hungarian(HUN_ENG)]).await;
    assert_eq!(decided.taken, [PLAIN]);
    assert_eq!(
        decided.rule(PLAIN, "languages"),
        ("accept".into(), "Original audio".into())
    );
    for (dub, held) in [(HUN, "Hungarian"), (HUN_ENG, "Hungarian, English")] {
        assert_eq!(
            decided.rule(dub, "languages"),
            ("reject".into(), format!("{held} audio, not in languages"))
        );
        assert_eq!(decided.judged(dub)["ruled_out_words"], "in other languages");
    }

    for dub in [HUN, HUN_ENG] {
        let decided = Decided::of(vec![hungarian(dub)]).await;
        assert!(decided.taken.is_empty(), "{dub}: {:?}", decided.taken);
    }
}

/// Inside one Level the language with more points wins, whichever it is (#3135). A Release in
/// the other is taken when its Level has none.
#[tokio::test]
async fn the_language_with_more_points_wins_inside_a_level() {
    use Language::{Hungarian, Original};
    let decided = Decided::in_languages(
        &[at(Original, 200), at(Hungarian, 100)],
        vec![plain(), hungarian(HUN)],
    )
    .await;
    assert_eq!(decided.taken, [PLAIN]);
    assert_eq!(decided.decided_by(), "score");
    assert_eq!(
        decided.chosen()["reason"],
        "best of 2 Releases: Level 2, 1080p, Original"
    );

    let decided = Decided::in_languages(
        &[at(Original, 200), at(Hungarian, 100)],
        vec![hungarian(HUN_ENG)],
    )
    .await;
    assert_eq!(decided.taken, [HUN_ENG]);

    let decided = Decided::in_languages(
        &[at(Original, 100), at(Hungarian, 200)],
        vec![plain(), hungarian(HUN)],
    )
    .await;
    assert_eq!(decided.taken, [HUN]);
    assert_eq!(decided.decided_by(), "score");

    let decided =
        Decided::in_languages(&[at(Original, 100), at(Hungarian, 200)], vec![plain()]).await;
    assert_eq!(decided.taken, [PLAIN]);
}

/// A Level is worth more here: a language with fewer points at a better Level wins.
#[tokio::test]
async fn the_level_outranks_the_language() {
    use Language::{Hungarian, Original};
    let uhd = "Dune.2021.2160p.WEB-DL.HUN-GRP";
    let decided = Decided::in_languages(
        &[at(Original, 200), at(Hungarian, 100)],
        vec![plain(), hungarian(uhd)],
    )
    .await;
    assert_eq!(decided.taken, [uhd]);
    assert_eq!(decided.decided_by(), "level");
}

/// BEHAVIORS.md 4.50 (#1781): a bare name from a category that states Hungarian audio is
/// Hungarian; an English name there holds English too; no category language leaves the
/// name alone.
#[tokio::test]
async fn a_category_language_counts_beside_the_name() {
    use Language::{English, Hungarian, Original};
    let bare = "Dune.2021.1080p.WEB-DL-DUB";
    let english = "Dune.2021.1080p.WEB-DL.ENG-DUB";
    let dubbed = |name| Release {
        category_language: Some(Hungarian),
        ..release(name, 5)
    };

    let decided = Decided::of(vec![dubbed(bare)]).await;
    assert!(decided.taken.is_empty(), "{:?}", decided.taken);
    assert_eq!(
        decided.rule(bare, "languages"),
        ("reject".into(), "Hungarian audio, not in languages".into())
    );

    let decided = Decided::in_languages(&[Hungarian.into()], vec![dubbed(bare)]).await;
    assert_eq!(decided.taken, [bare]);

    let decided = Decided::in_languages(&[English.into()], vec![dubbed(english)]).await;
    assert_eq!(decided.taken, [english]);

    let decided = Decided::in_languages(&[Original.into()], vec![release(bare, 5)]).await;
    assert_eq!(decided.taken, [bare]);
}

/// #2814: a judged Release keeps the Tracker category it was listed under, beside its
/// languages verdict; one listed under none, and a step stored before categories were kept,
/// read with none. Mutation: `judged_step` storing no category: the category is absent.
#[tokio::test]
async fn a_judged_release_keeps_its_tracker_category_and_an_older_step_reads_without() {
    let bare = "Dune.2021.1080p.WEB-DL-DUB";
    let plain = "Dune.2021.1080p.BluRay-GRP";
    let listed = Release {
        category: Some("hd_dub".into()),
        category_language: Some(Language::Hungarian),
        ..release(bare, 5)
    };
    let world = World::new();
    let plugins = Plugins {
        indexers: common::indexers(vec![(
            "fake",
            FakeFeed::finding(vec![listed, release(plain, 5)]),
        )]),
        profiles: common::profiles(json!({"hd": {
            "levels": [{ "resolution": "1080p" }],
        }})),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, _) = world
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    let jobs = engine.search_title(want.title.id).await.unwrap();
    engine.tick_at(common::now()).await.unwrap();
    let judged = |output: &Value, name: &str| {
        let step = (output["steps"].as_array().unwrap().iter())
            .find(|s| s["release_name"] == name && s["detail"]["name"] == "judged")
            .unwrap_or_else(|| panic!("{name} not judged: {output:#}"))
            .clone();
        let languages = (step["detail"]["rules"].as_array().unwrap().iter())
            .find(|rule| rule["rule"] == "languages")
            .map(|rule| rule["verdict"].clone());
        (step["detail"]["category"].clone(), languages)
    };
    let output = world.job_output(&engine, &jobs[0]).await;
    assert_eq!(
        judged(&output, bare),
        (json!("hd_dub"), Some(json!("reject"))),
        "{output:#}"
    );
    assert_eq!(judged(&output, plain), (Value::Null, Some(json!("accept"))));

    world
        .store
        .call(|c| {
            c.execute(
                "UPDATE step_result SET body = json_remove(body, '$.detail.category')",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let output = world.job_output(&engine, &jobs[0]).await;
    assert_eq!(
        judged(&output, bare),
        (Value::Null, Some(json!("reject"))),
        "{output:#}"
    );
}

/// #1137 is gone: a Release is in the first language it states, so `MULTi.VFF` is French.
/// `MULTi` or `Dual-Audio` alone states none, so it is the original.
#[tokio::test]
async fn multi_beside_a_language_is_that_language() {
    for name in [
        "Dune.2021.MULTi.VFF.1080p.BluRay-FLO",
        "Dune.2021.MULTi.GERMAN.1080p.WEB-DL-KLM",
        "Dune.2021.FRENCH.Multi-Subs.1080p.WEB-DL-SUB",
    ] {
        let decided = Decided::of(vec![release(name, 5)]).await;
        assert!(decided.taken.is_empty(), "{name}: {:?}", decided.taken);
        let (verdict, reason) = decided.rule(name, "languages");
        assert_eq!(verdict, "reject", "{name}: {reason}");
    }
    let multi = "Dune.2021.MULTi.1080p.BluRay-FLO";
    let decided = Decided::of(vec![release(multi, 5)]).await;
    assert_eq!(decided.taken, [multi]);
}

/// What one search for Quiet Harbor (2019), its original language `code`, took, and its
/// Job's steps.
async fn in_own_language(code: &str, releases: Vec<Release>) -> (Vec<String>, Value) {
    use bowerbird_core::id::ProfileId;
    use bowerbird_core::plugin::{PartMetadata, ReleaseDates, TitleFacts, TitleMetadata};
    use bowerbird_core::{ExternalIds, Kind, Scope};
    use bowerbird_wants::want::{self, NewWant};

    let world = World::new();
    let plugins = Plugins {
        indexers: common::indexers(vec![("fake", FakeFeed::finding(releases))]),
        profiles: common::profiles(json!({"hd": {
            "levels": [{ "resolution": "1080p" }],
        }})),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let bus = world.bus.clone();
    let code = code.to_owned();
    let want = world
        .store
        .call(move |c| {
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
            let today = bowerbird_core::date::today();
            let adopts = want::adopts_nothing();
            want::match_title(
                c,
                &bus,
                &want.id,
                &metadata,
                None,
                &today,
                bowerbird_core::date::now_seconds(),
                &adopts,
                None,
            )
        })
        .await
        .unwrap();
    let jobs = engine.search_title(want.title.id).await.unwrap();
    engine.tick_at(common::now()).await.unwrap();
    let taken = world.client.added().into_iter().map(|r| r.name).collect();
    let output = world.job_output(&engine, &jobs[0]).await;
    (taken, output["steps"].clone())
}

/// A Release in the film's own language is in the original: its language Tag, from the
/// metadata source's original language, says so (#1449). A German one is still turned down.
#[tokio::test]
async fn a_release_in_the_films_own_language_is_the_original() {
    let korean = "Quiet.Harbor.2019.KOREAN.1080p.BluRay.x264-GRP";
    let german = "Quiet.Harbor.2019.GERMAN.1080p.BluRay.x264-GRP";
    let (taken, steps) =
        in_own_language("ko", vec![release(german, 500), release(korean, 20)]).await;
    assert_eq!(taken, [korean], "{steps:#}");
}

/// BEHAVIORS.md 4.50 (#1795): a bare name from a Category saying only "not English" is a dub
/// of an English film, so `[original]` refuses it; of a Korean film it may be the original.
#[tokio::test]
async fn a_not_english_category_is_a_dub_only_of_an_english_film() {
    let foreign = "Quiet.Harbor.2019.1080p.WEB-DL.H264-GRP";
    let plain = "Quiet.Harbor.2019.1080p.BluRay.x264-GRP";
    let releases = || {
        vec![
            Release {
                category_language: Some(Language::NotEnglish),
                ..release(foreign, 500)
            },
            release(plain, 20),
        ]
    };
    let (taken, steps) = in_own_language("en", releases()).await;
    assert_eq!(taken, [plain], "{steps:#}");
    let judged = (steps.as_array().unwrap().iter())
        .find(|s| s["release_name"] == foreign && s["detail"]["name"] == "judged")
        .unwrap();
    let rule = (judged["detail"]["rules"].as_array().unwrap().iter())
        .find(|r| r["rule"] == "languages")
        .unwrap();
    assert_eq!(rule["reason"], "Not english audio, not in languages");

    let (taken, steps) = in_own_language("ko", releases()).await;
    assert_eq!(taken, [foreign], "{steps:#}");
}

/// A Release naming another year is another film (a remake, the 1984 Dune), and its
/// reason names both years. One naming no year passes on its name: some Indexers strip
/// the year.
#[tokio::test]
async fn a_film_naming_another_year_is_refused_and_one_naming_none_passes() {
    let remake = "Dune.1984.1080p.BluRay-OLD";
    let yearless = "Dune.1080p.BluRay-BARE";
    let decided = Decided::of(vec![release(remake, 50), release(yearless, 5)]).await;

    assert_eq!(decided.taken, [yearless]);
    assert_eq!(
        decided.rule(remake, "title_match"),
        ("reject".into(), "year 1984, not 2021".into())
    );
    assert_eq!(
        decided.judged(remake)["ruled_out_words"],
        "for another show or film"
    );
    assert_eq!(
        decided.rule(yearless, "title_match"),
        ("accept".into(), "title \"Dune\", no year in name".into())
    );
}

/// #1459: with a same-named film known, a Release naming no year could be either film, and
/// a search takes it for neither. A year in the name, or an id the Tracker gives, settles it.
#[tokio::test]
async fn a_release_naming_no_year_is_refused_beside_a_same_named_film() {
    let film = ("Glass Harbor", 2021, Some(77));
    let same_named = [(Kind::Film, "Glass Harbor", 1984)];
    let yearless = "Glass.Harbor.1080p.BluRay-BARE";
    let named = "Glass.Harbor.2021.1080p.BluRay-YEAR";
    let decided = Decided::beside(
        film,
        &same_named,
        &[Language::Original.into()],
        vec![release(yearless, 50)],
    )
    .await;
    assert!(decided.taken.is_empty(), "{:?}", decided.taken);
    assert_eq!(
        decided.rule(yearless, "same_named"),
        ("reject".into(), "fits 2 films of this name".into())
    );
    assert_eq!(
        decided.judged(yearless)["ruled_out_words"],
        "fit more than one Title"
    );

    let both = vec![release(yearless, 50), release(named, 5)];
    let decided = Decided::beside(film, &same_named, &[Language::Original.into()], both).await;
    assert_eq!(decided.taken, [named]);

    let by_id = Release {
        ids: bowerbird_core::ExternalIds {
            tmdb_id: Some(77),
            ..Default::default()
        },
        ..release(yearless, 50)
    };
    let decided =
        Decided::beside(film, &same_named, &[Language::Original.into()], vec![by_id]).await;
    assert_eq!(decided.taken, [yearless]);
    assert_eq!(
        decided.rule(yearless, "title_match"),
        ("accept".into(), "tmdb id 77 matches".into())
    );

    let three = [
        (Kind::Film, "Glass Harbor", 1984),
        (Kind::Film, "Glass Harbor", 1999),
    ];
    let decided = Decided::beside(
        film,
        &three,
        &[Language::Original.into()],
        vec![release(yearless, 50)],
    )
    .await;
    assert_eq!(
        decided.rule(yearless, "same_named"),
        ("reject".into(), "fits 3 films of this name".into())
    );

    // Another name, or a show of the same name, is no same-named Title of a film.
    for other in [
        (Kind::Film, "Glass Tower", 1984),
        (Kind::Show, "Glass Harbor", 1984),
    ] {
        let decided = Decided::beside(
            film,
            &[other],
            &[Language::Original.into()],
            vec![release(yearless, 50)],
        )
        .await;
        assert_eq!(decided.taken, [yearless], "beside {other:?}");
    }
}

/// #2021: the title Rules come before the Profile's Levels, so a Release of another film,
/// or of a shared name, reads so even when it fits no Level.
#[tokio::test]
async fn a_title_reject_reads_before_no_level() {
    let film = ("Glass Harbor", 2021, None);
    let same_named = [(Kind::Film, "Glass Harbor", 1984)];
    let other = "Glass.Harbor.1984.720p.BluRay-OLD";
    let shared = "Glass.Harbor.720p.BluRay-BARE";
    let releases = vec![release(other, 50), release(shared, 50)];
    let decided = Decided::beside(film, &same_named, &[Language::Original.into()], releases).await;
    assert!(decided.taken.is_empty(), "{:?}", decided.taken);
    assert_eq!(
        decided.judged(other)["ruled_out_words"],
        "for another show or film"
    );
    assert_eq!(
        decided.judged(shared)["ruled_out_words"],
        "fit more than one Title"
    );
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
    let film = ("Quiet Orchard", 2021, None);
    let releases = names.iter().map(|name| release(name, 0)).collect();
    let decided = Decided::beside(film, &[], &[Language::Original.into()], releases).await;
    assert!(decided.taken.is_empty(), "{:?}", decided.taken);
    let judged: Vec<(&str, &str)> = decided
        .steps
        .iter()
        .filter(|s| s["detail"]["name"] == "judged")
        .map(|s| {
            (
                s["release_name"].as_str().unwrap(),
                s["detail"]["ruled_out_words"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        judged,
        names.map(|name| (name, "too few seeders")),
        "{:#?}",
        decided.steps
    );
}
