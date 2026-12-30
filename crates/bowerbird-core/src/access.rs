//! An Indexer's secret values, and the Secret markers that stand for them in its links.

use std::fmt;
use std::fmt::Write as _;

use crate::operation::{ErrorKind, OperationError};
use crate::release::DownloadLink;

const OPEN: &str = SecretMarker::PREFIX;
const CLOSE: char = '⟧';

/// An Indexer's named secret values (`api_key`, `passkey`), resolved from its Config. Its
/// links are marked against them and filled from them. Never serialized; `Debug` shows
/// the names alone.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Access {
    values: Vec<(String, String)>,
}

impl Access {
    /// An empty value is left out: it would mark every gap between two characters.
    pub fn with(mut self, name: &str, value: &str) -> Self {
        if !value.is_empty() {
            self.values.push((name.to_owned(), value.to_owned()));
        }
        self
    }

    /// All but the value `name`.
    pub fn without(mut self, name: &str) -> Self {
        self.values.retain(|(known, _)| known != name);
        self
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn gives(&self, name: &str) -> bool {
        self.values.iter().any(|(known, _)| known == name)
    }

    /// `text` holds a value, in any case: a host is lowercased, so [`Access::mark`] misses it.
    pub fn is_in(&self, text: &str) -> bool {
        let text = text.to_lowercase();
        (self.values.iter()).any(|(_, value)| text.contains(&value.to_lowercase()))
    }

    /// `url` holds a value in any case, percent-encoded up to twice or with `+` for a space.
    pub fn is_in_url(&self, url: &str) -> bool {
        let once = percent_decode(url);
        let twice = percent_decode(&once);
        [url, &once, &twice]
            .iter()
            .any(|text| self.is_in(text) || self.is_in(&text.replace('+', " ")))
    }

    /// Every name and value, each prefixed with its length so no two Accesses read the
    /// same: what a stored hash of the Access is taken over.
    pub fn hash_input(&self) -> String {
        (self.values.iter()).fold(String::new(), |mut out, (name, value)| {
            let _ = write!(out, "{}:{name}{}:{value}", name.len(), value.len());
            out
        })
    }

    /// `text` with every value replaced by its Secret marker: plain, percent-encoded once or
    /// twice, or escaped as JSON or HTML does. An escaped one gets the plain marker, as a
    /// Script unescapes what it reads before using it. A marker of a name this Access gives is
    /// left alone, so marking twice is marking once; any other is read as plain text, as a
    /// value may stand inside it.
    pub fn mark(&self, text: &str) -> String {
        let mut forms: Vec<(String, SecretMarker)> = Vec::new();
        for (name, value) in &self.values {
            let mut spellings = vec![(value.clone(), Encoding::Plain)];
            for encoding in Encoding::PERCENT {
                spellings.push((encoding.spell(value), encoding));
            }
            for (spelled, encoding) in spellings {
                if !forms.iter().any(|(known, _)| *known == spelled) {
                    let marker = SecretMarker {
                        name: name.clone(),
                        encoding,
                    };
                    forms.push((spelled, marker));
                }
            }
        }
        // Longest first, so a value that holds another is marked whole.
        forms.sort_by_key(|(spelled, _)| std::cmp::Reverse(spelled.len()));
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(c) = rest.chars().next() {
            let own = marker_at(rest)
                .filter(|marker| SecretMarker::parse(marker).is_some_and(|m| self.gives(&m.name)));
            if let Some(marker) = own {
                out.push_str(marker);
                rest = &rest[marker.len()..];
            } else if let Some((spelled, marker)) = self.spelled_at(rest, &forms) {
                out.push_str(&marker.to_string());
                rest = &rest[spelled..];
            } else {
                out.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
        out
    }

    /// The longest value `text` starts with, in one of `forms` (the longest first) or escaped as
    /// JSON or HTML does: how long it stands there, and its marker.
    fn spelled_at(
        &self,
        text: &str,
        forms: &[(String, SecretMarker)],
    ) -> Option<(usize, SecretMarker)> {
        let plain = (forms.iter())
            .find(|(spelled, _)| text.starts_with(spelled.as_str()))
            .map(|(spelled, marker)| (spelled.len(), marker.clone()));
        let escaped = (self.values.iter())
            .filter_map(|(name, value)| Some((escaped_len(text, value)?, name)))
            .rev()
            .max_by_key(|(length, _)| *length)
            .map(|(length, name)| (length, SecretMarker::new(name)));
        match (plain, escaped) {
            (Some(plain), Some(escaped)) if escaped.0 > plain.0 => Some(escaped),
            (plain, escaped) => plain.or(escaped),
        }
    }

    /// The link with each marker replaced by its value, spelled as it was found. A marker
    /// naming a value this Access lacks is `forbidden`: the Indexer's Config no longer
    /// gives what its links need.
    pub fn fill(&self, link: &DownloadLink) -> Result<FilledLink, OperationError> {
        self.fill_text(link.as_str()).map(FilledLink)
    }

    /// [`Access::fill`] for any part of a request an Adapter described: its URL, a header,
    /// a body. Only what goes on the wire may hold the result.
    pub fn fill_text(&self, marked: &str) -> Result<String, OperationError> {
        let mut out = String::with_capacity(marked.len());
        let mut rest = marked;
        while let Some(c) = rest.chars().next() {
            let Some(marker) = marker_at(rest) else {
                out.push(c);
                rest = &rest[c.len_utf8()..];
                continue;
            };
            let parsed = SecretMarker::parse(marker);
            let value = parsed.as_ref().and_then(|parsed| {
                self.values
                    .iter()
                    .find(|(name, _)| *name == parsed.name)
                    .map(|(_, value)| (parsed.encoding, value))
            });
            let Some((encoding, value)) = value else {
                return Err(OperationError::new(
                    ErrorKind::Forbidden,
                    format!(
                        "a request or release link needs the tracker's {}, which its config does not give",
                        parsed.map_or_else(|| marker.to_owned(), |parsed| parsed.name)
                    ),
                )
                .with_hint("set it in the tracker's config"));
            };
            out.push_str(&encoding.spell(value));
            rest = &rest[marker.len()..];
        }
        Ok(out)
    }
}

/// `text` percent-encoded as a URL component, each marker kept whole in its percent form,
/// so filling it puts in the value encoded too.
pub fn percent_encode_marked(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(marker) = marker_at(rest) {
            match SecretMarker::parse(marker) {
                Some(SecretMarker {
                    name,
                    encoding: Encoding::Plain,
                }) => out.push_str(
                    &SecretMarker {
                        name,
                        encoding: Encoding::Percent,
                    }
                    .to_string(),
                ),
                // Already encoded where it stands.
                _ => out.push_str(marker),
            }
            rest = &rest[marker.len()..];
            continue;
        }
        // An unclosed marker at the start is plain text.
        let end = rest.find(OPEN).filter(|&at| at > 0).unwrap_or(rest.len());
        out.push_str(&percent_encode(&rest[..end]));
        rest = &rest[end..];
    }
    out
}

/// Magnet parameters that never hold a key: the info hash, name and length.
pub const MAGNET_PLAIN: [&str; 3] = ["xt", "dn", "xl"];

/// `link` with every place a key may sit and no marker stands for, other than a query
/// parameter named in `plain`, replaced by a marker of its name: each query value, a
/// query part with no name (`query`) and a userinfo (`userinfo`); in a magnet, a `tr`
/// tracker holding such a place is replaced whole. Also the names replaced, so a caller
/// can say which without the value. Marking twice is marking once.
pub fn mark_unlisted(link: &str, plain: &[String]) -> (String, Vec<String>) {
    let mut names = Vec::new();
    let magnet = is_magnet(link);
    let (rest, fragment) = link.split_at(link.find('#').unwrap_or(link.len()));
    let (head, query) = match rest.split_once('?') {
        Some((head, query)) => (head, Some(query)),
        None => (rest, None),
    };
    let mut out = String::with_capacity(link.len());
    match userinfo_span(head) {
        Some((start, end)) if !only_markers(&head[start..end]) => {
            out.push_str(&head[..start]);
            out.push_str(&SecretMarker::new("userinfo").to_string());
            out.push_str(&head[end..]);
            names.push("userinfo".to_owned());
        }
        _ => out.push_str(head),
    }
    if let Some(query) = query {
        out.push('?');
        let listed = |name: &str| {
            plain.iter().any(|known| known == name) || (magnet && MAGNET_PLAIN.contains(&name))
        };
        for part in query.split_inclusive(['&', ';']) {
            let (part, separator) = match part.char_indices().next_back() {
                Some((at, '&' | ';')) => part.split_at(at),
                _ => (part, ""),
            };
            let replaced = match part.split_once('=') {
                Some((name, value))
                    if listed(name) || (!value.is_empty() && only_markers(value)) =>
                {
                    None
                }
                Some(("tr", value)) if magnet && plain_tracker(&percent_decode(value), plain) => {
                    None
                }
                // An unlisted name with no value may be the key itself.
                Some((_, "")) => Some((String::new(), "query")),
                Some((name, _)) => Some((format!("{name}="), name)),
                None if part.is_empty() || listed(part) || only_markers(part) => None,
                None => Some((String::new(), "query")),
            };
            match replaced {
                Some((kept, name)) => {
                    out.push_str(&kept);
                    out.push_str(&SecretMarker::new(name).to_string());
                    names.push(name.to_owned());
                }
                None => out.push_str(part),
            }
            out.push_str(separator);
        }
    }
    out.push_str(fragment);
    (out, names)
}

/// A magnet's tracker that holds no key. A magnet is no tracker: refusing it here also keeps
/// nested ones from recursing.
fn plain_tracker(tracker: &str, plain: &[String]) -> bool {
    !is_magnet(tracker) && mark_unlisted(tracker, plain).1.is_empty()
}

/// Where `head`'s userinfo lies: between `://` and the authority's last `@`.
fn userinfo_span(head: &str) -> Option<(usize, usize)> {
    let start = head.find("://")? + 3;
    let authority = &head[start..];
    let authority = &authority[..authority.find('/').unwrap_or(authority.len())];
    authority.rfind('@').map(|at| (start, start + at))
}

/// Nothing but markers, or nothing at all.
fn only_markers(text: &str) -> bool {
    let mut rest = text;
    while let Some(marker) = marker_at(rest) {
        rest = &rest[marker.len()..];
    }
    rest.is_empty()
}

/// `text` with each `%XX` read as its byte; what is not UTF-8 is replaced.
pub fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = (bytes.get(at + 1..at + 3))
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match (bytes[at], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                at += 3;
            }
            (byte, _) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl fmt::Debug for Access {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = self.values.iter().map(|(name, _)| name.as_str()).collect();
        f.debug_struct("Access").field("names", &names).finish()
    }
}

/// What stands in a stored or shown link for one of its Indexer's secret values:
/// `⟦access:api_key⟧`, with `:pct` or `:pct2` where it was percent-encoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretMarker {
    pub name: String,
    /// How the value was spelled where the marker stands, so filling it gives back the same
    /// bytes.
    encoding: Encoding,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Encoding {
    Plain,
    Percent,
    PercentTwice,
    /// `%2f` for `%2F`.
    PercentLower,
    PercentLowerTwice,
}

impl Encoding {
    const PERCENT: [Self; 4] = [
        Self::Percent,
        Self::PercentTwice,
        Self::PercentLower,
        Self::PercentLowerTwice,
    ];

