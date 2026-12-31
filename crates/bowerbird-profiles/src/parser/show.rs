//! Show release names: the title runs up to the numbering. Marked numbering (`S02E05`, `2x05`,
//! `Season 2`, an air date) beats bare numbers wherever it sits, and `S02E05` or `2x05` beat
//! other markers; a bare number is an absolute number or, in scene names like `Show.207`,
//! season and number.

use std::path::Path;
use std::sync::LazyLock;

use bowerbird_core::plugin::Parser;
use bowerbird_core::{ParsedRelease, date};
use regex::Regex;

use crate::parser::film::{self, FilmParser};
use crate::parser::group::Group;
use crate::parser::name::{self, Word, regex};
use crate::parser::{language, quality};

/// Parses the release names of every show Kind: shows, daily shows and anime.
#[derive(Debug, Clone, Copy, Default)]
pub struct ShowParser;

impl Parser for ShowParser {
    fn parse(&self, name: &str) -> ParsedRelease {
        Self::read(name, false)
    }

    fn parse_file(&self, name: &str) -> ParsedRelease {
        Self::read(name, true).as_file(Path::new(name))
    }
}

impl ShowParser {
    /// `file`: a file's name, where `01e18` counts too.
    fn read(name: &str, file: bool) -> ParsedRelease {
        let name = name::bounded(name);
        let cleaned = name::clean(name);
        let (leading_group, body) = name::split_leading_group(&cleaned);
        let body = body.trim_matches(['-', '_', ' ']);
        let words = Words {
            body,
            words: split_hyphens(split_added(body)),
            anime: leading_group.is_some(),
            special: leading_group.is_some_and(is_special)
                || name::words(body)
                    .first()
                    .is_some_and(|w| is_special(w.text)),
            file,
        };
        // A show name with no numbering reads like a film's: title, year, tags.
        let Some(found) = numbering(&words) else {
            let mut parsed = FilmParser.parse(name);
            // A recap names no Part, but the title still ends there.
            if let Some(i) = (1..words.len()).find(|&i| words.recap(i)) {
                (parsed.titles, parsed.year) = title(&words, i);
            }
            return parsed;
        };

        let past_title = film::past_show_title(body, words.words[found.start].start);
        let group = Group::of(&cleaned, Some(past_title));
        let (titles, year) = title(&words, found.start);
        let tail = group.blanked(&body[words.words[found.end - 1].end..]);
        let full = group.blanked(name::strip_extension(name.trim()));
        let mut quality = quality::quality(&full);
        quality.three_d = quality::three_d(&tail, false);
        quality::mark_upscaled(&mut quality, &tail);
        let (episode_name, stated) = language::after_episode(&tail);
        let numbered = !found.numbers.is_empty()
            || !found.absolute_numbers.is_empty()
            || found.air_date.is_some();
        // An episode may be named `Bonus`, so only a name with no numbers is extras.
        let extras = !numbered
            && ((episode_name.as_deref())
                .is_some_and(|n| name::names_extras(n.split_whitespace()))
                || special_of_a_season(&words, &found));
        ParsedRelease {
            titles,
            year,
            edition: None,
            languages: stated.languages,
            several_tracks: stated.several_tracks,
            quality,
            revision: quality::revision(&full),
            hardcoded_subs: film::hardcoded_subs(&tail),
            group: group.name,
            seasons: found.seasons,
            numbers: found.numbers,
            absolute_numbers: found.absolute_numbers,
            air_date: found.air_date,
            season_part: found.season_part,
            episode_name,
            extras,
        }
    }
}

/// A name's body split into words.
struct Words<'a> {
    body: &'a str,
    words: Vec<Word<'a>>,
    /// The name starts with a `[Group]`, the anime convention: bare numbers are absolute.
    anime: bool,
    /// It starts by saying what it is: `[OVA] Show - 01`, `OVA - 01`.
    special: bool,
    /// The name is a file's: `01e18` is season 1, episode 18.
    file: bool,
}

impl Words<'_> {
    fn len(&self) -> usize {
        self.words.len()
    }

    fn text(&self, i: usize) -> Option<&str> {
        self.words.get(i).map(|w| w.text)
    }

    fn is(&self, i: usize, word: &str) -> bool {
        self.text(i).is_some_and(|t| t.eq_ignore_ascii_case(word))
    }

    fn dash(&self, i: usize) -> bool {
        self.is(i, "-")
    }

    /// Word `i` is in brackets: `(2099)`.
    fn bracketed(&self, i: usize) -> bool {
        self.words.get(i).is_some_and(|w| {
            self.body[..w.start].ends_with(['(', '[']) && self.body[w.end..].starts_with([')', ']'])
        })
    }

    /// What separates word `i` from the next.
    fn gap(&self, i: usize) -> &str {
        match (self.words.get(i), self.words.get(i + 1)) {
            (Some(a), Some(b)) => &self.body[a.end..b.start],
            _ => "",
        }
    }

    /// Word `i` is in the name beside the episodes, not in place of them: `01-12 + 2 OVAs`,
    /// `Season 1, OVA`.
    fn added(&self, i: usize) -> bool {
        const JOINS: [&str; 7] = ["+", "&", "and", "with", "plus", "incl", "including"];
        let joins = |at: usize| JOINS.iter().any(|j| self.is(at, j));
        let counted = || i > 1 && self.text(i - 1).and_then(small).is_some() && joins(i - 2);
        self.is(i + 1, "included")
            || (i > 0 && (self.gap(i - 1).contains(',') || joins(i - 1) || counted()))
    }

    /// Word `i` says the name is an OVA or the like.
    fn special_at(&self, i: usize) -> bool {
        self.text(i).is_some_and(is_special) && !self.added(i)
    }

    /// Words `i` and `i + 1` are a decimal, `12.5`: a recap between Parts, not a Part.
    fn decimal(&self, i: usize) -> bool {
        let digits = |t: Option<&str>| t.is_some_and(|t| t.bytes().all(|b| b.is_ascii_digit()));
        digits(self.text(i))
            && self.text(i + 1).is_some_and(|t| t.len() == 1)
            && digits(self.text(i + 1))
            && self.gap(i) == "."
    }

    /// A recap's number: `Show - 12.5`, or undashed in an anime name with only tags behind it,
    /// `[Group] Show 12.5 [720p]`. Other decimals there are the title's: `Show 2.0`.
    fn recap(&self, i: usize) -> bool {
        self.decimal(i)
            && (self.dash(i - 1)
                || (self.anime
                    && self.is(i + 1, "5")
                    && (self.text(i + 2).is_none_or(film::is_tag)
                        || self.gap(i + 1).contains(['[', '(']))))
    }
}

