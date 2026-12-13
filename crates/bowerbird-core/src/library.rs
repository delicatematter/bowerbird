use std::collections::BTreeMap;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::{ConfigKind, ValidationError};
use crate::id::{ConfigItemId, LibraryId, ProfileId, RootId};
use crate::storage::Storage;
use crate::tag::Tag;
use crate::text_enum;

/// The one Library: the Roots it spans, what each holds, and how placed files are named. Its file is `config/library/library.yaml`; an item
/// under any other id is refused.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Library {
    /// The Roots, places on disk the Library spans, by id: where each is, what it holds and how
    /// files get there.
    pub roots: BTreeMap<RootId, Root>,
    /// The Root a Title goes to when no Root holds one of its Tags.
    pub default_root: RootId,
    /// How Bowerbird names the folders and files it places, with the tokens `{title}`, `{year}`,
    /// `{quality}`, `{edition}`, `{season}` and `{number}`. A Title that already has a folder gets
    /// its next files there.
    #[serde(default)]
    pub naming: NamingScheme,
    /// The most of a Root's media files one Library scan may find missing from disk before it stops
    /// and asks to confirm they are gone.
    #[serde(default = "default_max_gone_percent")]
    pub max_gone_percent: u8,
    /// Whether a Library scan adopts files it does not know. Off: they are listed as unmatched, and
    /// only a scan asked to adopt them does.
    #[serde(default = "default_auto_import")]
    pub auto_import: bool,
    /// The Profile a scan gives a Title the Library holds that has none, so its files are upgraded
    /// as a Want's would be. Unset: such Titles are never upgraded. A Profile a person, a Want or
    /// an Import gave is never replaced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adopted_profile: Option<ProfileId>,
    /// Whether a show given `adopted_profile` follows: its newly announced episodes are wanted too.
    #[serde(default)]
    pub adopted_follow: bool,
}

/// A place on disk the Library spans.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Root {
    /// Where this Root is on disk, as Bowerbird sees it. An absolute path.
    pub path: PathBuf,
    /// How files are put in this Root.
    #[serde(default)]
    pub storage: Storage,
    /// The Tag of the Titles placed here: `film`, `show`, or a narrower one such as `standup`. No
    /// two Roots hold one Tag. Unset: nothing in particular.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holds: Option<Tag>,
}

fn default_max_gone_percent() -> u8 {
    10
}

fn default_auto_import() -> bool {
    true
}

impl Library {
    /// The id of the one Library item.
    pub const ID: &'static str = "library";

    /// The one Library among the loaded items.
    pub fn of(items: &BTreeMap<LibraryId, Library>) -> Option<&Library> {
        items.get(&LibraryId::new(Self::ID))
    }

