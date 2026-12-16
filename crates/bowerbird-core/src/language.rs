use serde::Serialize;

use crate::tag::Tag;
use crate::text_enum;
use crate::title::Title;

text_enum! {
    /// An audio language a release names.
    pub enum Language ("language") {
        /// The film's or show's own language, whatever it is.
        Original = "original",
        Afrikaans = "afrikaans",
        Albanian = "albanian",
        Arabic = "arabic",
        Bengali = "bengali",
        Bulgarian = "bulgarian",
        Catalan = "catalan",
        Chinese = "chinese",
        Croatian = "croatian",
        Czech = "czech",
        Danish = "danish",
        Dutch = "dutch",
        English = "english",
        Estonian = "estonian",
        Finnish = "finnish",
        Flemish = "flemish",
        French = "french",
        Georgian = "georgian",
        German = "german",
        Greek = "greek",
        Hebrew = "hebrew",
        Hindi = "hindi",
        Hungarian = "hungarian",
        Icelandic = "icelandic",
        Indonesian = "indonesian",
        Irish = "irish",
        Italian = "italian",
        Japanese = "japanese",
        Kannada = "kannada",
        Korean = "korean",
        Latvian = "latvian",
        Lithuanian = "lithuanian",
        Malayalam = "malayalam",
        Marathi = "marathi",
        Mongolian = "mongolian",
        Norwegian = "norwegian",
        Persian = "persian",
        Polish = "polish",
        Portuguese = "portuguese",
        PortugueseBr = "portuguese_br",
        Romanian = "romanian",
        Romansh = "romansh",
        Russian = "russian",
        Serbian = "serbian",
        Slovak = "slovak",
        Spanish = "spanish",
        SpanishLatino = "spanish_latino",
        Swedish = "swedish",
        Tagalog = "tagalog",
        Tamil = "tamil",
        Telugu = "telugu",
        Thai = "thai",
        Turkish = "turkish",
        Ukrainian = "ukrainian",
        Urdu = "urdu",
        Vietnamese = "vietnamese",
        /// Some language but English: a Tracker Category that names none (#1795). No name
        /// states it.
        NotEnglish = "not_english",
    }
}

/// The `engine.languages` setting read for one Title: which Release languages are taken,
/// best first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Languages {
    order: Vec<Language>,
    /// The Title's own languages, from its Tags: a Release in one is `original`.
    own: Vec<Language>,
}

/// `[original]` for a Title with no language Tag.
impl Default for Languages {
    fn default() -> Self {
        Self {
            order: vec![Language::Original],
            own: Vec::new(),
        }
    }
}

impl Languages {
    pub fn new(order: &[Language], title: &Title) -> Self {
        Self {
            order: order.to_vec(),
            own: Self::own(&title.tags),
        }
    }

    /// An `original` Tag names no language; a regional Tag counts as its base.
    pub fn own(tags: &[Tag]) -> Vec<Language> {
        (tags.iter())
            .filter_map(|tag| tag.as_str().parse::<Language>().ok())
            .filter(|language| *language != Language::Original)
            .map(base)
            .collect()
    }

    /// Every audio language a name `stated` holds: `HUN.ENG` holds both. The Title's own is
    /// `original`, and so is a name stating none. `not_english` is a dub only of a Title whose
    /// own languages are all English, the original of any other, an untagged Title included.
    pub fn audio(&self, stated: &[Language]) -> Vec<Language> {
        let mut audio: Vec<Language> = Vec::new();
        for language in named(stated) {
            let language = match language {
                Language::NotEnglish if !self.only_english() => Language::Original,
                language if self.own.contains(&base(language)) => Language::Original,
                language => language,
            };
            if !audio.contains(&language) {
                audio.push(language);
            }
        }
        if audio.is_empty() {
            audio.push(Language::Original);
        }
        audio
    }

    /// A Release's language: of those it [holds](Languages::audio), the one earliest on the
    /// list; with none on it, the first.
    pub fn of(&self, stated: &[Language]) -> Language {
        (self.audio(stated).into_iter())
            .min_by_key(|language| self.place(*language).unwrap_or(usize::MAX))
            .unwrap_or(Language::Original)
    }

    /// Whether `stated` names a language.
    pub fn names_one(stated: &[Language]) -> bool {
        named(stated).next().is_some()
    }

    fn only_english(&self) -> bool {
        !self.own.is_empty() && self.own.iter().all(|own| *own == Language::English)
    }

    /// The language standing of a Release or file whose name states `stated`: the one place
    /// Decide, an upgrade, `release_explain` and the Feed read it from. A name saying it
    /// has `several_tracks` is never alone, whether or not it lists them (#2135).
    pub fn spoken_of(&self, stated: &[Language], several_tracks: bool) -> Spoken {
        let language = self.of(stated);
        Spoken {
            language,
            place: self.place(language),
            alone: !several_tracks && self.audio(stated).len() == 1,
        }
    }

