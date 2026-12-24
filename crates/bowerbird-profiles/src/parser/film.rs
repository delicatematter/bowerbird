//! Film release names: the title runs up to the year or the first release tag.

use std::sync::LazyLock;

use bowerbird_core::plugin::Parser;
use bowerbird_core::{HardcodedSubs, ParsedRelease};
use regex::Regex;

use crate::parser::group::{Blanked, Group};
use crate::parser::name::{self, Word, regex};
use crate::parser::{edition, language, quality};

/// Parses film release names.
#[derive(Debug, Clone, Copy, Default)]
pub struct FilmParser;

impl Parser for FilmParser {
    fn parse(&self, name: &str) -> ParsedRelease {
        let name = name::bounded(name);
        let cleaned = name::clean(name);
        let (_, body) = name::split_leading_group(&cleaned);
        let body = body.trim_matches(['-', '_', ' ']);
        let words = name::words(body);
        let layout = layout(body, &words);

        let group = Group::of(&cleaned, past_title(body, &layout));
        // Quality reads the uncleaned name on purpose: a file named `movie.mkv`
        // still takes its quality from the directory it sits in.
        let full = group.blanked(name::strip_extension(name.trim()));

        let mut quality = quality::quality(&full);
        let tags = group.blanked(&body[layout.tags..]);
        quality.three_d = quality::three_d(&tags, true);
        quality::mark_upscaled(&mut quality, &tags);
        let extras = name::names_extras(name::words(tags.as_str()).iter().map(|w| w.text));
        let stated = language::after_title(&group.blanked(&body[layout.title.end..]));
        ParsedRelease {
            titles: titles(&body[layout.title.clone()]),
            year: layout.year,
            edition: edition::find(body, &words[layout.title_words..]),
            languages: stated.languages,
            several_tracks: stated.several_tracks,
            quality,
            revision: quality::revision(&full),
            hardcoded_subs: hardcoded_subs(&tags),
            group: group.name,
            extras,
            ..ParsedRelease::default()
        }
    }
}

/// What follows the title, when a year or a tag says where it ends.
fn past_title<'a>(body: &'a str, layout: &Layout) -> Option<&'a str> {
    Some(&body[layout.title.end..]).filter(|rest| !rest.is_empty())
}

/// [`past_title`] of a show's name whose numbering starts at byte `numbered`: a tag may stand
/// before a number, as in `Show 1080p x264-GRP [h.265]`.
pub(crate) fn past_show_title(body: &str, numbered: usize) -> &str {
    let numbered = &body[numbered..];
    let tagged = past_title(body, &layout(body, &name::words(body)));
    tagged
        .filter(|tagged| tagged.len() > numbered.len())
        .unwrap_or(numbered)
}

struct Layout {
    /// Byte range of the title in the name.
    title: std::ops::Range<usize>,
    /// Index of the first word after the title.
    title_words: usize,
    year: Option<u16>,
    /// Byte where the tags start: after the year, so `Piranha.3D.2010` keeps its `3D` out.
    tags: usize,
}

