use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What happens to files on disk, beside the Library's Media paths.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["delete_files_of_removed_titles", "take_files_it_cannot_check"]))]
pub struct StorageSettings {
    /// Delete the video files when removing a film or show.
    ///
    /// Subtitles, artwork and folders stay. On by default. When off, its files stay on disk.
    pub delete_files_of_removed_titles: bool,
    /// Also take videos it cannot look inside, like ISOs.
    ///
    /// Disc images (ISO, `VIDEO_TS`, `BDMV`), WMV or FLV, judged by size alone. When off, such
    /// releases are refused.
    pub take_files_it_cannot_check: bool,
}

impl Default for StorageSettings {
    fn default() -> Self {
        Self {
            delete_files_of_removed_titles: true,
            take_files_it_cannot_check: false,
        }
    }
}

impl SettingsSection for StorageSettings {
    const KEY: &'static str = "storage";
}
