use bowerbird_core::plugin::NameChecks;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The safety nets against taking another work's Release or file, by the stage they run at.
/// Each is on by default. Always on, with no key: primary matching (the Tracker's id, the name,
/// the year), extras, a video named as another episode, a video with no audio, and one heard
/// only in languages not taken.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = [
    "refuse_unrelated_name", "refuse_names_in_other_languages", "refuse_one_disc_of_a_set",
    "refuse_film_under_half_length", "refuse_replacement_of_other_length",
]))]
pub struct MatchingSettings {
    /// Refuses a name none of the Title's, even with its id.
    ///
    /// Compares the Release's name with the Title's names after its id agrees. A Release of
    /// "Quill and Lantern" tagged with the id of "Nora Quill: Paper Harbor" is refused.
    pub refuse_unrelated_name: bool,
    /// Refuses a name in a language that does not count.
    ///
    /// An alternative name or translation counts in the Title's own language, one on
    /// `engine.languages`, or English. A film named by one alone, with no id, must give its year.
    /// A source may list "Quill & Lantern" as the Spanish name of "Nora Quill: Paper Harbor". It
    /// never names that English film.
    pub refuse_names_in_other_languages: bool,
    /// Refuses a lone video marked as one disc.
    ///
    /// A video marked cd1 or Disc 2 must run three quarters of the listed time. One disc of a
    /// two-disc film runs about half and is refused. Disc 1 holding the whole film is placed.
    pub refuse_one_disc_of_a_set: bool,
    /// Refuses a film under half its listed time.
    ///
    /// Compares the downloaded film's running time with the listed one. A file under 30
    /// minutes is refused for a film listed at 60. Off, a film needs only the 20 minutes of the
    /// sample check.
    pub refuse_film_under_half_length: bool,
    /// Refuses a replacement far off in running time.
    ///
    /// Compares it with the held file and the listed time, and refuses it more than 40% off both.
    /// A 95-minute "Quill and Lantern" is refused in place of the 60-minute "Nora Quill: Paper
    /// Harbor".
    pub refuse_replacement_of_other_length: bool,
}

impl Default for MatchingSettings {
    fn default() -> Self {
        Self {
            refuse_unrelated_name: true,
            refuse_names_in_other_languages: true,
            refuse_one_disc_of_a_set: true,
            refuse_film_under_half_length: true,
            refuse_replacement_of_other_length: true,
        }
    }
}

impl MatchingSettings {
    /// The switches a Release's name is judged by.
    pub fn names(&self) -> NameChecks {
        NameChecks {
            refuse_names_in_other_languages: self.refuse_names_in_other_languages,
            refuse_unrelated_name: self.refuse_unrelated_name,
        }
    }
}

impl SettingsSection for MatchingSettings {
    const KEY: &'static str = "matching";
}
