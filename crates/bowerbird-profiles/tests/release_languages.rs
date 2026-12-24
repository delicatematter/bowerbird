//! BEHAVIORS.md 4.12 and 4.50: the languages a Release holds and the burned-in
//! subtitles that refuse it, through `release_explain` as a person or an agent asks it.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use std::sync::Arc;

use bowerbird_core::id::UserId;
use bowerbird_core::{CallContext, Caller, ErrorKind, OperationError, Registry};
use bowerbird_profiles::{ChainSettings, Profiles};
use serde_json::{Value, json};

const GB: u64 = 1_000_000_000;

/// The `engine.languages` setting is `[original]`, the default.
fn registry() -> Registry {
    let profiles = Profiles::shipped();
    let mut registry = Registry::default();
    bowerbird_profiles::register(
        &mut registry,
        &profiles,
        Arc::new(ChainSettings::default),
        // These tests give no `title_id`, so neither store read is called.
        Arc::new(|_| Box::pin(async { Err(OperationError::new(ErrorKind::NotFound, "no store")) })),
        Arc::new(|_, _, _| {
            Box::pin(async { Err(OperationError::new(ErrorKind::NotFound, "no store")) })
        }),
    )
    .unwrap();
    registry
}

/// `release_explain` for the film or show Quiet Meadow, in its `own` languages.
async fn explain(kind: &str, own: &[&str], releases: Value) -> Vec<Value> {
    let context = CallContext {
        caller: Caller::User(UserId::generate()),
    };
    let input = json!({
        "profile_id": "any",
        "name": "Quiet Meadow",
        "kind": kind,
        "own_languages": own,
        "releases": releases,
    });
    let output = (registry().call(context, "release_explain", input).await)
        .unwrap_or_else(|error| panic!("release_explain: {}", error.message));
    let explained = output["releases"].as_array().unwrap().clone();
    for release in &explained {
        let held: Vec<&Value> = (release["languages"].as_array().unwrap().iter())
            .map(|held| &held["language"])
            .collect();
        let judged: Vec<&Value> = release["parsed"]["languages"]
            .as_array()
            .unwrap()
            .iter()
            .collect();
        assert_eq!(
            held, judged,
            "`languages` is what Decide judged: {release:#}"
        );
    }
    explained
}

fn by_name<'a>(explained: &'a [Value], name: &str) -> &'a Value {
    (explained.iter())
        .find(|release| release["name"] == name)
        .unwrap_or_else(|| panic!("{name} not explained: {explained:#?}"))
}

/// The verdict `rule` gave.
fn verdict<'a>(release: &'a Value, rule: &str) -> &'a Value {
    let rules = release["rules"].as_array().unwrap();
    let found = rules.iter().find(|decision| decision["rule"] == rule);
    &found.unwrap_or_else(|| panic!("no {rule}: {release:#}"))["verdict"]
}

const ENGLISH_IN_HUNGARIAN: &str = "Quiet.Meadow.2021.1080p.WEB-DL.ENG.H.264-GRP";
const ENGLISH_ALONE: &str = "Quiet.Meadow.2021.1080p.WEB-DL.ENG.H.264-OTHERGRP";

/// The name and the Category add up: the Category's language is held beside the name's, and
/// each says where it came from. A second language costs nothing: the better seeded ranks first.
#[tokio::test]
async fn a_category_language_beside_a_named_one_holds_both() {
    let explained = explain(
        "film",
        &["english"],
        json!([
            {
                "name": ENGLISH_IN_HUNGARIAN,
                "bytes": 4 * GB,
                "seeders": 50,
                "category_language": "hungarian",
            },
            { "name": ENGLISH_ALONE, "bytes": 4 * GB, "seeders": 5 },
        ]),
    )
    .await;
    let both = by_name(&explained, ENGLISH_IN_HUNGARIAN);
    assert_eq!(
        both["languages"],
        json!([
            { "language": "english", "from": "name" },
            { "language": "hungarian", "from": "category" },
        ]),
        "{both:#}"
    );
    assert_eq!(both["parsed"]["languages"], json!(["english", "hungarian"]));
    assert_eq!(verdict(both, "languages"), "accept", "{both:#}");
    let ranked: Vec<&Value> = explained.iter().map(|release| &release["name"]).collect();
    assert_eq!(
        ranked,
        [ENGLISH_IN_HUNGARIAN, ENGLISH_ALONE],
        "{explained:#?}"
    );
}

/// The Tracker category a Release was listed under reads beside its languages; one
/// given none reads none.
#[tokio::test]
async fn a_release_listed_under_a_category_shows_that_category() {
    let bare = "Quiet.Meadow.2021.1080p.WEB-DL.H.264-GRP";
    let explained = explain(
        "film",
        &["english"],
        json!([
            { "name": bare, "category": "film_hun", "category_language": "hungarian" },
            { "name": ENGLISH_ALONE },
        ]),
    )
    .await;
    let listed = by_name(&explained, bare);
    assert_eq!(listed["category"], "film_hun", "{listed:#}");
    assert_eq!(
        listed["languages"],
        json!([{ "language": "hungarian", "from": "category" }]),
        "{listed:#}"
    );
    let alone = by_name(&explained, ENGLISH_ALONE);
    assert!(alone.get("category").is_none(), "{alone:#}");
}

