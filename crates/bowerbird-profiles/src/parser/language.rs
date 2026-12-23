use bowerbird_core::Language;

use crate::parser::film;
use crate::parser::group::Blanked;
use crate::parser::name::{self, Word, tokens};

/// Codes that count in any case.
const CODES: &[&str] = &[
    "eng", "fr", "fra", "fre", "geo", "ger", "hin", "hun", "ita", "jpn", "ka", "kat", "kor", "lav",
    "lv", "ru", "rus", "spa", "tam", "tel", "ukr", "vie",
];

/// Codes that can also end an episode's title: `Nine Lives Kat`.
const WORD_CODES: &[&str] = &["hin", "kat", "tam"];

/// Two-letter codes that are ordinary words in lower case, so only upper case counts.
const CAPITAL_CODES: &[&str] = &["BG", "DE", "EN", "ES", "LT", "PL", "SK"];

/// Names, codes and dub words matched in any case.
fn word(token: &str) -> Option<Language> {
    let lower = token.to_lowercase();
    if let Ok(language) = lower.parse::<Language>() {
        return Some(language);
    }
    if CODES.contains(&lower.as_str()) {
        return Language::from_code(&lower);
    }
    other_name(&lower).or_else(|| dub(&lower))
}

/// What names call a language beside its English name and its ISO code.
fn other_name(lower: &str) -> Option<Language> {
    Some(match lower {
        "orig" => Language::Original,
        "mandarin" | "cantonese" => Language::Chinese,
        "farsi" => Language::Persian,
        "filipino" => Language::Tagalog,
        "català" | "catala" | "catalán" => Language::Catalan,
        "español" | "castellano" | "esp" => Language::Spanish,
        "latino" => Language::SpanishLatino,
        // `dublado` is Portuguese for dubbed; Portugal subtitles its films.
        "brazilian" | "dublado" => Language::PortugueseBr,
        "jap" => Language::Japanese,
        "lat" => Language::Latvian,
        "gaeilge" => Language::Irish,
        "khalkha" => Language::Mongolian,
        "romansch" | "rumantsch" => Language::Romansh,
        "swissgerman" | "videomann" => Language::German,
        // Dubbed in France, not in Québec.
        "truefrench" => Language::French,
        _ => return None,
    })
}

/// A word that says which language a film is dubbed into.
fn dub(lower: &str) -> Option<Language> {
    // `VF`, version française: `VFF` from France, `VFQ` from Québec, `VFI` for both, and `VF2`
    // for a track of each.
    if let Some("" | "f" | "q" | "i" | "2") = lower.strip_prefix("vf") {
        return Some(Language::French);
    }
    if ukrainian_count(lower) {
        return Some(Language::Ukrainian);
    }
    if polish_dub(lower) {
        return Some(Language::Polish);
    }
    // Only these: a code before `dub` can also be a word, as in `NoDub`.
    match lower {
        "bgaudio" => Some(Language::Bulgarian),
        "hebdub" | "hebdubbed" => Some(Language::Hebrew),
        "hundub" => Some(Language::Hungarian),
        "rodubbed" => Some(Language::Romanian),
        _ => None,
    }
}

/// `PLDUB`, or `PLLEK` for a voice-over (`lektor`), either half first.
fn polish_dub(lower: &str) -> bool {
    lower.split_at_checked(2).is_some_and(is_polish_pair)
        || lower.split_at_checked(3).is_some_and(is_polish_pair)
}

fn is_polish_pair(halves: (&str, &str)) -> bool {
    matches!(halves, ("pl", "dub" | "lek") | ("dub" | "lek", "pl"))
}

