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
    "name_with_id", "alias_language", "extras", "episode_name", "one_disc", "short_film",
    "audio", "audio_language", "replace_length",
]))]
pub struct MatchingSettings {
    /// Refuses a name none of the Title's, even with its id.
    ///
    /// Compares the Release's name with the Title's names after its id agrees. A Tracker that
    /// tagged "Quill and Lantern 2018" with the id of "Nora Quill: Paper Harbor" is refused.
    pub name_with_id: bool,
    /// Counts other names only in some languages.
    ///
    /// An alternative name or translation counts in the Title's own language, one on
    /// `engine.languages`, or English. A film named by one alone, with no id, must give its year.
    /// TMDB's Mexican Spanish name of "Nora Quill: Paper Harbor" is "Quill and Lantern", so it
    /// never names that special.
    pub alias_language: bool,
    /// Refuses a Release named as extras.
    ///
    /// Reads the words after the name and year, like Extras, Bonus or Featurettes.
    /// `Dune.Part.One.2021.EXTRAS.1080p` is not the film "Dune".
    pub extras: bool,
    /// Refuses a video named as another episode or show.
    ///
    /// Reads each downloaded video's file name. A season pack holding one file named for another
    /// show is refused whole.
    pub episode_name: bool,
    /// Refuses a lone video marked as one disc.
    ///
    /// A video marked cd1 or Disc 2 must run three quarters of the listed time. One disc of a
    /// two-disc film runs about half and is refused. Disc 1 holding the whole film is placed.
    pub one_disc: bool,
    /// Refuses a film under half its listed time.
    ///
    /// Compares the downloaded film's running time with the listed one. "Nora Quill: Dirty
    /// Clean" is listed at 60 minutes, so a file under 30m is refused. Off, a film needs only
    /// the 20 minutes of the sample check.
    pub short_film: bool,
    /// Refuses a video with no audio, or only commentary.
    ///
    /// Reads the downloaded video's audio tracks. A film whose only track is its commentary is
    /// refused as `no_audio · 1 audio, all commentary`.
    pub audio: bool,
    /// Refuses a video heard only in languages not taken.
    ///
    /// Reads the language each audio track states. A Hungarian-only file for an English film is
    /// refused as `wrong_language · Hungarian audio · takes English`.
    pub audio_language: bool,
    /// Refuses a replacement far off in running time.
    ///
    /// Compares it with the held file and the listed time, and refuses it more than 40% off both.
    /// The 95-minute "Quill and Lantern" would replace the 60-minute "Nora Quill: Paper Harbor"
    /// and is refused.
    pub replace_length: bool,
}

impl Default for MatchingSettings {
    fn default() -> Self {
        let NameChecks {
            alias_language,
            name_with_id,
            extras,
        } = NameChecks::default();
        Self {
            name_with_id,
            alias_language,
            extras,
            episode_name: true,
            one_disc: true,
            short_film: true,
            audio: true,
            audio_language: true,
            replace_length: true,
        }
    }
}

impl MatchingSettings {
    /// The switches a Release's name is judged by.
    pub fn names(&self) -> NameChecks {
        NameChecks {
            alias_language: self.alias_language,
            name_with_id: self.name_with_id,
            extras: self.extras,
        }
    }
}

impl SettingsSection for MatchingSettings {
    const KEY: &'static str = "matching";
}
