use bowerbird_core::plugin::UnpackLimits;
use bowerbird_core::{Percent, Size};
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What a release may ask for before it is refused. Fixed, with no key: the 16 MiB any archive may
/// unpack to, the one level of archives in archives, and which file names are taken.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["max_archive_entries", "max_unpacked_size", "max_partial_download", "max_partial_piece_size"]))]
pub struct SecuritySettings {
    /// The most files one download's archives may list.
    ///
    /// All its RAR and zip archives count together, and a file counts once, however many volumes it
    /// spans. One that would pass the limit is not unpacked, and the release is refused when that
    /// archive may hold a wanted video.
    #[schemars(range(min = 1))]
    pub max_archive_entries: u64,
    /// The most an archive may unpack to, of its own size.
    ///
    /// At 200%, an archive of 5 GB may unpack to 10 GB. One that says it holds more is not
    /// unpacked, and the release is refused when that archive may hold a wanted video. 16 MiB is
    /// always allowed.
    #[schemars(extend("minimum" = 100))]
    pub max_unpacked_size: Percent,
    /// The most to download for one partial cross-seed.
    ///
    /// For each tracker whose `cross_seeding.match` is `partial`. It counts the files that differ
    /// and the pieces that touch one.
    #[schemars(extend("minimum" = 1))]
    pub max_partial_download: Size,
    /// The largest pieces a partial cross-seed may have.
    ///
    /// The part of a held video that shares a piece with another file is not checked, and larger
    /// pieces leave more of it unchecked. Torrents size their pieces in powers of 2, so 17MB takes
    /// 16 MiB and refuses 32 MiB. A release with the very same files may have pieces of any size.
    #[schemars(extend("minimum" = 1))]
    pub max_partial_piece_size: Size,
}

impl Default for SecuritySettings {
    fn default() -> Self {
        const MB: u64 = 1_000_000;
        Self {
            max_archive_entries: 10_000,
            max_unpacked_size: Percent::whole(200),
            max_partial_download: Size::from_bytes(100 * MB),
            max_partial_piece_size: Size::from_bytes(17 * MB),
        }
    }
}

impl SecuritySettings {
    pub(crate) fn unpack(&self) -> UnpackLimits {
        UnpackLimits {
            entries: self.max_archive_entries,
            unpacked: self.max_unpacked_size,
        }
    }
}

impl SettingsSection for SecuritySettings {
    const KEY: &'static str = "security";
}
