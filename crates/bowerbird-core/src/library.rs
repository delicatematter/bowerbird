use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::tag::Tag;
use crate::title::{Kind, Title};

/// Relative to its media path, with `/` between components.
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct LibraryPath(String);

impl LibraryPath {
    pub fn new(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for LibraryPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A kind and the tags a title needs to match it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["kind", "tags"]))]
pub struct UsedForRule {
    /// Film or show.
    pub kind: Kind,
    /// The title must have all these tags.
    ///
    /// If none, every film, or every show.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(example = ["anime"])]
    pub tags: Vec<Tag>,
}

impl UsedForRule {
    /// Whether `title` is this rule's Kind and has every one of its Tags.
    pub fn matches(&self, title: &Title) -> bool {
        self.kind == title.kind && self.tags.iter().all(|tag| title.tags.contains(tag))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_needs_its_kind_and_every_tag() {
        let rule = UsedForRule {
            kind: Kind::Show,
            tags: vec![Tag::new("anime").unwrap()],
        };
        let title = |kind: Kind, tags: &[&str]| Title {
            id: crate::id::TitleId::generate(),
            tags: tags.iter().filter_map(|tag| Tag::new(tag)).collect(),
            ..Title::new(kind, "Akira", None)
        };
        assert!(rule.matches(&title(Kind::Show, &["show", "anime"])));
        assert!(!rule.matches(&title(Kind::Film, &["anime"])));
        assert!(!rule.matches(&title(Kind::Show, &["show"])));
    }

    #[test]
    fn a_rule_matches_a_tag_in_any_spelling() {
        for (ruled, held) in [
            ("stand-up", "standup"),
            ("standup", "stand up"),
            ("stand up", "stand-up"),
        ] {
            let rule = UsedForRule {
                kind: Kind::Film,
                tags: Tag::new(ruled).into_iter().collect(),
            };
            let title = Title {
                id: crate::id::TitleId::generate(),
                tags: Tag::new(held).into_iter().collect(),
                ..Title::new(Kind::Film, "Quiet Harbor", None)
            };
            assert!(rule.matches(&title), "{ruled} {held}");
        }
    }
}