    /// Where `language` stands, 0 first; `None` when it is not taken. A listed language
    /// that is the Title's own takes `original`: `[hungarian]` keeps a Hungarian film.
    pub fn place(&self, language: Language) -> Option<usize> {
        self.order.iter().position(|taken| {
            *taken == language
                || (language == Language::Original && self.own.contains(&base(*taken)))
        })
    }

    /// More than one language is taken, so a reason names the one a Release is in.
    pub fn several(&self) -> bool {
        self.order.len() > 1
    }
}

/// The ISO 639 codes the metadata sources name each Language by, ISO 639-1 first. TMDB sends
/// two letters, TheTVDB three (ISO 639-2, either form). A regional Language has none: see [`base`].
const CODES: &[(Language, &[&str])] = {
    use Language as L;
    &[
        (L::Afrikaans, &["af", "afr"]),
        (L::Albanian, &["sq", "sqi", "alb"]),
        (L::Arabic, &["ar", "ara"]),
        (L::Bengali, &["bn", "ben"]),
        (L::Bulgarian, &["bg", "bul"]),
        (L::Catalan, &["ca", "cat"]),
        // TMDB sends `cn` for Cantonese.
        (L::Chinese, &["zh", "cn", "zho", "chi"]),
        (L::Croatian, &["hr", "hrv"]),
        (L::Czech, &["cs", "ces", "cze"]),
        (L::Danish, &["da", "dan"]),
        (L::Dutch, &["nl", "nld", "dut"]),
        (L::English, &["en", "eng"]),
        (L::Estonian, &["et", "est"]),
        (L::Finnish, &["fi", "fin"]),
        (L::French, &["fr", "fra", "fre"]),
        (L::Georgian, &["ka", "kat", "geo"]),
        (L::German, &["de", "deu", "ger"]),
        (L::Greek, &["el", "ell", "gre"]),
        (L::Hebrew, &["he", "heb"]),
        (L::Hindi, &["hi", "hin"]),
        (L::Hungarian, &["hu", "hun"]),
        (L::Icelandic, &["is", "isl", "ice"]),
        (L::Indonesian, &["id", "ind"]),
        (L::Irish, &["ga", "gle"]),
        (L::Italian, &["it", "ita"]),
        (L::Japanese, &["ja", "jpn"]),
        (L::Kannada, &["kn", "kan"]),
        (L::Korean, &["ko", "kor"]),
        (L::Latvian, &["lv", "lav"]),
        (L::Lithuanian, &["lt", "lit"]),
        (L::Malayalam, &["ml", "mal"]),
        (L::Marathi, &["mr", "mar"]),
        (L::Mongolian, &["mn", "mon"]),
        (L::Norwegian, &["no", "nb", "nn", "nor", "nob", "nno"]),
        (L::Persian, &["fa", "fas", "per"]),
        (L::Polish, &["pl", "pol"]),
        (L::Portuguese, &["pt", "por"]),
        (L::Romanian, &["ro", "ron", "rum"]),
        (L::Romansh, &["rm", "roh"]),
        (L::Russian, &["ru", "rus"]),
        (L::Serbian, &["sr", "srp"]),
        (L::Slovak, &["sk", "slk", "slo"]),
        (L::Spanish, &["es", "spa"]),
        (L::Swedish, &["sv", "swe"]),
        (L::Tagalog, &["tl", "tgl"]),
        (L::Tamil, &["ta", "tam"]),
        (L::Telugu, &["te", "tel"]),
        (L::Thai, &["th", "tha"]),
        (L::Turkish, &["tr", "tur"]),
        (L::Ukrainian, &["uk", "ukr"]),
        (L::Urdu, &["ur", "urd"]),
        (L::Vietnamese, &["vi", "vie"]),
    ]
};

fn coded(code: &str) -> Option<&'static (Language, &'static [&'static str])> {
    CODES.iter().find(|(_, codes)| codes.contains(&code))
}

impl Language {
    /// The Language an ISO 639 code names, two letters or three.
    pub fn from_code(code: &str) -> Option<Self> {
        coded(code).map(|(language, _)| *language)
    }

    /// The ISO 639-1 code of the Language any of its codes names.
    pub fn two_letter(code: &str) -> Option<&'static str> {
        coded(code).and_then(|(_, codes)| codes.first().copied())
    }
}

/// A file's or a Release's language, and where one Title's list puts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spoken {
    pub language: Language,
    /// 0 first; `None` when the list does not take it.
    pub place: Option<usize>,
    /// Its name states no other language. Below the place, it betters one held beside
    /// another (#2103).
    pub alone: bool,
}

/// The languages a name `stated` by name. Every `original` is left out, the one `MULTi` or
/// `DUAL` adds and an `ORIGINAL` word alike: a second track is never guessed, so `MULTi.VFF`
/// is French (#1137).
fn named(stated: &[Language]) -> impl Iterator<Item = Language> + '_ {
    (stated.iter().copied()).filter(|language| *language != Language::Original)
}