    /// What a marker carries after the name.
    const fn suffix(self) -> &'static str {
        match self {
            Self::Plain => "",
            Self::Percent => ":pct",
            Self::PercentTwice => ":pct2",
            Self::PercentLower => ":pctl",
            Self::PercentLowerTwice => ":pctl2",
        }
    }

    fn spell(self, value: &str) -> String {
        match self {
            Self::Plain => value.to_owned(),
            Self::Percent => percent_encode(value),
            Self::PercentTwice => percent_encode(&percent_encode(value)),
            Self::PercentLower => percent_encode_lower(value),
            Self::PercentLowerTwice => percent_encode(&percent_encode_lower(value)),
        }
    }
}

impl SecretMarker {
    pub const PREFIX: &str = "⟦access:";

    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            encoding: Encoding::Plain,
        }
    }

    /// The name of every marker in `text`, however encoded.
    pub fn names_in(text: &str) -> impl Iterator<Item = String> + '_ {
        text.match_indices(OPEN)
            .filter_map(|(at, _)| marker_at(&text[at..]).and_then(Self::parse))
            .map(|marker| marker.name)
    }

    fn parse(marker: &str) -> Option<Self> {
        let inner = marker.strip_prefix(OPEN)?.strip_suffix(CLOSE)?;
        let (name, encoding) = (Encoding::PERCENT.into_iter())
            .find_map(|encoding| Some((inner.strip_suffix(encoding.suffix())?, encoding)))
            .unwrap_or((inner, Encoding::Plain));
        Some(Self {
            name: name.to_owned(),
            encoding,
        })
    }
}

