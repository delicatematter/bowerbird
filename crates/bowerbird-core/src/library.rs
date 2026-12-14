use std::collections::BTreeMap;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::{ConfigKind, ValidationError};
use crate::id::{ConfigItemId, LibraryId, MediaPathId, ProfileId};
use crate::storage::Storage;
use crate::tag::Tag;
use crate::title::{Kind, Title};

/// The one Library: the Media paths it spans and which Titles each takes. Its file is
/// `config/library/library.yaml`; an item under any other id is refused.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Library {
    /// Where the library lives on disk, top first.
    ///
    /// A new Title goes to the first one with a placement rule it matches.
    pub media_paths: Vec<MediaPath>,
    /// Ask first if a scan finds more than this percent gone.
    ///
    /// Per Media path: the scan stops and asks you to confirm before removing them from the
    /// library. This guards against a disk that is not mounted.
    #[serde(default = "default_max_gone_percent")]
    #[schemars(range(max = 100))]
    pub max_gone_percent: u8,
    /// Add unknown files found on disk to the library.
    ///
    /// When off, they wait under On disk as Unrecognised until you pick what each one is.
    #[serde(default = "default_auto_adopt")]
    pub auto_adopt: bool,
    /// The Profile for films and shows found on disk.
    ///
    /// A scan gives it to each one it finds without a Profile, and their files are upgraded to it.
    /// If empty, they are never upgraded. A Profile already given is never replaced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adopted_profile: Option<ProfileId>,
    /// Also get new episodes of shows found on disk.
    ///
    /// For a show a scan gives `adopted_profile`, each new episode as it is announced. When off,
    /// only the episodes already there are upgraded.
    #[serde(default)]
    pub adopted_follow: bool,
}

/// A place on disk the Library spans.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MediaPath {
    /// Its name: letters, digits, `.`, `_` and `-`.
    pub id: MediaPathId,
    /// Where it is on disk, as Bowerbird sees it.
    ///
    /// Starts with `/`.
    pub path: PathBuf,
    /// How files are put here.
    #[serde(default)]
    pub storage: Storage,
    /// No rules: it takes only Titles already here or picked here.
    ///
    /// The first Media path with a matching rule gets the Title. Media paths are tried top to
    /// bottom. A rule matches when the Title is that Kind and has all of the rule's Tags.
    #[serde(default)]
    pub placement: Vec<PlacementRule>,
}

/// A Kind and the Tags a Title needs to match it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlacementRule {
    /// Film or show.
    pub kind: Kind,
    /// The Title must have all these Tags.
    ///
    /// If none, every film, or every show.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<Tag>,
}

impl PlacementRule {
    /// Whether `title` is this rule's Kind and has every one of its Tags. A show of any Kind
    /// matches `show`.
    pub fn matches(&self, title: &Title) -> bool {
        self.kind.is_show() == title.kind.is_show()
            && self.tags.iter().all(|tag| title.tags.contains(tag))
    }
}

impl MediaPath {
    /// The first of its rules `title` matches.
    pub fn rule_for(&self, title: &Title) -> Option<&PlacementRule> {
        self.placement.iter().find(|rule| rule.matches(title))
    }

    /// Whether every rule takes shows (`show`), or every rule takes films. False with no rules.
    pub fn takes_only(&self, show: bool) -> bool {
        !self.placement.is_empty()
            && self
                .placement
                .iter()
                .all(|rule| rule.kind.is_show() == show)
    }
}

fn default_max_gone_percent() -> u8 {
    10
}

fn default_auto_adopt() -> bool {
    true
}

impl Library {
    /// The id of the one Library item.
    pub const ID: &'static str = "library";

    /// The one Library among the loaded items.
    pub fn of(items: &BTreeMap<LibraryId, Library>) -> Option<&Library> {
        items.get(&LibraryId::new(Self::ID))
    }

    pub fn media_path(&self, id: &MediaPathId) -> Option<&MediaPath> {
        self.media_paths
            .iter()
            .find(|media_path| media_path.id == *id)
    }

    /// The Media paths' ids, in order.
    pub fn media_path_ids(&self) -> impl Iterator<Item = &MediaPathId> {
        self.media_paths.iter().map(|media_path| &media_path.id)
    }
}

