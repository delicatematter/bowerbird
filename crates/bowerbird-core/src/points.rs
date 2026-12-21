//! The points a Release's score sums (#2657). Inside a Level, the higher score
//! ranks first, and a Release replaces a held file only when its score is higher by the
//! [`MinIncrease`] for the Title's Kind (#2756).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::text_enum;
use crate::title::Kind;

text_enum! {
    /// One row of a score.
    pub enum Point ("point") {
        /// [`LEVEL_POINTS`] for each Level above the Profile's lowest.
        Level = "level",
        FullSeason = "full_season",
        Upscaled = "upscaled",
        /// [`Points::less_preferred_language`] for each place after the first on
        /// `engine.languages` (#3135).
        LessPreferredLanguage = "less_preferred_language",
        Multilanguage = "multilanguage",
        RecordedFromTv = "recorded_from_tv",
        Hdr = "hdr",
        DolbyVision = "dolby_vision",
        Hdr10Plus = "hdr10_plus",
        DolbyVisionAlone = "dolby_vision_alone",
        OnTarget = "on_target",
        /// The Tracker's number for the Title's Kind.
        Tracker = "tracker",
        /// Holds the other rows' sum within [`OTHER_POINTS_CAP`].
        Capped = "capped",
    }
}

/// What each Level above a Profile's lowest adds (BEHAVIORS 4.3): one score, Level a part
/// of it.
pub const LEVEL_POINTS: i64 = 10_000;
/// The other rows' sum is held within plus or minus this, so a Release never outscores one a
/// Level above it.
pub const OTHER_POINTS_CAP: i64 = LEVEL_POINTS / 2 - 1;

/// The number each row adds. Signed; 0 turns a row off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["on_target", "less_preferred_language", "full_season", "hdr", "dolby_vision", "hdr10_plus", "dolby_vision_alone", "recorded_from_tv", "multilanguage", "upscaled"]))]
pub struct Points {
    /// A whole season in one download.
    ///
    /// Added once, not per episode. Ranks Releases only: a held episode is no worse for coming
    /// singly.
    #[schemars(example = 1000)]
    pub full_season: i32,
    /// The name says upscaled.
    #[schemars(example = -1000)]
    pub upscaled: i32,
    /// Each place after the first on `engine.languages`.
    ///
    /// A file in a language not on the list counts one place after the last.
    #[schemars(example = -2000)]
    pub less_preferred_language: i32,
    /// A second language in the name, or `MULTi` or `DUAL`.
    #[schemars(example = -500)]
    pub multilanguage: i32,
    /// A broadcast capture: HDTV, PDTV, DSR or SDTV.
    #[schemars(example = -300)]
    pub recorded_from_tv: i32,
    /// Any HDR, at a Level that prefers HDR.
    #[schemars(example = 200)]
    pub hdr: i32,
    /// A Dolby Vision layer, added to `hdr`.
    #[schemars(example = 50)]
    pub dolby_vision: i32,
    /// HDR10+, added to `hdr`.
    #[schemars(example = 10)]
    pub hdr10_plus: i32,
    /// Dolby Vision with no HDR10, HDR10+ or HLG base.
    #[schemars(example = -100)]
    pub dolby_vision_alone: i32,
    /// At the Level's target size.
    ///
    /// Falls in a straight line to 0 at the Level's min and at its max. A Level with no target gives 0.
    #[schemars(example = 1000)]
    pub on_target: i32,
}

impl Default for Points {
    fn default() -> Self {
        Self {
            full_season: 1000,
            upscaled: -1000,
            less_preferred_language: -2000,
            multilanguage: -500,
            recorded_from_tv: -300,
            hdr: 200,
            dolby_vision: 50,
            hdr10_plus: 10,
            dolby_vision_alone: -100,
            on_target: 1000,
        }
    }
}

/// One row that applied, and what it added.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ScorePart {
    pub point: Point,
    pub points: i64,
}

/// A Release's or a held file's score: the sum of its parts. A row that adds 0 is left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Score {
    pub total: i64,
    pub parts: Vec<ScorePart>,
}

impl Score {
    /// Adds `points` under `point`; 0 adds no row.
    pub fn add(&mut self, point: Point, points: i64) {
        if points != 0 {
            self.total += points;
            self.parts.push(ScorePart { point, points });
        }
    }

    /// What `point` added; 0 when it did not apply.
    pub fn of(&self, point: Point) -> i64 {
        (self.parts.iter())
            .filter(|part| part.point == point)
            .map(|part| part.points)
            .sum()
    }

    /// Higher than `held`'s by at least `min_increase`.
    pub fn replaces(&self, held: &Score, min_increase: i64) -> bool {
        self.total >= held.total.saturating_add(min_increase)
    }
}

/// How much higher a Release's score must be than the held file's to replace it inside a
/// Level, one number per Kind (#2756). At least 1: 0 would let a copy of the same score
/// replace the file, and the next like it replace that one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["film", "show"]))]
pub struct MinIncrease {
    /// For films.
    #[schemars(range(min = 1), example = 200)]
    pub film: i64,
    /// For shows.
    #[schemars(range(min = 1), example = 200)]
    pub show: i64,
}

impl MinIncrease {
    pub const DEFAULT: i64 = 100;

    pub fn of(&self, kind: Kind) -> i64 {
        match kind {
            Kind::Film => self.film,
            Kind::Show => self.show,
        }
    }
}

impl Default for MinIncrease {
    fn default() -> Self {
        Self {
            film: Self::DEFAULT,
            show: Self::DEFAULT,
        }
    }
}