static SPECIAL: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?i)^(?:(?:ova|oav|ovd|oad)s?|ncop|nced)(?:\d{1,2}[a-z]?(?:-\d{1,2})?)?(?:v\d)?$")
});

/// `OVA`, `OADs`, `OVA2`, or a creditless opening or ending: outside the show's episodes.
fn is_special(word: &str) -> bool {
    SPECIAL.is_match(word)
}

/// `S02 OVA - 01` and `S02 - Hot Spring OVA` are one OVA, not season 2. After several seasons
/// the OVAs are there too: `S01-S03 OVA`.
fn special_of_a_season(words: &Words<'_>, found: &Numbering) -> bool {
    let start = found.end + usize::from(words.dash(found.end));
    found.seasons.len() == 1
        && (words.special_at(start)
            || (start > found.end
                && (start..words.len())
                    .take_while(|&i| !words.text(i).is_some_and(film::is_tag))
                    .any(|i| words.special_at(i))))
}

static KEEP_HYPHEN: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?i)^(?:[esx]?\d{1,4}|ep?\d{1,5}|s\d{1,4}e\d{1,4}|\d{1,2}x\d{1,3})(?:$|[-~])")
});

static VERSIONED_RANGE: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)^(?:s\d{1,4}e)?(\d{1,4})-(\d{1,4})v\d$"));

/// `11-12v2`. The numbers rise and are as long as each other: `100-12v2` is a title's number, then
/// an episode.
fn is_versioned_range(word: &str) -> bool {
    VERSIONED_RANGE
        .captures(word)
        .is_some_and(|c| c[1].len() == c[2].len() && c[1] < c[2])
}

static ADDED_TO_RANGE: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)^(?:ep?)?\d{1,4}(?:[-~](?:ep?)?\d{1,4})+(?:v\d)?\+"));

/// The words of `body`, `01-12+OVA` as the three that `01-12 + OVA` is.
fn split_added(body: &str) -> Vec<Word<'_>> {
    let mut out: Vec<Word<'_>> = Vec::new();
    for word in name::words(body) {
        // `S1 (01-12+OVA)` reads as season 1, as `Season 1 (01-12)` does.
        let in_season = body[..word.start].ends_with('(')
            && out.last().is_some_and(|last| SEASON.is_match(last.text));
        match ADDED_TO_RANGE.find(word.text).filter(|_| !in_season) {
            Some(found) => {
                let plus = found.end() - 1;
                push_part(&mut out, &word, 0, plus);
                push_part(&mut out, &word, plus, plus + 1);
                push_part(&mut out, &word, plus + 1, word.text.len());
            }
            None => out.push(word),
        }
    }
    out
}

/// Splits words at hyphens that join words (`Series-S07E12-Title`, `WEB-DL`) and keeps those
/// inside numbering (`S01E01-06`, `3x7-3x8`, `2023-10-22`).
fn split_hyphens(words: Vec<Word<'_>>) -> Vec<Word<'_>> {
    let mut out = Vec::with_capacity(words.len());
    for word in words {
        if word.text == "-" || is_versioned_range(word.text) {
            out.push(word);
            continue;
        }
        let mut from = 0;
        for (at, _) in word.text.match_indices('-') {
            let joins_numbers = word.text[..at].ends_with(|c: char| c.is_ascii_digit())
                && KEEP_HYPHEN.is_match(&word.text[at + 1..]);
            if !joins_numbers {
                push_part(&mut out, &word, from, at);
                from = at + 1;
            }
        }
        push_part(&mut out, &word, from, word.text.len());
    }
    out
}

fn push_part<'a>(out: &mut Vec<Word<'a>>, word: &Word<'a>, from: usize, to: usize) {
    if from < to {
        out.push(Word {
            text: &word.text[from..to],
            start: word.start + from,
            end: word.start + to,
        });
    }
}

/// The latest a bare trailing number can be a show's year: next year, as a show is listed
/// before it airs. Past it the number is part of the name ("Glass City 2099"); a number
/// in brackets is a year whatever it is.
fn latest_year() -> u16 {
    date::year(&date::today()).map_or(u16::MAX, |year| year.saturating_add(1))
}

/// The title before word `start`, without a trailing year, `Complete` or bracketed tags.
fn title(words: &Words<'_>, start: usize) -> (Vec<String>, Option<u16>) {
    let mut end = start;
    while end > 0 && words.dash(end - 1) {
        end -= 1;
    }
    if end > 2 && words.is(end - 1, "series") && words.is(end - 2, "complete") {
        end -= 2;
    } else if end > 1 && words.is(end - 1, "complete") {
        end -= 1;
    }
    let year = (end > 1)
        .then(|| film::year(&words.words[end - 1]))
        .flatten()
        .filter(|&year| words.bracketed(end - 1) || year <= latest_year());
    if year.is_some() {
        end -= 1;
    }
    let mut raw = &words.body[..words.words[end].start];
    // `Show [HDTV][Cap.207]`: brackets after the first word hold tags.
    if let Some(first) = words.words.first()
        && let Some(at) = raw.get(first.end..).and_then(|rest| rest.find('['))
    {
        raw = &raw[..first.end + at];
    }
    let mut titles = film::titles(raw);
    if let Some(first) = titles.first()
        && let Some((han, latin)) = han_then_latin(first)
    {
        for alt in [latin, han] {
            if !titles.contains(&alt) {
                titles.push(alt);
            }
        }
    }
    (titles, year)
}

/// `繁花 Blossoms Shanghai`: a Chinese title then its English one, each an alternative.
fn han_then_latin(title: &str) -> Option<(String, String)> {
    let han = |w: &str| {
        w.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
            && !w.chars().any(|c| c.is_ascii_alphabetic())
    };
    let words: Vec<&str> = title.split(' ').collect();
    let split = words.iter().position(|w| !han(w)).filter(|&at| at > 0)?;
    let latin = &words[split..];
    let latin = latin.join(" ");
    (latin.is_ascii() && latin.chars().any(|c| c.is_ascii_alphabetic()))
        .then(|| (words[..split].join(" "), latin))
}

#[derive(Debug, Default)]
struct Numbering {
    /// The words it spans: `start..end`.
    start: usize,
    end: usize,
    seasons: Vec<u32>,
    numbers: Vec<u32>,
    absolute_numbers: Vec<u32>,
    air_date: Option<String>,
    season_part: Option<u32>,
    /// `seasons` is a guess: the name gives a number and no season, as `E05` does.
    season_guessed: bool,
}

impl Numbering {
    fn at(start: usize, end: usize) -> Self {
        Self {
            start,
            end,
            ..Self::default()
        }
    }

    fn part(start: usize, end: usize, season: u32, numbers: Vec<u32>) -> Self {
        Self {
            seasons: vec![season],
            numbers,
            ..Self::at(start, end)
        }
    }