impl fmt::Display for SecretMarker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{OPEN}{}{}{CLOSE}", self.name, self.encoding.suffix())
    }
}

/// The marker `text` starts with, whole. One left open ends at the next bracket, so a text
/// full of them is not read to its end for each.
fn marker_at(text: &str) -> Option<&str> {
    let inner = text.strip_prefix(OPEN)?;
    let end = inner.find(['⟦', CLOSE])?;
    let marker = &text[..OPEN.len() + end + CLOSE.len_utf8()];
    marker.ends_with(CLOSE).then_some(marker)
}

/// Every byte but RFC 3986's unreserved ones as `%XX`, as a URL component.
fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// [`percent_encode`] with `%2f` for `%2F`.
fn percent_encode_lower(text: &str) -> String {
    let encoded = percent_encode(text);
    let mut hex = 0;
    (encoded.chars())
        .map(|c| {
            if c == '%' {
                hex = 2;
            } else if hex > 0 {
                hex -= 1;
                return c.to_ascii_lowercase();
            }
            c
        })
        .collect()
}

/// How much of the start of `text` is `value`, each character as it is or escaped as JSON or
/// HTML may write it.
fn escaped_len(text: &str, value: &str) -> Option<usize> {
    let mut rest = text;
    for wanted in value.chars() {
        rest = match rest.strip_prefix(wanted) {
            // A `\` or `&` in the value may also start its own escape: `\\`, `&amp;`.
            Some(after) if !matches!(wanted, '\\' | '&') => after,
            plain => match unescaped(rest) {
                Some((c, after)) if c == wanted => after,
                _ => plain?,
            },
        };
    }
    Some(text.len() - rest.len())
}

