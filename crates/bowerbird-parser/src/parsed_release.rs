use std::fmt;

use schemars::JsonSchema;
use serde::Serialize;

use crate::language::Language;

/// What the Parser reads from a Release name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ParsedRelease {
    /// The primary title first, then alternatives split on `AKA` or ` / `.
    pub titles: Vec<String>,
    pub year: Option<u16>,
    /// As written, e.g. `Director's Cut`.
    pub edition: Option<String>,
    pub quality: Quality,
    pub revision: Revision,
    pub codec: Option<Codec>,
    pub group: Option<String>,
    /// Audio languages named in the release, in order of appearance.
    pub languages: Vec<Language>,
    pub hardcoded_subs: Option<HardcodedSubs>,
}

impl ParsedRelease {
    pub fn title(&self) -> Option<&str> {
        self.titles.first().map(String::as_str)
    }
}

/// Source, resolution and modifier; each is `None` when the name does not say.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Quality {
    pub source: Option<Source>,
    pub resolution: Option<Resolution>,
    pub modifier: Option<Modifier>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Cam,
    Telesync,
    Telecine,
    Workprint,
    Dvd,
    Tv,
    WebDl,
    WebRip,
    BluRay,
}

/// Standard-definition heights below 576 (360, 480, 540) all count as 480p.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, JsonSchema)]
pub enum Resolution {
    #[serde(rename = "480p")]
    P480,
    #[serde(rename = "576p")]
    P576,
    #[serde(rename = "720p")]
    P720,
    #[serde(rename = "1080p")]
    P1080,
    #[serde(rename = "2160p")]
    P2160,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Modifier {
    /// The disc's streams in a new container, untouched.
    Remux,
    /// A full disc image or folder: Blu-ray, HD DVD or DVD-R.
    Disc,
    /// An untouched broadcast capture (MPEG-2 transport stream).
    Raw,
    Screener,
    Regional,
}

/// Version 1 is the first release; each PROPER, REPACK or `v2` tag raises it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Revision {
    pub version: u8,
    /// The group re-released its own release (REPACK, RERIP), rather than another group fixing it.
    pub repack: bool,
}

impl Default for Revision {
    fn default() -> Self {
        Self {
            version: 1,
            repack: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Codec {
    Xvid,
    Divx,
    Mpeg2,
    Vc1,
    H264,
    H265,
    H266,
    Av1,
}

/// Subtitles burned into the picture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HardcodedSubs {
    /// `HC` or `SUBBED`: no language given.
    Generic,
    /// A language tag as written, e.g. `KORSUB`.
    Tagged(String),
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Cam => "cam",
            Self::Telesync => "telesync",
            Self::Telecine => "telecine",
            Self::Workprint => "workprint",
            Self::Dvd => "dvd",
            Self::Tv => "tv",
            Self::WebDl => "web_dl",
            Self::WebRip => "web_rip",
            Self::BluRay => "blu_ray",
        })
    }
}

impl fmt::Display for Resolution {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::P480 => "480p",
            Self::P576 => "576p",
            Self::P720 => "720p",
            Self::P1080 => "1080p",
            Self::P2160 => "2160p",
        })
    }
}

impl fmt::Display for Modifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Remux => "remux",
            Self::Disc => "disc",
            Self::Raw => "raw",
            Self::Screener => "screener",
            Self::Regional => "regional",
        })
    }
}

impl fmt::Display for Codec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Xvid => "xvid",
            Self::Divx => "divx",
            Self::Mpeg2 => "mpeg2",
            Self::Vc1 => "vc1",
            Self::H264 => "h264",
            Self::H265 => "h265",
            Self::H266 => "h266",
            Self::Av1 => "av1",
        })
    }
}

impl fmt::Display for HardcodedSubs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Generic => f.write_str("generic"),
            Self::Tagged(tag) => f.write_str(tag),
        }
    }
}
