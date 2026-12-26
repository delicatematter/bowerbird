use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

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
#[schemars(extend("x-order" = ["media_paths"]))]
pub struct Library {
    /// Where the Library lives on disk, top first.
    ///
    /// A new Title goes to the first one that takes its Kind and whose Tags it has, else to the
    /// last one that takes its Kind.
    pub media_paths: Vec<MediaPath>,
}

/// A place on disk the Library spans.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["id", "path", "download_folder", "films", "shows", "tags"]))]
pub struct MediaPath {
    /// Its name: letters, digits, `.`, `_` and `-`.
    pub id: MediaPathId,
    /// Where it is on disk, as Bowerbird sees it.
    ///
    /// Starts with `/`.
    #[schemars(example = MediaPath::EXAMPLE)]
    pub path: PathBuf,
    /// Where the download client saves this Media path's downloads.
    ///
    /// Required. As Bowerbird sees it. On the same filesystem as `path`, a placed file can share
    /// its space with the download.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(example = "/downloads/films")]
    pub download_folder: Option<PathBuf>,
    /// New films go here.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub films: bool,
    /// New shows go here.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shows: bool,
    /// Which films and shows go here, by their Tags.
    ///
    /// Each entry is one Tag, or several a Title must all have; it goes here when it matches any
    /// entry. Media paths are tried top to bottom. The last that takes films takes every film left,
    /// and the last that takes shows every show: only where it is the last for all it takes may a
    /// Media path have no Tags.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(example = [["anime"]])]
    pub tags: Vec<Vec<Tag>>,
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
    /// If none, every film, or every show.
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

    /// Its `download_folder`; `None` when empty, as an older build or a person by hand may have
    /// written it: no save takes one without.
    pub fn own_download_folder(&self) -> Option<&Path> {
        (self.download_folder.as_deref()).filter(|folder| !folder.as_os_str().is_empty())
    }

    /// Whether new Titles of `kind` go here.
    pub fn takes(&self, kind: Kind) -> bool {
        match kind {
            Kind::Film => self.films,
            Kind::Show => self.shows,
        }
    }

    /// Whether it takes only shows (`show`), or only films. False when it takes neither.
    pub fn takes_only(&self, show: bool) -> bool {
        self.films != self.shows && self.shows == show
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

    /// Where a Title of `kind` no rule takes goes: the last Media path that takes the Kind.
    pub fn default_for(&self, kind: Kind) -> Option<&MediaPathId> {
        (self.media_paths.iter())
            .rfind(|media_path| media_path.takes(kind))
            .map(|media_path| &media_path.id)
    }

    /// The Kinds whose default `id` is.
    pub fn defaults_of(&self, id: &MediaPathId) -> Vec<Kind> {
        [Kind::Film, Kind::Show]
            .into_iter()
            .filter(|kind| self.default_for(*kind) == Some(id))
            .collect()
    }

    /// The Kinds no Media path takes.
    pub fn missing_defaults(&self) -> Vec<Kind> {
        [Kind::Film, Kind::Show]
            .into_iter()
            .filter(|kind| self.default_for(*kind).is_none())
            .collect()
    }

    /// The Tags of `media_path` that take `title` in its turn, none of them where it takes every
    /// Title of the Kind. `None` for the default with no Tags: it takes only what is left.
    pub fn tags_for<'a>(&self, media_path: &'a MediaPath, title: &Title) -> Option<&'a [Tag]> {
        if !media_path.takes(title.kind) {
            return None;
        }
        if media_path.tags.is_empty() {
            return (self.default_for(title.kind) != Some(&media_path.id)).then_some(&[]);
        }
        (media_path.tags.iter())
            .find(|tags| tags.iter().all(|tag| title.tags.contains(tag)))
            .map(Vec::as_slice)
    }
}

impl ConfigKind for Library {
    const KEY: &'static str = "library";
    const FOLDER: &'static str = "library";
    type Id = LibraryId;