    pub fn root(&self, id: &RootId) -> Option<&Root> {
        self.roots.get(id)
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
        if self.roots.is_empty() {
            errors.push(ValidationError::new("roots", "must name at least one Root"));
        }
        for (id, root) in &self.roots {
            let field = format!("roots.{id}");
            if let Err(message) = ConfigItemId::try_new(id.as_str()) {
                errors.push(ValidationError::new(field.clone(), message));
            }
            errors.extend(root.storage.validate(&format!("{field}.storage")));
            // Relative to what would depend on the working directory of whoever applied it.
            if !root.path.is_absolute() {
                errors.push(ValidationError::new(
                    format!("{field}.path"),
                    "must be absolute",
                ));
            }
        }
        // Two Roots holding one Tag would leave a Title's place to their names' order.
        let mut holders: BTreeMap<&Tag, &RootId> = BTreeMap::new();
        for (id, root) in &self.roots {
            let Some(tag) = &root.holds else { continue };
            match holders.get(tag) {
                Some(first) => errors.push(ValidationError::new(
                    format!("roots.{id}.holds"),
                    format!("taken by {first}"),
                )),
                None => {
                    holders.insert(tag, id);
                }
            }
        }
        if !self.roots.is_empty() && !self.roots.contains_key(&self.default_root) {
            errors.push(ValidationError::new(
                "default_root",
                format!("no Root named {}", self.default_root),
            ));
        }
        if self.adopted_follow && self.adopted_profile.is_none() {
            errors.push(ValidationError::new(
                "adopted_follow",
                "following fetches new episodes, which needs adopted_profile",
            ));
        }
        if self.max_gone_percent > 100 {
            errors.push(ValidationError::new("max_gone_percent", "must be 0 to 100"));
        }
        let naming = &self.naming;
        // An episode file without its number would overwrite the season's other episodes.
        // A folder Bowerbird creates is `Title (Year)`, always with the year (#159 8.11).
        if !naming.folder.contains("{year}") {
            errors.push(ValidationError::new("naming.folder", "must contain {year}"));
        }
        let templates = [
            ("naming.folder", &naming.folder, "{title}"),
            ("naming.file", &naming.file, "{title}"),
            ("naming.season_folder", &naming.season_folder, ""),
            ("naming.episode_file", &naming.episode_file, "{number}"),
        ];
        for (field, template, required) in templates {
            if let Err(message) = NamingScheme::segments(template) {
                errors.push(ValidationError::new(field, message));
            } else if template.contains(['/', '\\']) {
                errors.push(ValidationError::new(
                    field,
                    "must not contain a path separator",
                ));
            } else if !template.contains(required) {
                errors.push(ValidationError::new(
                    field,
                    format!("must contain {required}"),
                ));
            }
        }
        // Without a season, S01E01 and S02E01 would land on one path.
        if !naming.season_folder.contains("{season}") && !naming.episode_file.contains("{season}") {
            errors.push(ValidationError::new(
                "naming.episode_file",
                "must contain {season}, or naming.season_folder must",
            ));
        }
        errors
    }
}

/// Where a placed file goes inside its Root: `<folder>/<file>.<extension>`. Each
/// template is text with `{token}`s; a bracket pair left empty (no year) is dropped.
/// The default is what Radarr writes, so the films already on disk follow it. An episode
/// goes to `<folder>/<season_folder>/<episode_file>.<extension>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct NamingScheme {
    /// A film's or show's folder in its Root. Must hold `{title}` and `{year}`.
    pub folder: String,
    /// A film's file name, before its extension. Must hold `{title}`.
    pub file: String,
    /// A season's folder inside its show's folder.
    pub season_folder: String,
    /// An episode's file name, before its extension. Must hold `{number}`, and `{season}` unless
    /// the season folder does.
    pub episode_file: String,
}

impl Default for NamingScheme {
    fn default() -> Self {
        Self {
            folder: "{title} ({year})".into(),
            file: "{title} ({year}) [{quality}]".into(),
            season_folder: "Season {season}".into(),
            episode_file: "{title} - S{season}E{number} [{quality}]".into(),
        }
    }
}

text_enum! {
    pub enum NamingToken ("naming token") {
        Title = "title",
        Year = "year",
        /// Radarr's spelling, e.g. `Bluray-1080p`, so the Parser reads it back.
        Quality = "quality",
        Edition = "edition",
        /// The Part's season and number, two digits at least: `S{season}E{number}` is
        /// `S01E05`. Empty for a film.
        Season = "season",
        Number = "number",
    }
}

/// A piece of a naming template.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Segment<'a> {
    Text(&'a str),
    Token(NamingToken),
}

