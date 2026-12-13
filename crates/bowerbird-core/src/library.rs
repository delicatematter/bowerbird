use std::collections::BTreeMap;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::{ConfigKind, ValidationError};
use crate::id::{ConfigItemId, LibraryId, MediaPathId, ProfileId};
use crate::storage::Storage;
use crate::tag::Tag;
use crate::text_enum;

/// The one Library: the Media paths it spans, what each holds, and how placed files are named. Its file is `config/library/library.yaml`; an item
/// under any other id is refused.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Library {
    /// The Media paths, places on disk the Library spans, by id: where each is, what it holds and how
    /// files get there.
    pub media_paths: BTreeMap<MediaPathId, MediaPath>,
    /// The Media path a film or show goes to when no Media path's `holds` matches one of its Tags.
    pub default_media_path: MediaPathId,
    /// How Bowerbird names the folders and files it places, with the tokens `{title}`, `{year}`,
    /// `{quality}`, `{edition}`, `{season}` and `{number}`. A Title that already has a folder gets
    /// its next files there.
    #[serde(default)]
    pub naming: NamingScheme,
    /// If one library scan finds more than this percent of a Media path's files missing, it stops
    /// and asks you to confirm before removing them from the library. This guards against a disk
    /// that is not mounted.
    #[serde(default = "default_max_gone_percent")]
    #[schemars(range(max = 100))]
    pub max_gone_percent: u8,
    /// When on, a library scan adds files it does not know yet to the library. When off, they wait
    /// under On disk as Unrecognised until you pick what each one is.
    #[serde(default = "default_auto_adopt")]
    pub auto_adopt: bool,
    /// The Profile a library scan gives each film or show it finds without one, so Bowerbird
    /// upgrades its files as it would for a Want. If empty, they are never upgraded; a Profile
    /// already given is never replaced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adopted_profile: Option<ProfileId>,
    /// When on, a show that a library scan gives `adopted_profile` also gets each new episode as it
    /// is announced. When off, only the episodes already there are upgraded.
    #[serde(default)]
    pub adopted_follow: bool,
}

/// A place on disk the Library spans.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MediaPath {
    /// Where this Media path is on disk as Bowerbird sees it, starting with `/`.
    pub path: PathBuf,
    /// How files are put in this Media path.
    #[serde(default)]
    pub storage: Storage,
    /// The Tag of the Titles placed here: `film`, `show`, or a narrower one such as `standup`. No
    /// two Media paths hold one Tag. If empty, nothing in particular.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holds: Option<Tag>,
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
        self.media_paths.get(id)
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
        for (id, media_path) in &self.media_paths {
            let field = format!("media_paths.{id}");
            if let Err(message) = ConfigItemId::try_new(id.as_str()) {
                errors.push(ValidationError::new(field.clone(), message));
            }
            // Relative to what would depend on the working directory of whoever applied it.
            if !media_path.path.is_absolute() {
                errors.push(ValidationError::new(
                    format!("{field}.path"),
                    "must be absolute",
                ));
            }
        }
        // Two Media paths holding one Tag would leave a Title's place to their names' order.
        let mut holders: BTreeMap<&Tag, &MediaPathId> = BTreeMap::new();
        for (id, media_path) in &self.media_paths {
            let Some(tag) = &media_path.holds else {
                continue;
            };
            match holders.get(tag) {
                Some(first) => errors.push(ValidationError::new(
                    format!("media_paths.{id}.holds"),
                    format!("taken by {first}"),
                )),
                None => {
                    holders.insert(tag, id);
                }
            }
        }
        if !self.media_paths.is_empty() && !self.media_paths.contains_key(&self.default_media_path)
        {
            errors.push(ValidationError::new(
                "default_media_path",
                format!("no Media path named {}", self.default_media_path),
            ));
        }
        if self.adopted_follow && self.adopted_profile.is_none() {
            errors.push(ValidationError::new(
                "adopted_follow",
                "following fetches new episodes, which needs adopted_profile",
            ));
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

/// Where a placed file goes inside its Media path: `<folder>/<file>.<extension>`. Each
/// template is text with `{token}`s; a bracket pair left empty (no year) is dropped.
/// The default is what Radarr writes, so the films already on disk follow it. An episode
/// goes to `<folder>/<season_folder>/<episode_file>.<extension>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct NamingScheme {
    /// A film's or show's folder in its Media path. Must hold `{title}` and `{year}`.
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
            media_paths: BTreeMap::from([(
                MediaPathId::new("films"),
                MediaPath {
                    path: "/films".into(),
                    storage: Storage::default(),
                    holds: Tag::new("film"),
                },
            )]),
            default_media_path: MediaPathId::new("films"),
            naming: NamingScheme {
                folder: folder.into(),
                file: file.into(),
                ..NamingScheme::default()
            },
            max_gone_percent: 10,
            auto_adopt: true,
            adopted_profile: None,
            adopted_follow: false,
        }
    }

    #[test]
    fn media_paths_are_checked() {
        let mut bad = library("{title} ({year})", "{title}");
        bad.default_media_path = MediaPathId::new("shows");
        bad.media_paths.insert(
            MediaPathId::new("Standup"),
            MediaPath {
                path: "standup".into(),
                storage: Storage::default(),
                holds: None,
            },
        );
        bad.media_paths.insert(
            MediaPathId::new("movies"),
            MediaPath {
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
                "media_paths.Standup",
                "media_paths.Standup.path",
                "media_paths.movies.holds",
                "default_media_path"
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