/// Finds where the title ends: at a year, or at the first word that can only be a release tag.
/// The first word always belongs to the title, so `1941.1979` and `Danish.Girl` keep theirs.
fn layout(body: &str, words: &[Word<'_>]) -> Layout {
    let n = words.len();
    let end_of = |i: usize| words.get(i).map_or(body.len(), |w| w.start);
    // Brackets after the first word hold tags, a year or a hash: `Hereditary [2018]`, `Ran [1080p]`.
    let first_end = words.first().map_or(0, |w| w.end);
    let bracket = body
        .char_indices()
        .find(|&(i, c)| i >= first_end && matches!(c, '[' | '{'))
        .map(|(i, _)| words.iter().position(|w| w.start > i).unwrap_or(n));
    let stop = (1..n).find(|&i| is_stop(words, i));
    let stop = match (stop, bracket) {
        (Some(s), Some(b)) => Some(s.min(b)),
        (s, b) => s.or(b),
    };

    // The title starts at 0, not the first word: `(Untitled)` keeps its bracket.
    match (last_year_of_run(words, 1), stop) {
        (Some(y), s) if s.is_none_or(|s| y <= s) => Layout {
            title: 0..end_of(y),
            title_words: y,
            year: year(&words[y]),
            tags: words[y].end,
        },
        (_, Some(s)) => {
            let y = last_year_of_run(words, s);
            Layout {
                title: 0..end_of(s),
                title_words: s,
                year: y.and_then(|y| year(&words[y])),
                tags: y.map_or(end_of(s), |y| words[y].end),
            }
        }
        // `(1968) Bullitt`: a folder named year first.
        _ if n > 1 && year(&words[0]).is_some() => Layout {
            title: words[1].start..body.len(),
            title_words: n,
            year: year(&words[0]),
            tags: body.len(),
        },
        _ => Layout {
            title: 0..body.len(),
            title_words: n,
            year: None,
            tags: body.len(),
        },
    }
}

/// The first year from `from` on, extended to the last of a run: `Death Race 2000 (1975)` is
/// a 1975 film, so a run ends the title at its last year.
fn last_year_of_run(words: &[Word<'_>], from: usize) -> Option<usize> {
    let mut last = (from..words.len()).find(|&i| year(&words[i]).is_some())?;
    while words.get(last + 1).is_some_and(|w| year(w).is_some()) {
        last += 1;
    }
    Some(last)
}

pub(crate) fn year(word: &Word<'_>) -> Option<u16> {
    let year: u16 = word.text.parse().ok().filter(|_| word.text.len() == 4)?;
    (1800..2100).contains(&year).then_some(year)
}

/// Release tags no film title uses.
const TAGS: &[&str] = &[
    "bluray",
    "blu-ray",
    "mbluray",
    "bdrip",
    "brrip",
    "bdremux",
    "uhdremux",
    "bdmux",
    "bdiso",
    "bd",
    "bd25",
    "bd50",
    "bd66",
    "uhdbd",
    "uhd2bd",
    "uhdbdrip",
    "bdlight",
    "hddvd",
    "hddvdrip",
    "webdl",
    "web-dl",
    "webrip",
    "web-rip",
    "webmux",
    "webhd",
    "hdtv",
    "pdtv",
    "sdtv",
    "dsr",
    "tvrip",
    "dvd",
    "dvdrip",
    "dvdr",
    "dvd-r",
    "dvd5",
    "dvd9",
    "dvdscr",
    "hdrip",
    "hdtc",
    "hdts",
    "hd-ts",
    "tsrip",
    "telesync",
    "telesynch",
    "telecine",
    "camrip",
    "hdcam",
    "hd-cam",
    "hqcam",
    "newcam",
    "screener",
    "workprint",
    "amzn",
    "dsnp",
    "hmax",
    "atvp",
    "avc",
    "hevc",
    "xvid",
    "divx",
    "av1",
    "mpeg2",
    "mpeg-2",
    "vc-1",
    "10bit",
    "8bit",
    "hdr",
    "hdr10",
    "dovi",
    "aac",
    "ac3",
    "dts",
    "eac3",
    "truehd",
    "atmos",
    "flac",
    "uhd",
    "4k",
    "fhd",
    "remux",
    "x264",
    "x265",
    "x266",
    "h264",
    "h265",
    "h266",
];

/// Release tags that are also ordinary words; they end a title only before another tag or a year.
const WORD_TAGS: &[&str] = &[
    "proper", "repack", "rerip", "internal", "limited", "complete", "dubbed", "subbed", "multi",
    "dual", "dl", "ml", "hybrid", "cam", "ts", "tc", "scr", "dv", "hc", "nf", "dd", "web", "pal",
    "ntsc", "3d", "nfo", "readnfo",
];

static TAG_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"^(?:\d{3,4}[pi]|\d{3,4}x\d{3,4}|[xh]26[456]|ddp?\d.*|aac\d.*|ac3.*|eac3.*|dts.*|v\d{1,2})$",
    )
});

pub(crate) fn is_tag(word: &str) -> bool {
    let lower = word.to_lowercase();
    TAGS.contains(&lower.as_str())
        || lower
            .split('-')
            .filter(|p| !p.is_empty())
            .any(|p| TAGS.contains(&p) || TAG_PATTERN.is_match(p))
}

pub(crate) fn is_word_tag(word: &str) -> bool {
    WORD_TAGS.contains(&word.to_lowercase().as_str())
}