impl ConfigKind for Library {
    const KEY: &'static str = "library";
    const FOLDER: &'static str = "library";
    type Id = LibraryId;

    /// invariant 1: one Library. Another id would load and then be ignored.
    fn refuse_id(id: &ConfigItemId) -> Option<String> {
        let want = Self::ID;
        (id.as_str() != want).then(|| {
            format!("there is one Library and its id is `{want}`; write this item as `{want}`")
        })
    }

    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        if self.media_paths.is_empty() {
            errors.push(ValidationError::new(
                "media_paths",
                "must name at least one Media path",
            ));
        }
        let mut seen: Vec<&MediaPathId> = Vec::new();
        for (index, media_path) in self.media_paths.iter().enumerate() {
            let id = &media_path.id;
            // A refused id is named by its place: what was typed may be a secret (invariant 6).
            let field = match ConfigItemId::try_new(id.as_str()) {
                Ok(_) => format!("media_paths.{id}"),
                Err(message) => {
                    errors.push(ValidationError::new(
                        format!("media_paths.{index}.id"),
                        message,
                    ));
                    format!("media_paths.{index}")
                }
            };
            // Operations and errors address a Media path by its id.
            if seen.contains(&id) {
                errors.push(ValidationError::new(field.clone(), "taken"));
            }
            seen.push(id);
            // Relative to what would depend on the working directory of whoever applied it.
            if !media_path.path.is_absolute() {
                errors.push(ValidationError::new(
                    format!("{field}.path"),
                    "must be absolute",
                ));
            }
            // #931 deletes `daily_show` and `anime`; a rule's `show` matches every show.
            for (index, rule) in media_path.placement.iter().enumerate() {
                if rule.kind != Kind::Film && rule.kind != Kind::Show {
                    errors.push(ValidationError::new(
                        format!("{field}.placement.{index}.kind"),
                        "film or show",
                    ));
                }
            }
        }
        if self.adopted_follow && self.adopted_profile.is_none() {
            errors.push(ValidationError::new(
                "adopted_follow",
                "following fetches new episodes, which needs adopted_profile",
            ));
        }
        errors
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library() -> Library {
        Library {
            media_paths: vec![media_path("films", "/films", Kind::Film)],
            max_gone_percent: 10,
            auto_adopt: true,
            adopted_profile: None,
            adopted_follow: false,
        }
    }

    #[test]
    fn media_paths_are_checked() {
        let mut bad = library();
        bad.media_paths
            .push(media_path("Standup", "standup", Kind::Film));
        bad.media_paths
            .push(media_path("films", "/movies", Kind::Film));
        bad.media_paths
            .push(media_path("anime", "/anime", Kind::Anime));
        let errors = bad.validate();
        let fields: Vec<&str> = errors.iter().map(|e| e.field.as_str()).collect();
        assert_eq!(
            fields,
            [
                "media_paths.1.id",
                "media_paths.1.path",
                "media_paths.films",
                "media_paths.anime.placement.0.kind",
            ]
        );
        assert_eq!(errors[2].message, "taken");
    }

    fn media_path(id: &str, path: &str, kind: Kind) -> MediaPath {
        MediaPath {
            id: MediaPathId::new(id),
            path: path.into(),
            storage: Storage::default(),
            placement: vec![PlacementRule {
                kind,
                tags: Vec::new(),
            }],
        }
    }

    #[test]
    fn a_rule_needs_its_kind_and_every_tag() {
        let rule = PlacementRule {
            kind: Kind::Show,
            tags: vec![Tag::new("anime").unwrap()],
        };
        let title = |kind: Kind, tags: &[&str]| Title {
            id: crate::id::TitleId::generate(),
            kind,
            name: "Akira".into(),
            year: None,
            ids: Default::default(),
            poster: None,
            aliases: Vec::new(),
            profile_id: None,
            never_upgrade: false,
            follow: false,
            removed: false,
            needs_pick: false,
            tags: tags.iter().filter_map(|tag| Tag::new(tag)).collect(),
            show_type: None,
            status: None,
        };
        assert!(rule.matches(&title(Kind::Show, &["show", "anime"])));
        assert!(rule.matches(&title(Kind::Anime, &["anime"])), "any show");
        assert!(!rule.matches(&title(Kind::Film, &["anime"])));
        assert!(!rule.matches(&title(Kind::Show, &["show"])));
    }
}
