use bowerbird_core::plugin::{DownloadFile, UnpackLimits};
use bowerbird_core::{Percent, RefusalCause, Size, words};
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What a release may ask for before it is refused. Fixed, with no key: the 16 MiB any archive may
/// unpack to, the one level of archives in archives, how deep its folders go, and which file names
/// are taken.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["refuse_programs", "listed_size_tolerance", "max_archive_entries", "max_unpacked_size", "max_partial_download", "max_partial_piece_size"]))]
pub struct SecuritySettings {
    /// Refusing a torrent that holds a program.
    pub refuse_programs: RefuseProgramsSettings,
    /// How much larger than its listed size a torrent may be.
    ///
    /// At 25%, one listed as 4 GB may hold 5 GB. A larger one is refused before it is added, or
    /// for a magnet once the download client knows its files, and the next release is tried. One
    /// whose tracker lists no size, or that you picked, is not held to it.
    pub listed_size_tolerance: Percent,
    /// The most files and folders one download's archives may list.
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

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct RefuseProgramsSettings {
    /// Refuse a torrent that holds a program, such as an exe.
    ///
    /// One whose file list shows it is not downloaded. One found to hold it after the download,
    /// also inside a RAR or zip archive, is removed from the download client at once with its
    /// files, whatever its tracker's seeding rule says. A disc image (iso, img) counts as a program
    /// unless `storage.allow_unchecked_files` is on. Off, a program refuses nothing, and it is
    /// still never placed in the library.
    pub enabled: bool,
}

impl Default for RefuseProgramsSettings {
    fn default() -> Self {
        Self { enabled: true }
    }
}

impl Default for SecuritySettings {
    fn default() -> Self {
        const MB: u64 = 1_000_000;
        Self {
            refuse_programs: RefuseProgramsSettings::default(),
            // A listing in GB that counts by 1024 is 7% low, one decimal hides 5% more, and some
            // leave out samples and subtitles.
            listed_size_tolerance: Percent::whole(25),
            max_archive_entries: 10_000,
            max_unpacked_size: Percent::whole(200),
            max_partial_download: Size::from_bytes(100 * MB),
            max_partial_piece_size: Size::from_bytes(17 * MB),
        }
    }
}

impl SecuritySettings {
    pub(crate) fn unpack(&self, allow_unchecked_files: bool) -> UnpackLimits {
        UnpackLimits {
            entries: self.max_archive_entries,
            unpacked: self.max_unpacked_size,
            refuse_programs: self.refuse_programs.enabled,
            refuse_disc_images: self.refuse_programs.enabled && !allow_unchecked_files,
        }
    }

    /// The program among `files` that refuses their Release.
    pub(crate) fn refused_program(
        &self,
        files: &[DownloadFile],
        allow_unchecked_files: bool,
    ) -> Option<String> {
        if !self.refuse_programs.enabled {
            return None;
        }
        let image = |file: &&DownloadFile| bowerbird_library::is_disc_image(&file.path);
        program(files).or_else(|| {
            let image = files.iter().find(image).filter(|_| !allow_unchecked_files);
            file_name(image?)
        })
    }

    /// Why a Release listed as `listed` is refused when its torrent holds `bytes`, as it is stored.
    pub(crate) fn larger_than_listed(&self, listed: Option<u64>, bytes: u64) -> Option<String> {
        let listed = listed.filter(|listed| *listed > 0)?;
        let most = listed as f64 * (1.0 + self.listed_size_tolerance.value() / 100.0);
        (bytes as f64 > most).then(|| {
            let (listed, bytes) = (words::size(listed), words::size(bytes));
            let cause = RefusalCause::LargerThanListed.as_str();
            format!("{cause} · {listed} → {bytes}")
        })
    }
}

/// The name of the first program among `files`.
pub(crate) fn program(files: &[DownloadFile]) -> Option<String> {
    file_name((files.iter()).find(|file| bowerbird_library::is_program(&file.path))?)
}

fn file_name(file: &DownloadFile) -> Option<String> {
    Some(file.path.file_name()?.to_string_lossy().into_owned())
}

/// Why a Release that holds `program` is refused, as it is stored.
pub(crate) fn program_reason(program: &str) -> String {
    format!("{} · {program}", RefusalCause::HoldsProgram.as_str())
}

impl SettingsSection for SecuritySettings {
    const KEY: &'static str = "security";
}
