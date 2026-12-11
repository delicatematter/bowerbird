use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::{ConfigKind, ValidationError};
use crate::id::LibraryId;
use crate::storage::Storage;
use crate::text_enum;

/// A destination directory tree for placed files, defined in `config/libraries/<id>.yaml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Library {
    /// Absolute path of the tree's root.
    pub path: PathBuf,
    #[serde(default)]
    pub naming: NamingScheme,
    #[serde(default)]
    pub storage: Storage,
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
        let templates = [
            ("naming.folder", &self.naming.folder),
            ("naming.file", &self.naming.file),
        ];
        for (field, template) in templates {
            if let Err(message) = NamingScheme::segments(template) {
                errors.push(ValidationError::new(field, message));
            } else if template.contains(['/', '\\']) {
                errors.push(ValidationError::new(
                    field,
                    "must not contain a path separator",
                ));
            } else if !template.contains("{title}") {
                errors.push(ValidationError::new(field, "must contain {title}"));
            }
        }
        errors
    }
}

/// Where a placed file goes inside its Library: `<folder>/<file>.<extension>`. Each
/// template is text with `{token}`s; a bracket pair left empty (no year) is dropped.
/// The default is what Radarr writes, so the films already on disk follow it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NamingScheme {
    pub folder: String,
    pub file: String,
}

impl Default for NamingScheme {
    fn default() -> Self {
        Self {
            folder: "{title} ({year})".into(),
            file: "{title} ({year}) [{quality}]".into(),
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
            naming: NamingScheme {
                folder: folder.into(),
                file: file.into(),
            },
            storage: Storage::default(),
        }
    }

    #[test]
    fn the_default_is_valid_and_parses() {
        let default = NamingScheme::default();
        assert_eq!(
            library(&default.folder, &default.file).validate(),
            Vec::new()
        );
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
