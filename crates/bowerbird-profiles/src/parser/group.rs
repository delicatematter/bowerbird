//! The release group: usually the `-GROUP` suffix.

use std::sync::LazyLock;

use regex::Regex;

use crate::parser::name::{regex, split_leading_group, strip_extension};
use crate::parser::{YEARS, language, quality};

/// `[Judas]` closing a name.
static TRAILING_BRACKET: LazyLock<Regex> = LazyLock::new(|| regex(r"[-._ ]\[([A-Za-z0-9]+)\]$"));

static RESOLUTION: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)(?:480|576|720|1080|2160)[pi]"));
/// `S01`, `E05`, the `12v2` of `11-12v2`, or the eight hex digits of a CRC-32: each stands where
/// a group would.
static NUMBER_OR_CHECKSUM: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)^(?:[se]\d+|\d{1,4}v\d|[0-9a-f]{8})$"));

/// Hyphenated tags that look like `-GROUP`: (word before the hyphen, word after).
const HYPHENATED_TAGS: &[(&str, &[&str])] = &[
    ("web", &["dl", "rip", "hdrip", "dlrip"]),
    ("multi", &["sub", "subs"]),
    ("blu", &["ray"]),
    ("dts", &["hd", "x", "ma", "es"]),
    ("dual", &["audio"]),
    ("dvd", &["r", "5", "9"]),
    ("h", &["264", "265", "266"]),
    ("x", &["264", "265", "266", "vid"]),
    ("sd", &["tv", "dvd"]),
    ("hd", &["tv", "dvd", "dvdrip", "ts", "tc", "cam", "camrip"]),
    ("br", &["disk"]),
    ("bd", &["rip", "100"]),
    ("raw", &["hd"]),
    ("ws", &["dsr"]),
    ("e", &["ac"]),
    ("dolby", &["vision"]),
    ("hdr10", &["plus"]),
    ("tmdb", &[]),
    ("tmdbid", &[]),
];

/// Codes written as `-es` or `ENG-it` that the language reader takes only in upper case or
/// not at all.
const LANGUAGE_CODES: &[&str] = &["es", "en", "cat", "de", "it"];

/// A name's Release group and where it stands.
pub(crate) struct Group {
    pub(crate) name: Option<String>,
    leading: bool,
}

impl Group {
    /// `cleaned` is `name::clean`'s answer, and `past_title` what stands in it after the title,
    /// when a year, a tag or a number says where that ends: the `Man` of `Spider-Man (2002)`
    /// is the title's.
    pub(crate) fn of(cleaned: &str, past_title: Option<&str>) -> Self {
        let title_end = past_title.map_or(0, |rest| cleaned.len().saturating_sub(rest.len()));
        Self {
            name: group(cleaned, title_end),
            leading: split_leading_group(cleaned).0.is_some(),
        }
    }

    pub(crate) fn blanked(&self, text: &str) -> Blanked {
        let Some(group) = self.name.as_deref().filter(|g| !g.is_empty()) else {
            return Blanked(text.to_owned());
        };
        let at = if self.leading {
            text.find(&format!("[{group}]")).map(|at| at + 1)
        } else {
            // The last whole-word match: the group closes the name.
            text.match_indices(group)
                .map(|(at, _)| at)
                .filter(|&at| {
                    let before = text[..at].chars().next_back();
                    let after = text[at + group.len()..].chars().next();
                    !before.is_some_and(char::is_alphanumeric)
                        && !after.is_some_and(char::is_alphanumeric)
                })
                .last()
        };
        let mut text = text.to_owned();
        if let Some(at) = at {
            let end = at + group.len();
            // `-GROUP.LT` signs with its site's domain: `.LT` is no Lithuanian.
            let end = if &text[end..] == ".LT" {
                text.len()
            } else {
                end
            };
            text.replace_range(at..end, " ");
        }
        Blanked(text)
    }
}

/// Text with its Release group blanked out, the only text a flag reader takes: `-NORDSUBS`
/// is no burned-in subtitles and `-DV` no Dolby Vision.
pub(crate) struct Blanked(String);

