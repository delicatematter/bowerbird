//! The parsers' cases, `tests/cases/{film,show}/*.tsv`. A case is a line: a release name, then
//! `field=value` checks, with tabs between.
//!
//! - `{a|b}` in a name makes one case for each alternative; `{}` in a value is the alternative.
//! - In `names.tsv` a field the line leaves out must read empty, `version` 1 and `repack` false.
//! - `titles` holds every title with `|` between; a number list writes 3, 4, 5, 7 as `3-5,7`.
//!
//! The cases that fail must be exactly those in `known_failures.tsv`: a regression fails, and a
//! fix must delete its line.
#![allow(
    clippy::unwrap_used,
    reason = "a malformed case should fail the test loudly"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Display;
use std::fs;
use std::path::Path;

use bowerbird_core::ParsedRelease;
use bowerbird_core::plugin::Parser;
use bowerbird_profiles::parser::{FilmParser, ShowParser};

type Fields = BTreeMap<String, String>;

#[test]
fn film_cases() {
    run("film", &FilmParser);
}

#[test]
fn show_cases() {
    run("show", &ShowParser);
}

fn run(dir: &str, parser: &dyn Parser) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/cases")
        .join(dir);
    let mut known = BTreeSet::new();
    let (mut failures, mut detail) = (BTreeSet::new(), Vec::new());
    let mut seen = BTreeSet::new();
    for entry in fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let file = path.file_name().unwrap().to_str().unwrap().to_owned();
        let text = fs::read_to_string(&path).unwrap();
        let lines = text
            .lines()
            .filter(|l| !l.is_empty() && !l.starts_with('#'));
        if file == "known_failures.tsv" {
            known.extend(lines.map(str::to_owned));
            continue;
        }
        for (name, expected) in lines.flat_map(cases) {
            let actual = fields(&parser.parse(&name));
            let mut wrong = Vec::new();
            for field in expected.keys() {
                assert!(actual.contains_key(field), "{name}: no field {field}");
            }
            for (field, got) in &actual {
                let want = match expected.get(field) {
                    Some(want) => want,
                    None if file != "names.tsv" => continue,
                    None => match field.as_str() {
                        "version" => "1",
                        "repack" => "false",
                        _ => "",
                    },
                };
                if got != want {
                    wrong.push(format!("{field}: want {want:?}, got {got:?}"));
                }
            }
            let key = format!("{file}\t{name}");
            assert!(seen.insert(key.clone()), "{key} is there twice");
            if !wrong.is_empty() {
                detail.push(format!("{key}\t{}", wrong.join("; ")));
                failures.insert(key);
            }
        }
    }
    assert!(!seen.is_empty(), "no cases in {}", dir.display());

    detail.retain(|d| !known.iter().any(|k| d.starts_with(&format!("{k}\t"))));
    let fixed: Vec<_> = known.difference(&failures).cloned().collect();
    assert!(
        detail.is_empty() && fixed.is_empty(),
        "new failures:\n{}\n\nnot failing, delete from known_failures.tsv:\n{}",
        detail.join("\n"),
        fixed.join("\n"),
    );
}

/// The names a line stands for, each with the values it should read.
fn cases(line: &str) -> Vec<(String, Fields)> {
    let mut columns = line.split('\t');
    let name = columns.next().unwrap();
    let expected: Vec<_> = columns.map(|c| c.split_once('=').unwrap()).collect();
    let case = |name: String, chosen: &str| {
        let values = expected
            .iter()
            .map(|(field, value)| ((*field).to_owned(), value.replace("{}", chosen)));
        (name, values.collect())
    };
    let group = name.match_indices('{').find_map(|(open, _)| {
        let inner = &name[open + 1..];
        let inner = &inner[..inner.find('}')?];
        inner.contains('|').then_some((open, inner))
    });
    let Some((open, inner)) = group else {
        return vec![case(name.to_owned(), "{}")];
    };
    let (before, after) = (&name[..open], &name[open + inner.len() + 2..]);
    inner
        .split('|')
        .map(|chosen| case(format!("{before}{chosen}{after}"), chosen))
        .collect()
}

fn fields(parsed: &ParsedRelease) -> Fields {
    fn text<T: Display>(value: Option<&T>) -> String {
        value.map(ToString::to_string).unwrap_or_default()
    }
    let languages: Vec<_> = parsed
        .languages
        .iter()
        .map(|l| {
            serde_json::to_value(l)
                .unwrap()
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    let quality = &parsed.quality;
    [
        ("titles", parsed.titles.join("|")),
        ("year", text(parsed.year.as_ref())),
        ("seasons", ranges(&parsed.seasons)),
        ("season_part", text(parsed.season_part.as_ref())),
        ("numbers", ranges(&parsed.numbers)),
        ("absolute_numbers", ranges(&parsed.absolute_numbers)),
        ("air_date", text(parsed.air_date.as_ref())),
        ("edition", text(parsed.edition.as_ref())),
        ("source", text(quality.source.as_ref())),
        ("resolution", text(quality.resolution.as_ref())),
        ("modifier", text(quality.modifier.as_ref())),
        ("version", parsed.revision.version.to_string()),
        ("repack", parsed.revision.repack.to_string()),
        ("languages", languages.join(",")),
        ("hardcoded_subs", text(parsed.hardcoded_subs.as_ref())),
        ("group", text(parsed.group.as_ref())),
    ]
    .map(|(field, value)| (field.to_owned(), value))
    .into()
}

fn ranges(numbers: &[u32]) -> String {
    numbers
        .chunk_by(|a, b| *b == a + 1)
        .map(|run| match run {
            [first, .., last] => format!("{first}-{last}"),
            _ => run[0].to_string(),
        })
        .collect::<Vec<_>>()
        .join(",")
}
