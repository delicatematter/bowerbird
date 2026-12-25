use bowerbird_core::ValidationError;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::name_format::{NameFault, NameKind};

/// The names of the folders Bowerbird makes and the files it places. Values stand in braces; one
/// that is missing goes with the brackets around it. What is in the Library keeps its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = [
    "film_folder", "film_file", "show_folder", "season_folder", "specials_folder", "episode_file",
]))]
pub struct NamingSettings {
    /// A new film's folder.
    ///
    /// Starts with `{title} ({year})`. After it: `{id}` as `[tmdbid-1]`, `{plex_id}` as `{tmdb-1}`.
    #[schemars(example = "{title} ({year}) {id}")]
    pub film_folder: String,
    /// A film's file, without its extension.
    ///
    /// Starts with `{title}` and `{year}`. Also `{quality}` `{hdr}` `{codec}` `{audio}`
    /// `{edition}` `{plex_edition}` `{group}` `{revision}` `{id}` `{plex_id}`.
    #[schemars(example = "{title} ({year}) {plex_edition} [{quality}][{hdr}]")]
    pub film_file: String,
    /// A new show's folder.
    ///
    /// As `film_folder`; the id is TheTVDB's.
    #[schemars(example = "{title} ({year}) {id}")]
    pub show_folder: String,
    /// A season's folder.
    ///
    /// `{season}` is `01`, `{season_short}` is `1`. A form a scan reads: `Season 01`, `Series 1`
    /// or `S01`.
    #[schemars(example = "Season {season_short}")]
    pub season_folder: String,
    /// The folder of season 0.
    ///
    /// A form a scan reads: `Season 00`, `S00` or `Specials`.
    #[schemars(example = &"Specials")]
    pub specials_folder: String,
    /// An episode's file, without its extension.
    ///
    /// Holds `S{season}E{episode}` or `{season_short}x{episode}`. Also `{title}` `{year}`
    /// `{episode_name}` `{air_date}` `{absolute}` `{quality}` `{hdr}` `{codec}` `{audio}`
    /// `{group}` `{revision}` `{id}` `{plex_id}`.
    #[schemars(example = "{title} - S{season}E{episode} - {episode_name} [{quality}][{hdr}]")]
    pub episode_file: String,
}

impl Default for NamingSettings {
    fn default() -> Self {
        Self {
            film_folder: "{title} ({year})".to_owned(),
            film_file: "{title} ({year}) [{quality}][{hdr}]".to_owned(),
            show_folder: "{title} ({year})".to_owned(),
            season_folder: "Season {season}".to_owned(),
            specials_folder: "Season 00".to_owned(),
            episode_file: "{title} - S{season}E{episode} [{quality}][{hdr}]".to_owned(),
        }
    }
}

impl NamingSettings {
    pub fn format(&self, kind: NameKind) -> &str {
        match kind {
            NameKind::FilmFolder => &self.film_folder,
            NameKind::FilmFile => &self.film_file,
            NameKind::ShowFolder => &self.show_folder,
            NameKind::SeasonFolder => &self.season_folder,
            NameKind::SpecialsFolder => &self.specials_folder,
            NameKind::EpisodeFile => &self.episode_file,
        }
    }
}

/// What a save says of a refused format.
fn refusal(kind: NameKind, fault: NameFault) -> &'static str {
    match fault {
        NameFault::NoTitleYear if kind == NameKind::FilmFile => {
            "start it with `{title}` and `{year}`"
        }
        NameFault::NoTitleYear => {
            "start it with `{title} ({year})`; only `{id}` or `{plex_id}` can follow"
        }
        NameFault::NoEpisode => {
            "it needs `S{season}E{episode}` or `{season_short}x{episode}`, with spaces, dots or \
             dashes around it"
        }
        NameFault::NoSeason if kind == NameKind::SpecialsFolder => {
            "write it as `Season 00`, `S00` or `Specials`"
        }
        NameFault::NoSeason => "write it as `Season {season}`, `Series {season}` or `S{season}`",
        NameFault::Value => "a value in braces is not one this name has",
        NameFault::Character => r#"it cannot hold any of / \ : * ? " < > |"#,
    }
}

impl SettingsSection for NamingSettings {
    const KEY: &'static str = "naming";

    fn validate(&self) -> Vec<ValidationError> {
        (NameKind::ALL.iter())
            .filter_map(|&kind| {
                let fault = kind.check(self.format(kind)).err()?;
                let field = format!("{}.{}", Self::KEY, kind.as_str());
                Some(ValidationError::new(field, refusal(kind, fault)))
            })
            .collect()
    }
}