/// `Italian, English`.
pub fn languages_words(languages: &[Language]) -> String {
    let words: Vec<String> = (languages.iter().copied()).map(language_words).collect();
    words.join(", ")
}

/// The metadata's original language has no region: a Brazilian film is `portuguese`.
fn base(language: Language) -> Language {
    match language {
        Language::PortugueseBr => Language::Portuguese,
        Language::SpanishLatino => Language::Spanish,
        Language::Flemish => Language::Dutch,
        other => other,
    }
}

/// `Hungarian`, `Original`, `Portuguese (Brazil)`: the one name a person reads, in a reason and
/// as a choice of `engine.languages` (#2078).
pub fn language_words(language: Language) -> String {
    match language {
        Language::PortugueseBr => "Portuguese (Brazil)".to_owned(),
        Language::SpanishLatino => "Spanish (Latin America)".to_owned(),
        language => crate::words::capitalized(&language.as_str().replace('_', " ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tag::Tag;

    /// Every Language a name can state reaches its own Tag from either source's code.
    #[test]
    fn every_language_with_a_word_has_codes_that_reach_its_tag() {
        for language in Language::ALL.iter().copied() {
            if matches!(language, Language::Original | Language::NotEnglish)
                || base(language) != language
            {
                continue;
            }
            let codes = CODES
                .iter()
                .find(|(coded, _)| *coded == language)
                .map_or(&[][..], |(_, codes)| *codes);
            assert!(
                codes.iter().any(|c| c.len() == 2),
                "{language}: no two-letter code"
            );
            assert!(
                codes.iter().any(|c| c.len() == 3),
                "{language}: no three-letter code"
            );
            for code in codes {
                assert_eq!(Language::from_code(code), Some(language), "{code}");
                let two = Language::two_letter(code).unwrap();
                let facts = crate::plugin::TitleFacts {
                    original_language: Some(two.into()),
                    ..crate::plugin::TitleFacts::default()
                };
                let tags: Vec<Tag> = crate::tag::classify(crate::Kind::Show, None, &facts)
                    .into_iter()
                    .collect();
                assert_eq!(Languages::own(&tags), [language], "{code}");
            }
        }
    }

    /// #2078: a regional Language reads as a person names it, not as half its code.
    #[test]
    fn a_regional_language_reads_by_its_region() {
        assert_eq!(
            languages_words(&[
                Language::PortugueseBr,
                Language::SpanishLatino,
                Language::English
            ]),
            "Portuguese (Brazil), Spanish (Latin America), English"
        );
    }

    fn title_in(language: &str) -> Title {
        Title {
            id: crate::id::TitleId::generate(),
            kind: crate::Kind::Film,
            name: "Made Up".into(),
            year: None,
            ids: crate::ExternalIds::default(),
            poster: None,
            aliases: Vec::new(),
            profile_id: None,
            never_upgrade: false,
            removed: false,
            needs_pick: false,
            tags: Tag::new(language).into_iter().collect(),
            show_type: None,
            status: None,
            namesakes: None,
            genre: None,
            rating: None,
        }
    }

    /// #2049: of every language a name states, the earliest on the list; none on it, the
    /// first. A `MULTi` beside a named language adds no original.
    #[test]
    fn a_release_is_in_the_earliest_listed_language_it_names() {
        use Language::{English, German, Hungarian, Italian, Korean, Original};
        for (order, states, is) in [
            (&[Original][..], vec![], Original),
            (&[Original], vec![Hungarian, English], Hungarian),
            (&[Original], vec![Hungarian, Korean], Original),
            (&[Original], vec![Korean], Original),
            (&[Original], vec![German, Original], German),
            (&[Original, Italian], vec![German, Italian], Italian),
            (&[Italian, Original], vec![Korean, Italian], Italian),
            (&[Original, Italian], vec![Italian, Korean], Original),
        ] {
            let languages = Languages::new(order, &title_in("korean"));
            assert_eq!(languages.of(&states), is, "{order:?} {states:?}");
        }
    }

    #[test]
    fn a_listed_language_that_is_the_titles_own_takes_original() {
        let languages = Languages::new(&[Language::Hungarian], &title_in("hungarian"));
        let hun = languages.of(&[Language::Hungarian]);
        assert_eq!(languages.place(hun), Some(0));
    }

    /// #1795: a Category saying only "not English" dubs an English Title and may be the
    /// original of any other.
    #[test]
    fn not_english_is_a_dub_only_of_an_english_title() {
        for (own, is) in [
            ("english", Language::NotEnglish),
            ("korean", Language::Original),
            ("drama", Language::Original),
        ] {
            let languages = Languages::new(&[Language::Original], &title_in(own));
            assert_eq!(languages.of(&[Language::NotEnglish]), is, "{own}");
        }
    }
}
