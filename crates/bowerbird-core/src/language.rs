use serde::Serialize;

use crate::parsed_release::ParsedRelease;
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

    /// The first language the name states. None stated, or the Title's own: `original`.
    /// A second track is not looked at: `HUN.ENG` is Hungarian.
    pub fn of(&self, parsed: &ParsedRelease) -> Language {
        self.of_first(parsed.languages.first().copied())
    }

    /// [`Languages::of`] from the first language a name states.
    pub fn of_first(&self, first: Option<Language>) -> Language {
        match first {
            Some(language) if !self.own.contains(&base(language)) => language,
            _ => Language::Original,
        }
    }

    /// `language` with its place on the list.
    pub fn spoken(&self, language: Language) -> Spoken {
        Spoken {
            language,
            place: self.place(language),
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

/// A file's or a Release's language, and where one Title's list puts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spoken {
    pub language: Language,
    /// 0 first; `None` when the list does not take it.
    pub place: Option<usize>,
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

/// `Hungarian`, `Original`, `Portuguese br`: for a reason, with no table to keep.
pub fn language_words(language: Language) -> String {
    let words = language.as_str().replace('_', " ");
    let mut chars = words.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tag::Tag;

    fn parsed(languages: &[Language]) -> ParsedRelease {
        ParsedRelease {
            languages: languages.to_vec(),
            ..ParsedRelease::default()
        }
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
        }
    }

    #[test]
    fn a_release_has_the_first_language_it_states() {
        let languages = Languages::new(&[Language::Original], &title_in("korean"));
        for (states, is) in [
            (vec![], Language::Original),
            (
                vec![Language::Hungarian, Language::English],
                Language::Hungarian,
            ),
            (vec![Language::Korean], Language::Original),
            (vec![Language::German, Language::Original], Language::German),
        ] {
            assert_eq!(languages.of(&parsed(&states)), is, "{states:?}");
        }
    }

    #[test]
    fn a_listed_language_that_is_the_titles_own_takes_original() {
        let languages = Languages::new(&[Language::Hungarian], &title_in("hungarian"));
        let hun = languages.of(&parsed(&[Language::Hungarian]));
        assert_eq!(languages.place(hun), Some(0));
    }
}
