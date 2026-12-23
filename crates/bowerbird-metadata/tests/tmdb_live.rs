//! Whether the made-up answers in `fixtures/tmdb` still have TMDB's format: one film and one
//! show of your choice, asked of the real TMDB, hold every field ours do, with the same types.
//! Run by hand, never by CI. It writes nothing and prints field names, never a value.
//!
//! With the v4 read access token in the environment as `TMDB_TOKEN`, from the repo root:
//!
//! ```text
//! TMDB_FILM=<id> TMDB_SHOW=<id> cargo test -p bowerbird-metadata --test tmdb_live -- --ignored
//! ```
//!
//! Take a film with a cinema and a digital date, and a show with a first season.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "a hand-run check; a failure should be loud"
)]

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{Value, json};

const FILM_PARTS: &str = "release_dates,external_ids,alternative_titles,keywords,translations";
const SHOW_PARTS: &str = "external_ids,alternative_titles,keywords,translations";

fn made_up(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/tmdb")
        .join(name);
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

async fn live(path: &str, parts: &str) -> Value {
    let token = std::env::var("TMDB_TOKEN").expect("TMDB_TOKEN: the v4 read access token");
    let url = format!(
        "{}{path}?append_to_response={parts}",
        bowerbird_metadata::tmdb::API
    );
    let answer = reqwest::Client::new()
        .get(url)
        .bearer_auth(token)
        .send()
        .await
        .expect("TMDB answers");
    assert!(answer.status().is_success(), "{path}: {}", answer.status());
    answer.json().await.expect("JSON")
}

fn id(name: &str) -> u64 {
    let id = std::env::var(name).unwrap_or_else(|_| panic!("{name}: a TMDB id"));
    id.parse().unwrap_or_else(|_| panic!("{name}: a TMDB id"))
}

#[tokio::test]
#[ignore = "calls the real TMDB; see this file's module doc"]
async fn the_made_up_answers_have_tmdbs_format() {
    let film = live(&format!("/movie/{}", id("TMDB_FILM")), FILM_PARTS).await;
    let show_path = format!("/tv/{}", id("TMDB_SHOW"));
    let show = live(&show_path, SHOW_PARTS).await;
    let season = live(&show_path, "season/1").await;
    let ours = made_up("tv_9400002_seasons_0-3.json");
    let mut drift = drift(&made_up("movie_9300001.json"), &film, "film");
    drift.extend(self::drift(&made_up("tv_9400002.json"), &show, "show"));
    let (ours, theirs) = (&ours["season/1"], &season["season/1"]);
    drift.extend(self::drift(ours, theirs, "season"));
    assert!(drift.is_empty(), "{drift:#?}");
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "true or false",
        Value::Number(_) => "a number",
        Value::String(_) => "text",
        Value::Array(_) => "a list",
        Value::Object(_) => "an object",
    }
}

/// Where `theirs` lacks a field of `ours` or holds another type there. `null` fits any type,
/// and a list is compared by its first items, as TMDB's are all alike.
fn drift(ours: &Value, theirs: &Value, at: &str) -> BTreeSet<String> {
    match (ours, theirs) {
        (Value::Null, _) | (_, Value::Null) => BTreeSet::new(),
        (Value::Object(ours), Value::Object(theirs)) => (ours.iter())
            .flat_map(|(name, value)| match theirs.get(name) {
                Some(other) => drift(value, other, &format!("{at}.{name}")),
                None => BTreeSet::from([format!("{at}.{name}: missing")]),
            })
            .collect(),
        (Value::Array(ours), Value::Array(theirs)) => match (ours.first(), theirs.first()) {
            (Some(ours), Some(theirs)) => drift(ours, theirs, &format!("{at}[0]")),
            _ => BTreeSet::new(),
        },
        _ if kind(ours) == kind(theirs) => BTreeSet::new(),
        _ => BTreeSet::from([format!("{at}: {} is now {}", kind(ours), kind(theirs))]),
    }
}

#[test]
fn drift_names_a_field_gone_or_of_another_type() {
    let ours = json!({"id": 1, "name": "A", "poster": null, "rows": [{"day": "x"}], "none": []});
    let same = json!({"id": 2, "name": null, "poster": "p", "rows": [], "none": [1], "new": 1});
    assert_eq!(drift(&ours, &same, "show"), BTreeSet::new());
    let moved = json!({"id": "2", "poster": 1, "rows": [{"day": 5}], "none": []});
    let expected = [
        "show.id: a number is now text",
        "show.name: missing",
        "show.rows[0].day: text is now a number",
    ];
    assert_eq!(
        drift(&ours, &moved, "show"),
        expected.map(str::to_owned).into()
    );
}
