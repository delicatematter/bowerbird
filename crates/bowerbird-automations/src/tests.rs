use std::collections::{BTreeMap, BTreeSet};

use bowerbird_core::condition::{HeldValues, Known, SeasonValues};
use bowerbird_core::config::ConfigKind;
use bowerbird_core::id::{AutomationId, ListId};
use bowerbird_core::plugin::{Rating, ShowStatus, ShowType, TitleFacts};
use bowerbird_core::{Kind, Tag, TagOrigin};
use serde_json::{Value, json};

use crate::{
    Action, AddSteps, Automation, AutomationEvent, Run, SHIPPED, Sample, Step, Trigger, WebhookKey,
    release_like, samples, test, too_long,
};

fn automation(item: Value) -> Automation {
    serde_json::from_value(item).unwrap()
}

fn code(trigger: Trigger, code: &str) -> Automation {
    automation(json!({"name": "one", "triggers": [trigger], "code": code}))
}

fn step(trigger: Trigger, all: impl IntoIterator<Item = (&'static str, Automation)>) -> Step {
    let all = (all.into_iter()).map(|(id, one)| (AutomationId::new(id), one));
    Step::new(all.collect(), trigger)
}

/// Runs `step` for `known` with `tags`, which it changes.
fn changed(step: &Step, known: &Known<'_>, tags: &mut BTreeMap<Tag, TagOrigin>) -> Vec<Run> {
    let title = known.values("A", crate::shown(tags));
    step.run(AutomationEvent::new(step.trigger(), title, None), tags)
}

fn names(tags: &BTreeMap<Tag, TagOrigin>) -> Vec<&str> {
    tags.keys().map(Tag::as_str).collect()
}

fn tagged(of: &[(&str, TagOrigin)]) -> BTreeMap<Tag, TagOrigin> {
    (of.iter())
        .map(|(raw, origin)| (Tag::new(raw).unwrap(), *origin))
        .collect()
}

fn facts() -> TitleFacts {
    TitleFacts {
        genres: vec!["Animation".into(), "Sci-Fi & Fantasy".into()],
        keywords: vec!["based on manga".into(), "a \"b\" \\ c".into()],
        studios: vec!["Télé Nord".into()],
        original_language: Some("ja".into()),
        countries: vec!["jp".into(), "US".into()],
        show_type: Some(ShowType::Scripted),
        rating: Rating::out_of_ten(7.8, 120),
        votes: Some(120),
        name_languages: None,
        premiere_year: None,
    }
}

const NOTHING: Known<'_> = Known {
    kind: Kind::Film,
    year: None,
    status: None,
    lists: None,
    facts: None,
    seasons: &[],
};

/// Whether an Automation of `conditions` holds for `known`.
fn holds(combine: &str, conditions: &Value, known: &Known<'_>) -> bool {
    let one = automation(
        json!({"name": "one", "triggers": ["title.metadata_refreshed"], "match": combine,
        "conditions": conditions, "actions": {"tag_add": ["hit"]}}),
    );
    assert_eq!(one.validate(), [], "{}", one.source());
    let mut tags = tagged(&[("stand-up", TagOrigin::Added), ("kids", TagOrigin::Removed)]);
    let runs = changed(
        &step(Trigger::TitleMetadataRefreshed, [("one", one)]),
        known,
        &mut tags,
    );
    assert_eq!(runs[0].error, None);
    tags.contains_key(&Tag::new("hit").unwrap())
}

