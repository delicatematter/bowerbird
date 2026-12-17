use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::{ConfigKind, ValidationError, entry_field};
use crate::id::{ConfigItemId, LibraryId, MediaPathId, ProfileId};
use crate::size::Percent;
use crate::storage::Storage;
use crate::tag::Tag;
use crate::title::{Kind, Title};

/// A path in the Library, relative to its Media path, with `/` between components.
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
#[schemars(extend("x-order" = ["media_paths", "default_for_films", "default_for_shows", "auto_adopt", "adopted_profile", "adopted_follow", "max_gone"]))]
pub struct Library {
    /// Where the Library lives on disk, top first.
    ///
    /// A new Title goes to the first one with a placement rule it matches.
    pub media_paths: Vec<MediaPath>,
    /// Ask first if a scan finds over this share of files gone.
    ///
    /// Per Media path: the scan stops and asks you to confirm before removing them from the
    /// library. This guards against a disk that is not mounted. A whole percentage, at most
    /// 100%.
    #[serde(default = "default_max_gone")]
    pub max_gone: Percent,
    /// Add unknown files found on disk to the Library.
    ///
    /// When off, they wait on the Library's Unmatched tab until you say what each one is.
    #[serde(default = "default_auto_adopt")]
    pub auto_adopt: bool,
    /// The Profile for films and shows found on disk.
    ///
    /// A scan makes a Want with it for each one nobody asked for, over the files it has. If
    /// empty, they are never upgraded. A Profile already given is never replaced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adopted_profile: Option<ProfileId>,
    /// Also get new episodes of shows found on disk.
    ///
    /// Only with `adopted_profile`. When off, a show found on disk gets only the episodes it has.
    #[serde(default)]
    pub adopted_follow: bool,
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
    /// default.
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
    /// A `path` its empty field shows, and its refusal names (#2436).
    pub const EXAMPLE: &'static str = "/media/films";

    /// The first of its rules `title` matches.
    pub fn rule_for(&self, title: &Title) -> Option<&PlacementRule> {
        self.placement.iter().find(|rule| rule.matches(title))
    }
}

fn default_max_gone() -> Percent {
    Percent::whole(10)
}

/// A `library.yaml` as builds before #1213 wrote it, or a kept scan refusal before #1290,
/// `max_gone_percent: 20`, as `max_gone: 20%`. `None` without the old key, or with a value that
/// is not a number 0 or more, which Config then refuses by its key.
pub fn rewrite_max_gone_percent(item: &serde_json::Value) -> Option<serde_json::Value> {
    let mut item = item.clone();
    let map = item.as_object_mut()?;
    let percent = map
        .remove("max_gone_percent")?
        .as_f64()
        .and_then(Percent::new)?;
    map.insert("max_gone".to_owned(), percent.to_string().into());
    Some(item)
}

fn default_auto_adopt() -> bool {
    true
}

impl Library {
    /// The id of the one Library item.
    pub const ID: &'static str = "library";

    /// `max_gone` as the scan counts it; `validate` holds it whole and at most 100, so an invalid Library never loads.
    pub fn max_gone_whole(&self) -> u8 {
        self.max_gone.whole_to_100().unwrap_or(100)
    }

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

    /// The Catch-all of `kind`: the first Media path with a rule naming it and no Tag.
    pub fn catch_all(&self, kind: Kind) -> Option<&MediaPathId> {
        self.media_paths
            .iter()
            .find(|media_path| {
                media_path
                    .placement
                    .iter()
                    .any(|rule| rule.kind == kind && rule.tags.is_empty())
            })
            .map(|media_path| &media_path.id)
    }

    /// Where a new `kind` Title with no Tags, no files and no pick goes, as
    /// `media_path_choice::choose` places it: the Catch-all, else the default.
    pub fn untagged_goes_to(&self, kind: Kind) -> Option<&MediaPathId> {
        self.catch_all(kind).or_else(|| self.default_for(kind))
    }

    /// The Kinds whose untagged new Title goes to `id`.
    pub fn takes_untagged(&self, id: &MediaPathId) -> Vec<Kind> {
        [Kind::Film, Kind::Show]
            .into_iter()
            .filter(|kind| self.untagged_goes_to(*kind) == Some(id))
            .collect()
    }