/// A language followed by Sub or Tekst names a separate subtitle track: no audio language,
/// and nothing refused.
#[tokio::test]
async fn a_language_followed_by_sub_or_tekst_sets_no_audio_and_is_not_refused() {
    let names = [
        "Quiet.Meadow.2021.1080p.WEB-DL.HUNSUB.H.264-GRP",
        "Quiet.Meadow.2021.1080p.WEB-DL.ENGSUBS.H.264-GRP",
        "Quiet.Meadow.2021.1080p.WEB-DL.HUN.SUB.H.264-GRP",
        "Quiet.Meadow.2021.1080p.WEB-DL.ENG.Tekst.H.264-GRP",
    ];
    let releases: Vec<Value> = (names.iter())
        .map(|name| json!({ "name": name, "bytes": 4 * GB }))
        .collect();
    // A Korean film, so a stated English would be a dub and refused.
    let explained = explain("film", &["korean"], json!(releases)).await;
    for name in names {
        let release = by_name(&explained, name);
        assert_eq!(release["languages"], json!([]), "{name}");
        assert_eq!(
            verdict(release, "reject_hardcoded_subs"),
            "accept",
            "{name}"
        );
        assert_eq!(release["verdict"], "accept", "{name}: {release:#}");
    }
}

/// Only the words that mean burned in refuse.
#[tokio::test]
async fn each_burned_in_word_is_refused() {
    let words = ["HC", "SUBBED", "HARDSUB", "HARDSUBS", "KORSUB", "KORSUBS"];
    let name = |word: &str| format!("Quiet.Meadow.2021.1080p.WEBRip.{word}.H.264-GRP");
    let releases: Vec<Value> = (words.iter())
        .map(|word| json!({ "name": name(word), "bytes": 4 * GB }))
        .collect();
    let explained = explain("film", &["english"], json!(releases)).await;
    for word in words {
        let release = by_name(&explained, &name(word));
        assert_eq!(
            verdict(release, "reject_hardcoded_subs"),
            "reject",
            "{word}"
        );
        assert_eq!(release["verdict"], "reject", "{word}");
    }
}

/// A title may hold a burned-in word: only one after the title refuses.
#[tokio::test]
async fn a_burned_in_word_of_the_title_is_not_refused() {
    for (kind, title, refused) in [
        (
            "film",
            "The.Subbed.Meadow.2021.1080p",
            "The.Subbed.Meadow.2021.HC.1080p",
        ),
        (
            "film",
            "HC.Meadow.2021.1080p",
            "HC.Meadow.2021.SUBBED.1080p",
        ),
        (
            "show",
            "The.Subbed.Meadow.S01E02.1080p",
            "The.Subbed.Meadow.S01E02.HC.1080p",
        ),
    ] {
        let name = |start: &str| format!("{start}.WEB-DL.H.264-GRP");
        let releases = json!([
            { "name": name(title), "bytes": 4 * GB },
            { "name": name(refused), "bytes": 4 * GB },
        ]);
        let explained = explain(kind, &["english"], releases).await;
        for (start, verdict_is) in [(title, "accept"), (refused, "reject")] {
            let release = by_name(&explained, &name(start));
            assert_eq!(
                verdict(release, "reject_hardcoded_subs"),
                verdict_is,
                "{start}"
            );
        }
    }
}

/// Nothing stated holds no language, and the `languages` Rule reads it as the original, for
/// a film and a show alike, whatever their own language.
#[tokio::test]
async fn a_name_that_states_nothing_is_judged_as_the_original() {
    for (kind, name) in [
        ("film", "Quiet.Meadow.2021.1080p.WEB-DL.H.264-GRP"),
        ("show", "Quiet.Meadow.S01E02.1080p.WEB-DL.H.264-GRP"),
    ] {
        let explained = explain(kind, &["japanese"], json!([{ "name": name, "bytes": GB }])).await;
        let release = by_name(&explained, name);
        assert_eq!(release["languages"], json!([]), "{kind}");
        assert_eq!(
            verdict(release, "languages"),
            "accept",
            "{kind}: {release:#}"
        );
    }
}

/// On a Tracker that marks Hungarian as an added dub, a Release stating Hungarian alone, by
/// name or Category, holds the original too. One stating another language, or none, reads as
/// on any Tracker, and so does a dub in another language.
#[tokio::test]
async fn an_added_dub_stated_alone_holds_the_original_too() {
    let hungarian = |from: &str| json!({ "language": "hungarian", "from": from });
    let english = json!({ "language": "english", "from": "name" });
    let original = json!({ "language": "original", "from": "tracker" });
    for (tags, category, holds, taken) in [
        ("HUN", None, json!([hungarian("name"), original]), true),
        (
            "HUN",
            Some("hungarian"),
            json!([hungarian("name"), original]),
            true,
        ),
        (
            "MULTi.HUN",
            None,
            json!([hungarian("name"), original]),
            true,
        ),
        (
            "H.264",
            Some("hungarian"),
            json!([hungarian("category"), original]),
            true,
        ),
        (
            "HUN.ENG",
            Some("hungarian"),
            json!([hungarian("name"), english]),
            true,
        ),
        (
            "ENG",
            Some("hungarian"),
            json!([english, hungarian("category")]),
            true,
        ),
        ("H.264", None, json!([]), true),
        (
            "GERMAN",
            None,
            json!([{ "language": "german", "from": "name" }]),
            false,
        ),
    ] {
        let name = format!("Quiet.Meadow.2021.1080p.WEB-DL.{tags}-GRP");
        let release = json!({
            "name": name, "bytes": 4 * GB,
            "category_language": category, "added_dub": "hungarian",
        });
        let explained = explain("film", &["english"], json!([release])).await;
        let release = by_name(&explained, &name);
        assert_eq!(release["languages"], holds, "{tags} {category:?}");
        let verdict = verdict(release, "languages") == "accept";
        assert_eq!(verdict, taken, "{tags} {category:?}");
    }
}