/// The character the JSON or HTML escape at the start of `text` stands for, and what follows.
fn unescaped(text: &str) -> Option<(char, &str)> {
    if let Some(escape) = text.strip_prefix('\\') {
        if let Some((unit, rest)) = json_unit(text) {
            // Past the first 65,536 characters JSON writes two halves.
            let low = json_unit(rest);
            let units = [Some(unit), low.map(|(low, _)| low)].into_iter().flatten();
            let c = char::decode_utf16(units).next()?.ok()?;
            let rest = if c.len_utf16() == 2 { low?.1 } else { rest };
            return Some((c, rest));
        }
        let c = escape.chars().next()?;
        return matches!(c, '"' | '\\' | '/').then(|| (c, &escape[1..]));
    }
    const NAMED: [(&str, char); 5] = [
        ("&amp;", '&'),
        ("&lt;", '<'),
        ("&gt;", '>'),
        ("&quot;", '"'),
        ("&apos;", '\''),
    ];
    if let Some((name, c)) = NAMED.iter().find(|(name, _)| text.starts_with(name)) {
        return Some((*c, &text[name.len()..]));
    }
    let number = text.strip_prefix("&#")?;
    let (number, radix) = match number.strip_prefix(['x', 'X']) {
        Some(hex) => (hex, 16),
        None => (number, 10),
    };
    let end = number.find(|c: char| !c.is_digit(radix))?;
    let rest = number[end..].strip_prefix(';')?;
    let c = u32::from_str_radix(&number[..end], radix).ok()?;
    Some((char::from_u32(c)?, rest))
}

/// The `\u002f` at the start of `text`, and what follows.
fn json_unit(text: &str) -> Option<(u16, &str)> {
    let hex = text.strip_prefix("\\u")?;
    let digits = (hex.get(..4)).filter(|digits| digits.bytes().all(|b| b.is_ascii_hexdigit()))?;
    Some((u16::from_str_radix(digits, 16).ok()?, &hex[4..]))
}

/// A Download link with its markers filled: what goes on the wire, and nowhere else. No
/// `Display` or `Serialize`, and `Debug` hides it.
#[derive(Clone, PartialEq, Eq)]
pub struct FilledLink(String);

impl FilledLink {
    /// A link that came off the wire, such as a redirect's `Location`: it may hold the
    /// Indexer's secrets as they are.
    pub fn received(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }

    /// URL schemes are case-insensitive.
    pub fn is_magnet(&self) -> bool {
        is_magnet(&self.0)
    }
}

impl fmt::Debug for FilledLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FilledLink(..)")
    }
}

