use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::{ConfigKind, ValidationError, entry_field};
use crate::id::{ConfigItemId, LibraryId, MediaPathId, ProfileId};
use crate::size::Percent;
use crate::storage::Storage;
use crate::tag::Tag;
use crate::title::{Kind, Title};

/// Relative to its Media path, with `/` between components.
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

/// The one Library: the Media paths it spans and which Titles each takes. Its file is
/// `config/library/library.yaml`; an item under any other id is refused.
// #1919: its keys are bare under the item until the project rules on a prefix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["media_paths", "default_for_films", "default_for_shows", "add_files_found_on_disk", "profile_for_files_found_on_disk", "get_new_episodes_of_shows_found_on_disk", "ask_when_missing_more_than"]))]
pub struct Library {
    /// Where the Library lives on disk, top first.
    ///
    /// A new Title goes to the first one with a placement rule it matches.
    pub media_paths: Vec<MediaPath>,
    /// A scan asks first if more than this share of files are gone.
    ///
    /// Per Media path: the scan stops and asks you to confirm before removing them from the
    /// library. This guards against a disk that is not mounted.
    #[serde(default = "default_ask_when_missing_more_than")]
    #[schemars(extend("maximum" = 100))]
    pub ask_when_missing_more_than: Percent,
    /// Add unknown files found on disk to the Library.
    ///
    /// When off, they wait on the Library's Unmatched tab until you say what each one is.
    #[serde(default = "default_add_files_found_on_disk")]
    pub add_files_found_on_disk: bool,
    /// The Profile for films and shows found on disk.
    ///
    /// A scan makes a Want with it for each one nobody asked for, over the files it has. If
    /// empty, nothing replaces their files. A Profile already given is never replaced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_for_files_found_on_disk: Option<ProfileId>,
    /// Also get new episodes of shows found on disk.
    ///
    /// Only with `profile_for_files_found_on_disk`. When off, a show found on disk gets only the episodes it has.
    #[serde(default)]
    pub get_new_episodes_of_shows_found_on_disk: bool,
    /// Where a film goes when no rule takes it.
    ///
    /// Needed once there is a Media path; it may also be the default for shows. Until both
    /// defaults are set, a film no rule takes is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_for_films: Option<MediaPathId>,
    /// Where a show goes when no rule takes it.
    ///
    /// Needed once there is a Media path; it may also be the default for films. Until both
    /// defaults are set, a show no rule takes is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_for_shows: Option<MediaPathId>,
}

/// A place on disk the Library spans.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["id", "path", "storage", "placement"]))]
pub struct MediaPath {
    /// Its name: letters, digits, `.`, `_` and `-`.
    pub id: MediaPathId,
    /// Where it is on disk, as Bowerbird sees it.
    ///
    /// Starts with `/`.
    #[schemars(example = MediaPath::EXAMPLE)]
    pub path: PathBuf,
    /// How files are put here.
    #[serde(default)]
    pub storage: Storage,
    /// Add a rule to take new Titles by Kind and Tags.
    ///
    /// With no rules it takes only picks, defaults and what is here. The first Media path with a
    /// matching rule gets the Title. Media paths are tried top to bottom. A rule matches when the
    /// Title is that Kind and has all of the rule's Tags. A Title no rule takes goes to its Kind's
    /// default. A rule with no Tags makes this Media path its Kind's default.
    #[serde(default)]
    pub placement: Vec<PlacementRule>,
}

/// A Kind and the Tags a Title needs to match it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["kind", "tags"]))]
pub struct PlacementRule {
    /// Film or show.
    pub kind: Kind,
    /// The Title must have all these Tags.
    ///
    /// If none, every film, or every show: this Media path is that Kind's default.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(example = ["anime"])]
    pub tags: Vec<Tag>,
}

impl PlacementRule {
    /// Whether `title` is this rule's Kind and has every one of its Tags.
    pub fn matches(&self, title: &Title) -> bool {
        self.kind == title.kind && self.tags.iter().all(|tag| title.tags.contains(tag))
    }
}

impl MediaPath {
    /// A `path` its empty field shows, and its refusal names (#2436).
    pub const EXAMPLE: &'static str = "/media/films";

    /// The first of its rules `title` matches.
    pub fn rule_for(&self, title: &Title) -> Option<&PlacementRule> {
        self.placement.iter().find(|rule| rule.matches(title))
    }
}

fn default_ask_when_missing_more_than() -> Percent {
    Percent::whole(10)
}

