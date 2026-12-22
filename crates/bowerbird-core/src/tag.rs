//! Tags and the Classifier that fills them from metadata.

use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::fmt;
use std::hash::{Hash, Hasher};

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

use crate::language::Language;
use crate::operation::{ErrorKind, OperationError};
use crate::plugin::{ShowType, TitleFacts};
use crate::text_enum;
use crate::title::{Kind, Numbering};

/// Lowercase letters and digits, words joined with `-`: `science-fiction`, `1990s`.
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(transparent)]
pub struct Tag(String);

// Tags compare by their letters and digits alone, so `stand-up` and `standup` are one Tag
// wherever two meet. An insert into a set or map keeps the
// spelling already there.
impl PartialEq for Tag {
    fn eq(&self, other: &Self) -> bool {
        self.key().eq(other.key())
    }
}

impl Eq for Tag {}

impl Ord for Tag {
    fn cmp(&self, other: &Self) -> Ordering {
        self.key().cmp(other.key())
    }
}

impl PartialOrd for Tag {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Hash for Tag {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.key().for_each(|c| c.hash(state));
    }
}

impl Tag {
    /// The most characters a Tag a person adds may hold. Not checked on read: a longer one
    /// stored before the limit, or brought by an Import, still reads.
    pub const MAX_CHARS: usize = 40;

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

    /// What Tags are compared by.
    fn key(&self) -> impl Iterator<Item = char> {
        self.0.chars().filter(|c| *c != '-')
    }

    /// Refuses any of `tags` past `MAX_CHARS`.
    pub fn check_added<'a>(tags: impl IntoIterator<Item = &'a Tag>) -> Result<(), OperationError> {
        let too_long = |tag: &Tag| tag.0.chars().count() > Self::MAX_CHARS;
        if tags.into_iter().any(too_long) {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("a Tag holds at most {} characters", Self::MAX_CHARS),
            ));
        }
        Ok(())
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

/// The Classifier: what a Title is, from its metadata. Kind and decade always; genres,
/// language and the descriptive words below when the metadata names them. Never where it
/// comes from or who made it (#1947), and never `daily` or `anime`: see `suggested`.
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
    if let Some(code) = &facts.original_language {
        add(Language::from_code(code).map_or(code.as_str(), |language| language.as_str()));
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
    // ever `suggested`, whatever genre carries the word.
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

    /// The cases `Tag::new` is held to; the page's `tagOf` (`ui/src/placement-rules.ts`) writes the
    /// same forms, so the form a person sees is the one saved.
    #[derive(Deserialize)]
    struct Forms {
        max_chars: usize,
        forms: Vec<(String, Option<String>)>,
    }

    #[test]
    fn tags_are_plain_lowercase_words() {
        let forms: Forms = serde_json::from_str(include_str!("tag_forms.json")).unwrap();
        assert_eq!(forms.max_chars, Tag::MAX_CHARS);
        for (raw, tag) in forms.forms {
            assert_eq!(Tag::new(&raw).map(|t| t.0), tag, "{raw:?}");
        }
    }

    #[test]
    fn stand_up_standup_and_stand_up_are_one_tag() {
        let spelled = ["stand-up", "standup", "stand up"].map(|raw| Tag::new(raw).unwrap());
        for a in &spelled {
            for b in &spelled {
                assert_eq!(a, b);
            }
        }
        let mut kept = BTreeSet::new();
        kept.extend(spelled);
        assert_eq!(words(kept), ["stand-up"], "the first spelling stays");
        assert_ne!(Tag::new("stand-up"), Tag::new("stand-up comedy"));
    }

    #[test]
    fn a_tag_added_holds_at_most_forty_characters() {
        let tag = |chars: usize| Tag::new(&"a".repeat(chars)).unwrap();
        assert!(Tag::check_added([&tag(40), &Tag::new("film").unwrap()]).is_ok());
        let refused = Tag::check_added([&Tag::new("film").unwrap(), &tag(41)]).unwrap_err();
        assert_eq!(refused.kind, ErrorKind::InvalidInput);
        // Characters, not bytes: 40 accented letters are 80 bytes.
        assert!(Tag::check_added([&Tag::new(&"é".repeat(40)).unwrap()]).is_ok());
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
                    rating: None,
                    votes: None,
                    name_languages: None,
                },
                &["1970s", "crime", "drama", "english", "film"],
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
                facts(&["Anime"], &["anime"]),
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

    /// #1947: where a Title comes from and who made it are not what it is. Made-up answers.
    #[test]
    fn no_country_studio_or_network_is_a_tag() {
        let cases: &[(Kind, TitleFacts, &[&str])] = &[
            (
                Kind::Film,
                TitleFacts {
                    studios: vec!["Lantern Hill Pictures".into(), "Copper Gate".into()],
                    countries: vec!["US".into(), "GB".into()],
                    original_language: Some("en".into()),
                    ..facts(&["Documentary", "Music"], &["concert film", "copper gate"])
                },
                &["2000s", "documentary", "english", "film", "music"],
            ),
            (
                Kind::Film,
                TitleFacts {
                    studios: vec!["Stand-Up Studios".into()],
                    countries: vec!["FR".into()],
                    ..facts(&["Comedy"], &["stand-up special"])
                },
                &["2000s", "comedy", "film", "standup"],
            ),
            (
                Kind::Show,
                TitleFacts {
                    studios: vec!["Kids Channel One".into()],
                    countries: vec!["JP".into()],
                    original_language: Some("ja".into()),
                    ..facts(&["Animation"], &[])
                },
                &["2000s", "animation", "japanese", "show"],
            ),
        ];
        for (kind, facts, expected) in cases {
            assert_eq!(
                words(classify(*kind, Some(2004), facts)),
                *expected,
                "{kind} {facts:?}"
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