    /// Season 1, for a name that gives no season.
    fn first_season(start: usize, end: usize, numbers: Vec<u32>) -> Self {
        Self {
            season_guessed: true,
            ..Self::part(start, end, 1, numbers)
        }
    }

    fn absolute(start: usize, end: usize, numbers: Vec<u32>) -> Self {
        Self {
            absolute_numbers: numbers,
            ..Self::at(start, end)
        }
    }

    fn is_empty(&self) -> bool {
        self.seasons.is_empty()
            && self.numbers.is_empty()
            && self.absolute_numbers.is_empty()
            && self.air_date.is_none()
    }
}

fn numbering(words: &Words<'_>) -> Option<Numbering> {
    let first = (0..words.len()).find_map(|i| marked(words, i));
    // `S01E05` and `1x05` beat a weaker marker in the title (`Show.Part.2.S01E05`), but not an
    // earlier air date: daily shows put the date first.
    let first = match first {
        Some(f) if dated(words, f.start).is_none() => (0..words.len())
            .find_map(|i| season_and_part(words, i))
            .or_else(|| unmarked_season(words))
            .or(Some(f)),
        None => unmarked_season(words),
        first => first,
    };
    let mut found = match first {
        Some(mut found) => {
            absolute_around(words, &mut found);
            found
        }
        None => dashed_absolute(words)
            .or_else(|| (!words.anime).then(|| scene(words)).flatten())
            .or_else(|| last_absolute(words))?,
    };
    // `EP01 OVA`: the number counts the OVAs, so it is kept and names no episode.
    let seasonless = found.seasons.is_empty() || found.season_guessed;
    // A batch may hold its OVAs too, so there only a word right after the numbers counts.
    let batch = found.numbers.len() + found.absolute_numbers.len() > 1;
    let next = found.end + usize::from(words.dash(found.end));
    let tail = found.end..if batch { next + 1 } else { words.len() };
    let special = words.special || tail.into_iter().any(|i| words.special_at(i));
    if seasonless && found.air_date.is_none() && !found.is_empty() && special {
        found.seasons = vec![0];
        found.absolute_numbers.append(&mut found.numbers);
    }
    // An ambiguous date comes back empty: no numbering beats a guess.
    (!found.is_empty()).then_some(found)
}

static SEASON_PART: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?i)^s(\d{1,4})(ep?\d{1,4}[ab]?(?:-?e\d{1,4}|-\d{1,4}|-s\d{1,4}e\d{1,4})*)(?:v\d)?$")
});
/// `01e18`, `01e18-e19`. Two digits on each side at least, so that a group of a UUID (`12e4`) is
/// no episode.
static UNMARKED_SEASON: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)^(\d{2})(e\d{2,3}(?:-?e\d{2,3}|-\d{2,3})*)$"));
/// `E05`, `e03-e04`, `ep01-26`, `afl.6`'s `afl6`; the prefix decides how the number counts.
static PART_RUN: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?i)^(e|ep|afl)(\d{1,5})((?:-?e\d{1,5}|-\d{1,5}|-s\d{1,4}e\d{1,5})*)$")
});
/// Skips the season in `S4E8-S4E9` so only numbers are captured.
static PART_NUMBER: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)s\d+|(\d+)"));
/// `2x05`, and `2004x15` for shows whose seasons are years: 1950 to 2039, which leaves out the
/// `1920x800` and `2048x858` frame sizes.
static CROSS: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?i)^(\d{1,2}|19[5-9]\d|20[0-3]\d)x(\d{1,3})((?:-?x\d{1,3}|-(?:\d{1,2}x)?\d{1,3})*)$")
});
static CROSS_REST: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)[-x](?:\d{1,2}x)?(\d{1,3})"));
static SEASON: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)^s(\d{1,4})(?:-s?(\d{1,2}))?$"));
static SEASON_WORD: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?i)^(?:season|seasons|saison|stagione|temporada|seizoen|staffel|sezon|se)(\d{1,2})?$")
});
static PART_WORD: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)^part(\d{1,2})?$"));
static EPISODE_WORD: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)^(?:e|ep|episode|episodio|afl)$"));
static OF: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)^(\d{1,2})of\d{1,2}$"));
static HASH: LazyLock<Regex> = LazyLock::new(|| regex(r"^#(\d{1,4})$"));
static ORDINAL_DAY: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)^(\d{1,2})(?:st|nd|rd|th)$"));

/// `S02E05` or `2x05` at word `i`, with the Parts that follow.
fn season_and_part(words: &Words<'_>, i: usize) -> Option<Numbering> {
    let text = words.text(i)?;
    if let Some((season, numbers, mut end)) = season_run(words, i, &SEASON_PART) {
        let mut numbers = expand(numbers);
        // Russian trackers' `S2E1-6 of 6`: every Part of the season is a pack.
        if words.is(end, "of")
            && let Some(total) = words.text(end + 1).and_then(small)
        {
            end += 2;
            if numbers == range(1, total) {
                numbers.clear();
            }
        }
        return Some(Numbering::part(i, end, season, numbers));
    }
    if let Some(c) = CROSS.captures(text) {
        let season = parse(&c[1]);
        let mut numbers = cross_numbers(&c[2], &c[3]);
        let end = continue_parts(words, i + 1, season, &mut numbers, |w| {
            CROSS
                .captures(w)
                .map(|c| (parse(&c[1]), cross_numbers(&c[2], &c[3])))
        });
        return Some(Numbering::part(i, end, season, expand(numbers)));
    }
    None
}

/// The season and Parts at word `i` in `form`, those that follow too, and the word after them.
fn season_run(words: &Words<'_>, i: usize, form: &Regex) -> Option<(u32, Vec<u32>, usize)> {
    let read = |word: &str| {
        let c = form.captures(word)?;
        Some((parse(&c[1]), part_numbers(&c[2])))
    };
    let (season, mut numbers) = read(words.text(i)?)?;
    let end = continue_parts(words, i + 1, season, &mut numbers, read);
    Some((season, numbers, end))
}

/// `Show.01e18` in a file's name. In brackets it is a tag, such as a checksum.
fn unmarked_season(words: &Words<'_>) -> Option<Numbering> {
    if !words.file {
        return None;
    }
    (0..words.len())
        .filter(|&i| !words.bracketed(i))
        .find_map(|i| Some((i, season_run(words, i, &UNMARKED_SEASON)?)))
        .map(|(i, (season, numbers, end))| Numbering::part(i, end, season, expand(numbers)))
}

fn dated(words: &Words<'_>, i: usize) -> Option<Numbering> {
    let (air_date, end) = air_date(words, i)?;
    Some(Numbering {
        air_date,
        ..Numbering::at(i, end)
    })
}

