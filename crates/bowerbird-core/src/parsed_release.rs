use std::fmt;
use std::path::Path;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::language::Language;
use crate::plugin::{Unchecked, unchecked};
use crate::text_enum;

/// What the parser reads from a release name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ParsedRelease {
    /// The primary title first, then alternatives split on `AKA` or ` / `.
    pub titles: Vec<String>,
    pub year: Option<u16>,
    /// As written, e.g. `Director's Cut`.
    pub edition: Option<String>,
    pub quality: Quality,
    pub revision: Revision,
    pub group: Option<String>,
    /// Audio languages named in the release, in order of appearance.
    pub languages: Vec<Language>,
    /// It says `MULTi`, `DUAL` or the like: more than one audio track, listed or not.
    pub several_tracks: bool,
    pub hardcoded_subs: Option<HardcodedSubs>,
    /// Empty for a film. Several for a multi-season pack; `0` holds specials.
    #[serde(default)]
    pub seasons: Vec<u32>,
    /// Numbers within the season, as `Part::number`. Empty for a season pack.
    #[serde(default)]
    pub numbers: Vec<u32>,
    /// A part's place counting across all seasons, as anime names it.
    #[serde(default)]
    pub absolute_numbers: Vec<u32>,
    /// A daily show's part, `YYYY-MM-DD`.
    #[serde(default)]
    pub air_date: Option<String>,
    /// The `2` of `S03 Part 2` or `S03 Vol.2`: some of the season's parts, not which.
    #[serde(default)]
    pub season_part: Option<u32>,
    /// The words between a show's numbering and its tags, read as the episode's name.
    #[serde(default)]
    pub episode_name: Option<String>,
    /// A pack of extras (`S08.EXTRAS`, `S02.Featurettes`): it holds no part.
    #[serde(default)]
    pub extras: bool,
}

impl ParsedRelease {
    /// Read from the name of the file at `path`: it proves only the HDR it states.
    #[must_use]
    pub fn as_file(self, path: &Path) -> Self {
        Self {
            quality: self.quality.as_file(unchecked(path)),
            ..self
        }
    }

    pub fn title(&self) -> Option<&str> {
        self.titles.first().map(String::as_str)
    }

    /// With the languages a Release holds in place of those its name states
    /// ([`ReleaseLanguage::of`]).
    #[must_use]
    pub fn listed_as(
        mut self,
        category_language: Option<Language>,
        added_dub: Option<Language>,
    ) -> Self {
        self.languages = ReleaseLanguage::of(&self.languages, category_language, added_dub)
            .into_iter()
            .map(|held| held.language)
            .collect();
        self
    }

    /// The Absolute numbers a Part may be matched by. None beside season 0: the `01` of
    /// `Show - 01 - OVA` counts the show's OVAs, not its episodes.
    pub fn matchable_absolutes(&self) -> &[u32] {
        if self.seasons.contains(&0) {
            &[]
        } else {
            &self.absolute_numbers
        }
    }

    /// Whole seasons with no Part named: every Part of each season in `seasons`. Never season 0
    /// alone: a bare `OVA` or `Special` names one special, not all of them. Never extras.
    pub fn is_season_pack(&self) -> bool {
        !self.extras
            && !self.seasons.is_empty()
            && self.seasons != [0]
            && self.season_part.is_none()
            && self.numbers.is_empty()
            && self.absolute_numbers.is_empty()
            && self.air_date.is_none()
    }
}

/// What a release or a media file has, as a profile's levels read it. `None` where the name
/// or the file does not say.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Quality {
    pub source: Option<Source>,
    pub resolution: Option<Resolution>,
    pub modifier: Option<Modifier>,
    #[serde(default)]
    pub codec: Option<Codec>,
    #[serde(default)]
    pub hdr: Option<Hdr>,
    /// Where a release's or a disc image's `hdr` was read; absent with no HDR.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hdr_from: Option<HdrFrom>,
    #[serde(default)]
    pub audio: Option<Audio>,
    /// Full 3D, side-by-side or over-under.
    #[serde(default)]
    pub three_d: bool,
    /// Its name says upscaled, as `UPSCALED`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub upscaled: bool,
    /// Named with an `i` height, as `1080i`. No level reads it.
    #[serde(default)]
    pub interlaced: bool,
    /// Bytes per part: the film, or one episode of a pack (its size over the parts it
    /// holds). A name never gives it; `decide` takes it from the release and the library from
    /// the file. Levels read it per hour of running time.
    #[serde(default)]
    pub size: Option<u64>,
}

impl Quality {
    pub fn with_size(self, size: Option<u64>) -> Self {
        Self { size, ..self }
    }

