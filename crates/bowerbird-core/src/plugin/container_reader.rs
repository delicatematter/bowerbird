use std::path::Path;
use std::time::Duration;

use futures::future::BoxFuture;

use crate::ExternalIds;
use crate::operation::OperationError;
use crate::parsed_release::Resolution;

/// Reads a video's container headers without decoding a frame.
pub trait ContainerReader: Send + Sync {
    /// `Ok(None)` for a container it does not read (AVI, TS, disc images); an error when
    /// the file claims a container it reads but is not one.
    fn read<'a>(
        &'a self,
        path: &'a Path,
    ) -> BoxFuture<'a, Result<Option<Container>, OperationError>>;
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
