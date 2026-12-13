//! An Indexer's secret values, and the Secret markers that stand for them in its links.

use std::fmt;
use std::fmt::Write as _;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD as BASE64, URL_SAFE_NO_PAD as BASE64URL};
use sha1::Sha1;
use sha2::{Digest, Sha256};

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

    pub fn gives(&self, name: &str) -> bool {
        self.values.iter().any(|(known, _)| known == name)
    }

    /// Every name and value, each prefixed with its length so no two Accesses read the
    /// same: what a stored hash of the Access is taken over.
    pub fn hash_input(&self) -> String {
        (self.values.iter()).fold(String::new(), |mut out, (name, value)| {
            let _ = write!(out, "{}:{name}{}:{value}", name.len(), value.len());
            out
        })
    }

    /// `text` with every value replaced by its Secret marker: plain, base64, hex or as its
    /// SHA-1 or SHA-256, each plain or percent-encoded once or twice. A marker already in
    /// `text` is left alone, so marking twice is marking once.
    pub fn mark(&self, text: &str) -> String {
        let mut forms: Vec<(String, SecretMarker)> = Vec::new();
        for (name, value) in &self.values {
            let transforms = if value.len() >= MIN_TRANSFORMED {
                Transform::ALL.as_slice()
            } else {
                &[Transform::None]
            };
            for &transform in transforms {
                let transformed = transform.apply(value);
                let once = percent_encode(&transformed);
                let twice = percent_encode(&once);
                for (spelled, encoding) in [
                    (transformed, Encoding::Plain),
                    (once, Encoding::Percent),
                    (twice, Encoding::PercentTwice),
                ] {
                    if !forms.iter().any(|(known, _)| *known == spelled) {
                        let marker = SecretMarker {
                            name: name.clone(),
                            form: Form {
                                transform,
                                encoding,
                            },
                        };
                        forms.push((spelled, marker));
                    }
                }
            }
        }
        // Longest first, so a value that holds another is marked whole.
        forms.sort_by_key(|(spelled, _)| std::cmp::Reverse(spelled.len()));
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(c) = rest.chars().next() {
            if let Some(marker) = marker_at(rest) {
                out.push_str(&rest[..marker.len()]);
                rest = &rest[marker.len()..];
            } else if let Some((spelled, marker)) = forms
                .iter()
                .find(|(spelled, _)| rest.starts_with(spelled.as_str()))
            {
                out.push_str(&marker.to_string());
                rest = &rest[spelled.len()..];
            } else {
                out.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
        out
    }

    /// The link with each marker replaced by its value, spelled as it was found. A marker
    /// naming a value this Access lacks is `forbidden`: the Indexer's Config no longer
    /// gives what its links need.
    pub fn fill(&self, link: &DownloadLink) -> Result<FilledLink, OperationError> {
        self.fill_text(link.as_str()).map(FilledLink)
    }

    /// [`Access::fill`] for any part of a request a script described: its URL, a header,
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
                    .map(|(_, value)| (parsed.form, value))
            });
            let Some((form, value)) = value else {
                return Err(OperationError::new(
                    ErrorKind::Forbidden,
                    format!(
                        "a request or Release link needs the Indexer's {}, which its Config does not give",
                        parsed.map_or_else(|| marker.to_owned(), |parsed| parsed.name)
                    ),
                )
                .with_hint("set it in the Indexer's Config"));
            };
            let value = form.transform.apply(value);
            match form.encoding {
                Encoding::Plain => out.push_str(&value),
                Encoding::Percent => out.push_str(&percent_encode(&value)),
                Encoding::PercentTwice => out.push_str(&percent_encode(&percent_encode(&value))),
            }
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
                    form:
                        Form {
                            transform,
                            encoding: Encoding::Plain,
                        },
                }) => out.push_str(
                    &SecretMarker {
                        name,
                        form: Form {
                            transform,
                            encoding: Encoding::Percent,
                        },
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

impl fmt::Debug for Access {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = self.values.iter().map(|(name, _)| name.as_str()).collect();
        f.debug_struct("Access").field("names", &names).finish()
    }
}

/// What stands in a stored or shown link for one of its Indexer's secret values:
/// `⟦access:api_key⟧`, with `:b64`, `:b64url`, `:hex`, `:sha1` or `:sha256` where the
/// site echoed it transformed, then `:pct` or `:pct2` where it was percent-encoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretMarker {
    pub name: String,
    form: Form,
}

/// How the value was spelled where the marker stands, so filling it gives back the same
/// bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Form {
    transform: Transform,
    encoding: Encoding,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Encoding {
    Plain,
    Percent,
    PercentTwice,
}

