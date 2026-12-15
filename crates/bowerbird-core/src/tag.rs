//! Tags and the Classifier that fills them from metadata.

use std::collections::BTreeSet;
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

use crate::language::Language;
use crate::plugin::{ShowType, TitleFacts};
use crate::text_enum;
use crate::title::{Kind, Numbering};

/// A plain lowercase word about a Title: `standup`, `comedy`, `japanese`, `1990s`. Letters
/// and digits, with `-` between words (`science-fiction`, `warner-bros-pictures`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, JsonSchema)]
#[serde(transparent)]
pub struct Tag(String);

impl Tag {
    /// Lowercases and joins the words with `-`; `None` when nothing is left.
    pub fn new(raw: &str) -> Option<Self> {
        let mut tag = String::with_capacity(raw.len());
        for c in raw.chars().flat_map(char::to_lowercase) {
            if c.is_alphanumeric() {
                tag.push(c);
            } else if !tag.is_empty() && !tag.ends_with('-') {
                tag.push('-');
            }
        }
        while tag.ends_with('-') {
            tag.pop();
        }
        (!tag.is_empty()).then_some(Self(tag))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// `film` or `show`: the Classifier gives every Title one of them, so any other Tag is
    /// narrower.
    pub fn is_broad(&self) -> bool {
        Self::broad().contains(self)
    }

    /// `daily` or `anime`: it changes how a show is numbered.
    pub fn is_numbering(&self) -> bool {
        [Numbering::AirDate, Numbering::Absolute]
            .into_iter()
            .any(|numbering| numbering.tag().as_ref() == Some(self))
    }

    /// `film` and `show`, the broad Tags.
    pub fn broad() -> [Self; 2] {
        [Self("film".into()), Self("show".into())]
    }
}

impl fmt::Display for Tag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Normalizes too, so `"Stand Up"` from a person is `stand-up` like any other.
impl<'de> Deserialize<'de> for Tag {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::new(&raw)
            .ok_or_else(|| serde::de::Error::custom(format!("{raw:?} holds no letter or digit")))
    }
}

text_enum! {
    /// Where a Title's Tag comes from. A refresh replaces only the Classifier's.
    pub enum TagOrigin ("tag origin") {
        Classifier = "classifier",
        /// A person or agent added it.
        Added = "added",
        /// A person or agent took it away; the Classifier does not bring it back.
        Removed = "removed",
    }
}

/// The Classifier: every Tag the metadata supports. Kind and decade always; the rest only
/// when the metadata names them. Never `daily` or `anime`: see `suggested`.
pub fn classify(kind: Kind, year: Option<u16>, facts: &TitleFacts) -> BTreeSet<Tag> {
    let mut tags = BTreeSet::new();
    let mut add = |raw: &str| tags.extend(Tag::new(raw));
    add(kind.as_str());
    if let Some(year) = year {
        add(&format!("{}s", year / 10 * 10));
    }
    for genre in &facts.genres {
        add(genre);
    }
    for studio in &facts.studios {
        add(studio);
    }
    for country in &facts.countries {
        add(country);
    }
    if let Some(code) = &facts.original_language {
        add(language_name(code).unwrap_or(code));
    }
    if let Some(tag) = facts.show_type.and_then(ShowType::tag) {
        add(tag);
    }
    if named(
        facts,
        &["stand-up", "standup", "stand-up-comedy", "stand-up-special"],
    ) {
        add("standup");
    }
    if named(facts, &["documentary", "docuseries"]) {
        add("documentary");
    }
    if named(facts, &["animation", "anime", "animated"]) {
        add("animation");
    }
    if named(facts, &["kids", "family", "children", "children-s"]) {
        add("kids");
    }
    // `daily` and `anime` change how a show is searched and numbered, so they are only
    // ever `suggested`, whatever genre or studio carries the word.
    tags.retain(|tag| !tag.is_numbering());
    tags
}