    /// What a scan did with files of no Title: each is a person's to import now. And the share
    /// of files gone past which a scan asked first: it asks once none is left. And each Media
    /// path's filesystem: every placement finds out by trying. The rules by Kind become one
    /// list of Tags, and the two defaults the order.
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
                rules_into_tags(path);
            }
        }
        defaults_into_order(item);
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

    /// The only Media path takes films and shows.
    fn settle(item: &mut Value) {
        let media_paths = item.get_mut("media_paths").and_then(Value::as_array_mut);
        if let Some([only]) = media_paths.map(Vec::as_mut_slice)
            && let Some(only) = only.as_object_mut()
        {
            only.insert("films".into(), json!(true));
            only.insert("shows".into(), json!(true));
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
            for (at, _) in (media_path.tags.iter().enumerate()).filter(|(_, tags)| tags.is_empty())
            {
                let field = format!("{field}.tags.{at}");
                errors.push(ValidationError::new(field, "at least one Tag"));
            }
        }
        errors
    }
}

/// An older build kept a list of Tags for each Kind, in `placement`: one list has them all, and the
/// Media path takes each Kind it had a rule for.
fn rules_into_tags(media_path: &mut serde_json::Map<String, Value>) {
    let Some(Value::Array(rules)) = media_path.remove("placement") else {
        return;
    };
    let mut tags: Vec<Value> = Vec::new();
    for rule in &rules {
        match rule.get("kind").and_then(Value::as_str) {
            Some("film") => media_path.insert("films".into(), json!(true)),
            Some("show") => media_path.insert("shows".into(), json!(true)),
            _ => None,
        };
        if let Some(own) = rule.get("tags").filter(|own| **own != json!([]))
            && !tags.contains(own)
        {
            tags.push(own.clone());
        }
    }
    if !tags.is_empty() {
        media_path.insert("tags".into(), tags.into());
    }
}