/// A word that may sit inside a title.
fn is_plain(words: &[Word<'_>], i: usize) -> bool {
    let w = &words[i];
    year(w).is_none()
        && !is_tag(w.text)
        && !is_word_tag(w.text)
        && !language::is_name(w.text)
        && edition::run_len(&words[i..=i]) == 0
}

fn is_stop(words: &[Word<'_>], i: usize) -> bool {
    let w = &words[i];
    let then_tag = |at: usize| at >= words.len() || !is_plain(words, at);
    if is_tag(w.text) {
        return true;
    }
    if is_word_tag(w.text) && then_tag(i + 1) {
        return true;
    }
    // `The.Russian.1987` is a title; `Solino.German.2002` is not.
    let prev = words[i - 1].text.to_lowercase();
    if language::is_name(w.text) && prev != "the" && prev != "good" && then_tag(i + 1) {
        return true;
    }
    let edition = edition::run_len(&words[i..]);
    edition > 0 && then_tag(i + edition)
}

/// The title as written, then each name in it when it holds several: `Zerkalo AKA The Mirror`,
/// `Zerkalo (aka The Mirror)`, `Zerkalo / The Mirror`.
pub(crate) fn titles(raw: &str) -> Vec<String> {
    let dotted = |word: &str| word.to_lowercase() == "a.k.a.";
    let whole = between(&title_text(raw), dotted).join(" AKA ");
    if whole.is_empty() {
        return Vec::new();
    }
    let open = match second_in_bracket(&whole) {
        Some((first, second)) => format!("{first} AKA {second}"),
        None => whole.clone(),
    };
    let mut titles = vec![whole];
    for name in between(&open, |word| word == "/" || is_aka(word)) {
        let name = name.trim();
        if !name.is_empty() && !titles.iter().any(|t| t == name) {
            titles.push(name.to_owned());
        }
    }
    titles
}

fn is_aka(word: &str) -> bool {
    word.to_lowercase() == "aka"
}

/// What stands between the words that are a `joint`. A joint has space on both sides, and two in
/// a row share none: `Aka Ana` and `A.K.A. Cassius Clay` are titles.
fn between(text: &str, joint: impl Fn(&str) -> bool) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut from, mut at) = (0, 0);
    while let Some(offset) = text[at..].find(|c: char| !c.is_whitespace()) {
        let start = at + offset;
        let Some(len) = text[start..].find(char::is_whitespace) else {
            break;
        };
        at = start + len;
        if text[from..start].ends_with(char::is_whitespace) && joint(&text[start..at]) {
            parts.push(text[from..start].trim_end());
            at = text.len() - text[at..].trim_start().len();
            from = at;
        }
    }
    parts.push(&text[from..]);
    parts
}

/// `Harbor (aka Port)` and `Harbor ( aka Port)`: the title and the one its last bracket gives.
fn second_in_bracket(text: &str) -> Option<(&str, &str)> {
    let open = text.strip_suffix(')')?;
    open.rmatch_indices(" (").find_map(|(at, bracket)| {
        let inside = open[at + bracket.len()..].trim_start();
        let (word, second) = inside.split_once(char::is_whitespace)?;
        is_aka(word).then(|| (&open[..at], second.trim_start()))
    })
}

/// Separators become spaces, except dots in acronyms (`M.A.S.H.`) and after `Dr`.
pub(crate) fn title_text(raw: &str) -> String {
    let chars: Vec<char> = raw.chars().collect();
    let mut out = String::with_capacity(raw.len());
    let mut in_acronym = false;
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '_' => {
                out.push(' ');
                in_acronym = false;
            }
            '.' => {
                let at = |j: usize| chars.get(j).copied();
                let prev = i.checked_sub(1).and_then(at);
                let next = at(i + 1);
                let lone_letter = prev.is_some_and(char::is_alphabetic)
                    && (i < 2
                        || at(i - 2).is_some_and(|c| matches!(c, ' ' | '.' | '_' | '(' | '[')));
                let starts_acronym =
                    lone_letter && next.is_some_and(char::is_alphabetic) && at(i + 2) == Some('.');
                let numbers = prev.is_some_and(|c| c.is_ascii_digit())
                    && next.is_some_and(|c| c.is_ascii_digit());
                if !numbers && (starts_acronym || (lone_letter && in_acronym) || honorific(&out)) {
                    out.push('.');
                    if !starts_acronym && next.is_some_and(char::is_alphanumeric) {
                        out.push(' ');
                    }
                    in_acronym = lone_letter;
                } else {
                    out.push(' ');
                    in_acronym = false;
                }
            }
            _ => out.push(c),
        }
    }
    out.trim_end_matches(|c: char| {
        c.is_whitespace() || matches!(c, '-' | '(' | '[' | '{' | ',' | '/')
    })
    .trim_start()
    .to_owned()
}

fn honorific(before: &str) -> bool {
    let last = before.rsplit(' ').next().unwrap_or(before);
    matches!(last, "Dr" | "Mr" | "Mrs" | "Ms")
}

