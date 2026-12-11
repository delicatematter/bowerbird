use std::fmt;

use bowerbird_core::text_enum;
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

text_enum! {
    pub enum Source ("source") {
        Cam = "cam",
        Telesync = "telesync",
        Telecine = "telecine",
        Workprint = "workprint",
        Dvd = "dvd",
        Tv = "tv",
        WebDl = "web_dl",
        WebRip = "web_rip",
        BluRay = "blu_ray",
    }
}

text_enum! {
    /// Standard-definition heights below 576 (360, 480, 540) all count as 480p.
    #[derive(PartialOrd, Ord)]
    pub enum Resolution ("resolution") {
        P480 = "480p",
        P576 = "576p",
        P720 = "720p",
        P1080 = "1080p",
        P2160 = "2160p",
    }
}

text_enum! {
    pub enum Modifier ("modifier") {
        /// The disc's streams in a new container, untouched.
        Remux = "remux",
        /// A full disc image or folder: Blu-ray, HD DVD or DVD-R.
        Disc = "disc",
        /// An untouched broadcast capture (MPEG-2 transport stream).
        Raw = "raw",
        Screener = "screener",
        Regional = "regional",
    }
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

text_enum! {
    pub enum Codec ("codec") {
        Xvid = "xvid",
        Divx = "divx",
        Mpeg2 = "mpeg2",
        Vc1 = "vc1",
        H264 = "h264",
        H265 = "h265",
        H266 = "h266",
        Av1 = "av1",
    }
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

impl fmt::Display for HardcodedSubs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Generic => f.write_str("generic"),
            Self::Tagged(tag) => f.write_str(tag),
        }
    }
}
