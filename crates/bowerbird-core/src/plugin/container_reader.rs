use std::path::Path;
use std::time::Duration;

use futures::future::BoxFuture;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::parsed_release::{Audio, Codec, Hdr, Resolution};
use crate::size::Size;
use crate::text_enum;
use crate::{ExternalIds, Language};

text_enum! {
    /// Why Bowerbird did not read a media file's container: one it does not read, or a file
    /// named as one it reads that it could not (a [`ReadFailure`]).
    pub enum Unchecked ("unchecked reason") {
        /// A disc image or a file of a disc folder (ISO, IMG, VOB, `VIDEO_TS`, `BDMV`).
        Disc = "disc",
        /// A container Bowerbird does not read: WMV, FLV, MPEG-PS, …
        Container = "container",
        /// Opening or reading the file failed. A scan tries again.
        CannotOpen = "cannot_open",
        /// Its headers do not parse as the container its name claims. A scan tries again.
        Unreadable = "unreadable",
        /// 0 bytes.
        Empty = "empty",
        /// Its container says the file is larger than it is: a download that never finished.
        CutShort = "cut_short",
    }
}

/// Why a file named as a container Bowerbird reads could not be read; `why` is only ever
/// one its constructors give.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct ReadFailure {
    pub why: Unchecked,
    pub message: String,
    /// For `cut_short`: the size its container says the whole file is.
    pub declared_bytes: Option<u64>,
    /// For `cut_short`: what its headers state of color, as a whole file's would.
    pub color: Option<Color>,
}

impl ReadFailure {
    pub fn cannot_open(message: impl Into<String>) -> Self {
        Self::new(Unchecked::CannotOpen, message)
    }

    pub fn unreadable(message: impl Into<String>) -> Self {
        Self::new(Unchecked::Unreadable, message)
    }

    pub fn empty() -> Self {
        Self::new(Unchecked::Empty, "0 bytes")
    }

    /// `bytes` on disk of the `declared` its container says: "800MB of 6.2GB". `color` is
    /// what the headers state, as they are written first.
    pub fn cut_short(bytes: u64, declared: u64, color: Option<Color>) -> Self {
        let (have, whole) = (Size::measured(bytes), Size::measured(declared));
        Self {
            declared_bytes: Some(declared),
            color,
            ..Self::new(Unchecked::CutShort, format!("{have} of {whole}"))
        }
    }

    fn new(why: Unchecked, message: impl Into<String>) -> Self {
        Self {
            why,
            message: message.into(),
            declared_bytes: None,
            color: None,
        }
    }
}

/// Matroska, MP4, AVI and MPEG-TS (M2TS too).
const READ: &[&str] = &[
    "mkv", "mk3d", "webm", "mp4", "m4v", "mov", "avi", "divx", "ts", "m2ts", "mts",
];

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
    /// The first video track's dynamic range; `None` when its headers do not say.
    pub color: Option<Color>,
    pub tracks: Tracks,
}

/// Most tracks of one kind kept: a hostile header may list thousands.
pub const TRACKS_KEPT: usize = 64;
/// Most characters of a track's name kept.
pub const NAME_KEPT: usize = 120;

/// What a file's headers state of its tracks. Every fact is `None` when they do not state
/// it; nothing comes from the file's name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Tracks {
    /// The first video track, the one `picture` and `color` describe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<VideoTrack>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audio: Vec<AudioTrack>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subtitles: Vec<SubtitleTrack>,
}

