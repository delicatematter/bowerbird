pub use bowerbird_metadata_api::metadata_types::language::Language;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::plugin::AudioTrack;
use crate::title::Title;

/// One entry of `engine.languages`: an audio language to take, and what it adds to a score.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["language", "points"]))]
pub struct LanguagePoints {
    /// The language, or `original` for the film's or show's own.
    #[schemars(schema_with = "chosen_language")]
    pub language: Language,
    /// Added to the score of a release or file in this language.
    #[serde(default = "LanguagePoints::default_points")]
    pub points: i32,
}

impl LanguagePoints {
    pub const DEFAULT: i32 = 100;

    pub const fn new(language: Language, points: i32) -> Self {
        Self { language, points }
    }

    fn default_points() -> i32 {
        Self::DEFAULT
    }
}

/// `language` at the default points.
impl From<Language> for LanguagePoints {
    fn from(language: Language) -> Self {
        Self {
            language,
            points: Self::DEFAULT,
        }
    }
}

/// Every Language but `not_english`: only a Tracker Category says it, and a person
/// listing it would take a dub of every English Title. Out of the choices, a save refuses it.
/// Each choice's `title` is its [`language_words`], so a page names it as a reason does.
fn chosen_language(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    let choices: Vec<serde_json::Value> = (Language::ALL.iter().copied())
        .filter(|language| *language != Language::NotEnglish)
        .map(|language| {
            serde_json::json!({ "const": language.as_str(), "title": language_words(language) })
        })
        .collect();
    schemars::json_schema!({ "type": "string", "oneOf": choices })
}

/// The `engine.languages` setting read for one Title: which Release languages are taken, and
/// the points of each. Their order means nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Languages {
    listed: Vec<LanguagePoints>,
    /// The Title's own languages: the one its source gives, and its language Tags. A Release in
    /// one is `original`.
    own: Vec<Language>,
}

/// `[original]` for a Title of no known language.
impl Default for Languages {
    fn default() -> Self {
        Self {
            listed: vec![Language::Original.into()],
            own: Vec::new(),
        }
    }
}

impl Languages {
    pub fn new(listed: &[LanguagePoints], title: &Title) -> Self {
        Self {
            listed: listed.to_vec(),
            own: Self::own(title),
        }
    }

    /// An `original` Tag names no language; a regional Tag counts as its base.
    pub fn own(title: &Title) -> Vec<Language> {
        let tags = (title.tags.iter()).filter_map(|tag| tag.as_str().parse().ok());
        (title.original_language.into_iter())
            .chain(tags)
            .filter(|language| *language != Language::Original)
            .map(base)
            .collect()
    }