#[test]
fn a_condition_tests_each_fact() {
    let said = facts();
    let lists = BTreeSet::from(["friends", "sunday-films"].map(ListId::new));
    let show = Known {
        kind: Kind::Show,
        year: Some(2013),
        status: Some(ShowStatus::Ended),
        lists: Some(&lists),
        facts: Some(&said),
        seasons: &[],
    };
    let film = Known {
        kind: Kind::Film,
        status: None,
        ..show
    };
    let empty = TitleFacts::default();
    let unknown = Known {
        facts: Some(&empty),
        ..NOTHING
    };
    type Case<'a> = (&'a Known<'a>, &'a str, &'a str, &'a [&'a str], bool);
    let cases: &[Case<'_>] = &[
        (&show, "kind", "is", &["show"], true),
        (&film, "kind", "is", &["show"], false),
        (&film, "kind", "is", &["show", "film"], true),
        (&film, "kind", "is_not", &["show"], true),
        (&show, "genre", "is", &["Drama", "animation"], true),
        (&show, "genre", "is", &["fantasy"], false),
        (&show, "genre", "contains", &["fantasy"], true),
        (&show, "genre", "is", &["sci fi and fantasy"], true),
        (&show, "genre", "is_not", &["Drama"], true),
        (&show, "genre", "is_not", &["Drama", "Animation"], false),
        (&show, "keyword", "contains", &["Manga"], true),
        (&show, "keyword", "is", &["a \"b\" \\ c"], true),
        (&show, "keyword", "is", &["\"b\""], false),
        (&show, "network", "is", &["tele nord"], true),
        (&show, "studio", "is", &["tele nord"], false),
        (&film, "studio", "is", &["tele nord"], true),
        (&film, "network", "is", &["tele nord"], false),
        (&show, "original_language", "is", &["ja"], true),
        (&show, "original_language", "is", &["jpn"], true),
        (&show, "original_language", "is", &["Japanese"], true),
        (&show, "original_language", "is", &["french"], false),
        (&show, "country", "is", &["us"], true),
        (&show, "country", "is", &["JP"], true),
        (&show, "show_type", "is", &["news", "scripted"], true),
        (&show, "status", "is", &["ended"], true),
        (&show, "genre_or_keyword", "is", &["animation"], true),
        (&show, "genre_or_keyword", "is", &["based on manga"], true),
        (&show, "genre_or_keyword", "contains", &["manga"], true),
        (
            &show,
            "genre_or_keyword",
            "is_not",
            &["based on manga"],
            false,
        ),
        (&show, "genre_or_keyword", "is_not", &["Drama"], true),
        (&show, "tag", "is", &["standup"], true),
        (&show, "tag", "contains", &["dup"], true),
        // A person took it away.
        (&show, "tag", "is", &["kids"], false),
        (&show, "tag", "is_not", &["kids"], true),
        (&show, "list", "is", &["friends"], true),
        (&show, "list", "is", &["sunday-films"], true),
        (&show, "list", "is", &["sunday"], false),
        (&show, "list", "is_not", &["friends"], false),
        (&unknown, "list", "is_not", &["friends"], true),
        (&show, "year", "from", &["2013"], true),
        (&show, "year", "from", &["2014"], false),
        (&show, "year", "to", &["2013"], true),
        (&show, "year", "to", &["2012"], false),
        (&show, "year", "is", &["2013"], true),
        (&show, "rating", "from", &["7.8"], true),
        (&show, "rating", "from", &["7.9"], false),
        (&show, "rating", "to", &["8"], true),
        (&show, "votes", "to", &["120"], true),
        // The source does not say.
        (&unknown, "original_language", "is_not", &["en"], true),
        (&unknown, "original_language", "is", &["en"], false),
        (&unknown, "year", "to", &["2050"], false),
        (&unknown, "year", "from", &["1900"], false),
        // No source was asked yet.
        (&NOTHING, "kind", "is", &["film"], true),
        (&NOTHING, "genre", "is_not", &["Drama"], false),
        (&NOTHING, "genre_or_keyword", "is_not", &["Drama"], false),
        (&NOTHING, "rating", "to", &["8"], false),
    ];
    for (known, fact, test, values, expected) in cases {
        let condition = json!({"fact": fact, "test": test, "values": values});
        let holds = holds("all", &json!([condition]), known);
        assert_eq!(holds, *expected, "{condition} for {known:?}");
    }
}

#[test]
fn conditions_hold_by_all_or_any() {
    let (yes, no) = (
        json!({"fact": "kind", "test": "is", "values": ["film"]}),
        json!({"fact": "kind", "test": "is", "values": ["show"]}),
    );
    for (combine, conditions, expected) in [
        ("all", json!([yes, yes]), true),
        ("all", json!([yes, no]), false),
        ("any", json!([no, yes]), true),
        ("any", json!([no, no]), false),
        ("all", json!([]), true),
        ("any", json!([]), true),
    ] {
        let holds = holds(combine, &conditions, &NOTHING);
        assert_eq!(holds, expected, "{combine} of {conditions}");
    }
}

#[test]
fn an_action_adds_a_fact_as_tags() {
    let said = facts();
    let show = Known {
        kind: Kind::Show,
        year: Some(2013),
        facts: Some(&said),
        ..NOTHING
    };
    let film = Known {
        kind: Kind::Film,
        ..show
    };
    for (known, fact, expected) in [
        (&show, "kind", &["show"][..]),
        (&show, "genre", &["animation", "sci-fi-fantasy"]),
        (&show, "keyword", &["a-b-c", "based-on-manga"]),
        (&show, "network", &["télé-nord"]),
        (&show, "studio", &[]),
        (&film, "studio", &["télé-nord"]),
        (&show, "original_language", &["japanese"]),
        (&show, "country", &["jp", "us"]),
        (&show, "show_type", &["scripted"]),
        (&show, "decade", &["2010s"]),
        (&NOTHING, "decade", &[]),
        (&NOTHING, "genre", &[]),
    ] {
        let one = automation(
            json!({"name": "one", "triggers": ["title.metadata_refreshed"],
            "actions": {"tag_add_facts": [fact]}}),
        );
        assert_eq!(one.validate(), []);
        let given = AddSteps::new(vec![(AutomationId::new("one"), one)]).tags("A", known);
        let given: Vec<&str> = given.iter().map(Tag::as_str).collect();
        assert_eq!(given, expected, "{fact}");
    }
}

/// A fact's Tag past the limit is left out and told of, and the rest of the run is done.
#[test]
fn a_fact_too_long_for_a_tag_fails_no_run() {
    let trigger = Trigger::TitlePlaced;
    let long = "a".repeat(Tag::MAX_CHARS + 1);
    let tag = |raw: &str| Tag::new(raw).unwrap();
    let left_out = || Action::TagTooLong { tag: tag(&long) };
    let sample = || {
        let mut sample = samples(&[trigger].into()).remove(0);
        sample.event.title.studio = Some(vec![long.clone(), "Pixar".into(), long.clone()]);
        sample
    };
    let one = automation(json!({"name": "one", "triggers": [trigger],
        "actions": {"tag_add": ["mine"], "tag_add_facts": ["studio"], "webhook_send": true},
        "webhook": {"url": "https://receiver.example/hook"}}));
    let outcome = test(&one, vec![sample()]).unwrap().remove(0);
    assert_eq!(outcome.error, None);
    let (webhook, done) = outcome.actions.split_last().unwrap();
    assert!(matches!(webhook, Action::WebhookSend { .. }), "{webhook:?}");
    let added = |raw: &str| Action::TagAdd { tag: tag(raw) };
    assert_eq!(done, [added("mine"), left_out(), added("pixar")]);

    let mut tags = BTreeMap::new();
    let ran = step(trigger, [("one", one)]).run(sample().event, &mut tags);
    assert_eq!(names(&tags), ["mine", "pixar"]);
    assert_eq!(too_long(&ran), [tag(&long)].into());

    let none = BTreeMap::new;
    let held = || tagged(&[(&long, TagOrigin::Automation)]);
    let removed = || Action::TagRemove { tag: tag(&long) };
    for (call, tags, expected) in [
        ("tag_add(event.title.studio[0])", none(), None),
        ("tag_remove(event.title.studio[0])", held(), None),
        (
            "tag_add(event.title.studio)",
            held(),
            Some(vec![added("pixar")]),
        ),
        (
            "tag_remove(event.title.studio)",
            held(),
            Some(vec![removed()]),
        ),
        ("tag_remove(event.title.studio)", none(), Some(vec![])),
    ] {
        let one = code(trigger, &format!("fn run(event) {{ [{call}] }}"));
        let outcome = test(&one, vec![Sample { tags, ..sample() }])
            .unwrap()
            .remove(0);
        let done = outcome.error.is_none().then_some(outcome.actions);
        assert_eq!(done, expected, "{call}");
    }
}

#[test]
fn conditions_and_actions_are_refused_by_field() {
    let bad = |fact: &str, test: &str, values: &[&str]| {
        let condition = json!({"fact": fact, "test": test, "values": values});
        (json!([condition]), json!({"tag_add": ["x"]}))
    };
    let does = |actions: Value| (json!([]), actions);
    for ((conditions, actions), fields) in [
        (does(json!({"tag_add": ["x"]})), &[][..]),
        (does(json!({"tag_add_facts": ["genre"]})), &[]),
        (does(json!({"tag_remove": ["x"]})), &[]),
        (does(json!({})), &["actions"]),
        (
            does(json!({"tag_add": ["stand-up"], "tag_remove": ["standup"]})),
            &["actions.tag_remove"],
        ),
        (
            does(json!({"tag_add": ["a".repeat(41)]})),
            &["actions.tag_add"],
        ),
        (bad("tag", "is", &["-"]), &["conditions.0.values.0"]),
        (bad("genre", "from", &["a"]), &["conditions.0.test"]),
        (bad("year", "contains", &["19"]), &["conditions.0.test"]),
        (
            bad("year", "from", &["1990", "2000"]),
            &["conditions.0.values"],
        ),
        (bad("genre", "is", &[]), &["conditions.0.values"]),
        (
            bad("genre", "is", &["Drama", "?"]),
            &["conditions.0.values.1"],
        ),
        (bad("kind", "is", &["movie"]), &["conditions.0.values.0"]),
        (bad("country", "is", &["Japan"]), &["conditions.0.values.0"]),
        (
            bad("original_language", "is", &["klingon"]),
            &["conditions.0.values.0"],
        ),
        (bad("year", "is", &["90s"]), &["conditions.0.values.0"]),
        (bad("rating", "from", &["11"]), &["conditions.0.values.0"]),
    ] {
        let one = automation(
            json!({"name": "one", "triggers": ["title.metadata_refreshed"],
            "conditions": conditions, "actions": actions}),
        );
        let errors = one.validate();
        let refused: Vec<&str> = errors.iter().map(|error| error.field.as_str()).collect();
        assert_eq!(refused, fields, "{conditions} {actions}");
    }
}

/// Read as a start places them, in the order they run.
fn shipped() -> AddSteps {
    let all = (SHIPPED.iter().enumerate())
        .map(|(at, (id, text))| {
            let item: Value = serde_saphyr::from_str(text).unwrap();
            let one = automation(item);
            assert_eq!(one.validate(), [], "{id}");
            assert_eq!(usize::try_from(one.priority).unwrap(), at + 1, "{id}");
            (AutomationId::new(*id), one)
        })
        .collect();
    AddSteps::new(all)
}

/// Each fact its own Tag, as the source says it, and no Tag of a country or a studio.
#[test]
fn the_shipped_automations_tag_what_a_title_is() {
    let of = |genres: &[&str], keywords: &[&str]| TitleFacts {
        genres: genres.iter().map(|&g| g.into()).collect(),
        keywords: keywords.iter().map(|&k| k.into()).collect(),
        ..TitleFacts::default()
    };
    let typed = |show_type| TitleFacts {
        show_type: Some(show_type),
        ..TitleFacts::default()
    };
    let spoken = |language: &str| TitleFacts {
        original_language: Some(language.into()),
        ..TitleFacts::default()
    };
    let from = |country: &str, facts: TitleFacts| TitleFacts {
        countries: vec![country.into()],
        ..facts
    };
    let drama = TitleFacts {
        studios: vec!["Copper Gate".into()],
        original_language: Some("en".into()),
        ..from("US", of(&["Drama", "Music"], &["copper gate"]))
    };
    let (film, show) = (Kind::Film, Kind::Show);
    let shipped = shipped();
    for (kind, year, facts, expected) in [
        (film, Some(1972), None, &["1970s"][..]),
        (film, None, Some(TitleFacts::default()), &[]),
        (
            film,
            Some(2004),
            Some(drama),
            &["2000s", "drama", "english", "music"],
        ),
        (show, None, Some(spoken("xx")), &["xx"]),
        (
            film,
            None,
            Some(of(&[], &["stand-up comedy"])),
            &["standup"],
        ),
        // A keyword alone makes no anime, whatever the country.
        (show, None, Some(from("JP", of(&[], &["anime"]))), &[]),
        (
            show,
            None,
            Some(from("JP", of(&["Animation"], &[]))),
            &["animation", "anime"],
        ),
        (
            show,
            None,
            Some(from("US", of(&["Animation"], &[]))),
            &["animation"],
        ),
        (
            film,
            None,
            Some(from("JP", of(&["Animation"], &[]))),
            &["animation"],
        ),
        (show, None, Some(typed(ShowType::Miniseries)), &[]),
        (show, None, Some(typed(ShowType::TalkShow)), &["daily"]),
        (show, None, Some(typed(ShowType::News)), &["daily"]),
    ] {
        let known = Known {
            kind,
            year,
            facts: facts.as_ref(),
            ..NOTHING
        };
        let given = shipped.tags("A", &known);
        let given: Vec<&str> = given.iter().map(Tag::as_str).collect();
        assert_eq!(given, expected, "{kind} {year:?} {facts:?}");
    }
}

/// Each sees what the one before it did. What one added stays when it fails, no longer answers it
/// or is gone.
#[test]
fn a_tag_an_automation_added_stays_whatever_becomes_of_it() {
    let second = r#"fn run(event) { if has_tag(event.title.tags, ["one"]) { [tag_add("two")] } else { [] } }"#;
    let of = |first: &str| {
        let on = Trigger::TitleMetadataRefreshed;
        step(on, [("a", code(on, first)), ("b", code(on, second))])
    };
    let mut tags = BTreeMap::new();
    changed(
        &of(r#"fn run(event) { [tag_add("one")] }"#),
        &NOTHING,
        &mut tags,
    );
    assert_eq!(names(&tags), ["one", "two"]);
    let runs = changed(&of("fn run(event) { nothing() }"), &NOTHING, &mut tags);
    assert!(
        runs[0].error.is_some() && runs[1].error.is_none(),
        "{runs:?}"
    );
    assert_eq!(names(&tags), ["one", "two"], "it fails");
    changed(&of("fn run(event) { [] }"), &NOTHING, &mut tags);
    assert_eq!(names(&tags), ["one", "two"], "no longer answered");
    changed(
        &step(Trigger::TitleMetadataRefreshed, []),
        &NOTHING,
        &mut tags,
    );
    assert_eq!(names(&tags), ["one", "two"], "gone");
}

/// An Automation removes any Tag but a person's, and adds none a person took away. Both see a
/// person's.
#[test]
fn a_persons_tags_outlast_an_automation() {
    let source = r#"fn run(event) {
        let read = if has_tag(event.title.tags, ["mine"]) { "read" } else { "not-read" };
        [tag_add(["mine", "gone", read]), tag_remove(["mine", "old", "older"])]
    }"#;
    let on = Trigger::TitleMetadataRefreshed;
    let one = step(on, [("a", code(on, source))]);
    let mut tags = tagged(&[
        ("mine", TagOrigin::Added),
        ("gone", TagOrigin::Removed),
        ("old", TagOrigin::Rule),
        ("older", TagOrigin::Classifier),
    ]);
    changed(&one, &NOTHING, &mut tags);
    let expected = tagged(&[
        ("mine", TagOrigin::Added),
        ("gone", TagOrigin::Removed),
        ("read", TagOrigin::Automation),
    ]);
    assert_eq!(tags, expected);
}

/// Automations that undo each other each run once per event, so nothing goes back and forth.
#[test]
fn automations_that_undo_each_other_run_once_each() {
    let swap = |has: &str, other: &str| {
        format!(
            r#"fn run(event) {{
                if has_tag(event.title.tags, ["{has}"]) {{ [tag_remove("{has}"), tag_add("{other}")] }}
                else {{ [tag_add("{has}"), tag_remove("{other}")] }}
            }}"#
        )
    };
    let on = Trigger::TitleMetadataRefreshed;
    for (case, second) in [
        ("the same swap", swap("one", "two")),
        ("opposite swaps", swap("two", "one")),
    ] {
        let first = swap("one", "two");
        let both = step(on, [("a", code(on, &first)), ("b", code(on, &second))]);
        let mut tags = BTreeMap::new();
        for round in 0..3 {
            let runs = changed(&both, &NOTHING, &mut tags);
            let ran: Vec<_> = runs.iter().map(|run| run.id.as_str()).collect();
            assert_eq!(ran, ["a", "b"], "{case}, run {round}");
            assert!(runs.iter().all(|run| run.error.is_none()), "{runs:?}");
            assert_eq!(names(&tags), ["two"], "{case}, run {round}");
        }
    }
}

