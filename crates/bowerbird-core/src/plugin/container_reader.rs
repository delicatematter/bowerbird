use std::path::Path;
use std::time::Duration;

use futures::future::BoxFuture;

use crate::ExternalIds;
use crate::parsed_release::Resolution;
use crate::text_enum;

text_enum! {
    /// Why Bowerbird did not read a media file's container: one it does not read, or a file
    /// named as one it reads that it could not (a [`ReadFailure`]).
    pub enum Unchecked ("unchecked reason") {
        /// A disc image or a file of a disc folder (ISO, IMG, VOB, `VIDEO_TS`, `BDMV`).
        Disc = "disc",
        /// A container Bowerbird does not read: MPEG-TS, M2TS, WMV, FLV, MPEG-PS, …
        Container = "container",
        /// Opening or reading the file failed. A scan tries again.
        CannotOpen = "cannot_open",
        /// Its headers do not parse as the container its name claims.
        Unreadable = "unreadable",
    }
}

/// Why a file named as a container Bowerbird reads could not be read; `why` is only ever
/// `cannot_open` or `unreadable`, as its two constructors give.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct ReadFailure {
    pub why: Unchecked,
    pub message: String,
}

impl ReadFailure {
    pub fn cannot_open(message: impl Into<String>) -> Self {
        Self::new(Unchecked::CannotOpen, message)
    }

    pub fn unreadable(message: impl Into<String>) -> Self {
        Self::new(Unchecked::Unreadable, message)
    }

    fn new(why: Unchecked, message: impl Into<String>) -> Self {
        Self {
            why,
            message: message.into(),
        }
    }
}

/// Matroska, MP4 and AVI.
const READ: &[&str] = &["mkv", "mk3d", "webm", "mp4", "m4v", "mov", "avi", "divx"];

const DISC_IMAGES: &[&str] = &["iso", "img", "vob"];

/// Why the container at `path` cannot be read, by its name alone; `None` when it can. A
/// file anywhere under a `VIDEO_TS` or `BDMV` folder is part of a disc, whatever its
/// extension.
pub fn unchecked(path: &Path) -> Option<Unchecked> {
    let in_disc_folder = path.components().any(|component| {
        let name = component.as_os_str().to_string_lossy();
        name.eq_ignore_ascii_case("VIDEO_TS") || name.eq_ignore_ascii_case("BDMV")
    });
    let extension = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if in_disc_folder || DISC_IMAGES.contains(&extension.as_str()) {
        Some(Unchecked::Disc)
    } else if READ.contains(&extension.as_str()) {
        None
    } else {
        Some(Unchecked::Container)
    }
}

/// Reads a video's container headers without decoding a frame.
pub trait ContainerReader: Send + Sync {
    /// `Ok(None)` for a container it does not read ([`unchecked`] says why).
    fn read<'a>(&'a self, path: &'a Path) -> BoxFuture<'a, Result<Option<Container>, ReadFailure>>;
}

/// What a video's headers say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Container {
    /// `None` when the headers do not say.
    pub duration: Option<Duration>,
    /// The first video track's picture size, `None` without a video track.
    pub picture: Option<Picture>,
    /// The title written into the file (Matroska's segment title or `TITLE` tag, MP4's
    /// `©nam`): a name a person or tagger chose, or often a release name.
    pub title: Option<String>,
    /// From a release-date tag (`DATE_RELEASED`, MP4's `©day`).
    pub year: Option<u16>,
    /// IMDb and TMDB ids the file carries in its tags.
    pub ids: ExternalIds,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
}

impl Picture {
    /// By width first: a 1920x800 scope film is 1080p. Below 480p is still 480p.
    pub fn resolution(self) -> Resolution {
        let Self { width, height } = self;
        if width >= 3200 || height >= 1800 {
            Resolution::P2160
        } else if width >= 1700 || height >= 1000 {
            Resolution::P1080
        } else if width >= 1100 || height >= 700 {
            Resolution::P720
        } else if height >= 540 {
            Resolution::P576
        } else {
            Resolution::P480
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchecked_by_name() {
        let cases = [
            ("Dune (2021)/Dune.mkv", None),
            ("dune.AVI", None),
            ("dune.ts", Some(Unchecked::Container)),
            ("dune.m2ts", Some(Unchecked::Container)),
            ("Dune/BDMV/STREAM/00001.m2ts", Some(Unchecked::Disc)),
            ("Dune/video_ts/VTS_01_1.VOB", Some(Unchecked::Disc)),
            ("Dune.2021.iso", Some(Unchecked::Disc)),
            ("dune.wmv", Some(Unchecked::Container)),
            ("dune", Some(Unchecked::Container)),
        ];
        for (path, want) in cases {
            assert_eq!(unchecked(Path::new(path)), want, "{path}");
        }
    }

    #[test]
    fn resolution_from_picture_size() {
        let cases = [
            (3840, 2160, Resolution::P2160),
            (3840, 1600, Resolution::P2160),
            (1920, 1080, Resolution::P1080),
            (1920, 800, Resolution::P1080),
            (1440, 1080, Resolution::P1080),
            (1280, 720, Resolution::P720),
            (1280, 534, Resolution::P720),
            (720, 576, Resolution::P576),
            (720, 480, Resolution::P480),
            (640, 360, Resolution::P480),
        ];
        for (width, height, want) in cases {
            assert_eq!(
                Picture { width, height }.resolution(),
                want,
                "{width}x{height}"
            );
        }
    }
}