    /// Every audio language of `stated`, those a Release holds (`ReleaseLanguage::of`):
    /// `HUN.ENG` holds both. The Title's own is `original`, and so is a name stating none.
    /// `not_english` is a dub only of a Title whose own languages are all English, the
    /// original of any other, one of no known language included.
    pub fn audio(&self, stated: &[Language]) -> Vec<Language> {
        let mut audio: Vec<Language> = Vec::new();
        for language in stated.iter().copied() {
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

    /// A Release's language: of those it [holds](Languages::audio), the listed one with the
    /// most points, the first stated at a tie; with none listed, the first.
    pub fn of(&self, stated: &[Language]) -> Language {
        // `None` is least; reversed, as `max_by_key` keeps the last of equals.
        (self.audio(stated).into_iter().rev())
            .max_by_key(|language| self.points(*language))
            .unwrap_or(Language::Original)
    }

    /// Whether `stated` names a language.
    pub fn names_one(stated: &[Language]) -> bool {
        stated.iter().any(|l| *l != Language::Original)
    }

    fn only_english(&self) -> bool {
        !self.own.is_empty() && self.own.iter().all(|own| *own == Language::English)
    }

    /// The language of a Release or file whose name states `stated`: the one place
    /// Decide, an upgrade, `release_explain` and the Feed read it from. A name saying it
    /// has `several_tracks` is never alone, whether or not it lists them.
    pub fn spoken_of(&self, stated: &[Language], several_tracks: bool) -> Spoken {
        let language = self.of(stated);
        Spoken {
            language,
            points: self.points(language),
            alone: !several_tracks && self.audio(stated).len() == 1,
        }
    }

    /// What `language` adds to a score; `None` when it is not taken. A listed language that
    /// is the Title's own takes `original`: `[hungarian]` keeps a Hungarian film. Listed both
    /// ways, the higher counts.
    pub fn points(&self, language: Language) -> Option<i32> {
        (self.listed.iter())
            .filter(|taken| {
                taken.language == language
                    || (language == Language::Original && self.own.contains(&base(taken.language)))
            })
            .map(|taken| taken.points)
            .max()
    }

    /// More than one language is taken, so a reason names the one a Release is in.
    pub fn several(&self) -> bool {
        self.listed.len() > 1
    }

    /// Whether a downloaded file's audio, every track stating one of `heard` ([`heard`]),
    /// holds no language taken. Never while `original` is taken and the Title's own
    /// language is not known: any heard one may be it.
    pub fn takes_none_of(&self, heard: &[Language]) -> bool {
        if self.own.is_empty() && self.lists(Language::Original) {
            return false;
        }
        (self.audio(heard).into_iter()).all(|language| self.points(language).is_none())
    }

    fn lists(&self, language: Language) -> bool {
        self.listed.iter().any(|taken| taken.language == language)
    }

    /// The same list read for `title`.
    pub fn for_title(&self, title: &Title) -> Self {
        Self::new(&self.listed, title)
    }

    /// Whether a name the metadata source tags `language` counts as the Title's under
    /// `matching.refuse_names_in_other_languages`: in its own language, one on the list, or English.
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
            || self
                .listed
                .iter()
                .any(|taken| base(taken.language) == language)
    }

    /// The languages taken, most points first, `original` as the Title's own where known.
    pub fn taken(&self) -> Vec<Language> {
        let mut taken = Vec::new();
        let mut listed = self.listed.clone();
        listed.sort_by_key(|taken| std::cmp::Reverse(taken.points));
        for LanguagePoints { language, .. } in listed {
            let named = match language {
                Language::Original if !self.own.is_empty() => self.own.clone(),
                language => vec![language],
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

/// A file's or a Release's language, and what one Title's list gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spoken {
    pub language: Language,
    /// `None` when the list does not take it: it adds nothing to a score.
    pub points: Option<i32>,
    /// Its name states no other language. Shown, never scored.
    pub alone: bool,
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
/// as a choice of `engine.languages`.
pub fn language_words(language: Language) -> String {
    match language {
        Language::PortugueseBr => "Portuguese (Brazil)".to_owned(),
        Language::SpanishLatino => "Spanish (Latin America)".to_owned(),
        language => crate::words::capitalized(&language.as_str().replace('_', " ")),
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_metadata_api::metadata_types::language::CODES;

    use crate::condition::Known;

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
                let title = Known {
                    kind: crate::Kind::Show,
                    year: None,
                    status: None,
                    lists: None,
                    facts: Some(&facts),
                    seasons: &[],
                };
                let named = title.values("", Vec::new()).original_language;
                let tags: Vec<Tag> = named.iter().filter_map(|name| Tag::new(name)).collect();
                let tagged = Title {
                    tags,
                    ..Title::new(crate::Kind::Show, "Copper Street", None)
                };
                assert_eq!(Languages::own(&tagged), [language], "{code}");
                let title = Title {
                    original_language: Language::named(two),
                    ..Title::new(crate::Kind::Show, "Copper Street", None)
                };
                assert_eq!(Languages::own(&title), [language], "{code}");
            }
        }
    }

    /// A regional Language reads as a person names it, not as half its code.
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
            ids: crate::ExternalIds::default(),
            tags: Tag::new(language).into_iter().collect(),
            ..Title::new(crate::Kind::Film, "Made Up", None)
        }
    }

    fn listed(languages: &[Language]) -> Vec<LanguagePoints> {
        languages.iter().copied().map(Into::into).collect()
    }

    /// Of every language a name states, the listed one with the most points, wherever
    /// it stands in the list or the name; the first stated at a tie, and with none listed.
    #[test]
    fn a_release_is_in_the_listed_language_with_the_most_points_the_first_at_a_tie() {
        use Language::{English, German, Hungarian, Italian, Korean, Original};
        let of = |list: &[(Language, i32)], states: &[Language]| {
            let list: Vec<LanguagePoints> = (list.iter())
                .map(|(language, points)| LanguagePoints::new(*language, *points))
                .collect();
            Languages::new(&list, &title_in("korean")).of(states)
        };
        let original = &[(Original, 100)][..];
        assert_eq!(of(original, &[]), Original);
        assert_eq!(of(original, &[Hungarian, English]), Hungarian);
        assert_eq!(of(original, &[Hungarian, Korean]), Original);
        assert_eq!(of(original, &[German, Original]), Original);
        for list in [
            [(Original, 100), (Italian, 50)],
            [(Italian, 50), (Original, 100)],
        ] {
            assert_eq!(of(&list, &[Italian, Korean]), Original, "{list:?}");
            assert_eq!(of(&list, &[Korean, Italian]), Original, "{list:?}");
            assert_eq!(of(&list, &[German, Italian]), Italian, "{list:?}");
        }
        let tie = [(Italian, 100), (Hungarian, 100)];
        assert_eq!(of(&tie, &[Hungarian, Italian]), Hungarian);
        assert_eq!(of(&tie, &[Italian, Hungarian]), Italian);
    }

    #[test]
    fn a_listed_language_that_is_the_titles_own_takes_original() {
        let languages = Languages::new(&listed(&[Language::Hungarian]), &title_in("hungarian"));
        let hun = languages.of(&[Language::Hungarian]);
        assert_eq!(languages.points(hun), Some(LanguagePoints::DEFAULT));
    }

    /// A Category saying only "not English" dubs an English Title and may be the
    /// original of any other.
    #[test]
    fn not_english_is_a_dub_only_of_an_english_title() {
        for (own, is) in [
            ("english", Language::NotEnglish),
            ("korean", Language::Original),
            ("drama", Language::Original),
        ] {
            let languages = Languages::new(&listed(&[Language::Original]), &title_in(own));
            assert_eq!(languages.of(&[Language::NotEnglish]), is, "{own}");
        }
    }

    /// A file whose every audio track states a language takes none only when no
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
            let languages = Languages::new(&listed(order), &title_in(own));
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
        let taken =
            |order: &[Language], own| Languages::new(&listed(order), &title_in(own)).taken();
        assert_eq!(
            taken(&[Hungarian, Original], "english"),
            [Hungarian, English]
        );
        assert_eq!(taken(&[Original, English], "english"), [English]);
        assert_eq!(taken(&[Original], "drama"), [Original]);
    }
}