fn default_add_files_found_on_disk() -> bool {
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

    /// Where a Title of `kind` no rule takes goes. `None` until both defaults name a listed
    /// Media path (#2127): a Library written before them places as it did.
    pub fn default_for(&self, kind: Kind) -> Option<&MediaPathId> {
        if !self.missing_defaults().is_empty() {
            return None;
        }
        match kind {
            Kind::Film => self.default_for_films.as_ref(),
            Kind::Show => self.default_for_shows.as_ref(),
        }
    }

    /// The Kinds whose default `id` is.
    pub fn defaults_of(&self, id: &MediaPathId) -> Vec<Kind> {
        [Kind::Film, Kind::Show]
            .into_iter()
            .filter(|kind| self.default_for(*kind) == Some(id))
            .collect()
    }

    /// The Kinds whose default is unset or names no listed Media path.
    pub fn missing_defaults(&self) -> Vec<Kind> {
        [
            (Kind::Film, &self.default_for_films),
            (Kind::Show, &self.default_for_shows),
        ]
        .into_iter()
        .filter(|(_, id)| id.as_ref().is_none_or(|id| self.media_path(id).is_none()))
        .map(|(kind, _)| kind)
        .collect()
    }

    /// Whether `media_path` takes only shows (`show`), or only films: by its rules, a default
    /// counting as a rule naming its Kind. False when it takes neither.
    pub fn takes_only(&self, media_path: &MediaPath, show: bool) -> bool {
        let mut kinds = media_path
            .placement
            .iter()
            .map(|rule| rule.kind)
            .chain(self.defaults_of(&media_path.id))
            .peekable();
        kinds.peek().is_some() && kinds.all(|kind| kind.is_show() == show)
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

    /// #1854: deleting it drops every Media path at once, past the rule that keeps one.
    fn refuse_delete() -> Option<String> {
        Some("the Library is never deleted; remove a Media path from `media_paths`".to_owned())
    }

    /// A rule with no Tag takes its whole Kind, which is what a default does: the first Media
    /// path with one becomes that Kind's default, and every such rule goes. Media paths with a
    /// rule then come first, each group in its own order, so nothing stands above a rule that
    /// takes all its Titles for being a default.
    ///
    /// An item without both defaults stays as it is, so the save asks for the one missing and,
    /// until then, a Title no rule takes is refused (#2127).
    fn settle(item: &mut Value) {
        let Some(media_paths) = item.get("media_paths").and_then(Value::as_array) else {
            return;
        };
        let takes_all = |rule: &Value| {
            rule.get("tags")
                .and_then(Value::as_array)
                .is_none_or(Vec::is_empty)
        };
        let rules = |media_path: &Value| -> Vec<Value> {
            let rules = media_path.get("placement").and_then(Value::as_array);
            rules.cloned().unwrap_or_default()
        };
        let mut defaults = Vec::new();
        for (kind, key) in [
            (Kind::Film, "default_for_films"),
            (Kind::Show, "default_for_shows"),
        ] {
            let of_kind = |rule: &Value| {
                rule.get("kind").and_then(Value::as_str) == Some(kind.as_str()) && takes_all(rule)
            };
            let ids = || media_paths.iter().map(|media_path| &media_path["id"]);
            let Some(set) = ids().find(|id| item.get(key) == Some(id)) else {
                return;
            };
            let takes_kind = (media_paths.iter())
                .find(|media_path| rules(media_path).iter().any(of_kind))
                .map(|media_path| &media_path["id"]);
            defaults.push((key, takes_kind.unwrap_or(set).clone()));
        }
        let mut settled = media_paths.clone();
        for media_path in &mut settled {
            if let Some(rules) = media_path
                .get_mut("placement")
                .and_then(Value::as_array_mut)
            {
                rules.retain(|rule| !takes_all(rule));
            }
        }
        settled.sort_by_key(|media_path| rules(media_path).is_empty());
        item["media_paths"] = settled.into();
        for (key, id) in defaults {
            item[key] = id;
        }
    }

    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        if self.media_paths.is_empty() {
            errors.push(ValidationError::new(
                "media_paths",
                "at least one Media path",
            ));
        }
        let mut seen: Vec<&MediaPathId> = Vec::new();
        for (index, media_path) in self.media_paths.iter().enumerate() {
            let id = &media_path.id;
            let field = entry_field("media_paths", index, Some(id.as_str()));
            if let Err(message) = ConfigItemId::try_new(id.as_str()) {
                errors.push(ValidationError::new(format!("{field}.id"), message));
            }
            // Operations and errors address a Media path by its id.
            if seen.contains(&id) {
                errors.push(ValidationError::new(field.clone(), "taken"));
            }
            seen.push(id);
            // Relative to what would depend on the working directory of whoever applied it.
            if !media_path.path.is_absolute() {
                errors.push(ValidationError::new(
                    format!("{field}.path"),
                    format!("an absolute path, like {}", MediaPath::EXAMPLE),
                ));
            }
        }
        errors
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn library() -> Library {
        Library {
            media_paths: vec![media_path("films", "/films", Kind::Film)],
            ask_when_missing_more_than: Percent::whole(10),
            add_files_found_on_disk: true,
            profile_for_files_found_on_disk: None,
            get_new_episodes_of_shows_found_on_disk: false,
            default_for_films: None,
            default_for_shows: None,
        }
    }

    #[test]
    fn media_paths_are_checked() {
        let mut bad = library();
        bad.media_paths
            .push(media_path("Standup", "standup", Kind::Film));
        bad.media_paths
            .push(media_path("films", "/movies", Kind::Film));
        let errors = bad.validate();
        let fields: Vec<&str> = errors.iter().map(|e| e.field.as_str()).collect();
        assert_eq!(
            fields,
            [
                "media_paths.1.id",
                "media_paths.1.path",
                "media_paths.films",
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

    fn settled(mut item: Value) -> Value {
        Library::settle(&mut item);
        let once = item.clone();
        Library::settle(&mut item);
        assert_eq!(item, once, "settled twice");
        serde_json::from_value::<Library>(item.clone()).unwrap();
        item
    }

    fn at(id: &str, placement: Value) -> Value {
        json!({"id": id, "path": format!("/{id}"), "placement": placement})
    }

    #[test]
    fn a_media_path_that_takes_everything_is_the_default_and_stands_below_every_rule() {
        let anime = json!([{"kind": "show", "tags": ["anime"]}]);
        let item = settled(json!({
            "media_paths": [
                at("movies", json!([{"kind": "film"}])),
                at("tv", json!([{"kind": "show", "tags": []}])),
                at("animated", anime.clone()),
            ],
            "default_for_films": "movies",
            "default_for_shows": "tv",
        }));
        assert_eq!(
            item,
            json!({
                "media_paths": [at("animated", anime), at("movies", json!([])), at("tv", json!([]))],
                "default_for_films": "movies",
                "default_for_shows": "tv",
            })
        );
    }

    #[test]
    fn a_media_path_given_a_rule_lands_last_of_those_with_one() {
        let rule = |tag: &str| json!([{"kind": "show", "tags": [tag]}]);
        let item = settled(json!({
            "media_paths": [
                at("anime", rule("anime")),
                at("tv", json!([])),
                at("kids", rule("kids")),
                {"id": "attic", "path": "/attic"},
                at("news", rule("news")),
            ],
            "default_for_films": "tv",
            "default_for_shows": "tv",
        }));
        let ids: Vec<&str> = (item["media_paths"].as_array().unwrap().iter())
            .filter_map(|media_path| media_path["id"].as_str())
            .collect();
        assert_eq!(ids, ["anime", "kids", "news", "tv", "attic"]);
    }

    /// It took every film before, so it still does.
    #[test]
    fn the_first_media_path_that_takes_everything_is_the_default_over_the_one_named() {
        let item = settled(json!({
            "media_paths": [
                at("films", json!([{"kind": "film", "tags": ["standup"]}, {"kind": "film"}])),
                at("more", json!([{"kind": "film"}])),
                at("shows", json!([])),
            ],
            "default_for_films": "more",
            "default_for_shows": "shows",
        }));
        assert_eq!(item["default_for_films"], "films");
        assert_eq!(
            item["media_paths"][0]["placement"],
            json!([{"kind": "film", "tags": ["standup"]}])
        );
        assert_eq!(item["media_paths"][1], at("more", json!([])));
    }

    #[test]
    fn a_library_missing_a_default_keeps_its_rules() {
        for shows in [json!(null), json!("gone")] {
            let item = json!({
                "media_paths": [
                    at("films", json!([{"kind": "film"}])),
                    at("shows", json!([{"kind": "show"}])),
                ],
                "default_for_films": "films",
                "default_for_shows": shows,
            });
            assert_eq!(settled(item.clone()), item);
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
            let rule = PlacementRule {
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