impl Tracks {
    /// Why the video has no audio a person would watch it with (#2915): `no audio track`, or
    /// `2 audio, all commentary`. Nothing when the headers list no video track: a reader that
    /// states no tracks. Verify refuses a download by it; Library Doctor reads a held file by it.
    pub fn no_audio(&self) -> Option<String> {
        self.video.as_ref()?;
        let commentary = |track: &AudioTrack| track.commentary == Some(true);
        if self.audio.is_empty() {
            Some("no audio track".to_owned())
        } else if self.audio.iter().all(commentary) {
            Some(format!("{} audio, all commentary", self.audio.len()))
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VideoTrack {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codec: Option<Codec>,
    /// Bits per luma sample.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bit_depth: Option<u8>,
    /// Frames in 1000 seconds: 23976 is 23.976 a second. Only a constant rate is stated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_rate: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AudioTrack {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codec: Option<Audio>,
    /// Channels with the LFE: 6 is 5.1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channels: Option<u8>,
    /// A BCP 47 tag, ISO 639-1 where the language has one: `en`, `pt-BR`, `yue`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Dolby Atmos: MP4's E-AC-3 configuration, or the first frame of E-AC-3 (its JOC flag)
    /// or TrueHD (its 16-channel presentation).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub atmos: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<bool>,
    /// The container's commentary flag, or the whole word `Commentary` in its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commentary: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SubtitleTrack {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<SubtitleFormat>,
    /// As [`AudioTrack::language`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// The container's forced flag, or the whole word `Forced` in its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forced: Option<bool>,
    /// The container's hearing-impaired flag, or `SDH` or `hearing impaired` in its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hearing_impaired: Option<bool>,
    /// As [`AudioTrack::commentary`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commentary: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

text_enum! {
    pub enum SubtitleFormat ("subtitle format") {
        Srt = "srt",
        /// ASS or SSA.
        Ass = "ass",
        WebVtt = "webvtt",
        /// MP4's `tx3g`.
        TimedText = "timed_text",
        Pgs = "pgs",
        VobSub = "vobsub",
        Dvb = "dvb",
        Teletext = "teletext",
    }
}

/// A language as a header states it, as [`AudioTrack::language`] holds it; `None` for
/// undetermined (`und`, `mis`, `zxx`, `mul`) or nothing.
pub fn language_tag(stated: &str) -> Option<String> {
    let tag = stated.trim().trim_end_matches('\0').trim();
    let (primary, rest) = tag.split_once('-').unwrap_or((tag, ""));
    let primary = primary.to_ascii_lowercase();
    if primary.is_empty()
        || !primary.chars().all(|c| c.is_ascii_alphabetic())
        || !(2..=8).contains(&primary.len())
        || matches!(primary.as_str(), "und" | "mis" | "zxx" | "mul")
    {
        return None;
    }
    let primary = Language::two_letter(&primary)
        .unwrap_or(&primary)
        .to_owned();
    Some(if rest.is_empty() {
        primary
    } else {
        format!("{primary}-{rest}")
    })
}

/// A track name as a header states it, cut to [`NAME_KEPT`] characters.
pub fn track_name(stated: &str) -> Option<String> {
    let name: String = stated
        .trim_end_matches('\0')
        .trim()
        .chars()
        .take(NAME_KEPT)
        .collect();
    (!name.is_empty()).then_some(name)
}

/// What a video track's headers say of its dynamic range: Matroska's `Colour` and MP4's
/// `colr` give the transfer, or else the stream's sequence header does; a Dolby Vision
/// configuration record (an MPEG-TS descriptor) gives Dolby Vision and its base layer. The
/// first frame adds HDR10+, a Dolby Vision RPU and an HDR alternative transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub dolby_vision: bool,
    /// HDR10, HDR10+ or HLG; `None` for an SDR picture or a Dolby Vision layer with no HDR
    /// base.
    pub hdr: Option<Hdr>,
    /// Headers read through the first frame that state no color at all: not HDR, unless the
    /// file's name says so (BEHAVIORS 8.1).
    pub silent: bool,
}

impl Color {
    /// A file's HDR where its headers say, over `named`, what its name says. A name's HDR10+
    /// stays on a PQ picture and its Dolby Vision on an HDR picture: the reader sees only the
    /// first frame.
    pub fn over(self, named: Option<Hdr>) -> Option<Hdr> {
        if self.silent {
            return named;
        }
        let (named_dolby_vision, named_base) = named.map_or((false, None), Hdr::facts);
        let base = match (self.hdr, named_base) {
            (Some(Hdr::Hdr10), Some(Hdr::Hdr10Plus)) => Some(Hdr::Hdr10Plus),
            (base, _) => base,
        };
        Hdr::of(
            self.dolby_vision || (named_dolby_vision && base.is_some()),
            base,
        )
    }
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
            ("dune.ts", None),
            ("dune.m2ts", None),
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