    /// Takes from `other`, another word on the same file, what this does not say. HDR is left out:
    /// a file's is measured or its own name's.
    pub fn fill(&mut self, other: &Self) {
        self.source = self.source.or(other.source);
        self.resolution = self.resolution.or(other.resolution);
        self.modifier = self.modifier.or(other.modifier);
        self.codec = self.codec.or(other.codec);
        self.audio = self.audio.or(other.audio);
        self.upscaled |= other.upscaled;
    }

    /// [`Self::fill`] without the modifier of another source: a WEB-DL is no remux.
    pub fn fill_same_source(&mut self, other: &Self) {
        let differ = self.source.is_some() && self.source != other.source;
        self.fill(&Self {
            modifier: other.modifier.filter(|_| !differ),
            ..*other
        });
    }

    /// A remux or a full disc, as its name or the stored source says. A size cannot tell: some
    /// 1080p remuxes are as small as an encode.
    pub fn is_remux_or_disc(&self) -> bool {
        matches!(self.modifier, Some(Modifier::Remux | Modifier::Disc))
    }

    /// As a file holds it: a file's HDR is measured or stated (BEHAVIORS 8.1), never read
    /// from its Release's source. A disc image's headers are never read, so there its
    /// name's source reading stands, as for its Release.
    #[must_use]
    pub fn as_file(self, unchecked: Option<Unchecked>) -> Self {
        if unchecked == Some(Unchecked::Disc) {
            return self;
        }
        let hdr = self.hdr.filter(|_| self.hdr_from != Some(HdrFrom::Source));
        Self {
            hdr,
            hdr_from: None,
            ..self
        }
    }
}

/// For people: `Blu-ray 2160p remux, HEVC, HDR10, TrueHD, 65.8GB` (`words::quality`).
impl fmt::Display for Quality {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&crate::words::quality(self))
    }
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
    /// Heights below 576 (360, 480, 540) count as 480p.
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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
    /// A video codec, as a release's name or a file's headers state it.
    pub enum Codec ("codec") {
        /// MPEG-4 Part 2 by its encoder: a name's `XviD`, a FourCC's `XVID`.
        Xvid = "xvid",
        Divx = "divx",
        /// MPEG-4 Part 2 whose encoder is not stated.
        Mpeg4Part2 = "mpeg4_part2",
        Mpeg1 = "mpeg1",
        Mpeg2 = "mpeg2",
        Vc1 = "vc1",
        H264 = "h264",
        H265 = "h265",
        H266 = "h266",
        Av1 = "av1",
        Vp9 = "vp9",
    }
}

text_enum! {
    /// Two facts in one value: whether Dolby Vision is held, and the HDR base under it, if any.
    /// `DolbyVision` holds no base.
    pub enum Hdr ("hdr") {
        Hdr10 = "hdr10",
        Hdr10Plus = "hdr10_plus",
        DolbyVision = "dolby_vision",
        Hlg = "hlg",
        DolbyVisionHdr10 = "dolby_vision_hdr10",
        DolbyVisionHdr10Plus = "dolby_vision_hdr10_plus",
        DolbyVisionHlg = "dolby_vision_hlg",
    }
}

impl Hdr {
    /// The one value for the two facts. `base` is `Hdr10`, `Hdr10Plus` or `Hlg`.
    pub fn of(dolby_vision: bool, base: Option<Hdr>) -> Option<Hdr> {
        match (dolby_vision, base) {
            (false, base) => base,
            (true, None) => Some(Hdr::DolbyVision),
            (true, Some(Hdr::Hdr10Plus)) => Some(Hdr::DolbyVisionHdr10Plus),
            (true, Some(Hdr::Hlg)) => Some(Hdr::DolbyVisionHlg),
            (true, Some(_)) => Some(Hdr::DolbyVisionHdr10),
        }
    }

    /// `Hdr::of`'s inverse.
    pub fn facts(self) -> (bool, Option<Hdr>) {
        match self {
            Hdr::Hdr10 | Hdr::Hdr10Plus | Hdr::Hlg => (false, Some(self)),
            Hdr::DolbyVision => (true, None),
            Hdr::DolbyVisionHdr10 => (true, Some(Hdr::Hdr10)),
            Hdr::DolbyVisionHdr10Plus => (true, Some(Hdr::Hdr10Plus)),
            Hdr::DolbyVisionHlg => (true, Some(Hdr::Hlg)),
        }
    }
}

text_enum! {
    /// Where a release's HDR is read from: what its name states, or its 2160p disc source,
    /// whose base is HDR10.
    pub enum HdrFrom ("hdr_from") {
        Name = "name",
        Source = "source",
    }
}