/// Numbering marked as such, starting at word `i`.
fn marked(words: &Words<'_>, i: usize) -> Option<Numbering> {
    let text = words.text(i)?;
    let lower = text.to_lowercase();

    if let Some(found) = season_and_part(words, i) {
        return Some(found);
    }
    if let Some(found) = seasons(words, i) {
        return Some(found);
    }
    if let Some(found) = dated(words, i) {
        return Some(found);
    }
    if let Some(c) = PART_RUN.captures(text) {
        let mut numbers = vec![parse(&c[2])];
        numbers.extend(part_numbers(&c[3]));
        let numbers = expand(numbers);
        // `Show EP11` counts like an anime's `Show - 11`; `Show E11` is a mini-series' eleventh.
        // `Show E1105` is a long-running anime's absolute number, but Korean names date theirs:
        // `Show.E612.220710` is season 1. `Show.E001` is a zero-padded mini-series.
        let long_run = c[1].eq_ignore_ascii_case("e")
            && c[2].len() >= 3
            && !c[2].starts_with('0')
            && c[3].is_empty()
            && words
                .text(i + 1)
                .is_none_or(|t| !(t.len() == 6 && t.bytes().all(|b| b.is_ascii_digit())));
        return Some(if is_ep(&c[1]) || long_run {
            Numbering::absolute(i, i + 1, numbers)
        } else {
            Numbering::first_season(i, i + 1, numbers)
        });
    }
    if let Some(c) = HASH.captures(text) {
        return Some(Numbering::absolute(i, i + 1, vec![parse(&c[1])]));
    }
    if let Some(c) = OF.captures(text) {
        return Some(Numbering::first_season(i, i + 1, vec![parse(&c[1])]));
    }
    if i > 0
        && let Some(c) = PART_WORD.captures(text)
    {
        let (number, end) = match c.get(1) {
            Some(n) => (Some(parse(n.as_str())), i + 1),
            None => (words.text(i + 1).and_then(small), i + 2),
        };
        if let Some(number) = number {
            return Some(Numbering::first_season(i, end, vec![number]));
        }
    }
    if matches!(lower.as_str(), "episode" | "episodio")
        && let Some(numbers) = words.text(i + 1).and_then(sequence)
    {
        return Some(Numbering::absolute(i, i + 2, numbers));
    }
    if let Some(found) = cap(words, i) {
        return Some(found);
    }
    // Turkish: `35. Bölüm`, `112.Bolum`.
    if i > 0
        && matches!(lower.as_str(), "blm" | "bolum" | "bölüm")
        && let Some(numbers) = words.text(i - 1).and_then(sequence)
    {
        return Some(Numbering::absolute(i - 1, i + 1, numbers));
    }
    let tags_follow =
        words.text(i + 1).is_none_or(film::is_tag) || words.gap(i).contains(['[', '(']);
    // A plain `OVA` counts even after a `+` or a number, but not beside a batch: `01-12 + OVA`.
    // For the other spellings the number before them is read first, and `numbering` then sees
    // the word.
    let beside_batch = || {
        let batch = |j| absolute_at(words, j).is_some_and(|n| n.absolute_numbers.len() > 1);
        words.added(i) && (1..i).any(batch)
    };
    let plain = matches!(lower.as_str(), "ova" | "ovd" | "oav" | "ncop" | "nced");
    let special = (plain && !beside_batch())
        || (words.special_at(i) && (1..i).all(|j| absolute_at(words, j).is_none()))
        || (words.dash(i.wrapping_sub(1))
            && tags_follow
            && matches!(lower.as_str(), "special" | "specials"));
    if i > 0 && special {
        return Some(Numbering {
            seasons: vec![0],
            ..Numbering::at(i, i + 1)
        });
    }
    None
}

/// Season packs (`S02`, `S01-S04`, `Season 4`, `S01 S03 S06`) and the Parts or absolute
/// numbers that may follow (`Season 1 Episode 5`, anime's `S2 - 07`).
fn seasons(words: &Words<'_>, i: usize) -> Option<Numbering> {
    let (mut seasons, mut end) = season_token(words, i)?;
    loop {
        let skip = usize::from(words.dash(end));
        match season_token(words, end + skip) {
            Some((more, next)) => {
                seasons.extend(more);
                end = next;
            }
            None => break,
        }
    }

    // Anime's `Show S2 - 19` and `Show S5 [08]` count within the season. `Show S19 873` is a
    // long run's absolute count, so its season stays in the title.
    let plain_season = end == i + 1 && SEASON.is_match(words.text(i)?);
    if plain_season {
        let dashed = words.dash(end);
        let at = end + usize::from(dashed);
        let bracketed = words.gap(end - 1).contains('[');
        let numbered = match words.text(at) {
            Some(t) if dashed && EPISODE_WORD.is_match(t) => {
                words.text(at + 1).and_then(sequence).map(|n| (n, at + 2))
            }
            Some(t) if dashed && PART_RUN.captures(t).is_some_and(|c| is_ep(&c[1])) => {
                PART_RUN.captures(t).map(|c| (vec![parse(&c[2])], at + 1))
            }
            Some(t) => sequence(t)
                .filter(|_| dashed || bracketed)
                .filter(|_| !words.decimal(at))
                .map(|n| (n, at + 1)),
            None => None,
        };
        // A range (`S1-2 - 05`) names no one season, so its number stays absolute.
        match (numbered, &seasons[..]) {
            (Some((numbers, after)), [season]) => {
                return Some(Numbering::part(i, after, *season, numbers));
            }
            (Some((numbers, after)), _) => return Some(Numbering::absolute(at, after, numbers)),
            (None, _) => {}
        }
        if let Some(numbers) = words.text(at).filter(|t| t.len() >= 3).and_then(sequence) {
            return Some(Numbering::absolute(at, at + 1, numbers));
        }
    }

    seasons.dedup();
    let seasons = expand(seasons);
    let skip = usize::from(words.dash(end));
    if let [season] = seasons[..]
        && let Some((mut numbers, after)) = parts_after_season(words, end + skip)
    {
        let after = continue_parts(words, after, season, &mut numbers, |_| None);
        return Some(Numbering::part(i, after, season, expand(numbers)));
    }
    if let [_] = seasons[..]
        && let Some((season_part, after)) = season_part(words, end + skip)
    {
        return Some(Numbering {
            seasons,
            season_part: Some(season_part),
            ..Numbering::at(i, after)
        });
    }
    // `Temporada 3 [HDTV][Cap.304]`
    if let Some(found) = (end..words.len()).find_map(|j| cap(words, j)) {
        return Some(Numbering { start: i, ..found });
    }
    Some(Numbering {
        seasons,
        ..Numbering::at(i, end)
    })
}