#[test]
fn one_turned_off_or_on_another_trigger_does_not_run() {
    let on = Trigger::TitleMetadataRefreshed;
    let mut off = code(on, "fn run(event) { [] }");
    off.enabled = false;
    let other = code(Trigger::TitleRequested, "fn run(event) { [] }");
    assert!(step(on, [("a", off), ("b", other)]).is_empty());
}

/// One that fails, or never ends, does nothing and the next runs.
#[test]
fn a_failing_automation_holds_up_no_other() {
    let trigger = Trigger::TitleMatched;
    let big = automation(json!({"name": "Big", "triggers": [trigger],
        "code": "fn run(event) { if event.release.size_gb > 100.0 { [webhook_send()] } else { [] } }",
        "webhook": {"url": "https://receiver.example/hook"}}));
    let all = [
        ("a", code(trigger, "fn run(event) { throw \"no\" }")),
        ("b", code(trigger, "fn run(event) { loop { } }")),
        (
            "c",
            code(Trigger::TitleDownloadStarted, "fn run(event) { [] }"),
        ),
        ("d", big),
    ];
    let all = step(trigger, all);
    for sample in samples(&[trigger].into()) {
        let ran: Vec<_> = (all.run(sample.event, &mut BTreeMap::new()).into_iter())
            .map(|run| {
                (
                    run.id.to_string(),
                    run.error.is_some(),
                    run.webhook.is_some(),
                )
            })
            .collect();
        let expected = [
            ("a".to_owned(), true, false),
            ("b".to_owned(), true, false),
            ("d".to_owned(), false, sample.name == "Friends"),
        ];
        assert_eq!(ran, expected, "{}", sample.name);
    }
}

