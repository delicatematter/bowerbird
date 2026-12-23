//! Cleaning and splitting a release name, shared by every field parser.

use std::sync::LazyLock;

use regex::Regex;

/// Compiles a pattern written in this crate.
pub(crate) fn regex(pattern: &str) -> Regex {
    #[allow(
        clippy::expect_used,
        reason = "every pattern is a literal, and the fixture tests run each one"
    )]
    Regex::new(pattern).expect("literal pattern compiles")
}

const MEDIA_EXTENSIONS: &[&str] = &[
    "mkv", "mp4", "m4v", "avi", "mov", "wmv", "ts", "m2ts", "mpg", "mpeg", "webm", "flv", "ogm",
    "vob", "nzb", "torrent",
];

/// Domains end in a known TLD so `Quiet.Harbor - ` is not mistaken for one.
static WEBSITE_PREFIX: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?i)^(?:[\[(]\s*)?(?:www\.)?[-a-z0-9]{1,64}\.(?:com|org|net|tc|to|me|cc|io|info|biz|tv|ws|lt|mx|ag|in|co|xyz|club|site|online|ru|nl|eu|pw|se|li|am|vip|top|link|cd|si)(?:\s*[\])]\s*-*\s*|\s*-+\s*)",
    )
});
/// Fewer TLDs than the prefix. `LT` is also a language, as in `[EN.LT]`, so its site has a
/// longer name: `[Site.LT]`.
static WEBSITE_SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?i)\s*\[\s*(?:www\.)?(?:[-a-z0-9]{1,64}\.(?:com|org|net|tc|to|me|cc|io|info|biz|tv|ws|in|co|xyz|ru|nl|eu)|[-a-z0-9]{3,64}\.lt)\s*\]$",
    )
});

/// The most bytes of a name a Parser reads, as long as a path may be: group and tag reading
/// takes time growing with the square of the length.
const MAX_READ: usize = 4_096;

pub(crate) fn bounded(name: &str) -> &str {
    &name[..name.floor_char_boundary(MAX_READ.min(name.len()))]
}

/// The name with any directory, media extension and site tags removed.
pub(crate) fn clean(name: &str) -> String {
    let name = name.rsplit('\\').next().unwrap_or(name).trim();
    let name = strip_extension(name).replace('【', "[").replace('】', "]");
    let mut name = WEBSITE_PREFIX.replace(&name, "").into_owned();
    loop {
        let before = name.len();
        name = WEBSITE_SUFFIX.replace(&name, "").into_owned();
        name = without_site_mark(&name).to_owned();
        name = name.trim_end_matches(['-', '_', ' ']).to_owned();
        if name.len() == before {
            return name;
        }
    }
}

/// Drops the bracket in which a public torrent site signs a copy: `x264-GRP[eztv]`.
fn without_site_mark(name: &str) -> &str {
    let bracket = name.strip_suffix(']').and_then(|n| n.rsplit_once('['));
    match bracket {
        Some((signed, mark)) if is_site(mark) => signed.trim_end(),
        _ => name,
    }
}

fn is_site(mark: &str) -> bool {
    matches!(
        mark.to_ascii_lowercase().as_str(),
        "cttv" | "ettv" | "eztv" | "publichd" | "rarbg" | "rartv"
    )
}

pub(crate) fn strip_extension(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, ext)) if MEDIA_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()) => stem,
        _ => name,
    }
}

/// Splits a leading `[Group]`, the anime convention, from the rest of the name.
pub(crate) fn split_leading_group(name: &str) -> (Option<&str>, &str) {
    let Some(rest) = name.strip_prefix('[') else {
        return (None, name);
    };
    match rest.split_once(']') {
        Some((group, rest)) if !group.is_empty() && group.trim() == group => {
            (Some(group), rest.trim_start_matches(['-', '_', '.', ' ']))
        }
        _ => (None, name),
    }
}