/// The Tags a person may want and the Classifier does not give: `daily` for a talk or news
/// show, `anime` for a show the source calls anime. Each changes how the show is numbered.
pub fn suggested(kind: Kind, facts: &TitleFacts) -> BTreeSet<Tag> {
    let mut tags = BTreeSet::new();
    if matches!(facts.show_type, Some(ShowType::TalkShow | ShowType::News)) {
        tags.extend(Numbering::AirDate.tag());
    }
    if kind.is_show() && named(facts, &["anime"]) {
        tags.extend(Numbering::Absolute.tag());
    }
    tags
}

/// Whether a genre or keyword is one of `words`, compared as Tags.
fn named(facts: &TitleFacts, words: &[&str]) -> bool {
    facts
        .genres
        .iter()
        .chain(&facts.keywords)
        .any(|said| words.contains(&Tag::new(said).as_ref().map_or("", Tag::as_str)))
}

/// ISO 639-1 codes TMDB gives as `original_language`. The Tag is the Language's word, which
/// `reject_dub_only` reads as the Title's own audio.
fn language_name(code: &str) -> Option<&'static str> {
    use Language as L;
    let language = match code {
        "af" => L::Afrikaans,
        "ar" => L::Arabic,
        "bg" => L::Bulgarian,
        "bn" => L::Bengali,
        "ca" => L::Catalan,
        "cn" | "zh" => L::Chinese,
        "cs" => L::Czech,
        "da" => L::Danish,
        "de" => L::German,
        "el" => L::Greek,
        "en" => L::English,
        "es" => L::Spanish,
        "et" => L::Estonian,
        "fa" => L::Persian,
        "fi" => L::Finnish,
        "fr" => L::French,
        "ga" => L::Irish,
        "he" => L::Hebrew,
        "hi" => L::Hindi,
        "hr" => L::Croatian,
        "hu" => L::Hungarian,
        "id" => L::Indonesian,
        "is" => L::Icelandic,
        "it" => L::Italian,
        "ja" => L::Japanese,
        "ka" => L::Georgian,
        "kn" => L::Kannada,
        "ko" => L::Korean,
        "lt" => L::Lithuanian,
        "lv" => L::Latvian,
        "ml" => L::Malayalam,
        "mn" => L::Mongolian,
        "mr" => L::Marathi,
        "nl" => L::Dutch,
        "no" | "nb" => L::Norwegian,
        "pl" => L::Polish,
        "pt" => L::Portuguese,
        "rm" => L::Romansh,
        "ro" => L::Romanian,
        "ru" => L::Russian,
        "sk" => L::Slovak,
        "sq" => L::Albanian,
        "sr" => L::Serbian,
        "sv" => L::Swedish,
        "ta" => L::Tamil,
        "te" => L::Telugu,
        "th" => L::Thai,
        "tl" => L::Tagalog,
        "tr" => L::Turkish,
        "uk" => L::Ukrainian,
        "ur" => L::Urdu,
        "vi" => L::Vietnamese,
        _ => return None,
    };
    Some(language.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(genres: &[&str], keywords: &[&str]) -> TitleFacts {
        TitleFacts {
            genres: genres.iter().map(|g| (*g).to_owned()).collect(),
            keywords: keywords.iter().map(|k| (*k).to_owned()).collect(),
            ..TitleFacts::default()
        }
    }

    fn words(tags: BTreeSet<Tag>) -> Vec<String> {
        tags.into_iter().map(|tag| tag.0).collect()
    }

    #[test]
    fn tags_are_plain_lowercase_words() {
        for (raw, tag) in [
            ("Science Fiction", Some("science-fiction")),
            ("Action & Adventure", Some("action-adventure")),
            ("Warner Bros. Pictures", Some("warner-bros-pictures")),
            ("  Stand-Up  ", Some("stand-up")),
            ("US", Some("us")),
            ("Amélie", Some("amélie")),
            ("&", None),
        ] {
            assert_eq!(Tag::new(raw).map(|t| t.0).as_deref(), tag, "{raw:?}");
        }
    }

    #[test]
    fn the_classifier_reads_everything_the_metadata_says() {
        let cases: &[(Kind, Option<u16>, TitleFacts, &[&str])] = &[
            (Kind::Film, None, TitleFacts::default(), &["film"]),
            (
                Kind::Film,
                Some(1972),
                TitleFacts {
                    genres: vec!["Drama".into(), "Crime".into()],
                    studios: vec!["Paramount".into()],
                    original_language: Some("en".into()),
                    countries: vec!["US".into()],
                    keywords: vec!["mafia".into()],
                    show_type: None,
                },
                &[
                    "1970s",
                    "crime",
                    "drama",
                    "english",
                    "film",
                    "paramount",
                    "us",
                ],
            ),
            (
                Kind::Film,
                Some(2021),
                facts(&["Comedy"], &["stand-up comedy"]),
                &["2020s", "comedy", "film", "standup"],
            ),
            (
                Kind::Film,
                Some(2019),
                facts(&["Documentary"], &[]),
                &["2010s", "documentary", "film"],
            ),
            (
                Kind::Film,
                Some(1995),
                facts(&["Animation", "Family"], &[]),
                &["1990s", "animation", "family", "film", "kids"],
            ),
            (
                Kind::Show,
                Some(2008),
                facts(&["Kids"], &[]),
                &["2000s", "kids", "show"],
            ),
            (
                Kind::Show,
                Some(2013),
                TitleFacts {
                    original_language: Some("ja".into()),
                    ..facts(&["Action & Adventure", "Anime"], &[])
                },
                &["2010s", "action-adventure", "animation", "japanese", "show"],
            ),
            (
                Kind::Show,
                None,
                TitleFacts {
                    studios: vec!["Daily".into()],
                    ..facts(&["Anime"], &["anime"])
                },
                &["animation", "show"],
            ),
            (
                Kind::Show,
                None,
                TitleFacts {
                    original_language: Some("xx".into()),
                    ..facts(&["Talk"], &[])
                },
                &["show", "talk", "xx"],
            ),
            (
                Kind::Show,
                Some(2019),
                TitleFacts {
                    show_type: Some(ShowType::Miniseries),
                    ..facts(&["Drama"], &[])
                },
                &["2010s", "drama", "miniseries", "show"],
            ),
            (
                Kind::Show,
                Some(2017),
                TitleFacts {
                    show_type: Some(ShowType::TalkShow),
                    ..TitleFacts::default()
                },
                &["2010s", "show", "talk-show"],
            ),
            (
                Kind::Show,
                None,
                TitleFacts {
                    show_type: Some(ShowType::Scripted),
                    ..TitleFacts::default()
                },
                &["show"],
            ),
        ];
        for (kind, year, facts, expected) in cases {
            assert_eq!(
                words(classify(*kind, *year, facts)),
                *expected,
                "{kind} {year:?} {facts:?}"
            );
        }
    }

    /// Design #926: `daily` and `anime` are offered, never classified.
    #[test]
    fn numbering_tags_are_only_suggested() {
        let talk = TitleFacts {
            show_type: Some(ShowType::TalkShow),
            ..TitleFacts::default()
        };
        let cases: &[(Kind, TitleFacts, &[&str])] = &[
            (Kind::Show, talk, &["daily"]),
            (Kind::Show, facts(&["Animation", "Anime"], &[]), &["anime"]),
            (Kind::Show, facts(&["Animation"], &["anime"]), &["anime"]),
            (Kind::Show, facts(&["Animation"], &[]), &[]),
            (Kind::Film, facts(&["Anime"], &[]), &[]),
        ];
        for (kind, facts, expected) in cases {
            assert_eq!(
                words(suggested(*kind, facts)),
                *expected,
                "{kind} {facts:?}"
            );
        }
    }
}