/// `E05`, `Ep.14`, `Episode 08-10`, `afl.5-6-7` after a season.
fn parts_after_season(words: &Words<'_>, i: usize) -> Option<(Vec<u32>, usize)> {
    let text = words.text(i)?;
    if let Some(c) = PART_RUN.captures(text) {
        let mut numbers = vec![parse(&c[2])];
        numbers.extend(part_numbers(&c[3]));
        return Some((numbers, i + 1));
    }
    if EPISODE_WORD.is_match(text) {
        return words.text(i + 1).and_then(sequence).map(|n| (n, i + 2));
    }
    None
}

static SEASON_PART_WORD: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)^(?:(?:part|vol|volume)(\d{1,2})?|p(\d{1,2}))$"));

/// `Part 2`, `Vol.03`, `P1` after a season: the number and the word after it.
fn season_part(words: &Words<'_>, i: usize) -> Option<(u32, usize)> {
    let c = SEASON_PART_WORD.captures(words.text(i)?)?;
    match c.get(1).or_else(|| c.get(2)) {
        Some(n) => Some((parse(n.as_str()), i + 1)),
        None => words.text(i + 1).and_then(small).map(|n| (n, i + 2)),
    }
}

/// Further Parts of the same season: `S03E09 E10`, `S03E09 - S03E10`, `4x11.4x12`. Returns the
/// word after the last one taken.
fn continue_parts(
    words: &Words<'_>,
    mut j: usize,
    season: u32,
    numbers: &mut Vec<u32>,
    same_form: impl Fn(&str) -> Option<(u32, Vec<u32>)>,
) -> usize {
    loop {
        let at = j + usize::from(words.dash(j));
        let Some(text) = words.text(at) else {
            return j;
        };
        let more = match PART_RUN.captures(text) {
            Some(c) if !c[1].eq_ignore_ascii_case("afl") => {
                let mut more = vec![parse(&c[2])];
                more.extend(part_numbers(&c[3]));
                Some(more)
            }
            _ => same_form(text).and_then(|(s, more)| (s == season).then_some(more)),
        };
        match more {
            Some(more) => {
                numbers.extend(more);
                j = at + 1;
            }
            None => return j,
        }
    }
}

/// `S02`, `S01-S04`, `Season 4`, `Saison3`, `S 01`, `- Series 4`: seasons and the word after.
fn season_token(words: &Words<'_>, i: usize) -> Option<(Vec<u32>, usize)> {
    let text = words.text(i)?;
    if let Some(c) = SEASON.captures(text) {
        let first = parse(&c[1]);
        return Some(match c.get(2) {
            Some(last) => (range(first, parse(last.as_str())), i + 1),
            None => (vec![first], i + 1),
        });
    }
    let numbered = || -> Option<Vec<u32>> {
        let text = words.text(i + 1)?;
        let (first, last) = text.split_once('-').unwrap_or((text, text));
        Some(range(small(first)?, small(last)?))
    };
    if let Some(c) = SEASON_WORD.captures(text) {
        return match c.get(1) {
            Some(n) => Some((vec![parse(n.as_str())], i + 1)),
            None => numbered().map(|s| (s, i + 2)),
        };
    }
    let series = words.dash(i.wrapping_sub(1)) && text.eq_ignore_ascii_case("series");
    if text.eq_ignore_ascii_case("s") || series {
        return numbered().map(|s| (s, i + 2));
    }
    None
}

/// Spanish `Cap.304` (season 3, Part 4) and `Cap.103_106` (season 1, Parts 3 to 6).
fn cap(words: &Words<'_>, i: usize) -> Option<Numbering> {
    if !words.is(i, "cap") {
        return None;
    }
    let scene = |t: &str| {
        let n = small_or_long(t).filter(|_| t.len() >= 3)?;
        Some((n / 100, n % 100))
    };
    let (season, first) = scene(words.text(i + 1)?)?;
    match words.text(i + 2).and_then(scene) {
        Some((_, last)) if words.gap(i + 1) == "_" => {
            Some(Numbering::part(i, i + 3, season, range(first, last)))
        }
        _ => Some(Numbering::part(i, i + 2, season, vec![first])),
    }
}

