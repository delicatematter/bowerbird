use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::{ConfigKind, ValidationError, entry_field};
use crate::id::{ConfigItemId, LibraryId, MediaPathId};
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
// Its keys are bare under the item until a prefix is decided.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["media_paths", "default_for_films", "default_for_shows"]))]
pub struct Library {
    /// Where the Library lives on disk, top first.
    ///
    /// A new Title goes to the first one with a placement rule it matches.
    pub media_paths: Vec<MediaPath>,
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
#[schemars(extend("x-order" = ["id", "path", "download_folder", "placement"]))]
pub struct MediaPath {
    /// Its name: letters, digits, `.`, `_` and `-`.
    pub id: MediaPathId,
    /// Where it is on disk, as Bowerbird sees it.
    ///
    /// Starts with `/`.
    #[schemars(example = MediaPath::EXAMPLE)]
    pub path: PathBuf,
    /// Where qBittorrent saves this Media path's downloads.
    ///
    /// As Bowerbird sees it. If empty, they go to qBittorrent's default folder. On the same
    /// filesystem as `path`, a placed file can share its space with the download.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(example = "/downloads/films")]
    pub download_folder: Option<PathBuf>,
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
    /// A `path` its empty field shows, and its refusal names.
    pub const EXAMPLE: &'static str = "/media/films";

    /// Its `download_folder`; `None` when empty.
    pub fn own_download_folder(&self) -> Option<&Path> {
        (self.download_folder.as_deref()).filter(|folder| !folder.as_os_str().is_empty())
    }

    /// The first of its rules `title` matches.
    pub fn rule_for(&self, title: &Title) -> Option<&PlacementRule> {
        self.placement.iter().find(|rule| rule.matches(title))
    }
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
    /// Media path: a Library written before them places as it did.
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

    /// What a scan did with files of no Title: each is a person's to import now. And the share
    /// of files gone past which a scan asked first: it asks once none is left. And each Media
    /// path's filesystem: every placement finds out by trying.
    fn rename_old_keys(item: &mut Value) {
        let Some(item) = item.as_object_mut() else {
            return;
        };
        for gone in [
            "add_files_found_on_disk",
            "profile_for_files_found_on_disk",
            "get_new_episodes_of_shows_found_on_disk",
            "ask_when_missing_more_than",
        ] {
            item.remove(gone);
        }
        for path in (item.get_mut("media_paths").and_then(Value::as_array_mut))
            .into_iter()
            .flatten()
        {
            if let Some(path) = path.as_object_mut() {
                path.remove("storage");
            }
        }
    }

    /// invariant 1: one Library. Another id would load and then be ignored.
    fn refuse_id(id: &ConfigItemId) -> Option<String> {
        let want = Self::ID;
        (id.as_str() != want).then(|| {
            format!("there is one Library and its id is `{want}`; write this item as `{want}`")
        })
    }

    /// Deleting it drops every Media path at once, past the rule that keeps one.
    fn refuse_delete() -> Option<String> {
        Some("the Library is never deleted; remove a Media path from `media_paths`".to_owned())
    }

    /// A rule with no Tag takes its whole Kind, which is what a default does: the first Media
    /// path with one becomes that Kind's default, and every such rule goes. Media paths with a
    /// rule then come first, each group in its own order, so nothing stands above a rule that
    /// takes all its Titles for being a default.
    ///
    /// A Kind only one Media path takes, as the only one or by its rules, has it as its default.
    /// An item still without both defaults stays as it is, so the save asks for the one missing and,
    /// until then, a Title no rule takes is refused.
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
        let alone = |kind: Kind| -> Option<Value> {
            let names =
                |rule: &Value| rule.get("kind").and_then(Value::as_str) == Some(kind.as_str());
            let mut taking = (media_paths.iter())
                .filter(|media_path| media_paths.len() == 1 || rules(media_path).iter().any(names));
            let first = taking.next()?;
            taking.next().is_none().then(|| first["id"].clone())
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
            let named = match item.get(key).filter(|id| !id.is_null()) {
                Some(id) => ids().any(|listed| listed == id).then(|| id.clone()),
                None => alone(kind),
            };
            let Some(set) = named else {
                return;
            };
            let takes_kind = (media_paths.iter())
                .find(|media_path| rules(media_path).iter().any(of_kind))
                .map(|media_path| &media_path["id"]);
            defaults.push((key, takes_kind.cloned().unwrap_or(set)));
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
            download_folder: None,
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
        for (shows, rules) in [
            (json!("gone"), json!([{"kind": "show"}])),
            (json!(null), json!([])),
        ] {
            let item = json!({
                "media_paths": [
                    at("films", json!([{"kind": "film"}])),
                    at("shows", rules),
                ],
                "default_for_films": "films",
                "default_for_shows": shows,
            });
            assert_eq!(settled(item.clone()), item);
        }
    }

    #[test]
    fn the_only_media_path_of_a_kind_is_its_default() {
        let rule = |kind: &str, tags: Value| json!([{"kind": kind, "tags": tags}]);
        let anime = rule("show", json!(["anime"]));
        for (case, media_paths, films, shows) in [
            ("one path", vec![at("all", json!([]))], "all", "all"),
            (
                "one path a kind",
                vec![
                    at("tv", anime.clone()),
                    at("films", rule("film", json!([]))),
                ],
                "films",
                "tv",
            ),
        ] {
            let item = settled(json!({"media_paths": media_paths}));
            assert_eq!(item["default_for_films"], films, "{case}");
            assert_eq!(item["default_for_shows"], shows, "{case}");
        }
        let two = json!({"media_paths": [
            at("tv", anime.clone()), at("more", anime), at("films", rule("film", json!([]))),
        ]});
        assert_eq!(settled(two.clone()), two, "two take shows");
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