/// `2xUkr`: Ukrainian releases count their dubs.
fn ukrainian_count(lower: &str) -> bool {
    lower
        .strip_suffix("xukr")
        .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

fn upper_code(token: &str) -> Option<Language> {
    // The country's code; the language's own, `CS`, is not used.
    if token == "CZ" {
        return Some(Language::Czech);
    }
    CAPITAL_CODES
        .contains(&token)
        .then(|| Language::from_code(&token.to_lowercase()))
        .flatten()
}

/// Language names that may end a title, e.g. `Quiet.Harbor.German.DL`. Short codes are left out:
/// `Vie`, `Tel` or `Kat` in a title are more likely words than languages.
pub(crate) fn is_name(word: &str) -> bool {
    word.chars().count() >= 5
        && word.chars().all(char::is_alphabetic)
        && self::word(word).is_some_and(|l| l != Language::Original)
}

/// A token the reader takes as a language: `HUN` in `DTS-HUN-RLS` is no group.
pub(crate) fn is_code(token: &str) -> bool {
    word(token).is_some_and(|l| l != Language::Original) || upper_code(token).is_some()
}

/// What a name says of its audio.
pub(crate) struct Stated {
    pub languages: Vec<Language>,
    /// `MULTi`, `DUAL` or German `DL`/`ML`: more than one track, listed or not.
    pub several_tracks: bool,
}

/// Languages named after the title; the group is blanked, so `-ITA` is not Italian audio.
pub(crate) fn after_title(tail: &Blanked) -> Stated {
    stated(tail.as_str())
}

/// A show's name past its numbering, read once: the episode's own title, then the languages
/// named after it. `S01E01.The.French.Lesson.1080p` is titled The French Lesson and not
/// French; `S01E01.Title.GERMAN.DL.1080p` is German.
pub(crate) fn after_episode(tail: &Blanked) -> (Option<String>, Stated) {
    let tail = tail.as_str();
    let words = name::words(tail);
    let mut start = words
        .iter()
        .position(|w| film::is_tag(w.text))
        .unwrap_or(words.len());
    // A title word breaks the run.
    while start > 0 && is_tag_like(words[start - 1].text) && !ends_title(tail, &words, start - 1) {
        start -= 1;
    }
    let title: Vec<&str> = (words[..start].iter())
        .map(|w| w.text)
        .filter(|text| *text != "-")
        .collect();
    let title = (!title.is_empty()).then(|| title.join(" "));
    (
        title,
        stated(words.get(start).map_or("", |w| &tail[w.start..])),
    )
}

/// Word `i` is a code of [`WORD_CODES`] where the episode's title ends: a title word stands before
/// it and no language after it. In capitals or in brackets it is a language. German does not count:
/// `hin` is a German word, as in `Wo.willst.du.hin.GERMAN`.
fn ends_title(tail: &str, words: &[Word<'_>], i: usize) -> bool {
    let word = &words[i];
    let titled = i > 0 && words[i - 1].text != "-" && !is_tag_like(words[i - 1].text);
    let bracketed = tail[..word.start].ends_with(['[', '(']);
    let listed = (words.get(i + 1))
        .is_some_and(|next| is_code(next.text) && self::word(next.text) != Some(Language::German));
    WORD_CODES.contains(&word.text.to_lowercase().as_str())
        && word.text != word.text.to_uppercase()
        && titled
        && !bracketed
        && !listed
}

/// A word made only of languages and tags that are also words: `GERMAN`, `DL`, `PT-BR`.
fn is_tag_like(word: &str) -> bool {
    let mut tokens = tokens(word).peekable();
    tokens.peek().is_some()
        && tokens.all(|t| {
            self::word(t).is_some()
                || upper_code(t).is_some()
                || film::is_word_tag(t)
                || matches!(
                    t.to_lowercase().as_str(),
                    "dub" | "lek" | "audio" | "pt" | "br"
                )
        })
}

/// Languages named in the part of a release name after its title.
pub(crate) fn stated(tail: &str) -> Stated {
    // `|` stays a token of its own: in `Ukr Eng | Sub Ukr` the subtitle word is not beside `Eng`.
    let mut parts = tail.split('|');
    let mut tokens: Vec<&str> = parts.next().into_iter().flat_map(tokens).collect();
    for part in parts {
        tokens.push("|");
        tokens.extend(name::tokens(part));
    }
    let lower: Vec<String> = tokens.iter().map(|t| t.to_lowercase()).collect();
    let mut found = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        let prev = i.checked_sub(1).map(|j| lower[j].as_str());
        let next = lower.get(i + 1).map(String::as_str);
        // `ENG.SUB` and `SUBS-PL` name subtitles, not the audio. A dub word (`HUNDUB`, `2xUkr`)
        // is audio wherever it stands: `2xUkr | Sub Eng`.
        let dub = lower[i].contains("dub") || ukrainian_count(&lower[i]);
        if !dub && (prev.is_some_and(is_subtitles) || next.is_some_and(is_subtitles)) {
            continue;
        }
        let language = if let Some(code) = upper_code(token) {
            // `DTS-ES` is an audio format.
            (!(code == Language::Spanish && prev == Some("dts"))).then_some(code)
        } else if lower[i] == "pt" && next == Some("br") {
            Some(Language::PortugueseBr)
        } else if next.is_some_and(|next| is_polish_pair((&lower[i], next))) {
            Some(Language::Polish)
        } else {
            word(token)
        };
        if let Some(language) = language {
            push_new(&mut found, language);
        }
    }
    if tail.contains(['简', '繁']) || tail.contains("字幕") || chinese_bracket(tail) {
        push_new(&mut found, Language::Chinese);
    }
    let mut several = several_tracks(&lower);
    if several {
        push_new(&mut found, Language::Original);
    }
    if found.contains(&Language::German) {
        let more = german_tracks(&lower);
        several |= !more.is_empty();
        for language in more {
            push_new(&mut found, *language);
        }
    }
    Stated {
        languages: found,
        several_tracks: several,
    }
}

/// What a German name's `DL` (dual language) or `ML` (multi-language) holds beside German: the
/// original, and for `ML` English too. The `DL` of `WEB-DL` is a source, and beside other
/// languages neither says anything.
fn german_tracks(lower: &[String]) -> &'static [Language] {
    let mut before = "";
    let mut more: &[Language] = &[];
    for token in lower {
        match (before, token.as_str()) {
            (_, "ml") => return &[Language::Original, Language::English],
            ("web", "dl") => {}
            (_, "dl") => more = &[Language::Original],
            _ => {}
        }
        before = token;
    }
    more
}