const MONTHS: &[&str] = &[
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

/// An air date at word `i` and the word after it. `Some(None)` is a date that reads two ways
/// (`04-07-2019`): numbering, but nothing a match can trust.
fn air_date(words: &Words<'_>, i: usize) -> Option<(Option<String>, usize)> {
    let text = words.text(i)?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let word = |j: usize| words.text(j).filter(|t| digits(t));
    if let (Some(a), Some(b), Some(c)) = (word(i), word(i + 1), word(i + 2))
        && let Some(date) = three_part_date(a, b, c)
    {
        return Some((date, i + 3));
    }
    if let [a, b, c] = text.split('-').collect::<Vec<_>>()[..]
        && [a, b, c].iter().all(|p| digits(p))
        && let Some(date) = three_part_date(a, b, c)
    {
        return Some((date, i + 1));
    }
    if digits(text) {
        let n = |r: std::ops::Range<usize>| text[r].parse::<u32>().ok();
        let date = match text.len() {
            8 => valid(n(0..4)?, n(4..6)?, n(6..8)?),
            // `YYMMDD` only after a title: a name that starts with six digits is too often
            // something else.
            6 if i > 0 => valid(2000 + n(0..2)?, n(2..4)?, n(4..6)?),
            _ => None,
        };
        return date.map(|d| (Some(d), i + 1));
    }
    // `21st Jun 2024`
    let day = ORDINAL_DAY.captures(text)?;
    let month = words.text(i + 1)?.get(..3)?.to_ascii_lowercase();
    let month = MONTHS.iter().position(|m| *m == month)?;
    let year = words.text(i + 2).filter(|t| digits(t) && t.len() == 4)?;
    let month = u32::try_from(month).ok()? + 1;
    valid(parse(year), month, parse(&day[1])).map(|d| (Some(d), i + 3))
}

/// `2023 10 22` (or `2015 19 02`, day and month swapped), `24 08 2022`, `08 26 2022`.
fn three_part_date(a: &str, b: &str, c: &str) -> Option<Option<String>> {
    let n = |s: &str| s.parse::<u32>().ok();
    match (a.len(), b.len(), c.len()) {
        (4, 1..=2, 1..=2) => {
            let (m, d) = (n(b)?, n(c)?);
            let (m, d) = if m > 12 { (d, m) } else { (m, d) };
            Some(Some(valid(n(a)?, m, d)?))
        }
        (1..=2, 1..=2, 4) => {
            let (x, y, year) = (n(a)?, n(b)?, n(c)?);
            match (x > 12, y > 12) {
                (true, false) => Some(Some(valid(year, y, x)?)),
                (false, true) => Some(Some(valid(year, x, y)?)),
                (false, false) if valid(year, x, y).is_some() => Some(None),
                _ => None,
            }
        }
        _ => None,
    }
}

fn valid(year: u32, month: u32, day: u32) -> Option<String> {
    let text = format!("{year:04}-{month:02}-{day:02}");
    (crate::parser::YEARS.contains(&year) && date::days(&text).is_some()).then_some(text)
}

/// Absolute numbers beside a marked Part: `Show - 176 - S07E01`, `Show S02E01 152`.
fn absolute_around(words: &Words<'_>, found: &mut Numbering) {
    if !found.absolute_numbers.is_empty()
        || (found.numbers.is_empty() && found.seasons != [0])
        || found.air_date.is_some()
    {
        return;
    }
    let mut at = found.start;
    if at > 0 && words.dash(at - 1) {
        at -= 1;
    }
    // `Show - 05.5 - S00E01`: a recap's number is neither title nor absolute number.
    if at >= 2 && words.decimal(at - 2) {
        found.start = at - 2;
        return;
    }
    if at > 0
        && let Some(numbers) = words.text(at - 1).and_then(sequence)
    {
        let dashed = at >= 2 && words.dash(at - 2);
        // An undashed number before anime's `S3 - 02` is the title's: `Psycho 100 S3 - 02`.
        let title_before_season = words.text(found.start).is_some_and(|t| SEASON.is_match(t));
        if dashed || (words.anime && words.words[at - 1].text.len() >= 3 && !title_before_season) {
            found.absolute_numbers = numbers;
            found.start = at - 1;
            return;
        }
    }
    let at = found.end + usize::from(words.dash(found.end));
    if let Some(text) = words.text(at)
        && !words.decimal(at)
        && let Some(numbers) = sequence(text)
    {
        // `S01E01 - 001`: zero-padded to three digits, the absolute number's usual form.
        let padded = text.split('-').all(|p| p.len() >= 3 && p.starts_with('0'));
        if padded || (words.anime && text.len() >= 3) {
            found.absolute_numbers = numbers;
            found.end = at + 1;
        }
    }
}

/// An absolute number after ` - ` (`Show - 031 - Name`) or a spaced range (`Show 01 - 75`).
/// A number that a title word follows (`Show - 100 Girlfriends - 07`) yields to a later one.
fn dashed_absolute(words: &Words<'_>) -> Option<Numbering> {
    let mut found = (1..words.len())
        .filter_map(|i| absolute_at(words, i))
        .filter(|found| words.dash(found.start - 1) || found.end - found.start == 3);
    let first = found.next()?;
    let in_title = |found: &Numbering| {
        words.text(found.end).is_some_and(|t| {
            !words.dash(found.end)
                && !film::is_tag(t)
                && !words.gap(found.end - 1).contains(['[', '('])
        })
    };
    if in_title(&first) {
        return Some(found.next().unwrap_or(first));
    }
    Some(first)
}

/// The last bare number before the tags: `[Group] Show 267 [1080p]`.
fn last_absolute(words: &Words<'_>) -> Option<Numbering> {
    let mut last = None;
    let mut i = 1;
    while i < words.len() && !words.text(i).is_some_and(film::is_tag) {
        match absolute_at(words, i) {
            Some(found) => {
                i = found.end;
                last = Some(found);
            }
            None => i += 1,
        }
    }
    last
}

/// A number or range at word `i`: `01-12`, or spaced, `01 ~ 25` and `01 - 75`. A spaced
/// hyphen needs a zero-padded start, or `Show - 12 - 287 Seconds` reads as a range.
fn absolute_at(words: &Words<'_>, i: usize) -> Option<Numbering> {
    if words.decimal(i) || (i > 0 && words.decimal(i - 1)) {
        return None;
    }
    let text = words.text(i)?;
    let numbers = sequence(text)?;
    let spaced = match (words.text(i + 1), words.text(i + 2).and_then(sequence)) {
        (Some(sep), Some(last))
            if numbers.len() == 1
                && last.len() == 1
                && last[0] > numbers[0]
                && (sep == "~" || (sep == "-" && text.starts_with('0'))) =>
        {
            Some(last[0])
        }
        _ => None,
    };
    Some(match spaced {
        Some(last) => Numbering::absolute(i, i + 3, range(numbers[0], last)),
        None => Numbering::absolute(i, i + 1, numbers),
    })
}

/// Scene numbering: `Show.207` is season 2, Part 7; `Show.1107.1108` season 11, Parts 7 and 8.
fn scene(words: &Words<'_>) -> Option<Numbering> {
    let split = |text: &str| -> Option<(u32, u32)> {
        let n = small_or_long(text).filter(|_| text.len() >= 3 && !is_year(text))?;
        Some((n / 100, n % 100)).filter(|&(_, part)| part > 0)
    };
    let i = (1..words.len()).find(|&i| words.text(i).and_then(split).is_some())?;
    let (season, first) = words.text(i).and_then(split)?;
    let mut numbers = vec![first];
    let mut end = i + 1;
    while let Some((s, part)) = words.text(end).and_then(split) {
        if s != season {
            break;
        }
        numbers.push(part);
        end += 1;
    }
    Some(Numbering::part(i, end, season, numbers))
}

static SEQUENCE: LazyLock<Regex> = LazyLock::new(|| regex(r"^(\d{1,4}(?:[-~]\d{1,4})*)(?:v\d)?$"));

/// `05`, `09v2`, `01-12`, `003-004-005`, `01~74`; a year is never one.
fn sequence(text: &str) -> Option<Vec<u32>> {
    let c = SEQUENCE.captures(text)?;
    let parts: Vec<&str> = c[1].split(['-', '~']).collect();
    if parts.iter().any(|p| is_year(p)) {
        return None;
    }
    Some(expand(parts.iter().map(|p| parse(p)).collect()))
}

fn is_ep(prefix: &str) -> bool {
    prefix.eq_ignore_ascii_case("ep")
}

fn is_year(text: &str) -> bool {
    text.len() == 4 && (text.starts_with("19") || text.starts_with("20"))
}

/// One to four digits.
fn small_or_long(text: &str) -> Option<u32> {
    let digits = (1..=4).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit());
    digits.then(|| parse(text))
}

/// One or two digits.
fn small(text: &str) -> Option<u32> {
    small_or_long(text).filter(|_| text.len() <= 2)
}

/// Digits a pattern already matched, at most five, so this never fails.
fn parse(digits: &str) -> u32 {
    digits.parse().unwrap_or_default()
}

fn part_numbers(text: &str) -> Vec<u32> {
    PART_NUMBER
        .captures_iter(text)
        .filter_map(|c| c.get(1).map(|m| parse(m.as_str())))
        .collect()
}

/// `3x07x08`, `3x7-3x8`, `1x01-02-03`: the repeated season is not a Part.
fn cross_numbers(first: &str, rest: &str) -> Vec<u32> {
    let mut numbers = vec![parse(first)];
    numbers.extend(CROSS_REST.captures_iter(rest).map(|c| parse(&c[1])));
    numbers
}