impl NamingScheme {
    /// Splits a template into text and tokens; the error names the bad token or brace.
    pub fn segments(template: &str) -> Result<Vec<Segment<'_>>, String> {
        let mut segments = Vec::new();
        let mut rest = template;
        while let Some(open) = rest.find(['{', '}']) {
            if rest[open..].starts_with('}') {
                return Err("a '}' without its '{'".into());
            }
            if open > 0 {
                segments.push(Segment::Text(&rest[..open]));
            }
            let after = &rest[open + 1..];
            let close = after.find('}').ok_or("a '{' without its '}'")?;
            let name = &after[..close];
            let token: NamingToken = name.parse().map_err(|_| {
                let known: Vec<&str> = NamingToken::ALL.iter().map(|t| t.as_str()).collect();
                format!("unknown token {{{name}}}; known: {}", known.join(", "))
            })?;
            segments.push(Segment::Token(token));
            rest = &after[close + 1..];
        }
        if !rest.is_empty() {
            segments.push(Segment::Text(rest));
        }
        Ok(segments)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library(folder: &str, file: &str) -> Library {
        Library {
            roots: BTreeMap::from([(
                RootId::new("films"),
                Root {
                    path: "/films".into(),
                    storage: Storage::default(),
                    holds: Tag::new("film"),
                },
            )]),
            default_root: RootId::new("films"),
            naming: NamingScheme {
                folder: folder.into(),
                file: file.into(),
                ..NamingScheme::default()
            },
            max_gone_percent: 10,
            auto_import: true,
            adopted_profile: None,
            adopted_follow: false,
        }
    }

    #[test]
    fn roots_are_checked() {
        let mut bad = library("{title} ({year})", "{title}");
        bad.default_root = RootId::new("shows");
        bad.roots.insert(
            RootId::new("Standup"),
            Root {
                path: "standup".into(),
                storage: Storage::default(),
                holds: None,
            },
        );
        bad.roots.insert(
            RootId::new("movies"),
            Root {
                path: "/movies".into(),
                storage: Storage::default(),
                holds: Tag::new("film"),
            },
        );
        let errors = bad.validate();
        let fields: Vec<&str> = errors.iter().map(|e| e.field.as_str()).collect();
        assert_eq!(
            fields,
            [
                "roots.Standup",
                "roots.Standup.path",
                "roots.movies.holds",
                "default_root"
            ]
        );
        assert_eq!(errors[2].message, "taken by films");
    }

    #[test]
    fn the_default_is_valid_and_parses() {
        let default = NamingScheme::default();
        assert_eq!(
            library(&default.folder, &default.file).validate(),
            Vec::new()
        );
        let mut numberless = library(&default.folder, &default.file);
        numberless.naming.episode_file = "{title} - S{season}".into();
        let fields: Vec<String> = numberless.validate().into_iter().map(|e| e.field).collect();
        assert_eq!(fields, ["naming.episode_file"]);
        let mut seasonless = library(&default.folder, &default.file);
        seasonless.naming.season_folder = "Episodes".into();
        seasonless.naming.episode_file = "{title} E{number}".into();
        let fields: Vec<String> = seasonless.validate().into_iter().map(|e| e.field).collect();
        assert_eq!(fields, ["naming.episode_file"]);
        let segments = NamingScheme::segments("{title} ({year})").unwrap();
        assert_eq!(
            segments,
            vec![
                Segment::Token(NamingToken::Title),
                Segment::Text(" ("),
                Segment::Token(NamingToken::Year),
                Segment::Text(")"),
            ]
        );
    }

    #[test]
    fn bad_templates_are_refused() {
        for (folder, file, field) in [
            ("{title} ({year}) {resolution}", "{title}", "naming.folder"),
            ("{title ({year})", "{title}", "naming.folder"),
            ("{title}", "{title}", "naming.folder"),
            ("{title} ({year})", "title}", "naming.file"),
            ("{title} ({year})", "{year}/{title}", "naming.file"),
            ("{title} ({year})", "{year}", "naming.file"),
        ] {
            let errors = library(folder, file).validate();
            assert_eq!(errors.len(), 1, "{folder:?} {file:?}: {errors:?}");
            assert_eq!(errors[0].field, field, "{folder:?} {file:?}");
        }
    }
}
