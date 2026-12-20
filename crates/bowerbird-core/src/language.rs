pub use bowerbird_metadata_types::language::Language;
use serde::Serialize;

use crate::plugin::AudioTrack;
use crate::tag::Tag;
use crate::title::Title;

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

    /// Whether a downloaded file's audio, every track stating one of `heard` ([`heard`]),
    /// holds no language taken (#2566). Never while `original` is taken and the Title's own
    /// language is not known: any heard one may be it.
    pub fn takes_none_of(&self, heard: &[Language]) -> bool {
        if self.own.is_empty() && self.order.contains(&Language::Original) {
            return false;
        }
        (self.audio(heard).into_iter()).all(|language| self.place(language).is_none())
    }

    /// The same list read for `title`.
    pub fn for_title(&self, title: &Title) -> Self {
        Self::new(&self.order, title)
    }

    /// Whether a name the metadata source tags `language` counts as the Title's under
    /// `matching.skip_names_in_other_languages` (#2916): in its own language, one on the list, or English.
    /// `None` is a tag naming a language Bowerbird does not know. Every name counts while
    /// the Title's own language is not known.
    pub fn counts_name(&self, language: Option<Language>) -> bool {
        if self.own.is_empty() {
            return true;
        }
        let Some(language) = language.map(base) else {
            return false;
        };
        language == Language::English
            || self.own.contains(&language)
            || self.order.iter().any(|taken| base(*taken) == language)
    }

    /// The languages taken, best first, `original` as the Title's own where known.
    pub fn taken(&self) -> Vec<Language> {
        let mut taken = Vec::new();
        for language in &self.order {
            let named = match language {
                Language::Original if !self.own.is_empty() => self.own.clone(),
                language => vec![*language],
            };
            for language in named {
                if !taken.contains(&language) {
                    taken.push(language);
                }
            }
        }
        taken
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

/// The languages a file's audio tracks state, each once in track order: what a held file is
/// judged by over its name. `None` unless every track states one Bowerbird names: a track
/// of a language not known could be the one that counts.
pub fn heard(audio: &[AudioTrack]) -> Option<Vec<Language>> {
    let mut heard = Vec::new();
    for track in audio {
        let language = of_tag(track.language.as_deref()?)?;
        if !heard.contains(&language) {
            heard.push(language);
        }
    }
    (!heard.is_empty()).then_some(heard)
}

/// The Language a BCP 47 tag names: its region only where a Language has one.
fn of_tag(tag: &str) -> Option<Language> {
    let (primary, region) = tag.split_once('-').unwrap_or((tag, ""));
    let language = Language::from_code(primary)?;
    let region = region.to_ascii_uppercase();
    Some(match (language, region.as_str()) {
        (Language::Portuguese, "BR") => Language::PortugueseBr,
        (Language::Spanish, region) if region != "ES" && !region.is_empty() => {
            Language::SpanishLatino
        }
        (Language::Dutch, "BE") => Language::Flemish,
        (language, _) => language,
    })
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
    use bowerbird_metadata_types::language::CODES;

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
            locked: false,
            removed: false,
            needs_pick: false,
            tags: Tag::new(language).into_iter().collect(),
            show_type: None,
            status: None,
            namesakes: None,
            genre: None,
            rating: None,
            language_names: Vec::new(),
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

    /// #2566: a file whose every audio track states a language takes none only when no
    /// track is in a taken one. A Title of no known language may be in any.
    #[test]
    fn heard_audio_takes_none_only_with_no_track_taken() {
        use Language::{English, Hungarian, Original, PortugueseBr};
        for (order, own, heard, none) in [
            (&[Original][..], "english", &[Hungarian][..], true),
            (&[Original], "english", &[Hungarian, English], false),
            (&[Original], "portuguese", &[PortugueseBr], false),
            (&[Original], "drama", &[Hungarian], false),
            (&[English], "drama", &[Hungarian], true),
            (&[Hungarian], "english", &[English], true),
            (&[Hungarian, Original], "english", &[English], false),
        ] {
            let languages = Languages::new(order, &title_in(own));
            assert_eq!(
                languages.takes_none_of(heard),
                none,
                "{order:?} {own} {heard:?}"
            );
        }
    }

    #[test]
    fn taken_reads_original_as_the_titles_own_where_known() {
        use Language::{English, Hungarian, Original};
        let taken = |order: &[Language], own| Languages::new(order, &title_in(own)).taken();
        assert_eq!(
            taken(&[Hungarian, Original], "english"),
            [Hungarian, English]
        );
        assert_eq!(taken(&[Original, English], "english"), [English]);
        assert_eq!(taken(&[Original], "drama"), [Original]);
    }
}