pub(crate) fn is_magnet(link: &str) -> bool {
    link.get(..7)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("magnet:"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn access() -> Access {
        Access::default()
            .with("api_key", "k3y+/=")
            .with("passkey", "pk")
    }

    #[test]
    fn every_spelling_is_marked_and_filled_back() {
        let cases = [
            (
                "http://tracker:9696/1/download?apikey=k3y+/=&link=x",
                "http://tracker:9696/1/download?apikey=⟦access:api_key⟧&link=x",
            ),
            (
                "http://tracker/dl?apikey=k3y%2B%2F%3D",
                "http://tracker/dl?apikey=⟦access:api_key:pct⟧",
            ),
            (
                "magnet:?xt=urn:btih:0&tr=http%3A%2F%2Ft%2Fa%3Fk%3Dk3y%252B%252F%253D",
                "magnet:?xt=urn:btih:0&tr=http%3A%2F%2Ft%2Fa%3Fk%3D⟦access:api_key:pct2⟧",
            ),
            (
                "https://tracker/rss/pk/download;tp=pk",
                "https://tracker/rss/⟦access:passkey⟧/download;tp=⟦access:passkey⟧",
            ),
            ("magnet:?xt=urn:btih:0", "magnet:?xt=urn:btih:0"),
        ];
        let access = access();
        for (raw, marked) in cases {
            let link = DownloadLink::marked(raw, &access);
            assert_eq!(link.as_str(), marked, "{raw}");
            assert_eq!(access.mark(marked), marked, "marking twice: {raw}");
            assert_eq!(access.fill(&link).unwrap().expose(), raw, "{raw}");
        }
    }

    #[test]
    fn a_magnet_named_as_a_tracker_is_marked_however_deep() {
        let nested = "magnet:?tr=".repeat(100_000);
        let (link, names) = mark_unlisted(&nested, &[]);
        assert_eq!(link, "magnet:?tr=⟦access:tr⟧");
        assert_eq!(names, ["tr"]);
    }

    /// Reading on to the end for each open marker would take minutes here.
    #[test]
    fn markers_left_open_are_plain_text() {
        let open = SecretMarker::PREFIX.repeat(300_000);
        let access = access();
        assert_eq!(access.mark(&open), open);
        assert_eq!(access.fill_text(&open).unwrap(), open);
        assert_eq!(
            access.mark("⟦access:⟦access:passkey⟧pk"),
            "⟦access:⟦access:passkey⟧⟦access:passkey⟧",
            "the whole one after it still reads"
        );
    }

    #[test]
    fn a_value_inside_a_marker_of_no_known_name_is_marked() {
        let access = access();
        assert_eq!(
            access.mark("⟦access:k3y+/=⟧ ⟦access:tr⟧"),
            "⟦access:⟦access:api_key⟧⟧ ⟦access:tr⟧"
        );
    }

    #[test]
    fn every_spelling_a_site_echoes_is_marked() {
        let access = Access::default().with("key", r#"a/b&"c'+\d"#);
        let cases = [
            (r#"{"k":"a\/b&\"c'+\\d"}"#, r#"{"k":"⟦access:key⟧"}"#),
            (r#"{"k":"a/b&\"c'+\\d"}"#, r#"{"k":"⟦access:key⟧"}"#),
            (r#"<b>a/b&amp;"c'+\d</b>"#, "<b>⟦access:key⟧</b>"),
            (r"<b>a/b&amp;&quot;c&#39;+\d</b>", "<b>⟦access:key⟧</b>"),
            (r"<b>a/b&amp;&quot;c&#x27;+\d</b>", "<b>⟦access:key⟧</b>"),
            (
                r#"{"k":"a\u002Fb\u0026\u0022c\u0027\u002b\\d"}"#,
                r#"{"k":"⟦access:key⟧"}"#,
            ),
            (
                "<b>a&#x2F;b&#38;&#034;c&apos;&#43;&#x5c;d</b>",
                "<b>⟦access:key⟧</b>",
            ),
            (r"a/b&#38;", r"a/b&#38;"),
            ("k=a%2fb%26%22c%27%2b%5cd", "k=⟦access:key:pctl⟧"),
            (
                "k=a%252fb%2526%2522c%2527%252b%255cd",
                "k=⟦access:key:pctl2⟧",
            ),
        ];
        for (raw, marked) in cases {
            assert_eq!(access.mark(raw), marked, "{raw}");
        }
        let access_of = |value: &str| Access::default().with("key", value);
        let astral = r#"["p\u00e9\ud83d\ude00!", "p\u00e9\ud83d!"]"#;
        assert_eq!(
            access_of("pé😀!").mark(astral),
            r#"["⟦access:key⟧", "p\u00e9\ud83d!"]"#
        );
        let lower = "k=a%2fb%26%22c%27%2b%5cd";
        assert_eq!(access.fill_text(&access.mark(lower)).unwrap(), lower);
    }

    #[test]
    fn every_place_a_key_may_sit_is_marked_unless_listed() {
        let plain = ["action".to_owned(), "id".to_owned()];
        let cases: [(&str, &str, &[&str]); 9] = [
            (
                "https://t/dl.php?action=download&id=1&key=⟦access:key:pct⟧",
                "https://t/dl.php?action=download&id=1&key=⟦access:key:pct⟧",
                &[],
            ),
            (
                "https://t/dl.php?id=1&x_zz9=f00dfeed;h=⟦access:h⟧#top",
                "https://t/dl.php?id=1&x_zz9=⟦access:x_zz9⟧;h=⟦access:h⟧#top",
                &["x_zz9"],
            ),
            (
                "https://u:f00dfeed@t/dl?f00dfeed&id=",
                "https://⟦access:userinfo⟧@t/dl?⟦access:query⟧&id=",
                &["userinfo", "query"],
            ),
            (
                "https://t/download.php/1/1.torrent",
                "https://t/download.php/1/1.torrent",
                &[],
            ),
            ("https://t/dl?&", "https://t/dl?&", &[]),
            (
                "https://t/dl?f00dfeed=",
                "https://t/dl?⟦access:query⟧",
                &["query"],
            ),
            (
                "magnet:?xt=urn:btih:0&dn=a+b",
                "magnet:?xt=urn:btih:0&dn=a+b",
                &[],
            ),
            (
                "magnet:?xt=urn:btih:0&tr=http%3A%2F%2Ft%2Fa%3Fpk%3D⟦access:pk:pct⟧",
                "magnet:?xt=urn:btih:0&tr=http%3A%2F%2Ft%2Fa%3Fpk%3D⟦access:pk:pct⟧",
                &[],
            ),
            (
                "magnet:?xt=urn:btih:0&tr=http%3A%2F%2Ft%2Fa%3Fsecret%3Df00dfeed",
                "magnet:?xt=urn:btih:0&tr=⟦access:tr⟧",
                &["tr"],
            ),
        ];
        for (link, marked, names) in cases {
            let (out, found) = mark_unlisted(link, &plain);
            assert_eq!(out, marked, "{link}");
            assert_eq!(found, names, "{link}");
            assert_eq!(
                mark_unlisted(&out, &plain),
                (out.clone(), Vec::new()),
                "twice: {link}"
            );
        }
    }

    #[test]
    fn a_marker_in_a_url_component_fills_encoded() {
        let encoded = percent_encode_marked("a b⟦access:api_key⟧&⟦access:passkey:pct⟧");
        assert_eq!(encoded, "a%20b⟦access:api_key:pct⟧%26⟦access:passkey:pct⟧");
        assert_eq!(
            access().fill_text(&encoded).unwrap(),
            "a%20bk3y%2B%2F%3D%26pk"
        );
    }

    #[test]
    fn a_marker_without_its_value_is_forbidden() {
        let link = DownloadLink::marked("http://x/dl/pk", &access());
        let error = Access::default().fill(&link).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Forbidden);
        assert!(error.message.contains("passkey"), "{}", error.message);
    }

    #[test]
    fn names_in_reads_every_form() {
        let text =
            "u=⟦access:username⟧&p=⟦access:password:pct⟧&k=⟦access:api_key:pct2⟧&x=⟦access:open";
        let names: Vec<_> = SecretMarker::names_in(text).collect();
        assert_eq!(names, ["username", "password", "api_key"]);
    }

    #[test]
    fn debug_never_shows_a_value() {
        let shown = format!("{:?}", access());
        assert!(
            !shown.contains("k3y") && shown.contains("api_key"),
            "{shown}"
        );
        let filled = access()
            .fill(&DownloadLink::marked("http://x/pk", &access()))
            .unwrap();
        assert_eq!(format!("{filled:?}"), "FilledLink(..)");
    }
}