impl Blanked {
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

/// `name` is already cleaned (`name::clean`); its title ends at `title_end`, or 0 if nothing
/// says where.
fn group(name: &str, title_end: usize) -> Option<String> {
    if let (Some(group), _) = split_leading_group(name) {
        return Some(group.to_owned());
    }
    let mut name = name.to_owned();
    loop {
        let before = name.len();
        if let Some((signed, mark)) = name.rsplit_once('-')
            && marks_a_repost(mark)
        {
            name = signed.to_owned();
        }
        name = strip_extension(&name)
            .trim_end_matches(['-', '_', ' '])
            .to_owned();
        if name.len() == before {
            break;
        }
    }
    let bracket = (TRAILING_BRACKET.captures(&name).and_then(|c| c.get(1)))
        .map(|inside| inside.as_str())
        .filter(|inside| !is_bracketed_tag(inside));
    bracket
        .or_else(|| hyphen_groups(&name, title_end).last().copied())
        .filter(|group| !NUMBER_OR_CHECKSUM.is_match(group))
        .map(str::to_owned)
}

/// What a Usenet post adds behind the group: `-NTb-Obfuscated`. A group of two words
/// (`-Lost-Reels`) has the same shape, so the word itself has to say it.
fn marks_a_repost(word: &str) -> bool {
    let word = word.to_lowercase();
    // What was done: the name hidden, a request filled, a post made again, a sample cut.
    let done = matches!(
        word.as_str(),
        "1" | "alternativetorequested"
            | "asrequested"
            | "obfuscated"
            | "obfuscation"
            | "pre"
            | "repackpost"
            | "rp"
            | "sample"
            | "scrambled"
            | "xpost"
    );
    // Who did it: an NZB site, a posting tool, or a person. Rakuv signs with endings too:
    // `Rakuv02`, `Rakuvfinhel`.
    let signed = matches!(
        word.as_str(),
        "4p" | "4planet"
            | "altezachen"
            | "buymore"
            | "chamele0n"
            | "gerov"
            | "nzbgeek"
            | "postbot"
            | "whiterev"
            | "z0ids3n"
    ) || (word.strip_prefix("rakuv"))
        .is_some_and(|ending| ending.bytes().all(|b| b.is_ascii_alphanumeric()));
    done || signed
}

/// Every `-GROUP` or `-GROUP-PART` from `from` on that is not a hyphenated tag, left to right.
fn hyphen_groups(name: &str, from: usize) -> Vec<&str> {
    let mut groups = Vec::new();
    let mut at = from;
    while let Some(offset) = name.get(at..).and_then(|rest| rest.find('-')) {
        let hyphen = at + offset;
        at = hyphen + 1;
        let prev = word_before(name, hyphen).to_ascii_lowercase();
        let first = ascii_run(&name[hyphen + 1..]);
        if first.is_empty() {
            continue;
        }
        let first_end = hyphen + 1 + first.len();
        let mut options = Vec::new();
        if name[first_end..].starts_with('-') {
            let second = ascii_run(&name[first_end + 1..]);
            if !second.is_empty() {
                options.push(first_end + 1 + second.len());
            }
        }
        options.push(first_end);
        for end in options {
            if ends_word(name, end) && is_group(&prev, &name[hyphen + 1..], end - hyphen - 1) {
                groups.push(&name[hyphen + 1..end]);
                at = end;
                break;
            }
        }
    }
    groups
}

/// `after` is the name past the hyphen; the candidate group is its first `len` bytes.
fn is_group(prev: &str, after: &str, len: usize) -> bool {
    let (group, rest) = after.split_at(len);
    let parts: Vec<String> = group.split('-').map(str::to_ascii_lowercase).collect();
    let first = parts[0].as_str();
    let tag = HYPHENATED_TAGS
        .iter()
        .any(|(before, after)| *before == prev && (after.is_empty() || after.contains(&first)));
    let bit_depth =
        first.starts_with("bit") && prev.len() <= 2 && prev.chars().all(|c| c.is_ascii_digit());
    let number = parts
        .iter()
        .any(|p| p.len() <= 2 && p.chars().all(|c| c.is_ascii_digit()));
    let language =
        LANGUAGE_CODES.contains(&first) || group.split('-').next().is_some_and(language::is_code);
    let resolution = parts.iter().any(|p| RESOLUTION.is_match(p));
    // `720p-BluRay`: a renamed file's quality.
    let source = RESOLUTION.is_match(prev) && quality::names_source(after);
    // `-REPACK-GRP`: GRP's repack.
    let revision = parts.len() > 1 && is_revision(first);
    !(tag
        || bit_depth
        || number
        || language
        || resolution
        || source
        || revision
        || RESOLUTION.is_match(rest))
}

/// A bracket closing the name that says something else than its group: `[HDTV]`, `[REPACK]`,
/// `[Hindi]`, `[CHS]`, `[720p]`, `[2024]`.
fn is_bracketed_tag(inside: &str) -> bool {
    quality::names_source(inside)
        || is_revision(inside)
        || language::is_code(inside)
        || language::is_chinese_script(inside)
        || (RESOLUTION.find(inside)).is_some_and(|found| found.len() == inside.len())
        || (inside.len() == 4 && inside.parse().is_ok_and(|year| YEARS.contains(&year)))
}

fn is_revision(word: &str) -> bool {
    matches!(
        word.to_ascii_lowercase().as_str(),
        "repack" | "proper" | "rerip"
    )
}

/// ASCII letters and digits, joined by `&` as in `K&L`.
fn ascii_run(s: &str) -> &str {
    let bytes = s.as_bytes();
    let mut end = 0;
    while let Some(&b) = bytes.get(end) {
        let joins =
            b == b'&' && end > 0 && bytes.get(end + 1).is_some_and(u8::is_ascii_alphanumeric);
        if !(b.is_ascii_alphanumeric() || joins) {
            break;
        }
        end += 1;
    }
    &s[..end]
}

/// Rejects `Cura` in `Curaçao`: an ASCII run must end at a non-letter.
fn ends_word(name: &str, end: usize) -> bool {
    name[end..]
        .chars()
        .next()
        .is_none_or(|c| !c.is_alphanumeric())
}

fn word_before(name: &str, end: usize) -> &str {
    let start = name[..end]
        .rfind(|c: char| !c.is_alphanumeric())
        .map_or(0, |i| {
            i + name[i..].chars().next().map_or(1, char::len_utf8)
        });
    &name[start..end]
}
