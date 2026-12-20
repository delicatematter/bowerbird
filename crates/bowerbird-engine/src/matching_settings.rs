use bowerbird_core::plugin::NameChecks;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The safety nets against taking another work's Release or file. Each is on by default.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["alias_language", "name_with_id", "replace_length", "audio"]))]
pub struct MatchingSettings {
    /// Other names count by language.
    ///
    /// An alternative title or translation counts only in the film's or show's own language,
    /// one on `engine.languages`, or English. A film matched by one alone, with no Tracker
    /// id, needs its year. When off, every alternative title counts in every language.
    pub alias_language: bool,
    /// Read a Release's name even when its id agrees.
    ///
    /// A release whose name is none of the title's names is refused, whatever its id. When
    /// off, an agreeing id takes the release by itself.
    pub name_with_id: bool,
    /// Refuse a download far off the held file's length.
    ///
    /// Refused when it runs more than 40% off the held file and also more than 40% off the
    /// listed time.
    pub replace_length: bool,
    /// Refuse a download with no audio, or only commentary.
    pub audio: bool,
}

impl Default for MatchingSettings {
    fn default() -> Self {
        let NameChecks {
            alias_language,
            name_with_id,
        } = NameChecks::default();
        Self {
            alias_language,
            name_with_id,
            replace_length: true,
            audio: true,
        }
    }
}

impl MatchingSettings {
    /// The switches `title_match` reads.
    pub fn names(&self) -> NameChecks {
        NameChecks {
            alias_language: self.alias_language,
            name_with_id: self.name_with_id,
        }
    }
}

impl SettingsSection for MatchingSettings {
    const KEY: &'static str = "matching";
}