/// A word of a release name and its byte span in it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Word<'a> {
    pub text: &'a str,
    pub start: usize,
    pub end: usize,
}

/// Splits on spaces, dots, underscores, commas, slashes and brackets. Hyphens stay inside words.
pub(crate) fn words(name: &str) -> Vec<Word<'_>> {
    let mut words = Vec::new();
    let mut start = None;
    for (i, c) in name.char_indices() {
        let separator = c.is_whitespace()
            || matches!(c, '.' | '_' | ',' | '/' | '(' | ')' | '[' | ']' | '{' | '}');
        match (separator, start) {
            (true, Some(s)) => {
                words.push(Word {
                    text: &name[s..i],
                    start: s,
                    end: i,
                });
                start = None;
            }
            (false, None) => start = Some(i),
            _ => {}
        }
    }
    if let Some(s) = start {
        words.push(Word {
            text: &name[s..],
            start: s,
            end: name.len(),
        });
    }
    words
}

/// What Trackers put after a season, or after a film's title and year, to mark its bonus
/// material (4.53).
const EXTRAS: [&[&str]; 8] = [
    &["extras"],
    &["bonus"],
    &["featurette"],
    &["featurettes"],
    &["special", "features"],
    &["behind", "the", "scenes"],
    &["making", "of"],
    &["deleted", "scenes"],
];

/// The words start with a mark of extras. Only the start counts: `S01-S05 + Extras` and
/// `Movie 2021 1080p BluRay incl Extras` hold the episodes or the film too.
pub(crate) fn names_extras<'a>(words: impl IntoIterator<Item = &'a str>) -> bool {
    let words: Vec<String> = (words.into_iter())
        .filter(|w| *w != "-")
        .map(str::to_lowercase)
        .collect();
    EXTRAS
        .iter()
        .any(|marker| marker.len() <= words.len() && marker.iter().zip(&words).all(|(m, w)| m == w))
}

/// Splits on every non-alphanumeric character, hyphens included.
pub(crate) fn tokens(name: &str) -> impl Iterator<Item = &str> {
    name.split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_strips_sites_and_extensions() {
        assert_eq!(
            clean("www.example.org - Quiet.Harbor.2021.720p.BluRay.x264-GRP"),
            "Quiet.Harbor.2021.720p.BluRay.x264-GRP"
        );
        assert_eq!(clean("[ www.example.org ] - Quiet.Harbor"), "Quiet.Harbor");
        assert_eq!(
            clean("Quiet.Harbor.2021.x264-GRP [ettv]-[example.com]"),
            "Quiet.Harbor.2021.x264-GRP"
        );
        // Only a site's mark goes: another bracket is the group's or a quality.
        assert_eq!(
            clean("Quiet.Harbor.2021.x264-GRP [TGx]"),
            "Quiet.Harbor.2021.x264-GRP [TGx]"
        );
        assert_eq!(clean("Quiet Harbor [HDTV]"), "Quiet Harbor [HDTV]");
        assert_eq!(clean("Quiet.Harbor - S01E02.mkv"), "Quiet.Harbor - S01E02");
        assert_eq!(
            clean(r"D:\Films\Quiet.Harbor.2021.x264-GRP.mkv"),
            "Quiet.Harbor.2021.x264-GRP"
        );
    }

    #[test]
    fn a_name_is_read_to_a_whole_character() {
        assert_eq!(bounded("Quiet.Harbor"), "Quiet.Harbor");
        let long = "é".repeat(MAX_READ);
        assert_eq!(bounded(&format!("a{long}")).len(), MAX_READ - 1);
    }

    #[test]
    fn leading_group() {
        assert_eq!(
            split_leading_group("[MTBB] Kimi (2016)"),
            (Some("MTBB"), "Kimi (2016)")
        );
        assert_eq!(split_leading_group("[ www ] x"), (None, "[ www ] x"));
    }
}
