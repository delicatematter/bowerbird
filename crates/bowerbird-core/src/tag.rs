//! Tags. Tag rules (`tag_rule`) give a Title its own.

use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

use crate::operation::{ErrorKind, OperationError};
use crate::text_enum;
use crate::title::Numbering;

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
    pub(crate) fn key(&self) -> impl Iterator<Item = char> {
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

    /// `film` or `show`: the first Classifier gave every Title one of them, so any other Tag is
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
    /// Where a Title's Tag comes from. A refresh replaces all but a person's.
    pub enum TagOrigin ("tag origin") {
        /// An older build gave it, before the built-in rules.
        Classifier = "classifier",
        /// A Tag rule gave it.
        Rule = "rule",
        /// A person or agent added it.
        Added = "added",
        /// A person or agent took it away; no rule brings it back.
        Removed = "removed",
    }
}

impl TagOrigin {
    /// Set by a person or agent on the Title: it outlasts every refresh.
    pub fn is_by_hand(self) -> bool {
        matches!(self, Self::Added | Self::Removed)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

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
}