/// Only the words that mean burned in: a language followed by `SUB` or `SUBS` (`HUNSUB`,
/// `ENGSUBS`) names a subtitle track that can be turned off. `tags` is what follows the title,
/// which may hold such a word itself.
pub(crate) fn hardcoded_subs(tags: &Blanked) -> Option<HardcodedSubs> {
    name::tokens(tags.as_str()).fold(None, |found, token| match token.to_lowercase().as_str() {
        "hc" | "subbed" | "hardsub" | "hardsubs" => Some(HardcodedSubs::Generic),
        "korsub" | "korsubs" => Some(HardcodedSubs::Tagged(token.to_owned())),
        _ => found,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use bowerbird_core::Language;
    use bowerbird_core::{Codec, Hdr, HdrFrom, Quality, Resolution, Revision, Source};

    #[test]
    fn whole_name() {
        let parsed = FilmParser.parse("Some.Film.2019.2160p.UHD.BluRay.x265-GROUP");
        assert_eq!(
            parsed,
            ParsedRelease {
                titles: vec!["Some Film".to_owned()],
                year: Some(2019),
                edition: None,
                quality: Quality {
                    source: Some(Source::BluRay),
                    resolution: Some(Resolution::P2160),
                    modifier: None,
                    codec: Some(Codec::H265),
                    // A 2160p disc silent on HDR holds the format's base.
                    hdr: Some(Hdr::Hdr10),
                    hdr_from: Some(HdrFrom::Source),
                    ..Quality::default()
                },
                revision: Revision::default(),
                group: Some("GROUP".to_owned()),
                languages: Vec::new(),
                hardcoded_subs: None,
                ..ParsedRelease::default()
            }
        );
        let parsed =
            FilmParser.parse("Some.Film.2010.Directors.Cut.German.DL.1080p.WEB.H264.REPACK-GRP");
        assert_eq!(parsed.edition.as_deref(), Some("Directors Cut"));
        assert_eq!(parsed.languages, [Language::German, Language::Original]);
        assert_eq!(
            parsed.revision,
            Revision {
                version: 2,
                repack: true
            }
        );
        assert_eq!(parsed.quality.source, Some(Source::WebDl));
    }

    #[test]
    fn acronyms_keep_their_dots() {
        let cases = [
            ("The.Spy.from.S.P.E.C.T.R.E.", "The Spy from S.P.E.C.T.R.E."),
            ("D.E.B.S.2.", "D.E.B.S. 2"),
            ("F.X.Murder.by.Illusion.(", "F.X. Murder by Illusion"),
            ("A.Bronx.Tale.(", "A Bronx Tale"),
            ("Patlabor 1.5 - Rain", "Patlabor 1 5 - Rain"),
            ("Kabinett.des.Dr.Caligari.", "Kabinett des Dr. Caligari"),
            (
                "Yojimbo a.k.a. The Bodyguard ",
                "Yojimbo a.k.a. The Bodyguard",
            ),
        ];
        for (raw, expected) in cases {
            assert_eq!(title_text(raw), expected, "{raw}");
        }
    }

    #[test]
    fn a_joint_needs_a_name_on_both_sides() {
        for whole in ["A.K.A. Cassius Clay", "Quiet Harbor AKA"] {
            assert_eq!(titles(whole), [whole]);
        }
        assert_eq!(
            titles("Harbor AKA Port (aka Haven)"),
            ["Harbor AKA Port (aka Haven)", "Harbor", "Port", "Haven"]
        );
        assert_eq!(
            titles("Harbor ( aka Port)"),
            ["Harbor ( aka Port)", "Harbor", "Port"]
        );
    }

    /// 4.53: a film named as extras after its title and year is a pack of extras.
    #[test]
    fn a_film_named_as_extras_after_its_year_is_extras() {
        for name in [
            "Dune.Part.One.2021.EXTRAS.1080p.Bluray.REMUX.DD2.0.AVC.HuNSUB-MiNER",
            "Some.Film.2019.Bonus.Disc.1080p.BluRay.x264-GRP",
            "Some Film (2019) - Special Features 1080p BluRay",
            "Some.Film.2019.Behind.The.Scenes.720p.WEB-DL-GRP",
        ] {
            assert!(FilmParser.parse(name).extras, "{name}");
        }
        for name in [
            "Bonus.Track.2023.1080p.WEB-DL.DDP5.1.H.264-GRP",
            "Extras.2019.1080p.WEB-DL-GRP",
            "Some.Film.2019.1080p.BluRay.x264-EXTRAS",
            "Some.Film.2019.1080p.BluRay.incl.Extras-GRP",
        ] {
            assert!(!FilmParser.parse(name).extras, "{name}");
        }
    }
}