text_enum! {
    /// An audio format, as a release's name or a file's headers state it. Atmos rides
    /// on TrueHD or E-AC-3 and is not told apart.
    pub enum Audio ("audio") {
        Aac = "aac",
        Ac3 = "ac3",
        Eac3 = "eac3",
        /// DTS whose kind is not stated, or a core alone as its first frame states.
        Dts = "dts",
        /// DTS-HD whose kind is not stated: every DTS-HD a name reads, `MA` too.
        DtsHd = "dts_hd",
        DtsHdMa = "dts_hd_ma",
        DtsHdHra = "dts_hd_hra",
        DtsExpress = "dts_express",
        DtsX = "dts_x",
        TrueHd = "truehd",
        Flac = "flac",
        Opus = "opus",
        Vorbis = "vorbis",
        Mp2 = "mp2",
        Mp3 = "mp3",
        Pcm = "pcm",
    }
}

text_enum! {
    /// Where a release's audio language comes from.
    pub enum LanguageFrom ("language_from") {
        Name = "name",
        Category = "category",
        /// The original, beside the added dub its Tracker marks (`Release::added_dub`).
        Tracker = "tracker",
    }
}

/// An audio language a release holds, and where it comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ReleaseLanguage {
    pub language: Language,
    pub from: LanguageFrom,
}

impl ReleaseLanguage {
    /// The languages a Release named with `named` holds in a Category stating `category`, on a
    /// Tracker that marks `added_dub`. Empty when nothing states one.
    ///
    /// A name's `original` counts only alone: `MULTi` or `DUAL` beside a named language proves
    /// no original, so `MULTi.VFF` is French.
    pub fn of(
        named: &[Language],
        category: Option<Language>,
        added_dub: Option<Language>,
    ) -> Vec<ReleaseLanguage> {
        let alone = (named.iter().chain(&category)).all(|l| *l == Language::Original);
        let mut held: Vec<ReleaseLanguage> = (named.iter())
            .filter(|language| alone || **language != Language::Original)
            .map(|&language| ReleaseLanguage {
                language,
                from: LanguageFrom::Name,
            })
            .collect();
        if let Some(language) = category
            && !named.contains(&language)
        {
            held.push(ReleaseLanguage {
                language,
                from: LanguageFrom::Category,
            });
        }
        if let [only] = held[..]
            && Some(only.language) == added_dub
        {
            held.push(ReleaseLanguage {
                language: Language::Original,
                from: LanguageFrom::Tracker,
            });
        }
        held
    }
}

/// Subtitles burned into the picture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HardcodedSubs {
    /// `HC`, `SUBBED` or `HARDSUB`: no language given.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_json_with_wire_names() {
        let parsed = ParsedRelease {
            titles: vec!["Alien".into()],
            year: Some(1979),
            edition: Some("Director's Cut".into()),
            quality: Quality {
                source: Some(Source::WebDl),
                resolution: Some(Resolution::P480),
                modifier: Some(Modifier::Remux),
                codec: Some(Codec::H265),
                ..Quality::default()
            },
            revision: Revision {
                version: 2,
                repack: true,
            },
            group: Some("GRP".into()),
            languages: vec![Language::English],
            hardcoded_subs: Some(HardcodedSubs::Tagged("KORSUB".into())),
            ..ParsedRelease::default()
        };
        let json = serde_json::to_value(&parsed).unwrap();
        assert_eq!(json["quality"]["source"], "web_dl");
        assert_eq!(json["quality"]["resolution"], "480p");
        assert_eq!(json["languages"][0], "english");
        assert_eq!(
            serde_json::from_value::<ParsedRelease>(json).unwrap(),
            parsed
        );
    }

    /// The row is the kept-state fixture's, written by 9e687df6; the spellings are
    /// every codec and audio main stored by an older build.
    #[test]
    fn a_stored_quality_from_before_reads() {
        let row = r#"{"source":"web_dl","resolution":"2160p","modifier":null,"codec":"h265","hdr":"hdr10","audio":"eac3","size":18000000000}"#;
        let quality: Quality = serde_json::from_str(row).unwrap();
        assert_eq!(
            (quality.codec, quality.audio, quality.size),
            (Some(Codec::H265), Some(Audio::Eac3), Some(18_000_000_000))
        );
        let codecs = [
            "xvid", "divx", "mpeg2", "vc1", "h264", "h265", "h266", "av1",
        ];
        let audio = [
            "aac", "ac3", "eac3", "dts", "dts_hd", "dts_x", "truehd", "flac", "opus", "mp3",
        ];
        for (audio, codec) in audio.iter().zip(codecs.iter().cycle()) {
            let row = row
                .replace(r#""codec":"h265""#, &format!(r#""codec":"{codec}""#))
                .replace(r#""audio":"eac3""#, &format!(r#""audio":"{audio}""#));
            let quality: Quality = serde_json::from_str(&row).unwrap();
            let written = serde_json::to_value(quality).unwrap();
            assert_eq!(
                (&written["codec"], &written["audio"]),
                (&(*codec).into(), &(*audio).into())
            );
        }
    }
}
