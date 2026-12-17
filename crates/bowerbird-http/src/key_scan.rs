//! The key scan: a run of 16 or more letters and digits, with at least one of each, looks
//! like a key. Keeping a fixture runs it, and so does the Fixture scrubber's test.

use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

/// What the scrubber leaves in place of a value.
pub(crate) const SCRUBBED: &str = "SCRUBBED";

/// A run that looks like a key: where it starts, in bytes, and how long it is. Never the
/// value: a refusal lands in logs and transcripts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyRun {
    pub start: usize,
    pub length: usize,
}

/// Every run in `text` that looks like a key, but for a query value under a parameter
/// `plain` names: `name`, or `file?name` for the parameter only on links to `file`.
pub fn key_runs(text: &str, plain: &[&str]) -> Vec<KeyRun> {
    pieces(text, plain)
        .keys
        .into_iter()
        .map(|run| KeyRun {
            start: run.start,
            length: run.len(),
        })
        .collect()
}

/// Whether `plain` names the query parameter `name` on a link to `file`.
fn names(plain: &[&str], file: &str, name: &str) -> bool {
    plain.iter().any(|id| match id.split_once('?') {
        Some((on, id)) => on == file && id == name,
        None => *id == name,
    })
}

/// A link's query pair: `?name=value`, `&name=value`, `&amp;name=value` or `;name=value`.
static QUERY: LazyLock<Regex> =
    LazyLock::new(|| regex(r#"(?:&amp;|[?&;])([A-Za-z0-9_.\[\]%-]+)=([^&;#"'\s<>\\]*)"#));

/// `-` and `_` break a run on purpose: an episode named `N2-O2-Ar-CO2-Ne-He-CH4` is no key.
static RUN: LazyLock<Regex> = LazyLock::new(|| regex(r"[A-Za-z0-9]{16,}"));

#[allow(
    clippy::expect_used,
    reason = "every pattern is a literal, and the tests run each one"
)]
fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("literal pattern compiles")
}

pub(crate) struct Pieces {
    /// What the scrubber replaces: query values not named plain, and runs outside them
    /// that look like keys.
    pub(crate) scrubbed: Vec<Range<usize>>,
    /// What the scan reports: runs that look like keys, outside values named plain.
    pub(crate) keys: Vec<Range<usize>>,
}

pub(crate) fn pieces(text: &str, plain: &[&str]) -> Pieces {
    let mut pieces = Pieces {
        scrubbed: Vec::new(),
        keys: Vec::new(),
    };
    let mut gap = 0;
    // The file of the link the pairs belong to: `details.php` in `/details.php?id=1`.
    let mut file = "";
    for pair in QUERY.captures_iter(text) {
        let (Some(whole), Some(name), Some(value)) = (pair.get(0), pair.get(1), pair.get(2)) else {
            continue;
        };
        let outside = runs(text, gap..whole.start());
        pieces.keys.extend(outside.iter().cloned());
        pieces.scrubbed.extend(outside);
        gap = whole.end();
        if whole.as_str().starts_with('?') {
            let link = &text[..whole.start()];
            file = link
                .rfind(['/', '"', '\'', ' ', '='])
                .map_or(link, |at| &link[at + 1..]);
        }
        if names(plain, file, name.as_str()) {
            continue;
        }
        pieces.keys.extend(runs(text, value.range()));
        let left = value.as_str();
        // `⟦access:…⟧`: Bowerbird's marker, standing for a value it never shows.
        let done = left.is_empty() || left.eq_ignore_ascii_case(SCRUBBED) || left.starts_with('⟦');
        if !done {
            pieces.scrubbed.push(value.range());
        }
    }
    let outside = runs(text, gap..text.len());
    pieces.keys.extend(outside.iter().cloned());
    pieces.scrubbed.extend(outside);
    pieces
}

/// Runs in `text[within]` that look like keys. 40 hex digits are an info hash.
fn runs(text: &str, within: Range<usize>) -> Vec<Range<usize>> {
    let start = within.start;
    let found = RUN.find_iter(&text[within]);
    let keys = found.filter(|run| {
        let run = run.as_str();
        let info_hash = run.len() == 40 && run.bytes().all(|b| b.is_ascii_hexdigit());
        run.bytes().any(|b| b.is_ascii_alphabetic())
            && run.bytes().any(|b| b.is_ascii_digit())
            && !info_hash
    });
    keys.map(|run| start + run.start()..start + run.end())
        .collect()
}