/// `MULTi` or `DUAL` not followed by a subtitle word: the name's own tags. Choosing drops this
/// `original` beside a named language (rules.md, "A Release holds every language its name
/// states").
fn several_tracks(lower: &[String]) -> bool {
    lower.iter().enumerate().any(|(i, t)| {
        matches!(t.as_str(), "multi" | "dual")
            && !lower
                .get(i + 1)
                .map(String::as_str)
                .is_some_and(is_subtitles)
    })
}

/// A word naming subtitles; `tekst` is the Scandinavian one.
fn is_subtitles(lower: &str) -> bool {
    matches!(lower, "sub" | "subs" | "subbed" | "subtitles" | "tekst")
}

/// Fansub groups bracket the Chinese script (`CHS` simplified, `CHT` traditional) or the text
/// encoding that goes with it. Only a whole bracket counts: `[40 GB]` is a size.
fn chinese_bracket(tail: &str) -> bool {
    tail.split('[')
        .skip(1)
        .filter_map(|opened| opened.split_once(']'))
        .any(|(inside, _)| is_chinese_script(inside))
}

pub(crate) fn is_chinese_script(inside: &str) -> bool {
    matches!(inside, "CHS" | "GB" | "CHT" | "BIG5")
}

fn push_new(languages: &mut Vec<Language>, language: Language) {
    if !languages.contains(&language) {
        languages.push(language);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Language as L;

    fn languages(tail: &str) -> Vec<Language> {
        stated(tail).languages
    }

    #[test]
    fn multi_or_dual_adds_original_after_any_named_language() {
        for (tail, want) in [
            (".MULTi.VFF.1080p.BluRay", vec![L::French, L::Original]),
            (".MULTi.GERMAN.1080p.WEB-DL", vec![L::German, L::Original]),
            (".CZECH.DUAL.1080p.BluRay", vec![L::Czech, L::Original]),
            (" [Dual-Audio] [1080p]", vec![L::Original]),
            (".MULTi.1080p.BluRay", vec![L::Original]),
            (
                " [Dual Latino/Ingles] [1080p]",
                vec![L::SpanishLatino, L::Original],
            ),
        ] {
            assert_eq!(languages(tail), want, "{tail}");
        }
    }

    /// #2135: `MULTi`, `DUAL` and German `DL`/`ML` say several tracks; an `ORIGINAL` word or
    /// a `Multi-Sub` does not.
    #[test]
    fn several_tracks_are_said_by_multi_or_dual_only() {
        for (tail, several) in [
            (".MULTi.1080p.BluRay", true),
            (" [Dual-Audio] [1080p]", true),
            (".MULTi.VFF.1080p.BluRay", true),
            (".GERMAN.DL.1080p.WEB", true),
            (".GERMAN.ML.1080p.WEB", true),
            (".ORIGINAL.720p.HDTV", false),
            (".FRENCH.Multi-Sub.1080p", false),
            (".GERMAN.1080p.WEB-DL", false),
            (".ENG.HUN.1080p.WEB", false),
        ] {
            assert_eq!(stated(tail).several_tracks, several, "{tail}");
        }
    }

    #[test]
    fn only_known_dub_words_name_the_audio() {
        for (tail, want) in [
            (".HebDubbed.1080p", vec![L::Hebrew]),
            (".BGAUDIO.1080p", vec![L::Bulgarian]),
            (".NoDub.1080p", vec![]),
            (".FanDub.1080p", vec![]),
            (".DUBBED.1080p", vec![]),
        ] {
            assert_eq!(languages(tail), want, "{tail}");
        }
    }

    /// #1516: a lone `HUN` is Hungarian at any resolution. It names a Hungarian tracker's
    /// Release, not an original track.
    #[test]
    fn a_lone_hun_is_hungarian_only() {
        use bowerbird_core::Kind;
        for (kind, name, want) in [
            (
                Kind::Film,
                "Made.Up.Film.2023.1080p.BluRay.DDP5.1.x264.HuN-GRP",
                vec![L::Hungarian],
            ),
            (
                Kind::Film,
                "Made.Up.Film.2023.2160p.WEB-DL.DDP5.1.HUN.H265-GRP",
                vec![L::Hungarian],
            ),
            (
                Kind::Show,
                "Made.Up.Show.S01.720p.WEB-DL.AAC2.0.H.264.HUN-GRP",
                vec![L::Hungarian],
            ),
            (
                Kind::Film,
                "Made.Up.Film.2023.BDRip.x264.HuN-GRP",
                vec![L::Hungarian],
            ),
            (
                Kind::Film,
                "Made.Up.Film.2023.1080p.BluRay.x264.HUNDUB-GRP",
                vec![L::Hungarian],
            ),
            (
                Kind::Film,
                "Made.Up.Film.2023.720p.BluRay.x264.HUN.ENG-GRP",
                vec![L::Hungarian, L::English],
            ),
            (
                Kind::Film,
                "Made.Up.Film.2023.German.1080p.BluRay.x264-GRP",
                vec![L::German],
            ),
        ] {
            assert_eq!(
                crate::parser::for_kind(kind).parse(name).languages,
                want,
                "{name}"
            );
        }
    }

    /// #1662: an episode's title is not audio; tags before or after the quality are.
    #[test]
    fn a_show_reads_languages_after_the_episode_title() {
        use bowerbird_core::Kind;
        for (kind, name, want) in [
            (
                Kind::Show,
                "Made.Up.S01E01.The.French.Lesson.1080p.WEB-DL",
                vec![],
            ),
            (
                Kind::Show,
                "Made.Up.S01E01.Irish.Fr.Ru.Thai.Point.720p.HDTV-GRP",
                vec![],
            ),
            (Kind::Show, "Made.Up.S01E01.The.French.Lesson-GRP", vec![]),
            (
                Kind::Show,
                "Made.Up.S01E01.FRENCH.1080p.WEB-DL",
                vec![L::French],
            ),
            (
                Kind::Show,
                "Made.Up.S01E01.1080p.WEB-DL.FRENCH",
                vec![L::French],
            ),
            (Kind::Show, "Made.Up.S01E01.FRENCH-GRP", vec![L::French]),
            (
                Kind::Show,
                "Made.Up.S01E01.The.French.Lesson.GERMAN.DL.1080p.WEB.x264-GRP",
                vec![L::German, L::Original],
            ),
            (
                Kind::Show,
                "Made.Up.S01E01.The.French.Lesson.1080p.WEB-DL.GERMAN-GRP",
                vec![L::German],
            ),
            (
                Kind::Show,
                "Made.Up.S01E01.ITA.ENG.1080p.WEB-DL-GRP",
                vec![L::Italian, L::English],
            ),
            (
                Kind::Show,
                "Made.Up.S01E01.PT-BR.1080p.WEB-DL-GRP",
                vec![L::PortugueseBr],
            ),
            (
                Kind::Show,
                "Made.Up.S01E01.PL.DUB.1080p.WEB-DL-GRP",
                vec![L::Polish],
            ),
            (
                Kind::Show,
                "Made.Up.S01E01.PL.LEK.1080p.WEB-DL-GRP",
                vec![L::Polish],
            ),
            (
                Kind::Show,
                "[Grp] Made Up - 01 (Dual Audio) [1080p]",
                vec![L::Original],
            ),
            (
                Kind::Film,
                "The.French.Lesson.2019.1080p.WEB-DL-GRP",
                vec![],
            ),
            (
                Kind::Film,
                "The.French.Lesson.2019.GERMAN.1080p.WEB-DL-GRP",
                vec![L::German],
            ),
        ] {
            assert_eq!(
                crate::parser::for_kind(kind).parse(name).languages,
                want,
                "{name}"
            );
        }
    }

    #[test]
    fn subtitle_tags_and_a_lone_language_add_no_original() {
        for (tail, want) in [
            (".GERMAN.1080p.WEB-DL", vec![L::German]),
            (" Ger Ita Multi Subs 1080p", vec![L::German, L::Italian]),
            (".FRENCH.Multi-Sub.1080p", vec![L::French]),
            (".ITALIAN.Dual.Sub.1080p", vec![L::Italian]),
        ] {
            assert_eq!(languages(tail), want, "{tail}");
        }
    }

    /// #1663: a language beside a subtitle word names subtitles, whatever its spelling. The
    /// word before `Multi-Sub` is still the audio.
    #[test]
    fn a_language_beside_a_subtitle_word_is_not_audio() {
        for (tail, want) in [
            (".ENG.SUB", vec![]),
            (".English.Subs", vec![]),
            (".ESP.Subbed", vec![]),
            (".SUBS.ENG", vec![]),
            (".Subtitles.French", vec![]),
            (".CZ-SUB", vec![]),
            (".KOREAN.ENG.SUB", vec![L::Korean]),
            (".HUN.ENG", vec![L::Hungarian, L::English]),
            (".KOR", vec![L::Korean]),
            (" 2xUkr | Sub Eng", vec![L::Ukrainian]),
            (".HUNDUB.SUB", vec![L::Hungarian]),
            (".MULTi.ENG.SUBS", vec![L::Original]),
            (".FRENCH.Multi-Sub.1080p", vec![L::French]),
        ] {
            assert_eq!(languages(tail), want, "{tail}");
        }
    }
}
