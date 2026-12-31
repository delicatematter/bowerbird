//! The points a Release's score sums, its Level among them. The higher score ranks
//! first, and at one Level a Release replaces a held file only when its score is higher by
//! [`Scoring::upgrade_threshold`] for the Title's Kind.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::title::Kind;
use crate::{Language, Word, text_enum};

text_enum! {
    /// One row of a score.
    pub enum Point ("point") {
        /// [`Scoring::level`] for each Level above the Profile's lowest.
        Level = "level",
        FullSeason = "full_season",
        Upscaled = "upscaled",
        /// The points its language has on `engine.languages`, named by [`ScorePart::language`].
        Language = "language",
        RecordedFromTv = "recorded_from_tv",
        Hdr = "hdr",
        DolbyVision = "dolby_vision",
        Hdr10Plus = "hdr10_plus",
        OnTarget = "on_target",
        /// The Tracker's number for the Title's Kind.
        Tracker = "tracker",
    }
}

/// The `scoring` settings: the number each row adds, signed, 0 turning it off, and how much
/// higher a score must be to replace a held file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(inline)]
#[schemars(extend("x-order" = ["level", "on_target", "full_season", "hdr", "dolby_vision", "hdr10_plus", "recorded_from_tv", "upscaled", "films_upgrade_threshold", "shows_upgrade_threshold"]))]
pub struct Scoring {
    /// Each level above the profile's lowest.
    #[schemars(example = 5000)]
    pub level: i32,
    /// A whole season in one download.
    ///
    /// Added once, not per episode. Ranks releases only: a held episode is no worse for coming
    /// singly.
    #[schemars(example = 1000)]
    pub full_season: i32,
    /// The name says upscaled.
    #[schemars(example = -1000)]
    pub upscaled: i32,
    /// A broadcast capture: HDTV, PDTV, DSR or SDTV.
    #[schemars(example = -300)]
    pub recorded_from_tv: i32,
    /// Any HDR, at a level that prefers HDR.
    #[schemars(example = 200)]
    pub hdr: i32,
    /// A Dolby Vision layer, added to `hdr`.
    #[schemars(example = 50)]
    pub dolby_vision: i32,
    /// HDR10+, added to `hdr`.
    #[schemars(example = 10)]
    pub hdr10_plus: i32,
    /// At the level's target size.
    ///
    /// Falls in a straight line to 0 at the level's min and at its max. A level with no target gives 0.
    #[schemars(example = 1000)]
    pub on_target: i32,
    /// Points a film's release must be better by to replace.
    ///
    /// From a higher level any higher score replaces.
    // 0 would let a copy of the same score replace the file, and the next like it that one.
    #[schemars(range(min = 1), example = 200)]
    pub films_upgrade_threshold: i64,
    /// Points a show's release must be better by to replace.
    ///
    /// From a higher level any higher score replaces.
    #[schemars(range(min = 1), example = 200)]
    pub shows_upgrade_threshold: i64,
}

impl Default for Scoring {
    fn default() -> Self {
        Self {
            level: 5000,
            full_season: 1000,
            upscaled: -1000,
            recorded_from_tv: -300,
            hdr: 200,
            dolby_vision: 50,
            hdr10_plus: 10,
            on_target: 1000,
            films_upgrade_threshold: Self::UPGRADE_THRESHOLD,
            shows_upgrade_threshold: Self::UPGRADE_THRESHOLD,
        }
    }
}

impl Scoring {
    /// The default of both upgrade thresholds.
    pub const UPGRADE_THRESHOLD: i64 = 200;

    pub fn upgrade_threshold(&self, kind: Kind) -> i64 {
        match kind {
            Kind::Film => self.films_upgrade_threshold,
            Kind::Show => self.shows_upgrade_threshold,
        }
    }
}

/// One row that applied, and what it added.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ScorePart {
    // A retired one is a row an older build scored by.
    pub point: Word<Point>,
    /// Which language a `language` row is for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<Language>,
    pub points: i64,
}

/// A release's or a held file's score: the sum of its parts. A row that adds 0 is left out.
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
            self.parts.push(ScorePart {
                point: point.into(),
                language: None,
                points,
            });
        }
    }

    /// Adds the points `language` has on `engine.languages`; 0 adds no row.
    pub fn add_language(&mut self, language: Language, points: i64) {
        if points != 0 {
            self.total += points;
            self.parts.push(ScorePart {
                point: Point::Language.into(),
                language: Some(language),
                points,
            });
        }
    }

    /// What `point` added; 0 when it did not apply.
    pub fn of(&self, point: Point) -> i64 {
        (self.parts.iter())
            .filter(|part| part.point == point)
            .map(|part| part.points)
            .sum()
    }

    /// The score with none of `points`' rows.
    pub fn without(mut self, points: &[Point]) -> Score {
        self.total -= points.iter().map(|point| self.of(*point)).sum::<i64>();
        (self.parts).retain(|part| !points.iter().any(|point| part.point == *point));
        self
    }

    /// Higher than `held`'s by at least `min_increase`.
    pub fn replaces(&self, held: &Score, min_increase: i64) -> bool {
        self.total >= held.total.saturating_add(min_increase)
    }
}
