use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

use bowerbird_core::{Access, OperationError, SecretMarker};

/// Names that carry a secret, compared in lower case without `_` and `-`: trackers' `passkey`,
/// `torrent_pass`, `authkey` and `;tp=` among them.
const SECRET_NAMES: &[&str] = &[
    "token",
    "passkey",
    "password",
    "torrentpass",
    "authkey",
    "rsskey",
    "clientsecret",
    "tp",
];

/// A name ending in one of these counts too: `site_apikey`, TMDB v3's `api_key`.
const SECRET_ENDINGS: &[&str] = &[
    "apikey",
    "apitoken",
    "accesstoken",
    "authtoken",
    "refreshtoken",
];

/// A JSON member with a text value: its name, then the value up to its closing quote.
static JSON_MEMBER: LazyLock<Regex> =
    LazyLock::new(|| regex(r#""([A-Za-z0-9_-]+)"\s*:\s*"((?:[^"\\]|\\.)*)"#));

/// An HTML form field.
static INPUT: LazyLock<Regex> =
    LazyLock::new(|| regex(r#"(?i)<input\b(?:[^>"']|"[^"]*"|'[^']*')*"#));

static ATTRIBUTE: LazyLock<Regex> =
    LazyLock::new(|| regex(r#"(?i)[\s"'/](name|value)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+))"#));

#[allow(
    clippy::expect_used,
    reason = "every pattern is a literal, and the tests run each one"
)]
fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("literal pattern compiles")
}

/// What stands for a secret parameter's value.
pub const REDACTED: &str = "REDACTED";

/// `text` with each of `access`'s values marked, wherever it sits (a path, a matrix
/// parameter, percent-encoded), then the value of every secret parameter replaced by
/// [`REDACTED`]: the names catch a secret Bowerbird was never given. For anything that
/// may render an address.
pub fn redact(text: &str, access: &Access) -> String {
    redact_names(&access.mark(text))
}

/// `error` with its message and hint [`redact`]ed.
pub fn redact_error(error: OperationError, access: &Access) -> OperationError {
    OperationError {
        message: redact(&error.message, access),
        hint: error.hint.map(|hint| redact(&hint, access)),
        ..error
    }
}

/// `text` with the value of every secret parameter, JSON member and form field replaced by
/// [`REDACTED`].
pub fn redact_names(text: &str) -> String {
    redact_parameters(&redact_fields(text))
}

/// A header's `value` with every secret in it replaced by [`REDACTED`], whole if the header's
/// `name` says it is one and no marker stands in it.
pub fn redact_header(name: &str, value: &str) -> String {
    if is_secret_name(name) && !value.is_empty() && !value.contains(SecretMarker::PREFIX) {
        return REDACTED.to_owned();
    }
    redact_names(value)
}

fn redact_fields(text: &str) -> String {
    let members = JSON_MEMBER.captures_iter(text).filter_map(|found| {
        let value = found.get(2)?;
        is_secret_name(found.get(1)?.as_str()).then(|| value.range())
    });
    let inputs = INPUT.find_iter(text).filter_map(|input| {
        let mut secret = false;
        let mut value = None;
        for attribute in ATTRIBUTE.captures_iter(input.as_str()) {
            let held = (2..=4).find_map(|group| attribute.get(group))?;
            if attribute[1].eq_ignore_ascii_case("name") {
                secret = is_secret_name(held.as_str());
            } else {
                value = Some(input.start() + held.start()..input.start() + held.end());
            }
        }
        value.filter(|_| secret)
    });
    let mut values: Vec<Range<usize>> = members
        .chain(inputs)
        .filter(|value| !value.is_empty())
        .filter(|value| !text[value.clone()].starts_with(SecretMarker::PREFIX))
        .collect();
    values.sort_by_key(|value| value.start);
    let mut out = String::with_capacity(text.len());
    let mut kept = 0;
    for value in values {
        // A member can sit inside a field's value, already gone.
        if value.start >= kept {
            out.push_str(&text[kept..value.start]);
            out.push_str(REDACTED);
            kept = value.end;
        }
    }
    out.push_str(&text[kept..]);
    out
}

fn redact_parameters(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((at, equals)) = next_equals(rest) {
        let (head, tail) = rest.split_at(at);
        let name_start = head
            .char_indices()
            .rev()
            .find(|(_, c)| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-')))
            .map_or(0, |(i, c)| i + c.len_utf8());
        let mut name = &head[name_start..];
        // `%3Fpasskey`, or `%253Fpasskey` encoded twice: the escape is not part of the name.
        if head[..name_start].ends_with('%') {
            while let Some(inner) = name.strip_prefix("25") {
                name = inner;
            }
            name = name.get(2..).unwrap_or_default();
        }
        out.push_str(head);
        out.push_str(&tail[..equals]);
        let value = &tail[equals..];
        if is_secret_name(name) && !value.starts_with(SecretMarker::PREFIX) {
            // `%3D` means the address sits encoded inside another, so `%26` ends the value.
            let encoded = equals > 1;
            let end = value
                .find(|c: char| {
                    c.is_whitespace()
                        || matches!(c, '&' | ';' | '#' | '"' | '\'' | '<' | '>' | ')' | ',')
                        || (encoded && c == '%')
                })
                .unwrap_or(value.len());
            if end > 0 {
                out.push_str(REDACTED);
            }
            rest = &value[end..];
        } else {
            rest = value;
        }
    }
    out.push_str(rest);
    out
}

/// Where the next `=` starts, `%3D` and `%253D` included, and its length. One pass up to the
/// match: this runs over whole response bodies, so a rescan per `=` would be quadratic.
fn next_equals(text: &str) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    bytes.iter().enumerate().find_map(|(i, &b)| match b {
        b'=' => Some((i, 1)),
        b'%' => {
            let escape = bytes.get(i + 1..)?;
            [&b"3d"[..], b"253d"]
                .iter()
                .find(|equals| {
                    escape
                        .get(..equals.len())
                        .is_some_and(|e| e.eq_ignore_ascii_case(equals))
                })
                .map(|equals| (i, equals.len() + 1))
        }
        _ => None,
    })
}

fn is_secret_name(name: &str) -> bool {
    let name = name.replace(['_', '-'], "").to_ascii_lowercase();
    SECRET_NAMES.contains(&name.as_str())
        || SECRET_ENDINGS.iter().any(|ending| name.ends_with(ending))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_parameters_are_redacted() {
        let cases = [
            (
                "http://tracker:9696/1/api?t=search&apikey=s3cr3t",
                "http://tracker:9696/1/api?t=search&apikey=REDACTED",
            ),
            (
                "error for url (https://api.themoviedb.org/3/movie/1?api_key=abc&x=1): boom",
                "error for url (https://api.themoviedb.org/3/movie/1?api_key=REDACTED&x=1): boom",
            ),
            ("?APIKEY=a#frag", "?APIKEY=REDACTED#frag"),
            (
                "a?passkey=p&token=t&q=dune",
                "a?passkey=REDACTED&token=REDACTED&q=dune",
            ),
            ("x?monkey=banana&apikey=", "x?monkey=banana&apikey="),
            ("é?apikey=k é", "é?apikey=REDACTED é"),
            ("connection refused", "connection refused"),
            (
                "/dl?site_apikey=j&path=x",
                "/dl?site_apikey=REDACTED&path=x",
            ),
            ("q=a=b&apikey=k", "q=a=b&apikey=REDACTED"),
            (
                "https://t/download.php;tp=p;id=1",
                "https://t/download.php;tp=REDACTED;id=1",
            ),
            (
                "magnet:?tr=http%3A%2F%2Ft%2Fa%3Fpasskey%3Dp%26x%3D1",
                "magnet:?tr=http%3A%2F%2Ft%2Fa%3Fpasskey%3DREDACTED%26x%3D1",
            ),
        ];
        for (text, expected) in cases {
            assert_eq!(redact(text, &Access::default()), expected, "{text}");
        }
    }

    #[test]
    fn a_large_body_full_of_parameters_redacts_in_one_pass() {
        let body = r#"<a href="t.php?id=1&amp;cat=2">x</a> %3D "#.repeat(100_000) + "passkey=p";
        let started = std::time::Instant::now();
        let redacted = redact(&body, &Access::default());
        assert!(redacted.ends_with("passkey=REDACTED"));
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }

    #[test]
    fn the_indexers_own_values_are_marked_wherever_they_sit() {
        let access = Access::default().with("passkey", "pk-123");
        assert_eq!(
            redact(
                "https://t/rss/pk-123/x.torrent?apikey=other&passkey=pk-123",
                &access
            ),
            "https://t/rss/⟦access:passkey⟧/x.torrent?apikey=REDACTED&passkey=⟦access:passkey⟧"
        );
    }

    #[test]
    fn a_secret_outside_a_link_is_redacted_by_its_name() {
        let cases = [
            (
                r#"{"response":{"passkey":"made-up","authkey" : "ma\"de","id":"7"}}"#,
                r#"{"response":{"passkey":"REDACTED","authkey" : "REDACTED","id":"7"}}"#,
            ),
            (
                r#"{"token":"","api-token":"t"#,
                r#"{"token":"","api-token":"REDACTED"#,
            ),
            (
                r#"{"token":"⟦access:token⟧","title":"The Token"}"#,
                r#"{"token":"⟦access:token⟧","title":"The Token"}"#,
            ),
            (
                r#"<input type="text" value="made-up" name="passkey"><input name="q" value="dune">"#,
                r#"<input type="text" value="REDACTED" name="passkey"><input name="q" value="dune">"#,
            ),
            (
                "<INPUT name=rss_key value=made-up>",
                "<INPUT name=rss_key value=REDACTED>",
            ),
            (
                "?torrentpass=a&rss_key=b&api_token=c&q=dune",
                "?torrentpass=REDACTED&rss_key=REDACTED&api_token=REDACTED&q=dune",
            ),
            (
                "u=https%253A%252F%252Ft%252F%253Fpasskey%253Dmade-up%2526id%253D1",
                "u=https%253A%252F%252Ft%252F%253Fpasskey%253DREDACTED%2526id%253D1",
            ),
        ];
        for (text, expected) in cases {
            assert_eq!(redact_names(text), expected, "{text}");
        }
    }
}