/// An older build named each Kind's default in `default_for_films` and `default_for_shows`: each
/// goes last, the films' one last of all when the shows' one also takes films. Where each takes
/// both Kinds, the films' one is the default for both. No Tag changes.
fn defaults_into_order(item: &mut serde_json::Map<String, Value>) {
    let named = [
        ("shows", item.remove("default_for_shows")),
        ("films", item.remove("default_for_films")),
    ];
    let Some(media_paths) = item.get_mut("media_paths").and_then(Value::as_array_mut) else {
        return;
    };
    let mut last: Vec<Value> = Vec::new();
    for (takes, id) in named {
        let is = |media_path: &Value| id.is_some() && media_path.get("id") == id.as_ref();
        if let Some(both) = last.iter_mut().find(|media_path| is(media_path)) {
            both[takes] = json!(true);
        } else if let Some(at) = media_paths.iter().position(is) {
            let mut media_path = media_paths.remove(at);
            media_path[takes] = json!(true);
            last.push(media_path);
        }
    }
    if last.len() == 2 && last[0].get("films") != Some(&json!(true)) {
        last.reverse();
    }
    media_paths.append(&mut last);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library() -> Library {
        Library {
            media_paths: vec![media_path("films", "/films")],
        }
    }

    #[test]
    fn media_paths_are_checked() {
        let mut bad = library();
        bad.media_paths.push(media_path("Standup", "standup"));
        bad.media_paths.push(media_path("films", "/movies"));
        bad.media_paths[0].tags.push(Vec::new());
        let errors = bad.validate();
        let fields: Vec<&str> = errors.iter().map(|e| e.field.as_str()).collect();
        assert_eq!(
            fields,
            [
                "media_paths.films.tags.0",
                "media_paths.1.id",
                "media_paths.1.path",
                "media_paths.films",
            ]
        );
        assert_eq!(errors[3].message, "taken");
    }

    fn media_path(id: &str, path: &str) -> MediaPath {
        MediaPath {
            id: MediaPathId::new(id),
            path: path.into(),
            download_folder: None,
            films: true,
            shows: false,
            tags: Vec::new(),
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

    /// A Media path as written: `takes` names its Kinds.
    fn at(id: &str, takes: &[&str], tags: &[&[&str]]) -> Value {
        let mut media_path = json!({"id": id, "path": format!("/{id}")});
        for kinds in takes {
            media_path[kinds] = json!(true);
        }
        if !tags.is_empty() {
            media_path["tags"] = json!(tags);
        }
        media_path
    }

    #[test]
    fn the_only_media_path_takes_films_and_shows_and_keeps_its_tags() {
        for tags in [&[][..], &[&["anime"][..]]] {
            for takes in [&[][..], &["shows"]] {
                let item = settled(json!({"media_paths": [at("all", takes, tags)]}));
                let both = at("all", &["films", "shows"], tags);
                assert_eq!(item, json!({"media_paths": [both]}));
            }
        }
        let two = json!({"media_paths": [at("films", &["films"], &[]), at("attic", &[], &[])]});
        assert_eq!(settled(two.clone()), two, "one of two takes what it says");
    }

    #[test]
    fn the_last_media_path_that_takes_a_kind_is_its_default() {
        let library = |media_paths: Value| -> Library {
            serde_json::from_value(json!({"media_paths": media_paths})).unwrap()
        };
        let default =
            |library: &Library, kind| (library.default_for(kind)).map(|id| id.as_str().to_owned());
        let both = library(json!([
            at("anime", &["shows"], &[&["anime"]]),
            at("media", &["films", "shows"], &[]),
            at("classics", &["films"], &[&["classics"]]),
            at("attic", &[], &[]),
        ]));
        assert_eq!(default(&both, Kind::Film).as_deref(), Some("classics"));
        assert_eq!(default(&both, Kind::Show).as_deref(), Some("media"));
        assert_eq!(both.missing_defaults(), []);
        let films = library(json!([at("films", &["films"], &[])]));
        assert_eq!(default(&films, Kind::Show), None);
        assert_eq!(films.missing_defaults(), [Kind::Show]);
    }

    /// What an older build stored: rules by Kind, and each Kind's default named beside them.
    #[test]
    fn the_rules_and_defaults_of_an_older_build_become_one_list_of_tags_and_the_order() {
        let rule = |kind: &str, tag: &str| json!({"kind": kind, "tags": [tag]});
        let of = |id: &str, rules: &[Value]| json!({"id": id, "path": format!("/{id}"), "placement": rules});
        let old_anime = || of("anime", &[rule("show", "anime")]);
        let anime = || at("anime", &["shows"], &[&["anime"]]);
        for (case, films, shows, media_paths, read) in [
            (
                "a default each",
                json!("movies"),
                json!("tv"),
                vec![of("movies", &[]), of("tv", &[]), old_anime()],
                vec![
                    anime(),
                    at("movies", &["films"], &[]),
                    at("tv", &["shows"], &[]),
                ],
            ),
            (
                "one for both, with its Tags",
                json!("media"),
                json!("media"),
                vec![of("media", &[rule("film", "classics")]), old_anime()],
                vec![anime(), at("media", &["films", "shows"], &[&["classics"]])],
            ),
            (
                "the shows' one takes films too",
                json!("movies"),
                json!("tv"),
                vec![of("movies", &[]), of("tv", &[rule("film", "kids")])],
                vec![
                    at("tv", &["films", "shows"], &[&["kids"]]),
                    at("movies", &["films"], &[]),
                ],
            ),
            (
                "one unset, one gone, and other Tags for each Kind",
                json!(null),
                json!("gone"),
                vec![of(
                    "kids",
                    &[
                        rule("film", "family"),
                        rule("show", "kids"),
                        rule("show", "family"),
                    ],
                )],
                vec![at("kids", &["films", "shows"], &[&["family"], &["kids"]])],
            ),
        ] {
            let mut item = json!({"media_paths": media_paths, "default_for_films": films, "default_for_shows": shows});
            Library::rename_old_keys(&mut item);
            assert_eq!(item, json!({"media_paths": read}), "{case}");
            Library::rename_old_keys(&mut item);
            assert_eq!(item, json!({"media_paths": read}), "{case}, read again");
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