/// At `title.requested` conditions test only what is known then, and no test event carries more.
#[test]
fn a_condition_at_an_add_tests_only_what_is_known() {
    for (fact, value, at_add) in [
        ("kind", "film", true),
        ("year", "1995", true),
        ("list", "friends", true),
        ("tag", "kids", true),
        ("genre", "Horror", false),
        ("genre_or_keyword", "Horror", false),
        ("rating", "7", false),
        ("status", "ended", false),
    ] {
        let conditions = json!([{"fact": fact, "test": "is", "values": [value]}]);
        for (trigger, passes) in [("title.requested", at_add), ("title.identified", true)] {
            let errors = automation(json!({"name": "one", "triggers": [trigger],
                "conditions": conditions, "actions": {"webhook_send": true},
                "webhook": {"url": "https://receiver.example/hook"}}));
            let errors = errors.validate();
            assert_eq!(errors.is_empty(), passes, "{fact} at {trigger}: {errors:?}");
        }
    }
    for sample in samples(&[Trigger::TitleRequested].into()) {
        let title = sample.event.title;
        assert!(title.genre.is_none() && title.status.is_none(), "{title:?}");
        assert!(
            title.rating.is_null() && title.seasons.is_empty(),
            "{title:?}"
        );
        assert!(
            title.year.is_number() && !title.kind.is_empty(),
            "{title:?}"
        );
    }
}

