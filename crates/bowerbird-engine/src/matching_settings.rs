use bowerbird_core::plugin::NameChecks;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The safety nets against taking another work's Release or file, by the stage they run at.
/// Each is on by default. Primary matching (the Tracker's id, the name, the year) has no
/// switch.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = [
    "refuse_unrelated_name", "skip_names_in_other_languages", "refuse_extras",
    "refuse_file_of_another_episode", "refuse_one_disc_of_a_set", "refuse_film_under_half_length",
    "refuse_video_without_audio", "refuse_wrong_audio_language",
    "refuse_replacement_of_other_length",
]))]
pub struct MatchingSettings {
    /// Refuses a name none of the Title's, even with its id.
    ///
    /// Compares the Release's name with the Title's names after its id agrees. A Tracker that
    /// tagged "Quill and Lantern 2018" with the id of "Nora Quill: Paper Harbor" is refused.
    pub refuse_unrelated_name: bool,
    /// Counts other names only in some languages.
    ///
    /// An alternative name or translation counts in the Title's own language, one on
    /// `engine.languages`, or English. A film named by one alone, with no id, must give its year.
    /// TMDB's Mexican Spanish name of "Nora Quill: Paper Harbor" is "Quill and Lantern", so it
    /// never names that special.
    pub skip_names_in_other_languages: bool,
    /// Refuses a Release named as extras.
    ///
    /// Reads the words after the name and year, like Extras, Bonus or Featurettes.
    /// `Dune.Part.One.2021.EXTRAS.1080p` is not the film "Dune".
    pub refuse_extras: bool,
    /// Refuses a video named as another episode or show.
    ///
    /// Reads each downloaded video's file name. A season pack holding one file named for another
    /// show is refused whole.
    pub refuse_file_of_another_episode: bool,
    /// Refuses a lone video marked as one disc.
    ///
    /// A video marked cd1 or Disc 2 must run three quarters of the listed time. One disc of a
    /// two-disc film runs about half and is refused. Disc 1 holding the whole film is placed.
    pub refuse_one_disc_of_a_set: bool,
    /// Refuses a film under half its listed time.
    ///
    /// Compares the downloaded film's running time with the listed one. "Nora Quill: Dirty
    /// Clean" is listed at 60 minutes, so a file under 30m is refused. Off, a film needs only
    /// the 20 minutes of the sample check.
    pub refuse_film_under_half_length: bool,
    /// Refuses a video with no audio, or only commentary.
    ///
    /// Reads the downloaded video's audio tracks. A film whose only track is its commentary is
    /// refused as `no_audio · 1 audio, all commentary`.
    pub refuse_video_without_audio: bool,
    /// Refuses a video heard only in languages not taken.
    ///
    /// Reads the language each audio track states. A Hungarian-only file for an English film is
    /// refused as `wrong_language · Hungarian audio · takes English`.
    pub refuse_wrong_audio_language: bool,
    /// Refuses a replacement far off in running time.
    ///
    /// Compares it with the held file and the listed time, and refuses it more than 40% off both.
    /// The 95-minute "Quill and Lantern" would replace the 60-minute "Nora Quill: Paper Harbor"
    /// and is refused.
    pub refuse_replacement_of_other_length: bool,
}

impl Default for MatchingSettings {
    fn default() -> Self {
        Self {
            refuse_unrelated_name: true,
            skip_names_in_other_languages: true,
            refuse_extras: true,
            refuse_file_of_another_episode: true,
            refuse_one_disc_of_a_set: true,
            refuse_film_under_half_length: true,
            refuse_video_without_audio: true,
            refuse_wrong_audio_language: true,
            refuse_replacement_of_other_length: true,
        }
    }
}

impl MatchingSettings {
    /// The switches a Release's name is judged by.
    pub fn names(&self) -> NameChecks {
        NameChecks {
            skip_names_in_other_languages: self.skip_names_in_other_languages,
            refuse_unrelated_name: self.refuse_unrelated_name,
            refuse_extras: self.refuse_extras,
        }
    }
}

impl SettingsSection for MatchingSettings {
    const KEY: &'static str = "matching";
}