/// What a site may have done to a key before echoing it. Hashes are one-way, but filling
/// needs only the value: the marker names the transform to apply again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Transform {
    None,
    Base64,
    Base64Url,
    Hex,
    Sha1,
    Sha256,
}

/// Shorter values are left to their plain forms: four hex digits of a two-letter value
/// would turn up inside unrelated text.
const MIN_TRANSFORMED: usize = 8;

impl Transform {
    const ALL: [Self; 6] = [
        Self::None,
        Self::Base64,
        Self::Base64Url,
        Self::Hex,
        Self::Sha1,
        Self::Sha256,
    ];

    fn suffix(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Base64 => Some("b64"),
            Self::Base64Url => Some("b64url"),
            Self::Hex => Some("hex"),
            Self::Sha1 => Some("sha1"),
            Self::Sha256 => Some("sha256"),
        }
    }

    fn apply(self, value: &str) -> String {
        match self {
            Self::None => value.to_owned(),
            Self::Base64 => BASE64.encode(value),
            Self::Base64Url => BASE64URL.encode(value),
            Self::Hex => hex(value.as_bytes()),
            Self::Sha1 => hex(&Sha1::digest(value)),
            Self::Sha256 => hex(&Sha256::digest(value)),
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

impl SecretMarker {
    pub const PREFIX: &str = "⟦access:";

    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            form: Form {
                transform: Transform::None,
                encoding: Encoding::Plain,
            },
        }
    }

    /// The name of every marker in `text`, in any form.
    pub fn names_in(text: &str) -> impl Iterator<Item = String> + '_ {
        text.match_indices(OPEN)
            .filter_map(|(at, _)| marker_at(&text[at..]).and_then(Self::parse))
            .map(|marker| marker.name)
    }

    fn parse(marker: &str) -> Option<Self> {
        let mut inner = marker.strip_prefix(OPEN)?.strip_suffix(CLOSE)?;
        let mut encoding = Encoding::Plain;
        if let Some((rest, last)) = inner.rsplit_once(':') {
            encoding = match last {
                "pct" => Encoding::Percent,
                "pct2" => Encoding::PercentTwice,
                _ => Encoding::Plain,
            };
            if encoding != Encoding::Plain {
                inner = rest;
            }
        }
        let mut transform = Transform::None;
        if let Some((rest, last)) = inner.rsplit_once(':')
            && let Some(found) = Transform::ALL
                .into_iter()
                .find(|t| t.suffix() == Some(last))
        {
            transform = found;
            inner = rest;
        }
        Some(Self {
            name: inner.to_owned(),
            form: Form {
                transform,
                encoding,
            },
        })
    }
}

impl fmt::Display for SecretMarker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{OPEN}{}", self.name)?;
        if let Some(suffix) = self.form.transform.suffix() {
            write!(f, ":{suffix}")?;
        }
        let encoding = match self.form.encoding {
            Encoding::Plain => "",
            Encoding::Percent => ":pct",
            Encoding::PercentTwice => ":pct2",
        };
        write!(f, "{encoding}{CLOSE}")
    }
}

/// The marker `text` starts with, whole.
fn marker_at(text: &str) -> Option<&str> {
    if !text.starts_with(OPEN) {
        return None;
    }
    let end = text.find(CLOSE)?;
    Some(&text[..end + CLOSE.len_utf8()])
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
    fn a_key_echoed_transformed_is_marked_and_filled_back() {
        let key = "stub-passkey-0123456789abcdef";
        let access = Access::default().with("passkey", key);
        let cases = [
            (BASE64.encode(key), "⟦access:passkey:b64⟧"),
            (BASE64URL.encode(key), "⟦access:passkey:b64url⟧"),
            (hex(key.as_bytes()), "⟦access:passkey:hex⟧"),
            (hex(&Sha1::digest(key)), "⟦access:passkey:sha1⟧"),
            (hex(&Sha256::digest(key)), "⟦access:passkey:sha256⟧"),
            (
                percent_encode(&BASE64.encode("k3y+/=long")),
                "⟦access:other:b64:pct⟧",
            ),
        ];
        let access = access.with("other", "k3y+/=long");
        for (echoed, marker) in cases {
            let raw = format!("http://x/dl/{echoed}?a=1");
            let link = DownloadLink::marked(&raw, &access);
            assert_eq!(link.as_str(), format!("http://x/dl/{marker}?a=1"), "{raw}");
            assert_eq!(access.fill(&link).unwrap().expose(), raw, "{raw}");
        }
        assert_eq!(
            Access::default().with("pk", "pk").mark("706b cGs="),
            "706b cGs=",
            "a short value is not looked for transformed"
        );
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
        let text = "u=⟦access:username⟧&p=⟦access:password:sha1:pct⟧&k=⟦access:api_key:pct2⟧&x=⟦access:open";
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