/// With several triggers a condition is on what each of them knows, and a test has the events of
/// each. One trigger at least.
#[test]
fn an_automation_takes_several_triggers() {
    let of = |triggers: &[Trigger], fact: &str, value: &str| {
        automation(json!({"name": "one", "triggers": triggers,
            "conditions": [{"fact": fact, "test": "is", "values": [value]}],
            "actions": {"tag_add": ["a"]}}))
    };
    let (added, refreshed) = (Trigger::TitleRequested, Trigger::TitleMetadataRefreshed);
    let placed = Trigger::TitlePlaced;
    for (triggers, fact, value, refused) in [
        (&[refreshed, placed][..], "genre", "Drama", &[][..]),
        (&[added, refreshed], "year", "1995", &[]),
        (
            &[added, refreshed],
            "genre",
            "Drama",
            &["conditions.0.fact"],
        ),
        (&[], "genre", "Drama", &["triggers"]),
    ] {
        let errors = of(triggers, fact, value).validate();
        let fields: Vec<_> = errors.iter().map(|error| error.field.as_str()).collect();
        assert_eq!(fields, refused, "{triggers:?} {fact}");
    }

    let both = of(&[refreshed, added], "kind", "film");
    for (at, runs) in [(added, true), (refreshed, true), (placed, false)] {
        assert_eq!(!step(at, [("one", both.clone())]).is_empty(), runs, "{at}");
    }
    let outcomes = test(&both, samples(&both.triggers)).unwrap();
    let events: Vec<_> = outcomes.iter().map(|one| one.trigger).collect();
    assert_eq!(events, [[added; 4], [refreshed; 4]].concat());
}

/// Code that reads the first file runs at `title.placed`, where there always is one.
#[test]
fn a_test_event_of_placed_files_has_them() {
    let first = "fn run(event) { let first = event.title.files[0]; [] }";
    for (trigger, runs) in [(Trigger::TitlePlaced, true), (Trigger::TitleMatched, false)] {
        let errors = code(trigger, first).validate();
        assert_eq!(errors.is_empty(), runs, "{trigger}");
    }
}

/// Beside code, only the code is checked: the rest is what Reset goes back to.
#[test]
fn conditions_and_actions_beside_code_are_not_checked() {
    let trigger = Trigger::TitleRequested;
    let unfit = json!({"name": "one", "triggers": [trigger],
        "conditions": [{"fact": "genre", "test": "is", "values": ["Drama"]}],
        "actions": {"webhook_send": true}});
    assert!(!automation(unfit.clone()).validate().is_empty());
    let mut coded = unfit;
    coded["code"] = json!("fn run(event) { [] }");
    assert_eq!(automation(coded).validate(), []);
}

/// A Title of the Library is tested with a Release of its own name.
#[test]
fn a_made_up_release_has_the_titles_name() {
    let on = Trigger::TitleMatched;
    for (kind, name, expected) in [
        (
            Kind::Film,
            "Amélie's Harbor: Two",
            "Amélies.Harbor.Two.1999.1080p.BluRay.x264-GROUP",
        ),
        (
            Kind::Show,
            "Night Ferry",
            "Night.Ferry.S01.1080p.BluRay.x264-GROUP",
        ),
    ] {
        let (release, _) = release_like(on, kind, name, Some(1999)).unwrap();
        assert_eq!(release.name, expected);
    }
    assert!(release_like(Trigger::TitleIdentified, Kind::Film, "A", None).is_none());
}

/// A description is one line, and none is needed.
#[test]
fn a_description_is_one_line() {
    for (description, passes) in [
        (Value::Null, true),
        (json!(""), true),
        (json!("one"), true),
        (json!("one\ntwo"), false),
    ] {
        let item = json!({"name": "one", "triggers": ["title.metadata_refreshed"],
            "code": "fn run(event) { [] }", "description": description});
        let errors = automation(item).validate();
        let fields: Vec<_> = errors.iter().map(|error| error.field.as_str()).collect();
        let expected: &[&str] = if passes { &[] } else { &["description"] };
        assert_eq!(fields, expected, "{description}");
    }
}

