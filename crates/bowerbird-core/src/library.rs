use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::{ConfigKind, ValidationError};
use crate::id::LibraryId;
use crate::storage::Storage;
use crate::text_enum;
use crate::title::Kind;

/// A destination directory tree for placed files, defined in `config/libraries/<id>.yaml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Library {
    /// Absolute path of the tree's root.
    pub path: PathBuf,
    /// The Kinds of Title it holds; `want_add` refuses any other. Default: every Kind.
    #[serde(default = "every_kind")]
    pub kinds: Vec<Kind>,
    #[serde(default)]
    pub naming: NamingScheme,
    #[serde(default)]
    pub storage: Storage,
    /// The most of its media files, in percent, one `library_scan` may find missing from
    /// disk before it asks for `confirm_gone`. Default 10.
    #[serde(default = "default_max_gone_percent")]
    pub max_gone_percent: u8,
}

fn every_kind() -> Vec<Kind> {
    Kind::ALL.to_vec()
}

fn default_max_gone_percent() -> u8 {
    10
}

impl Library {
    pub fn holds(&self, kind: Kind) -> bool {
        self.kinds.contains(&kind)
    }
}

impl ConfigKind for Library {
    const KEY: &'static str = "library";
    const FOLDER: &'static str = "libraries";
    type Id = LibraryId;

    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = self.storage.validate("storage");
        // Relative to what would depend on the working directory of whoever applied it.
        if !self.path.is_absolute() {
            errors.push(ValidationError::new("path", "must be absolute"));
        }
        if self.kinds.is_empty() {
            errors.push(ValidationError::new(
                "kinds",
                "must name a Kind; leave it out for every Kind",
            ));
        }
        if (1..self.kinds.len()).any(|i| self.kinds[..i].contains(&self.kinds[i])) {
            errors.push(ValidationError::new("kinds", "names a Kind twice"));
        }
        if self.max_gone_percent > 100 {
            errors.push(ValidationError::new("max_gone_percent", "must be 0 to 100"));
        }
        let naming = &self.naming;
        // An episode file without its number would overwrite the season's other episodes.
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

/// Where a placed file goes inside its Library: `<folder>/<file>.<extension>`. Each
/// template is text with `{token}`s; a bracket pair left empty (no year) is dropped.
/// The default is what Radarr writes, so the films already on disk follow it. An episode
/// goes to `<folder>/<season_folder>/<episode_file>.<extension>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct NamingScheme {
    pub folder: String,
    pub file: String,
    pub season_folder: String,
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
            path: "/films".into(),
            kinds: vec![Kind::Film],
            naming: NamingScheme {
                folder: folder.into(),
                file: file.into(),
                ..NamingScheme::default()
            },
            storage: Storage::default(),
            max_gone_percent: 10,
        }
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
            ("{title} {resolution}", "{title}", "naming.folder"),
            ("{title", "{title}", "naming.folder"),
            ("{title}", "title}", "naming.file"),
            ("{title}", "{year}/{title}", "naming.file"),
            ("{title}", "{year}", "naming.file"),
        ] {
            let errors = library(folder, file).validate();
            assert_eq!(errors.len(), 1, "{folder:?} {file:?}: {errors:?}");
            assert_eq!(errors[0].field, field, "{folder:?} {file:?}");
        }
    }
}