    /// The Media paths that take every Title `id` would get, in order: an earlier one for each
    /// of its rules and, for each Kind it is the default of, that Kind's Catch-all wherever it
    /// stands. Empty when some Title would still go to `id`, when `id` neither has a rule nor
    /// is a default, or when it is unknown.
    ///
    /// A Title with exactly a rule's Tags matches an earlier rule only if that rule's Tags are a
    /// subset, so comparing rule with rule misses no union of earlier rules.
    pub fn covered_by(&self, id: &MediaPathId) -> Vec<MediaPathId> {
        let mut covering: Vec<&MediaPathId> = Vec::new();
        for kind in self.defaults_of(id) {
            match self.catch_all(kind) {
                Some(first) if first != id => covering.push(first),
                _ => return Vec::new(),
            }
        }
        let Some((at, own)) = self
            .media_paths
            .iter()
            .enumerate()
            .find(|(_, media_path)| media_path.id == *id)
        else {
            return Vec::new();
        };
        let earlier = &self.media_paths[..at];
        for rule in &own.placement {
            let first = earlier.iter().find(|media_path| {
                media_path.placement.iter().any(|before| {
                    before.kind == rule.kind
                        && before.tags.iter().all(|tag| rule.tags.contains(tag))
                })
            });
            let Some(first) = first else {
                return Vec::new();
            };
            covering.push(&first.id);
        }
        self.media_paths
            .iter()
            .filter(|media_path| covering.contains(&&media_path.id))
            .map(|media_path| media_path.id.clone())
            .collect()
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

    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        if self.media_paths.is_empty() {
            errors.push(ValidationError::new(
                "media_paths",
                "at least one Media path",
            ));
        }
        if self.max_gone.whole_to_100().is_none() {
            errors.push(ValidationError::new(
                "max_gone",
                "a whole percentage, at most 100%",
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
    use super::*;

    fn library() -> Library {
        Library {
            media_paths: vec![media_path("films", "/films", Kind::Film)],
            max_gone: Percent::whole(10),
            auto_adopt: true,
            adopted_profile: None,
            adopted_follow: false,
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

    #[test]
    fn max_gone_is_a_whole_percentage_to_100() {
        for (text, fine) in [
            ("0%", true),
            ("100%", true),
            ("12.5%", false),
            ("101%", false),
        ] {
            let mut checked = library();
            checked.max_gone = text.parse().unwrap();
            let fields: Vec<String> = checked.validate().into_iter().map(|e| e.field).collect();
            assert_eq!(fields.is_empty(), fine, "{text}: {fields:?}");
        }
    }

    #[test]
    fn an_older_max_gone_percent_reads_as_a_percentage() {
        let rewrite = |item| rewrite_max_gone_percent(&item);
        assert_eq!(
            rewrite(serde_json::json!({"media_paths": [], "max_gone_percent": 20})),
            Some(serde_json::json!({"media_paths": [], "max_gone": "20%"}))
        );
        assert_eq!(rewrite(serde_json::json!({"max_gone": "20%"})), None);
        assert_eq!(rewrite(serde_json::json!({"max_gone_percent": -1})), None);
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

    /// #2027: a Tag-rule Media path after the catch-alls takes nothing by rule; moved first, or
    /// after a narrower rule, it does.
    #[test]
    fn a_media_path_earlier_rules_take_everything_from_is_covered() {
        let rule = |kind, tags: &[&str]| PlacementRule {
            kind,
            tags: tags.iter().filter_map(|tag| Tag::new(tag)).collect(),
        };
        let standup = MediaPath {
            placement: vec![
                rule(Kind::Film, &["standup"]),
                rule(Kind::Show, &["standup"]),
            ],
            ..media_path("standup", "/standup", Kind::Film)
        };
        let ids = |names: &[&str]| {
            names
                .iter()
                .map(|n| MediaPathId::new(*n))
                .collect::<Vec<_>>()
        };
        let mut checked = library();
        checked
            .media_paths
            .push(media_path("shows", "/shows", Kind::Show));
        checked.media_paths.push(standup.clone());
        let covered = |library: &Library, id: &str| library.covered_by(&MediaPathId::new(id));
        assert_eq!(covered(&checked, "standup"), ids(&["films", "shows"]));
        assert_eq!(covered(&checked, "films"), ids(&[]));
        assert_eq!(covered(&checked, "shows"), ids(&[]));

        // Moved first, it takes stand-up before the catch-alls, and covers nothing itself.
        checked.media_paths.rotate_right(1);
        assert_eq!(covered(&checked, "standup"), ids(&[]));
        assert_eq!(covered(&checked, "films"), ids(&[]));

        // Only films are caught before it: its show rule still takes stand-up shows.
        let mut half = library();
        half.media_paths.push(standup.clone());
        assert_eq!(covered(&half, "standup"), ids(&[]));

        // An earlier rule needing more Tags takes only some of its Titles.
        let mut narrower = library();
        narrower.media_paths[0].placement = vec![rule(Kind::Film, &["standup", "1990s"])];
        narrower.media_paths.push(MediaPath {
            placement: vec![rule(Kind::Film, &["standup"])],
            ..standup.clone()
        });
        assert_eq!(covered(&narrower, "standup"), ids(&[]));

        // No rules: it takes only picks and what it holds, which nothing earlier takes.
        let mut bare = library();
        bare.media_paths.push(MediaPath {
            placement: Vec::new(),
            ..standup
        });
        assert_eq!(covered(&bare, "standup"), ids(&[]));

        // A default counts only once both defaults are set (#2144).
        checked.media_paths.rotate_left(1);
        checked.default_for_films = Some(MediaPathId::new("standup"));
        assert_eq!(covered(&checked, "standup"), ids(&["films", "shows"]));
        checked.default_for_shows = Some(MediaPathId::new("shows"));
        // #2205: every film goes to the films Catch-all, so its default takes none.
        assert_eq!(covered(&checked, "standup"), ids(&["films", "shows"]));
        // A default no Catch-all takes first still takes what no rule takes.
        checked.media_paths[0].placement = vec![rule(Kind::Film, &["1990s"])];
        assert_eq!(covered(&checked, "standup"), ids(&[]));
        // A Catch-all after the default takes its Kind first too.
        let mut later = library();
        later.media_paths[0].placement = vec![rule(Kind::Film, &["standup"])];
        later
            .media_paths
            .push(media_path("all", "/all", Kind::Film));
        later.default_for_films = Some(MediaPathId::new("films"));
        later.default_for_shows = Some(MediaPathId::new("films"));
        assert_eq!(covered(&later, "films"), ids(&[]));
        later.media_paths[1].placement.push(rule(Kind::Show, &[]));
        assert_eq!(covered(&later, "films"), ids(&[]));
        later.media_paths[0].placement.clear();
        assert_eq!(covered(&later, "films"), ids(&["all"]));
    }

    /// #2205: the summary's "Films →" and "Shows →" are where `choose` puts an untagged Title.
    #[test]
    fn an_untagged_title_goes_to_the_catch_all_else_the_default() {
        let mut checked = library();
        checked.media_paths[0].placement = vec![PlacementRule {
            kind: Kind::Film,
            tags: vec![Tag::new("standup").unwrap()],
        }];
        checked
            .media_paths
            .push(media_path("series", "/series", Kind::Show));
        checked.default_for_films = Some(MediaPathId::new("films"));
        checked.default_for_shows = Some(MediaPathId::new("films"));
        let goes =
            |library: &Library, kind| library.untagged_goes_to(kind).map(ToString::to_string);
        assert_eq!(goes(&checked, Kind::Film).as_deref(), Some("films"));
        assert_eq!(goes(&checked, Kind::Show).as_deref(), Some("series"));
        assert_eq!(
            checked.takes_untagged(&MediaPathId::new("films")),
            [Kind::Film]
        );
        assert_eq!(
            checked.takes_untagged(&MediaPathId::new("series")),
            [Kind::Show]
        );
        checked.default_for_shows = None;
        assert_eq!(goes(&checked, Kind::Film), None);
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
            removed: false,
            needs_pick: false,
            tags: tags.iter().filter_map(|tag| Tag::new(tag)).collect(),
            show_type: None,
            status: None,
            namesakes: None,
            genre: None,
            rating: None,
        };
        assert!(rule.matches(&title(Kind::Show, &["show", "anime"])));
        assert!(!rule.matches(&title(Kind::Film, &["anime"])));
        assert!(!rule.matches(&title(Kind::Show, &["show"])));
    }
}
