/// Query parameters that carry a secret: Torznab's `apikey`, TMDB v3's `api_key`,
/// private trackers' `passkey`. Any name ending in `apikey` or `api_key` counts too,
/// such as Jackett's `jackett_apikey`.
const SECRET_PARAMS: &[&str] = &[
    "apikey",
    "api_key",
    "access_token",
    "token",
    "passkey",
    "password",
];

const REDACTED: &str = "REDACTED";

/// `text` with the value of every secret query parameter replaced by [`REDACTED`].
/// For anything that may render a URL.
pub(crate) fn redact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(eq) = rest.find('=') {
        let (head, tail) = rest.split_at(eq);
        let name_start = head
            .char_indices()
            .rev()
            .find(|(_, c)| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-')))
            .map_or(0, |(i, c)| i + c.len_utf8());
        let name = &head[name_start..];
        out.push_str(head);
        out.push('=');
        let value = &tail[1..];
        if is_secret_param(name) {
            let end = value
                .find(|c: char| {
                    c.is_whitespace() || matches!(c, '&' | '#' | '"' | '\'' | '<' | '>' | ')' | ',')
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
                "http://prowlarr:9696/1/api?t=caps&apikey=s3cr3t",
                "http://prowlarr:9696/1/api?t=caps&apikey=REDACTED",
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
                "/dl?jackett_apikey=j&path=x",
                "/dl?jackett_apikey=REDACTED&path=x",
            ),
            ("q=a=b&apikey=k", "q=a=b&apikey=REDACTED"),
        ];
        for (text, expected) in cases {
            assert_eq!(redact(text), expected, "{text}");
        }
    }
}