/// Two numbers are a range (`S01E01-06`, `S01-S04`); three or more are a list.
fn expand(numbers: Vec<u32>) -> Vec<u32> {
    match numbers[..] {
        [first, last] if first < last => range(first, last),
        _ => numbers,
    }
}

fn range(first: u32, last: u32) -> Vec<u32> {
    // A span this wide is no Part range; better no numbering than a confident wrong one.
    if first <= last && last - first < 1000 {
        (first..=last).collect()
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bowerbird_core::{Codec, Language, Quality, Resolution, Revision, Source};

    /// A file's name alone: a Release named so reads as before.
    #[test]
    fn a_season_without_its_s_counts_in_a_file_name() {
        let cases: [(&str, &[u32], &[u32]); 15] = [
            ("30.rock.01e18.ws.pdtv.xvid-tvtime.avi", &[1], &[18]),
            ("Harbor - 02E05 - Low Tide.mkv", &[2], &[5]),
            ("01e18.avi", &[1], &[18]),
            ("harbor.01e01e02.avi", &[1], &[1, 2]),
            ("harbor.01e01-e02.avi", &[1], &[1, 2]),
            ("harbor.01e01-03.avi", &[1], &[1, 2, 3]),
            ("harbor.01e01-01e02.avi", &[1], &[1, 2]),
            ("harbor.part.2.01e18.avi", &[1], &[18]),
            // `S01E05` and `1x05` say it outright.
            ("harbor.01e18.s02e05.avi", &[2], &[5]),
            ("harbor.01e18.2x05.avi", &[2], &[5]),
            // Not season and episode for sure.
            ("harbor.1e5.avi", &[], &[]),
            ("harbor.01e5.avi", &[], &[]),
            ("a1b2c3d4-12e4-41e2-9e10-0123456789ab.mkv", &[], &[]),
            ("harbor.01e18a7.avi", &[], &[]),
            ("[Grp] Harbor - 05 [12e34].mkv", &[], &[]),
        ];
        for (name, seasons, numbers) in cases {
            let read = ShowParser.parse_file(name);
            assert_eq!(
                (&read.seasons[..], &read.numbers[..]),
                (seasons, numbers),
                "{name}"
            );
        }
        let read = ShowParser.parse_file(cases[0].0);
        assert_eq!(read.title(), Some("30 rock"));
        let release = ShowParser.parse("30.Rock.01E18.WS.PDTV.XviD-TvTiME");
        assert!(release.seasons.is_empty(), "{release:?}");
    }

    #[test]
    fn whole_name() {
        let parsed = ShowParser.parse("Some.Show.2019.S02E05E06.German.1080p.WEB.H264-GROUP");
        assert_eq!(
            parsed,
            ParsedRelease {
                titles: vec!["Some Show".to_owned()],
                year: Some(2019),
                edition: None,
                quality: Quality {
                    source: Some(Source::WebDl),
                    resolution: Some(Resolution::P1080),
                    modifier: None,
                    codec: Some(Codec::H264),
                    ..Quality::default()
                },
                revision: Revision::default(),
                group: Some("GROUP".to_owned()),
                languages: vec![Language::German],
                several_tracks: false,
                hardcoded_subs: None,
                seasons: vec![2],
                numbers: vec![5, 6],
                absolute_numbers: Vec::new(),
                air_date: None,
                season_part: None,
                episode_name: None,
                extras: false,
            }
        );
    }

    /// The words between the numbering and the tags, split where the audio language
    /// is read.
    #[test]
    fn the_words_after_the_episode_tag_may_be_its_name() {
        let cases = [
            (
                "Harbor.Lights.S01E01.The.French.Lesson.1080p.WEB.H264-GRP",
                Some("The French Lesson"),
            ),
            (
                "Harbor.Lights.S01E01.Night.Ferry.GERMAN.DL.1080p.WEB.H264-GRP",
                Some("Night Ferry"),
            ),
            (
                "Harbor Lights - S01E01 - Night with Kat WEBDL-1080p",
                Some("Night with Kat"),
            ),
            (
                "Harbor.Lights.S01E01.Night.Ferry.Hin.Eng.1080p.WEB.H264-GRP",
                Some("Night Ferry"),
            ),
            ("Harbor Lights S02E05 - Low Tide [1080p]", Some("Low Tide")),
            ("Harbor.Lights.S02E05.1080p.WEB.H264-GRP", None),
            ("Harbor.Lights.S02E05E06.720p.HDTV.x264-GRP", None),
        ];
        for (name, episode_name) in cases {
            let parsed = ShowParser.parse(name);
            assert_eq!(parsed.episode_name.as_deref(), episode_name, "{name}");
        }
    }

    /// A bare far-future number is part of the name.
    #[test]
    fn a_trailing_year_is_one_only_up_to_next_year_unless_in_brackets() {
        let cases = [
            (
                "Glass City 2099 - S01E01 - Pilot.mkv",
                "Glass City 2099",
                None,
            ),
            (
                "Glass.City.2099.S01E01.720p.WEB-GRP",
                "Glass City 2099",
                None,
            ),
            (
                "Glass City (2099) - S01E01 - Pilot.mkv",
                "Glass City",
                Some(2099),
            ),
            ("Copper Street 2005 S01E01", "Copper Street", Some(2005)),
        ];
        for (name, title, year) in cases {
            let parsed = ShowParser.parse(name);
            assert_eq!((parsed.title(), parsed.year), (Some(title), year), "{name}");
        }
    }

    #[test]
    fn a_tag_ends_the_title_the_group_is_looked_for_after() {
        for (name, group) in [
            ("Quiet Harbor 2019 1080p x264-GRP [h.265]", Some("GRP")),
            ("Harbor-Man S01E02", None),
            ("Harbor-Man S01E02 x264-GRP", Some("GRP")),
        ] {
            assert_eq!(ShowParser.parse(name).group.as_deref(), group, "{name}");
        }
    }

    #[test]
    fn packs_dates_and_specials() {
        let pack = ShowParser.parse("Some.Show.S01-S03.1080p.BluRay.x264-GRP");
        assert!(pack.is_season_pack(), "{pack:?}");
        assert_eq!(pack.seasons, [1, 2, 3]);

        let daily = ShowParser.parse("Late.Show.2024.03.05.Guest.720p.WEB.h264-GRP");
        assert_eq!(daily.title(), Some("Late Show"));
        assert_eq!(daily.air_date.as_deref(), Some("2024-03-05"));
        assert!(!daily.is_season_pack(), "a daily episode is not a pack");

        let special = ShowParser.parse("Some.Show.S00E03.720p.HDTV.x264-GRP");
        assert_eq!((special.seasons, special.numbers), (vec![0], vec![3]));

        let ova = ShowParser.parse("[Grp] Show OVA [1080p]");
        assert_eq!(ova.seasons, [0]);
        assert!(
            !ova.is_season_pack(),
            "one OVA is not every special: {ova:?}"
        );

        let film = ShowParser.parse("Some.Film.2019.1080p.BluRay.x264-GRP");
        assert!(
            film.seasons.is_empty() && film.numbers.is_empty(),
            "{film:?}"
        );
        assert_eq!(film.title(), Some("Some Film"));
    }

    #[test]
    fn a_pack_of_extras_is_not_a_season_pack() {
        for name in [
            "Some.Show.S08.EXTRAS.1080p.WEB-DL.AAC2.0.H.264-GRP",
            "Some.Show.S02.Bonus.Disc.1080p.BluRay.x264-GRP",
            "Some Show S03 Featurettes 720p WEB-DL",
            "Some.Show.S01.Behind.the.Scenes.1080p.WEB.h264-GRP",
            "Some.Show.Season.4.Special.Features.DVDRip.x264-GRP",
            "[Grp] Some Show S2 OVA - 01 [1080p]",
            "[Grp] Some Show S2 - Hot Spring OVA [1080p]",
            "Some.Show.S02.OADs.1080p.BluRay.x264-GRP",
        ] {
            let parsed = ShowParser.parse(name);
            assert!(parsed.extras, "{name}: {parsed:?}");
            assert!(!parsed.is_season_pack(), "{name}: {parsed:?}");
        }
        for name in [
            "Bonus.Track.S01.1080p.WEB-DL-GRP",
            "Some.Show.S01-S05.+.Extras.1080p.BluRay.x264-GRP",
            "Some.Show.S01.incl.Extras.1080p.BluRay.x264-GRP",
            "[Grp] Some Show S1 + OVA [BD 1080p]",
            "[Grp] Some Show (Season 1, OVA) [1080p]",
            "[Grp] Some Show S1 - TV + OVA [1080p]",
            "[Grp] Some Show S1 - TV + 2 OVAs [1080p]",
            "Some.Show.S01-S03.OVA.1080p.BluRay.x264-GRP",
        ] {
            let parsed = ShowParser.parse(name);
            assert!(!parsed.extras, "{name}: {parsed:?}");
            assert!(parsed.is_season_pack(), "{name}: {parsed:?}");
        }
        let episode = ShowParser.parse("Some.Show.S01E05.Bonus.1080p.WEB-DL-GRP");
        assert!(!episode.extras, "an episode named Bonus: {episode:?}");
    }

    #[test]
    fn partial_seasons_are_not_packs() {
        assert!(ShowParser.parse("Show.S01.1080p-GRP").is_season_pack());
        for name in [
            "Show.S01.Part.1.1080p-GRP",
            "Show.S01.Vol.2.1080p-GRP",
            "Show Season 2 Part 1",
        ] {
            let parsed = ShowParser.parse(name);
            assert!(parsed.season_part.is_some(), "{name}: {parsed:?}");
            assert!(!parsed.is_season_pack(), "{name}: {parsed:?}");
        }
    }

    #[test]
    fn season_and_part_beat_earlier_markers() {
        let parsed = ShowParser.parse("Show.Part.2.S01E05.720p-GRP");
        assert_eq!(
            (&parsed.seasons[..], &parsed.numbers[..]),
            (&[1][..], &[5][..])
        );
        assert_eq!(parsed.title(), Some("Show Part 2"));
    }

    #[test]
    fn long_runs_and_dashed_fallback() {
        let long = ShowParser.parse("Show.E1105.720p-GRP");
        assert_eq!(long.absolute_numbers, [1105], "{long:?}");

        let padded = ShowParser.parse("Show.E001.720p-GRP");
        assert_eq!((padded.seasons, padded.numbers), (vec![1], vec![1]));

        // No later dashed number, so the first one stands.
        let titled = ShowParser.parse("Show - 01 Episode Title");
        assert_eq!(titled.absolute_numbers, [1], "{titled:?}");
    }

    /// A season before an anime's number counts that number within the season.
    #[test]
    fn a_season_before_an_anime_number_keeps_it() {
        for (name, season) in [
            ("Frieren S2 - 04.mkv", 2),
            ("[Group] Frieren S1 - 04 (1080p).mkv", 1),
            ("[Group] Frieren - S02 - 04 [1080p].mkv", 2),
            ("[Group] Frieren S2 [04][1080p].mkv", 2),
            ("[Group] Frieren S2 - EP04 [1080p].mkv", 2),
            ("[Group] Frieren S2 - Episode 4 (1080p).mkv", 2),
        ] {
            let parsed = ShowParser.parse(name);
            assert_eq!(parsed.title(), Some("Frieren"), "{name}: {parsed:?}");
            let numbering = (parsed.seasons, parsed.numbers, parsed.absolute_numbers);
            assert_eq!(numbering, (vec![season], vec![4], vec![]), "{name}");
        }
    }

    #[test]
    fn a_number_without_a_season_stays_absolute() {
        for (name, title, absolute) in [
            ("[Group] Frieren - 04 (1080p).mkv", "Frieren", 4),
            ("[Group] Teams2 - 04 [1080p].mkv", "Teams2", 4),
            // A bare three-digit number after the season is a long run's count.
            ("Long Show S19 873", "Long Show S19", 873),
        ] {
            let parsed = ShowParser.parse(name);
            assert_eq!(parsed.title(), Some(title), "{name}: {parsed:?}");
            let numbering = (parsed.seasons, parsed.numbers, parsed.absolute_numbers);
            assert_eq!(numbering, (vec![], vec![], vec![absolute]), "{name}");
        }
    }

    /// The absolute number is kept beside a spaced `S01 E05`.
    #[test]
    fn a_spaced_season_and_number_keep_the_absolute_beside_them() {
        for name in ["Show S01 E05 - 005", "Show - 05 - S01 E05"] {
            let parsed = ShowParser.parse(name);
            assert_eq!(parsed.title(), Some("Show"), "{name}: {parsed:?}");
            let numbering = (parsed.seasons, parsed.numbers, parsed.absolute_numbers);
            assert_eq!(numbering, (vec![1], vec![5], vec![5]), "{name}");
        }
    }

    #[test]
    fn a_season_range_before_a_number_keeps_it_absolute() {
        let parsed = ShowParser.parse("Show S1-2 - 05");
        assert_eq!(parsed.title(), Some("Show S1-2"), "{parsed:?}");
        let numbering = (parsed.seasons, parsed.numbers, parsed.absolute_numbers);
        assert_eq!(numbering, (vec![], vec![], vec![5]));
    }
}