/// A save refuses code that does not compile, has no `run`, or fails on any test event, and an
/// action its trigger does not take.
#[test]
fn a_save_refuses_what_a_test_event_fails() {
    let changed = Trigger::TitleMetadataRefreshed;
    for (name, trigger, source, passes) in [
        ("tags", changed, r#"fn run(event) { [tag_add("a")] }"#, true),
        ("no list", changed, "fn run(event) { 1 }", false),
        (
            "tag at an add",
            Trigger::TitleRequested,
            r#"fn run(event) { [tag_add("a")] }"#,
            true,
        ),
        (
            "not a tag",
            changed,
            r#"fn run(event) { [tag_add("!")] }"#,
            false,
        ),
        ("no run", changed, "fn other(event) { [] }", false),
        ("syntax", changed, "fn run(event) { [", false),
        (
            "unknown variable",
            changed,
            "fn run(event) { if false { x } else { [] } }",
            false,
        ),
        (
            "fails on a show only",
            changed,
            r#"fn run(event) { if event.title.kind == "show" { oops() } else { [] } }"#,
            false,
        ),
        (
            "misspelled field on a show only",
            changed,
            r#"fn run(event) { if event.title.kind == "show" { [tag_add(event.title.nme)] } else { [] } }"#,
            false,
        ),
        (
            "a fact not known yet",
            Trigger::TitleRequested,
            "fn run(event) { [tag_add(event.title.genre)] }",
            true,
        ),
    ] {
        let errors = code(trigger, source).validate();
        assert_eq!(errors.is_empty(), passes, "{name}: {errors:?}");
    }
    for fails in ["oops()", "event.title.nme"] {
        let source = format!(
            "fn run(event) {{\n  if event.title.kind == \"show\" {{ {fails} }} else {{ [] }}\n}}"
        );
        let outcomes = test(&code(changed, &source), samples(&[changed].into())).unwrap();
        let lines: Vec<_> = outcomes
            .iter()
            .map(|one| one.error.as_ref().and_then(|e| e.line))
            .collect();
        assert_eq!(lines, [None, None, Some(2), Some(2)], "{fails}");
    }
}

/// What a mark needs is known where each film, show and season has its turn.
#[test]
fn cleanup_mark_is_refused_at_other_triggers() {
    let hidden = r#"fn run(event) { if event.title.name == "x" { [cleanup_mark()] } else { [] } }"#;
    let bound = r#"fn run(event) { let mark = [cleanup_mark()]; mark }"#;
    for (triggers, passes) in [
        (&["title.enumerated"][..], true),
        (&["season.enumerated"], true),
        (&["title.enumerated", "season.enumerated"], true),
        (&["title.placed"], false),
        (&["season.enumerated", "title.placed"], false),
    ] {
        for source in [hidden, bound] {
            let one = json!({"name": "one", "triggers": triggers, "code": source});
            let errors = automation(one).validate();
            let fields: Vec<_> = errors.iter().map(|error| error.field.as_str()).collect();
            let expected: &[&str] = if passes { &[] } else { &["code"] };
            assert_eq!(fields, expected, "{triggers:?} {source}: {errors:?}");
        }
        let one = json!({"name": "one", "triggers": triggers, "actions": {"cleanup_mark": true}});
        let errors = automation(one).validate();
        assert_eq!(errors.is_empty(), passes, "{triggers:?}: {errors:?}");
        assert!(
            errors
                .iter()
                .all(|error| error.field == "actions.cleanup_mark")
        );
    }
}

/// However the code marks, a save sees that it does, and takes it.
#[test]
fn a_mark_counts_in_every_form_of_the_code() {
    for mark in [
        "cleanup_mark()",
        r#"Fn("cleanup_mark").call()"#,
        r#"#{action: "cleanup_mark"}"#,
    ] {
        let source = format!("fn run(event) {{ [{mark}] }}");
        let one = code(Trigger::TitleEnumerated, &source);
        assert!(one.deletes_files(), "{mark}");
        assert!(one.validate().is_empty(), "{mark}: {:?}", one.validate());
    }
}

/// Else a Token without `delete` could save it unseen.
#[test]
fn a_mark_whose_name_is_put_together_is_refused() {
    let source = r#"fn run(event) { [#{action: "cleanup" + "_mark"}] }"#;
    let one = code(Trigger::TitleEnumerated, source);
    assert!(!one.deletes_files());
    let errors = one.validate();
    assert_eq!(errors.len(), 1, "{errors:?}");
}

/// Whether an Automation of `condition` marks at `event`.
fn marks(condition: &Value, event: AutomationEvent) -> bool {
    let trigger = event.trigger;
    let one = automation(json!({"name": "one", "triggers": [trigger],
        "conditions": [condition], "actions": {"cleanup_mark": true}}));
    assert_eq!(one.validate(), [], "{}", one.source());
    let runs = step(trigger, [("one", one)]).run(event, &mut BTreeMap::new());
    assert_eq!(runs[0].error, None);
    runs[0].cleanup_mark
}

/// A season is judged by its own facts, a film or show by its own, and a fact not known fails
/// every test.
#[test]
fn a_condition_tests_what_is_held() {
    let held = HeldValues {
        wanted: Some(false),
        episodes_in_library: Some(8),
        episodes_total: Some(10),
        episodes_played: Some(8),
        episodes_unplayed: Some(0),
        days_since_played: Some(30),
        days_since_added: Some(200),
        size_gb: Some(42.5),
    };
    let known = Known {
        kind: Kind::Show,
        ..NOTHING
    };
    let title = |held: &HeldValues, new_episodes| {
        let mut title = known.values("A", Vec::new());
        title.held = held.clone();
        title.new_episodes = new_episodes;
        title
    };
    let unknown = HeldValues::default();
    let whole = AutomationEvent::new(Trigger::TitleEnumerated, title(&held, Some(false)), None);
    let empty = AutomationEvent::new(Trigger::TitleEnumerated, title(&unknown, None), None);
    // The show's own facts say otherwise.
    let season = |held: &HeldValues, ongoing| {
        let other = HeldValues {
            wanted: Some(true),
            size_gb: Some(900.0),
            ..HeldValues::default()
        };
        AutomationEvent::new(Trigger::SeasonEnumerated, title(&other, Some(true)), None).of_season(
            SeasonValues {
                number: 2,
                ongoing,
                held: held.clone(),
            },
        )
    };
    for (fact, test, value, expected) in [
        ("wanted", "is", "no", true),
        ("wanted", "is", "yes", false),
        ("episodes_in_library", "from", "8", true),
        ("episodes_in_library", "from", "9", false),
        ("episodes_total", "is", "10", true),
        ("episodes_total", "to", "9", false),
        ("episodes_played", "from", "8", true),
        ("episodes_played", "from", "9", false),
        ("episodes_unplayed", "is", "0", true),
        ("episodes_unplayed", "to", "0", true),
        ("days_since_played", "from", "30", true),
        ("days_since_played", "from", "31", false),
        ("days_since_added", "to", "200", true),
        ("days_since_added", "to", "199", false),
        ("size_gb", "from", "42.5", true),
        ("size_gb", "from", "43", false),
        ("size_gb", "to", "43", true),
    ] {
        let condition = json!({"fact": fact, "test": test, "values": [value]});
        assert_eq!(marks(&condition, whole.clone()), expected, "{condition}");
        assert_eq!(
            marks(&condition, season(&held, true)),
            expected,
            "season {condition}"
        );
        assert!(!marks(&condition, empty.clone()), "not known: {condition}");
        assert!(
            !marks(&condition, season(&unknown, true)),
            "not known: season {condition}"
        );
    }
    let says = |fact: &str, value: &str| json!({"fact": fact, "test": "is", "values": [value]});
    assert!(marks(&says("new_episodes", "no"), whole.clone()));
    assert!(!marks(&says("new_episodes", "yes"), whole.clone()));
    assert!(!marks(&says("new_episodes", "no"), empty));
    for ongoing in [true, false] {
        let event = season(&held, ongoing);
        assert_eq!(marks(&says("ongoing", "yes"), event.clone()), ongoing);
        assert_eq!(marks(&says("ongoing", "no"), event), !ongoing);
    }
}

/// No `is_not`: it would hold where nothing is known. No fact where its trigger has none.
#[test]
fn a_condition_that_says_nothing_is_refused() {
    for (trigger, fact, test, value, passes) in [
        ("title.enumerated", "wanted", "is", "no", true),
        ("title.enumerated", "wanted", "is", "false", false),
        ("title.enumerated", "wanted", "is_not", "yes", false),
        ("title.enumerated", "size_gb", "from", "2.5", true),
        ("title.enumerated", "size_gb", "from", "2.", false),
        ("title.enumerated", "size_gb", "from", "-1", false),
        (
            "title.enumerated",
            "days_since_played",
            "from",
            "2.5",
            false,
        ),
        ("title.enumerated", "ongoing", "is", "yes", false),
        ("season.enumerated", "ongoing", "is", "yes", true),
        ("season.enumerated", "size_gb", "contains", "4", false),
        ("title.placed", "wanted", "is", "no", false),
        ("title.placed", "size_gb", "from", "2", false),
    ] {
        let condition = json!({"fact": fact, "test": test, "values": [value]});
        let one = automation(json!({"name": "one", "triggers": [trigger],
            "conditions": [condition], "actions": {"tag_add": ["a"]}}));
        let errors = one.validate();
        assert_eq!(
            errors.is_empty(),
            passes,
            "{trigger} {condition}: {errors:?}"
        );
    }
}

/// No Automation cancels: a script that calls for it fails as at any unknown function.
#[test]
fn a_script_that_cancels_is_refused() {
    for trigger in Trigger::ALL.iter().copied() {
        let errors = code(trigger, "fn run(event) { [cancel()] }").validate();
        assert!(!errors.is_empty(), "{trigger}");
    }
}

/// The names in a JSON value's objects, down to the last.
fn shape(value: &Value, at: &str, names: &mut BTreeSet<String>) {
    if let Value::Object(object) = value {
        for (name, inner) in object {
            names.insert(format!("{at}{name}"));
            // Null, or whole: at some triggers alone.
            if name != "release" && name != "season" {
                shape(inner, &format!("{at}{name}."), names);
            }
        }
    }
}

/// An automation without code can send at every trigger, alone or beside its other actions, and the body has the
/// same names in it at each.
#[test]
fn an_action_sends_a_webhook_of_one_shape_at_every_trigger() {
    let mut shapes = BTreeSet::new();
    for trigger in Trigger::ALL.iter().copied() {
        for (actions, count) in [
            (json!({"webhook_send": true}), 1),
            (json!({"webhook_send": true, "tag_add": ["a"]}), 2),
        ] {
            let made = automation(
                json!({"name": "Tell", "triggers": [trigger], "actions": actions,
                "webhook": {"url": "https://receiver.example/hook"}}),
            );
            assert_eq!(made.validate(), [], "{trigger}");
            for outcome in test(&made, samples(&[trigger].into())).unwrap() {
                assert_eq!(outcome.actions.len(), count, "{trigger}: {outcome:?}");
                let request = (outcome.actions.iter())
                    .find_map(|action| match action {
                        Action::WebhookSend { request } => Some(request),
                        _ => None,
                    })
                    .unwrap();
                let body = serde_json::to_value(&request.body).unwrap();
                assert_eq!(body["trigger"], json!(trigger));
                assert_eq!(body["title"]["name"], json!(outcome.name));
                let mut names = BTreeSet::new();
                shape(&body, "", &mut names);
                shapes.insert(names);
            }
        }
    }
    assert_eq!(shapes.len(), 1, "{shapes:#?}");
}

/// What a save refuses of a webhook, and at which field.
#[test]
fn a_save_refuses_a_webhook_that_could_not_be_sent() {
    let secret = "automation.one.webhook.headers.x";
    let sends = "fn run(event) { [webhook_send()] }";
    let url = "https://receiver.example/hook";
    for (case, webhook, source, field) in [
        ("sent", json!({"url": url}), sends, None),
        ("no webhook", Value::Null, sends, Some("code")),
        ("no URL", json!({"url": ""}), sends, Some("webhook.url")),
        (
            "a query",
            json!({"url": "https://receiver.example/hook?wait=true"}),
            sends,
            None,
        ),
        (
            "a password in the URL",
            json!({"url": "https://a:b@receiver.example/hook"}),
            sends,
            Some("webhook.url"),
        ),
        (
            "a fragment",
            json!({"url": "https://receiver.example/hook#here"}),
            sends,
            Some("webhook.url"),
        ),
        (
            "a link-local address",
            json!({"url": "http://[fe80::1]/latest"}),
            sends,
            Some("webhook.url"),
        ),
        (
            "a header",
            json!({"url": url, "headers": {"authorization": secret, "x-team": secret}}),
            sends,
            None,
        ),
        (
            "Bowerbird's signature",
            json!({"url": url, "headers": {"x-bb-sig": secret}}),
            sends,
            Some("webhook.headers"),
        ),
        (
            "upper case",
            json!({"url": url, "headers": {"X-Team": secret}}),
            sends,
            None,
        ),
        (
            "one header in two cases",
            json!({"url": url, "headers": {"X-Team": secret, "x-team": secret}}),
            sends,
            Some("webhook.headers"),
        ),
        (
            "Bowerbird's own in upper case",
            json!({"url": url, "headers": {"Content-Type": secret}}),
            sends,
            Some("webhook.headers"),
        ),
        (
            "twice",
            json!({"url": url}),
            "fn run(event) { [webhook_send(), webhook_send()] }",
            Some("code"),
        ),
        (
            "a header from code",
            json!({"url": url}),
            r#"fn run(event) { [webhook_send(#{"X-Title": event.title.name})] }"#,
            None,
        ),
        (
            "a credential in code",
            json!({"url": url}),
            r#"fn run(event) { [webhook_send(#{"Authorization": "Bearer x"})] }"#,
            Some("code"),
        ),
        (
            "a signature from code",
            json!({"url": url}),
            r#"fn run(event) { [webhook_send(#{"X-BB-Sig": "x"})] }"#,
            Some("code"),
        ),
        (
            "two headers in one value",
            json!({"url": url}),
            r#"fn run(event) { [webhook_send(#{"x-a": "1\r\nx-b: 2"})] }"#,
            Some("code"),
        ),
    ] {
        let errors = automation(json!({"name": "one", "triggers": ["title.identified"],
            "webhook": webhook, "code": source}))
        .validate();
        let fields: Vec<_> = errors.iter().map(|error| error.field.as_str()).collect();
        assert_eq!(fields, Vec::from_iter(field), "{case}: {errors:?}");
    }
    let sends = automation(json!({"name": "one", "triggers": ["title.identified"],
        "actions": {"webhook_send": true}}));
    let fields: Vec<_> = sends.validate().into_iter().map(|e| e.field).collect();
    assert_eq!(fields, ["webhook.url"], "an action that sends nowhere");
}

/// As a receiver checks it: the body goes back in as the payload, and the key is the
/// downloaded one. Any other body, address, time or key fails.
#[test]
fn a_signature_holds_for_its_body_header_and_key_alone() {
    use aws_lc_rs::signature::{ECDSA_P384_SHA384_FIXED, UnparsedPublicKey};
    use base64::Engine as _;
    use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
    let key = || WebhookKey::read(&WebhookKey::generate().unwrap()).unwrap();
    let (mine, other) = (key(), key());
    let url = "https://receiver.example/hook";
    let body = r#"{"title":{"name":"Amélie"}}"#;
    let jws = mine.sign(url, 1_767_225_600, body).unwrap();
    let parts: Vec<&str> = jws.split('.').collect();
    assert_eq!((parts.len(), parts[1]), (3, ""), "{jws}");

    let decoded = URL_SAFE_NO_PAD.decode(parts[0]).unwrap();
    let header: Value = serde_json::from_slice(&decoded).unwrap();
    let public = mine.public().unwrap();
    assert_eq!(
        header,
        json!({"alg": "ES384", "kid": public.kid, "iat": 1_767_225_600, "url": url})
    );
    let holds = |key: &WebhookKey, header: &str, body: &str| {
        let jwk = key.public().unwrap().jwk;
        let mut point = vec![4];
        point.extend(URL_SAFE_NO_PAD.decode(jwk.x).unwrap());
        point.extend(URL_SAFE_NO_PAD.decode(jwk.y).unwrap());
        let signed = format!("{header}.{}", URL_SAFE_NO_PAD.encode(body));
        let signature = URL_SAFE_NO_PAD.decode(parts[2]).unwrap();
        UnparsedPublicKey::new(&ECDSA_P384_SHA384_FIXED, point)
            .verify(signed.as_bytes(), &signature)
            .is_ok()
    };
    assert!(holds(&mine, parts[0], body));
    assert!(!holds(&mine, parts[0], "{}"), "another body");
    let later = mine.sign(url, 1_767_225_601, body).unwrap();
    let later = later.split('.').next().unwrap();
    assert!(!holds(&mine, later, body), "another time");
    assert!(!holds(&other, parts[0], body), "another key");
    assert_ne!(other.public().unwrap().kid, public.kid);

    // The PEM is the same key: its DER ends in the point.
    let pem: String = (public.pem.lines())
        .filter(|line| !line.starts_with('-'))
        .collect();
    let der = STANDARD.decode(pem).unwrap();
    let y = URL_SAFE_NO_PAD.decode(&public.jwk.y).unwrap();
    assert!(der.ends_with(&y));
}
