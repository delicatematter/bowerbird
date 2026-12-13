use bowerbird_core::{Access, OperationError, SecretMarker};

/// Parameters that carry a secret: `apikey`, TMDB v3's `api_key`, trackers' `passkey`,
/// `torrent_pass`, `authkey` and `;tp=`. Any name ending in `apikey` or `api_key` counts
/// too.
const SECRET_PARAMS: &[&str] = &[
    "apikey",
    "api_key",
    "access_token",
    "token",
    "passkey",
    "password",
    "torrent_pass",
    "authkey",
    "rsskey",
    "tp",
];

const REDACTED: &str = "REDACTED";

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

/// `text` with the value of every secret parameter replaced by [`REDACTED`].
pub fn redact_names(text: &str) -> String {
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
        // `%3Fpasskey`: the escape's two hex digits are not part of the name.
        if head[..name_start].ends_with('%') {
            name = name.get(2..).unwrap_or_default();
        }
        out.push_str(head);
        out.push_str(&tail[..equals]);
        let value = &tail[equals..];
        if is_secret_param(name) && !value.starts_with(SecretMarker::PREFIX) {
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

/// Where the next `=` or `%3D` starts, and its length. One pass up to the match: this
/// runs over whole response bodies, so a rescan per `=` would be quadratic.
fn next_equals(text: &str) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    bytes.iter().enumerate().find_map(|(i, &b)| match b {
        b'=' => Some((i, 1)),
        b'%' if bytes.get(i + 1) == Some(&b'3')
            && bytes
                .get(i + 2)
                .is_some_and(|d| d.eq_ignore_ascii_case(&b'd')) =>
        {
            Some((i, 3))
        }
        _ => None,
    })
}

fn is_secret_param(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    SECRET_PARAMS.contains(&name.as_str()) || name.ends_with("apikey") || name.ends_with("api_key")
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
}
