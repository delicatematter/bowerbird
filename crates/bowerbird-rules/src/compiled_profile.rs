use bowerbird_core::id::{IndexerId, ProfileId};
use bowerbird_core::words;
use bowerbird_core::{
    Comparison, ComparisonReason, Facts, Hdr, HdrSeen, Kind, LEVEL_POINTS, Level, LevelResolution,
    MinIncrease, OTHER_POINTS_CAP, Percent, Point, Points, Profile, Quality, Rate, Resolution,
    RuledOut, Score, Size, Source, Span, Spoken, Target, ValidationError,
};
use schemars::JsonSchema;
use serde::Serialize;

use crate::rank::{Scored, capture, lower_first};
use crate::running::Measured;

const BYTES_PER_GB: f64 = 1e9;

/// A Profile with its numbers resolved, ready to judge a Quality.
#[derive(Debug, Clone)]
pub struct CompiledProfile {
    id: ProfileId,
    levels: Vec<Level>,
    tolerance_percent: f64,
    choose_after: Span,
    points: Points,
    min_increase: MinIncrease,
}

/// The Level a release or file meets, and how it sits against the Level's target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fit {
    /// Best being 0.
    pub level: usize,
    pub on_target: bool,
    pub bytes_per_hour: Option<u64>,
    /// Its Level prefers HDR and it has HDR: the score's HDR rows count.
    pub hdr_preferred: bool,
}

/// Why a release or file meets no Level.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Unmet {
    /// A cam, telesync, telecine or workprint: always refused.
    PreRelease(Source),
    /// No Level has its resolution.
    NoLevel(Option<Resolution>),
    /// Over the max of the nearest Level of its resolution, best being 0.
    Over {
        level: usize,
        max: Rate,
    },
    Under {
        level: usize,
        min: Rate,
    },
    /// Its size is unknown, and every Level of its resolution has a range.
    Unsized {
        level: usize,
    },
}

impl Unmet {
    /// The Level it was judged against, when there is one.
    pub fn level(self) -> Option<usize> {
        match self {
            Self::Over { level, .. } | Self::Under { level, .. } | Self::Unsized { level } => {
                Some(level)
            }
            Self::PreRelease(_) | Self::NoLevel(_) => None,
        }
    }

    /// In a few words, as a pill: `Too big for its Level`, `Cam`.
    pub fn short(self) -> String {
        let words = match self {
            Self::PreRelease(source) => return words::capitalized(source.as_str()),
            Self::NoLevel(_) => RuledOut::NoLevel.short(None),
            Self::Over { .. } => "Too big for its Level",
            Self::Under { .. } => "Too small for its Level",
            Self::Unsized { .. } => "Size unknown",
        };
        words.to_owned()
    }
}

/// Where the file held and the Release offered each came from: the Tracker their Facts name
/// with its number for the Title's Kind. A file's are its Release's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Provenance {
    /// `None` when not known, as an adopted file's.
    pub held: Option<IndexerId>,
    pub held_tracker: i64,
    /// `None` for `release_explain`'s, which names none.
    pub offered: Option<IndexerId>,
    pub offered_tracker: i64,
}

/// The file held: its Quality with size per Part, its measure, its language standing.
pub type HeldFile<'a> = (&'a Quality, Measured, Spoken);

/// A Release against a held file: its Quality, the Level it meets, its language standing.
pub type OfferedFit<'a> = (&'a Quality, &'a Fit, Spoken);

/// What a done Want takes over its file, by `engine.upgrade_language_when_done`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhenDone {
    LevelOnly,
    LevelOrLanguage,
}

/// One Level's answer for one release, for `profile_check`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct LevelCheck {
    /// 1 is best.
    pub level: usize,
    pub resolution: LevelResolution,
    pub met: bool,
    pub on_target: bool,
    /// In words, with the numbers for the running time given.
    pub why: String,
}

/// Cams and the like: always refused, and a file of one is below every Level.
pub fn pre_release(quality: &Quality) -> Option<Source> {
    quality.source.filter(|source| {
        matches!(
            source,
            Source::Cam | Source::Telesync | Source::Telecine | Source::Workprint
        )
    })
}

impl CompiledProfile {
    pub fn new(id: &ProfileId, profile: &Profile) -> Result<Self, Vec<ValidationError>> {
        use bowerbird_core::ConfigKind as _;
        let errors = profile.validate();
        if !errors.is_empty() {
            return Err(errors);
        }
        Ok(Self {
            id: id.clone(),
            levels: profile.levels.clone(),
            tolerance_percent: profile.tolerance().value(),
            choose_after: profile.choose_after(),
            points: Points::default(),
            min_increase: MinIncrease::default(),
        })
    }

    /// Scores by `points` in place of the defaults.
    #[must_use]
    pub fn with_points(self, points: Points) -> Self {
        Self { points, ..self }
    }

    /// Replaces by `min_increase` in place of the defaults.
    #[must_use]
    pub fn with_min_increase(self, min_increase: MinIncrease) -> Self {
        Self {
            min_increase,
            ..self
        }
    }

    /// The sum of the points that apply (BEHAVIORS 4.3): every reader's one score.
    pub fn score(&self, scored: Scored<'_>) -> Score {
        let (points, quality) = (&self.points, scored.quality);
        let mut score = Score::default();
        score.add(
            Point::LessPreferredLanguage,
            i64::from(points.less_preferred_language)
                .saturating_mul(i64::try_from(scored.spoken.later_by).unwrap_or(i64::MAX)),
        );
        let mut add = |point, applies: bool, value: i32| {
            if applies {
                score.add(point, i64::from(value));
            }
        };
        add(Point::FullSeason, scored.full_season, points.full_season);
        add(Point::Upscaled, quality.upscaled, points.upscaled);
        add(
            Point::Multilanguage,
            !scored.spoken.alone,
            points.multilanguage,
        );
        add(
            Point::RecordedFromTv,
            capture(quality.source),
            points.recorded_from_tv,
        );
        if let Some(hdr) = quality.hdr.filter(|_| scored.fit.hdr_preferred) {
            let (dolby_vision, base) = hdr.facts();
            add(Point::Hdr, true, points.hdr);
            add(Point::DolbyVision, dolby_vision, points.dolby_vision);
            add(
                Point::Hdr10Plus,
                base == Some(Hdr::Hdr10Plus),
                points.hdr10_plus,
            );
            add(
                Point::DolbyVisionAlone,
                dolby_vision && base.is_none(),
                points.dolby_vision_alone,
            );
        }
        score.add(Point::OnTarget, self.on_target_points(scored.fit));
        score.add(Point::Tracker, scored.tracker);
        let held = score.total.clamp(-OTHER_POINTS_CAP, OTHER_POINTS_CAP);
        score.add(Point::Capped, held - score.total);
        // One that meets no Level ranks below the lowest; it gets none.
        let above_lowest = (self.levels.len().saturating_sub(1)).saturating_sub(scored.fit.level);
        let mut leveled = Score::default();
        leveled.add(
            Point::Level,
            LEVEL_POINTS * i64::try_from(above_lowest).unwrap_or(0),
        );
        for part in score.parts {
            leveled.add(part.point, part.points);
        }
        leveled
    }

    /// `on_target` in full at the Level's target, falling in a straight line to 0 at its min
    /// below and its max above.
    fn on_target_points(&self, fit: &Fit) -> i64 {
        let Some(level) = self.levels.get(fit.level) else {
            return 0;
        };
        let (Some(target), Some(bytes)) = (level.target_gb(), fit.bytes_per_hour) else {
            return 0;
        };
        #[allow(clippy::cast_precision_loss, reason = "bytes per hour fit an f64")]
        let size = bytes as f64 / BYTES_PER_GB;
        let (min, max) = level.ends();
        let end = if size <= target { min } else { max }.map(Rate::gb_per_hour);
        // `ends` fills a missing end from the target, so `None` is never met with a target.
        let share = end.map_or(1.0, |end| {
            if (target - end).abs() < EPSILON {
                1.0
            } else {
                ((size - end) / (target - end)).clamp(0.0, 1.0)
            }
        });
        #[allow(
            clippy::cast_possible_truncation,
            reason = "a share of an i32 fits an i64"
        )]
        let points = (f64::from(self.points.on_target) * share).round() as i64;
        points
    }

    pub fn id(&self) -> &ProfileId {
        &self.id
    }

    pub fn level_count(&self) -> usize {
        self.levels.len()
    }

    /// See [`Level::takes_largest`].
    pub fn takes_largest(&self, index: usize) -> bool {
        self.levels.get(index).is_some_and(Level::takes_largest)
    }

    /// `Level 1, 2160p`.
    pub fn level_name(&self, index: usize) -> String {
        match self.levels.get(index) {
            Some(level) => format!("Level {}, {}", index + 1, level.resolution),
            None => format!("Level {}", index + 1),
        }
    }

    /// Measured bytes per hour, written to compare with `level`'s range, as in the UI.
    pub fn per_hour(&self, level: Option<usize>, bytes_per_hour: u64) -> String {
        let ends =
            (level.and_then(|index| self.levels.get(index))).map_or((None, None), Level::ends);
        words::per_hour(bytes_per_hour, ends).to_string()
    }

    /// Seconds after a better release's publish time at which to choose.
    pub fn choose_after_seconds(&self) -> i64 {
        self.choose_after.as_i64()
    }

    /// The first Level the release or file meets, or why it meets none.
    pub fn fit(&self, quality: &Quality, measured: Measured) -> Result<Fit, Unmet> {
        if let Some(source) = pre_release(quality) {
            return Err(Unmet::PreRelease(source));
        }
        let bytes_per_hour = measured.bytes_per_hour();
        let mut nearest: Option<(f64, Unmet)> = None;
        for (index, level) in self.levels.iter().enumerate() {
            if !level.resolution.takes(quality.resolution, quality.source) {
                continue;
            }
            let (min, max) = level.ends();
            let Some(per_hour) = measured.gb_per_hour() else {
                if min.is_none() && max.is_none() {
                    return Ok(self.fitted(index, None, quality));
                }
                nearest.get_or_insert((f64::INFINITY, Unmet::Unsized { level: index }));
                continue;
            };
            let over = max.filter(|max| per_hour > max.gb_per_hour() + EPSILON);
            let under = min.filter(|min| per_hour < min.gb_per_hour() - EPSILON);
            let missed = match (over, under) {
                (Some(max), _) => Some((
                    per_hour - max.gb_per_hour(),
                    Unmet::Over { level: index, max },
                )),
                (None, Some(min)) => Some((
                    min.gb_per_hour() - per_hour,
                    Unmet::Under { level: index, min },
                )),
                (None, None) => None,
            };
            match missed {
                None => return Ok(self.fitted(index, bytes_per_hour, quality)),
                Some((by, unmet)) => {
                    if nearest.is_none_or(|(least, _)| by < least) {
                        nearest = Some((by, unmet));
                    }
                }
            }
        }
        Err(nearest.map_or(Unmet::NoLevel(quality.resolution), |(_, unmet)| unmet))
    }

    fn fitted(&self, index: usize, bytes_per_hour: Option<u64>, quality: &Quality) -> Fit {
        let level = &self.levels[index];
        let target = level.target_gb();
        let on_target = match (target, bytes_per_hour) {
            (Some(target), Some(bytes)) => {
                #[allow(clippy::cast_precision_loss, reason = "bytes per hour fit an f64")]
                let off = bytes.abs_diff(self::bytes(target)) as f64 / BYTES_PER_GB;
                off <= self.band(target) + EPSILON
            }
            _ => false,
        };
        Fit {
            level: index,
            on_target,
            bytes_per_hour,
            hdr_preferred: level.prefer_hdr && quality.hdr.is_some(),
        }
    }

    /// Whether a better release is still looked for, by an open Want; a done one's is
    /// [`CompiledProfile::wants_better_when_done`]. A file that meets no Level, a cam among
    /// them, always wants better (#1057). So does one in a later language (#1585).
    /// Points never make a file want better: HDR is points like any other (#2756).
    pub fn wants_better(&self, on_disk: &Quality, measured: Measured, held_in: Spoken) -> bool {
        in_a_later_language(held_in)
            || match self.fit(on_disk, measured) {
                Ok(fit) => fit.level > 0 || (!fit.on_target && self.can_be_on_target(fit.level)),
                Err(_) => true,
            }
    }

    /// What a done Want still looks for: a move up a Level, any Level for a file that meets
    /// none, a Release nearer the target for a file off target (#2142), and with
    /// [`WhenDone::LevelOrLanguage`] a better language standing. An open Want's is
    /// [`CompiledProfile::wants_better`]. A Feed judges every held file regardless (#2756).
    pub fn wants_better_when_done(
        &self,
        on_disk: &Quality,
        measured: Measured,
        held_in: Spoken,
        when_done: WhenDone,
    ) -> bool {
        when_done == WhenDone::LevelOrLanguage && can_stand_better(held_in)
            || !self.fit(on_disk, measured).is_ok_and(|fit| fit.level == 0)
            || self.off_target(on_disk, measured)
    }

    /// The file meets a Level whose band it could be in, and is outside it: its Want is not
    /// done, only fulfilled (#2142). A Level with no target, or one no size in range is on
    /// target for, has nothing to be off.
    pub fn off_target(&self, on_disk: &Quality, measured: Measured) -> bool {
        self.fit(on_disk, measured)
            .is_ok_and(|fit| !fit.on_target && self.can_be_on_target(fit.level))
    }

    /// [`CompiledProfile::upgrade`] for a done Want: a higher Level, any Level for a file that
    /// meets none, a score higher by the minimum increase at the same Level (#2756, #3135),
    /// and with [`WhenDone::LevelOrLanguage`] a better language standing.
    pub fn upgrade_when_done(
        &self,
        held: HeldFile<'_>,
        candidate: OfferedFit<'_>,
        provenance: &Provenance,
        when_done: WhenDone,
        kind: Kind,
    ) -> Comparison {
        let upgrade = self.upgrade(held, candidate, provenance, kind);
        let (on_disk, measured, held_in) = held;
        let (_, fit, candidate_in) = candidate;
        let better_language = when_done == WhenDone::LevelOrLanguage
            && can_stand_better(held_in)
            && standing(candidate_in) > standing(held_in);
        match self.fit(on_disk, measured) {
            Ok(held_fit)
                if upgrade.better
                    && fit.level >= held_fit.level
                    && !better_language
                    && standing(candidate_in) != standing(held_in) =>
            {
                upgrade.with_reason(ComparisonReason::Done)
            }
            _ => upgrade,
        }
    }

    fn can_be_on_target(&self, level: usize) -> bool {
        self.levels
            .get(level)
            .is_some_and(|l| l.can_be_on_target(self.tolerance_percent))
    }

    /// A held file's facts as a comparison shows them, with its score where it meets a Level.
    pub fn facts(&self, held: HeldFile<'_>, provenance: &Provenance) -> Facts {
        let (quality, measured, spoken) = held;
        let fit = self.fit(quality, measured).ok();
        Facts {
            level: fit.map(|fit| fit.level + 1),
            resolution: quality.resolution,
            source: quality.source,
            upscaled: quality.upscaled,
            hdr: HdrSeen::of(quality.hdr, measured.hdr_unread),
            hdr_from: quality.hdr_from,
            bytes_per_hour: measured.bytes_per_hour(),
            bytes_per_hour_up_to: None,
            language: spoken.language,
            beside_another: !spoken.alone,
            tracker: provenance.held.clone(),
            score: fit.map(|fit| {
                self.score(Scored {
                    quality,
                    fit: &fit,
                    spoken,
                    full_season: false,
                    tracker: provenance.held_tracker,
                })
            }),
            incomplete: false,
            target: fit.and_then(|fit| self.target(fit.level)),
        }
    }

    /// Better as a Release ranks (BEHAVIORS 2.3): a higher Level, then at the same Level a
    /// score higher than the file's by `engine.min_increase` for `kind`, its language among
    /// the points (#3135). Neither side counts `full_season`: an episode is no better for
    /// coming in a pack (4.5). A language the list does not take betters nothing, not even a
    /// CAM.
    pub fn upgrade(
        &self,
        held: HeldFile<'_>,
        (quality, candidate, candidate_in): OfferedFit<'_>,
        provenance: &Provenance,
        kind: Kind,
    ) -> Comparison {
        let (on_disk, measured, _) = held;
        let fitted = self.fit(on_disk, measured);
        let held_facts = self.facts(held, provenance);
        let score = self.score(Scored {
            quality,
            fit: candidate,
            spoken: candidate_in,
            full_season: false,
            tracker: provenance.offered_tracker,
        });
        let candidate_facts = Facts {
            level: Some(candidate.level + 1),
            resolution: quality.resolution,
            source: quality.source,
            upscaled: quality.upscaled,
            hdr: HdrSeen::of(quality.hdr, false),
            hdr_from: quality.hdr_from,
            bytes_per_hour: candidate.bytes_per_hour,
            bytes_per_hour_up_to: None,
            language: candidate_in.language,
            beside_another: !candidate_in.alone,
            tracker: provenance.offered.clone(),
            score: Some(score.clone()),
            incomplete: false,
            target: self.target(candidate.level),
        };
        let reason = if candidate_in.place.is_none() {
            ComparisonReason::LanguageUnlisted
        } else if pre_release(on_disk).is_some() {
            ComparisonReason::HeldPreRelease
        } else if let (Ok(held), Some(held_score)) = (fitted, &held_facts.score) {
            // Rank's own order, so choosing and replacing cannot disagree.
            if candidate.level != held.level {
                if candidate.level < held.level {
                    ComparisonReason::LevelUp
                } else {
                    ComparisonReason::LevelDown
                }
            } else if score.replaces(held_score, self.min_increase.of(kind)) {
                ComparisonReason::ScoreUp
            } else {
                ComparisonReason::ScoreShort
            }
        } else {
            ComparisonReason::HeldNoLevel
        };
        Comparison {
            min_increase: Some(self.min_increase.of(kind)),
            ..Comparison::new(reason, held_facts, candidate_facts)
        }
        .with_reason(reason)
    }

    /// The Level's target and the band around it; none with no target there.
    fn target(&self, level: usize) -> Option<Target> {
        (self.levels.get(level)?.target)
            .zip(Percent::new(self.tolerance_percent))
            .map(|(rate, tolerance)| Target { rate, tolerance })
    }

    /// The band's width: how far from `target_gb` still counts as on target.
    fn band(&self, target_gb: f64) -> f64 {
        target_gb * self.tolerance_percent / 100.0
    }

    /// Read after the Quality, short as a page shows it: `32.9GB/h, max 30GB/h`. The
    /// Level is the one for its resolution, which the Quality already says.
    pub fn unmet_words(&self, unmet: Unmet, measured: Measured) -> String {
        let size = measured
            .bytes_per_hour()
            .map(|bytes| format!("{}, ", self.per_hour(unmet.level(), bytes)))
            .unwrap_or_default();
        let assumed = if measured.running.assumed {
            ", running time assumed"
        } else {
            ""
        };
        match unmet {
            Unmet::PreRelease(source) => format!("a {source}: always refused"),
            Unmet::NoLevel(Some(resolution)) => format!("no Level for {resolution}"),
            Unmet::NoLevel(None) => "of unknown resolution, which no Level takes".to_owned(),
            Unmet::Over { max, .. } => format!("{size}max {max}{assumed}"),
            Unmet::Under { min, .. } => format!("{size}min {min}{assumed}"),
            Unmet::Unsized { level } => format!(
                "of unknown size, and {} has a size range",
                self.level_name(level)
            ),
        }
    }

    /// Every Level's answer, best first.
    pub fn explain(&self, quality: &Quality, measured: Measured) -> Vec<LevelCheck> {
        let fit = self.fit(quality, measured);
        let hours = measured.running.hours();
        let running = measured.running.words();
        let per_hour = measured.gb_per_hour();
        let refused = match fit {
            Err(unmet @ Unmet::PreRelease(_)) => Some(self.unmet_words(unmet, measured)),
            _ => None,
        };
        self.levels
            .iter()
            .enumerate()
            .map(|(index, level)| {
                let met = fit.is_ok_and(|fit| fit.level == index);
                let on_target = met && fit.is_ok_and(|fit| fit.on_target);
                let (min, max) = level.ends();
                let why = if let Some(refused) = &refused {
                    refused.clone()
                } else if met && level.takes_largest() {
                    "meets it; the largest in range wins".to_owned()
                } else if let (true, Some(target)) = (met, level.target) {
                    format!(
                        "meets it, {} target ({target}, {} for {running})",
                        if on_target { "on" } else { "off" },
                        Size::measured(bytes(target.gb_per_hour() * hours))
                    )
                } else if fit.is_ok_and(|fit| fit.level < index) {
                    "a better Level is met first".to_owned()
                } else if !level.resolution.takes(quality.resolution, quality.source) {
                    match quality.resolution {
                        Some(resolution) => format!("{resolution} is not {}", level.resolution),
                        None => format!("of unknown resolution, not {}", level.resolution),
                    }
                } else if let (None, true) = (per_hour, min.is_some() || max.is_some()) {
                    "of unknown size, and it has a size range".to_owned()
                } else if let (Some(size), Some(max)) = (per_hour, max)
                    && size > max.gb_per_hour()
                {
                    format!(
                        "over its max of {max} ({} for {running})",
                        Size::measured(bytes(max.gb_per_hour() * hours))
                    )
                } else if let (Some(size), Some(min)) = (per_hour, min)
                    && size < min.gb_per_hour()
                {
                    format!(
                        "under its min of {min} ({} for {running})",
                        Size::measured(bytes(min.gb_per_hour() * hours))
                    )
                } else {
                    "not met".to_owned()
                };
                LevelCheck {
                    level: index + 1,
                    resolution: level.resolution,
                    met,
                    on_target,
                    why,
                }
            })
            .collect()
    }

    /// One warning per Level that nothing can meet, as a Level before it takes all it would.
    pub fn unreachable(&self) -> Vec<String> {
        let covers = |a: &Level, b: &Level| {
            let resolution = a.resolution == LevelResolution::Any || a.resolution == b.resolution;
            let ((a_min, a_max), (b_min, b_max)) = (a.range(), b.range());
            let low = match (a_min, b_min) {
                (None, _) => true,
                (Some(_), None) => false,
                (Some(a), Some(b)) => a <= b,
            };
            let high = match (a_max, b_max) {
                (None, _) => true,
                (Some(_), None) => false,
                (Some(a), Some(b)) => a >= b,
            };
            resolution && low && high
        };
        let mut warnings = Vec::new();
        for (later, level) in self.levels.iter().enumerate() {
            if let Some(earlier) = self.levels[..later].iter().position(|e| covers(e, level)) {
                warnings.push(format!(
                    "{} is never met: {} takes everything it would",
                    self.level_name(later),
                    self.level_name(earlier)
                ));
            }
        }
        warnings
    }
}

/// Room for rounding, so a size exactly on a bound counts as within it.
const EPSILON: f64 = 1e-9;

/// A done Want's language order: earlier on `engine.languages`, then at the same place one
/// held alone over one beside another (#2103).
fn standing(spoken: Spoken) -> impl Ord {
    (lower_first(spoken.place), spoken.alone)
}

/// GB to bytes, for `words`.
fn bytes(gb: f64) -> u64 {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a validated size, not negative; saturates"
    )]
    let bytes = (gb * BYTES_PER_GB).round() as u64;
    bytes
}

/// A file in a language after the first on `engine.languages` is not good enough, as one
/// below the top Level is not (#1585). One the list does not take is left alone: with the
/// default `[original]` nothing is searched for a language.
fn in_a_later_language(held_in: Spoken) -> bool {
    held_in.place.is_some_and(|place| place > 0)
}

/// A file a better language standing could replace: in a later language, or in a listed one
/// beside another (#2103). One the list does not take is left alone, as above.
fn can_stand_better(held_in: Spoken) -> bool {
    in_a_later_language(held_in) || held_in.place.is_some() && !held_in.alone
}

#[cfg(test)]
mod tests {
    use crate::parser::{FilmParser, ShowParser};
    use bowerbird_core::ConfigKind;
    use bowerbird_core::plugin::Parser;
    use serde_json::json;

    use super::*;
    use crate::builtin_profiles;
    use crate::running::Running;
    use WhenDone::{LevelOnly, LevelOrLanguage};

    const GB: u64 = 1_000_000_000;
    /// No Tracker known on either side, neither a whole season.
    const UNKNOWN: Provenance = Provenance {
        held: None,
        held_tracker: 0,
        offered: None,
        offered_tracker: 0,
    };

    /// Each side's Tracker number.
    fn pref(held_tracker: i64, offered_tracker: i64) -> Provenance {
        Provenance {
            held_tracker,
            offered_tracker,
            ..Provenance::default()
        }
    }
    const ORIGINAL: Spoken = Spoken {
        language: bowerbird_core::Language::Original,
        place: Some(0),
        later_by: 0,
        alone: true,
    };

    fn compiled(profile: serde_json::Value) -> CompiledProfile {
        let profile: Profile = serde_json::from_value(profile).unwrap();
        CompiledProfile::new(&ProfileId::new("test"), &profile).unwrap()
    }

    /// The Profile of choosing.md's examples.
    fn four_k() -> CompiledProfile {
        compiled(json!({ "levels": [
            { "resolution": "2160p", "min": "10GB/h", "max": "30GB/h",
              "target": "20GB/h" },
            { "resolution": "1080p", "min": "2.5GB/h", "max": "10GB/h",
              "target": "5GB/h" },
        ] }))
    }

    fn film(gb: u64) -> Measured {
        Measured {
            bytes: Some(gb * GB),
            running: Running::known(120),
            hdr_unread: false,
        }
    }

    fn uhd() -> Quality {
        FilmParser.parse("Dune.2021.2160p.WEB-DL-A").quality
    }

    fn hd() -> Quality {
        FilmParser.parse("Dune.2021.1080p.WEB-DL-A").quality
    }

    /// #2488: each rung of replacing serves its reason, the row that decided, and that row's
    /// held and candidate cells. `file_shared`, `picked` and `locked` are Decide's.
    #[test]
    fn each_reason_serves_its_constant_and_the_deciding_fact() {
        use bowerbird_core::Language::{French, Hungarian, Original};
        use bowerbird_core::words::{comparison_line, fact_cell};
        let hdr_level =
            compiled(json!({ "levels": [{ "resolution": "2160p", "prefer_hdr": true }] }));
        let largest = compiled(json!({ "levels": [
            { "resolution": "2160p", "min": "5GB/h", "max": "10GB/h", "target": "30GB/h" },
        ] }));
        let four_k = four_k();
        let q = |name: &str| FilmParser.parse(name).quality;
        let (cam, sd) = (q("Dune.2021.2160p.HDCAM-A"), q("Dune.2021.720p.WEB-DL-A"));
        let hdr10 = q("Dune.2021.2160p.WEB-DL.HDR10-A");
        let upscaled = q("Dune.2021.2160p.UPSCALED.WEB-DL.HDR10-A");
        let (uhd, hd) = (uhd(), hd());
        let unread = Measured {
            hdr_unread: true,
            ..film(40)
        };
        let any = || UNKNOWN;
        let beside = Spoken {
            alone: false,
            ..ORIGINAL
        };
        // Profile, held, candidate, Trackers, done, reason, the deciding row's cells.
        type Case<'a> = (
            &'a CompiledProfile,
            HeldFile<'a>,
            HeldFile<'a>,
            Provenance,
            bool,
            ComparisonReason,
            [&'a str; 2],
        );
        let cases: Vec<Case> = vec![
            (
                &four_k,
                (&cam, film(40), ORIGINAL),
                (&uhd, film(40), ORIGINAL),
                any(),
                false,
                ComparisonReason::HeldPreRelease,
                ["CAM", "WEB-DL"],
            ),
            (
                &four_k,
                (&sd, film(3), ORIGINAL),
                (&uhd, film(40), ORIGINAL),
                any(),
                false,
                ComparisonReason::HeldNoLevel,
                ["no Level, 720p", "Level 1, 2160p"],
            ),
            (
                &four_k,
                (&hd, film(10), ORIGINAL),
                (&uhd, film(40), ORIGINAL),
                any(),
                false,
                ComparisonReason::LevelUp,
                ["Level 2, 1080p", "Level 1, 2160p"],
            ),
            (
                &four_k,
                (&uhd, film(40), ORIGINAL),
                (&hd, film(10), ORIGINAL),
                any(),
                false,
                ComparisonReason::LevelDown,
                ["Level 1, 2160p", "Level 2, 1080p"],
            ),
            (
                &four_k,
                (&uhd, film(40), ORIGINAL),
                (&uhd, film(40), spoken(French)),
                any(),
                false,
                ComparisonReason::LanguageUnlisted,
                ["original", "french"],
            ),
            (
                &four_k,
                (&uhd, film(40), spoken(Hungarian)),
                (&uhd, film(40), spoken(Original)),
                any(),
                false,
                ComparisonReason::ScoreUp,
                ["9000", "11000"],
            ),
            (
                &four_k,
                (&uhd, film(40), spoken(Original)),
                (&uhd, film(40), spoken(Hungarian)),
                any(),
                false,
                ComparisonReason::ScoreShort,
                ["11000", "9000"],
            ),
            (
                &four_k,
                (&uhd, film(26), ORIGINAL),
                (&uhd, film(26), ORIGINAL),
                pref(0, 200),
                false,
                ComparisonReason::ScoreUp,
                ["10300", "10500"],
            ),
            (
                &four_k,
                (&uhd, film(26), ORIGINAL),
                (&uhd, film(26), ORIGINAL),
                pref(200, 0),
                false,
                ComparisonReason::ScoreShort,
                ["10500", "10300"],
            ),
            (
                &hdr_level,
                (&uhd, film(40), ORIGINAL),
                (&upscaled, film(40), ORIGINAL),
                any(),
                false,
                ComparisonReason::ScoreShort,
                ["0", "-800"],
            ),
            (
                &hdr_level,
                (&uhd, film(40), ORIGINAL),
                (&hdr10, film(40), ORIGINAL),
                any(),
                false,
                ComparisonReason::ScoreUp,
                ["0", "200"],
            ),
            (
                &hdr_level,
                (&hdr10, film(40), ORIGINAL),
                (&uhd, film(40), ORIGINAL),
                any(),
                false,
                ComparisonReason::ScoreShort,
                ["200", "0"],
            ),
            (
                &hdr_level,
                (&uhd, unread, ORIGINAL),
                (&hdr10, film(40), ORIGINAL),
                any(),
                false,
                ComparisonReason::ScoreUp,
                ["0", "200"],
            ),
            (
                &four_k,
                (&uhd, film(26), ORIGINAL),
                (&uhd, film(40), ORIGINAL),
                any(),
                false,
                ComparisonReason::ScoreUp,
                ["10300", "11000"],
            ),
            (
                &four_k,
                (&uhd, film(26), ORIGINAL),
                (&uhd, film(27), ORIGINAL),
                any(),
                false,
                ComparisonReason::ScoreShort,
                ["10300", "10350"],
            ),
            (
                &four_k,
                (&uhd, film(26), ORIGINAL),
                (&uhd, film(20), ORIGINAL),
                any(),
                false,
                ComparisonReason::ScoreShort,
                ["10300", "10000"],
            ),
            (
                &four_k,
                (&uhd, film(40), ORIGINAL),
                (&uhd, film(41), ORIGINAL),
                any(),
                false,
                ComparisonReason::ScoreShort,
                ["11000", "10950"],
            ),
            (
                &largest,
                (&uhd, film(16), ORIGINAL),
                (&uhd, film(18), ORIGINAL),
                any(),
                false,
                ComparisonReason::ScoreShort,
                ["120", "160"],
            ),
            (
                &four_k,
                (&uhd, film(40), beside),
                (&uhd, film(40), ORIGINAL),
                any(),
                true,
                ComparisonReason::Done,
                ["Level 1, 2160p", "Level 1, 2160p"],
            ),
        ];
        let mut seen = Vec::new();
        for (profile, held, (quality, measured, spoken), preferred, done, reason, cells) in cases {
            let fit = (profile.fit(quality, measured))
                .unwrap_or_else(|unmet| panic!("{reason}: {unmet:?}"));
            let candidate = (quality, &fit, spoken);
            let compared = if done {
                profile.upgrade_when_done(held, candidate, &preferred, LevelOnly, Kind::Film)
            } else {
                profile.upgrade(held, candidate, &preferred, Kind::Film)
            };
            assert_eq!(compared.reason, reason, "{compared:?}");
            assert_eq!(compared.better, reason.better(), "{reason}");
            let fact = compared
                .decided
                .unwrap_or_else(|| panic!("{reason} decides"));
            let shown = [&compared.held, &compared.release].map(|side| fact_cell(fact, side));
            assert_eq!(shown, cells, "{reason}");
            assert_eq!(
                comparison_line(&compared),
                format!("{reason} · {} → {}", cells[0], cells[1])
            );
            seen.push(reason);
        }
        // Decide's own, and the two no comparison gives since #3135.
        let decide = [
            ComparisonReason::LanguageUp,
            ComparisonReason::LanguageDown,
            ComparisonReason::HeldIncomplete,
            ComparisonReason::FileShared,
            ComparisonReason::Picked,
            ComparisonReason::Locked,
        ];
        for reason in ComparisonReason::ALL
            .iter()
            .filter(|reason| !decide.contains(reason))
        {
            assert!(seen.contains(reason), "{reason} has no case");
        }
    }

    #[test]
    fn builtin_profiles_compile() {
        let profiles = builtin_profiles();
        for (id, profile) in &profiles {
            assert_eq!(profile.validate(), [], "{id}");
            assert!(
                profile.description.is_some(),
                "{id} says in words what it takes"
            );
            let compiled = CompiledProfile::new(id, profile).unwrap();
            assert_eq!(compiled.unreachable(), Vec::<String>::new(), "{id}");
        }
    }

    #[test]
    fn a_release_meets_the_first_level_of_its_resolution_and_size() {
        let profile = four_k();
        // Quality, GB for a two-hour film, the Level (0 best) or why none.
        let cases: [(Quality, u64, Result<usize, Unmet>); 7] = [
            (uhd(), 20, Ok(0)),
            (uhd(), 60, Ok(0)),
            (
                uhd(),
                61,
                Err(Unmet::Over {
                    level: 0,
                    max: "30GB/h".parse().unwrap(),
                }),
            ),
            (
                uhd(),
                19,
                Err(Unmet::Under {
                    level: 0,
                    min: "10GB/h".parse().unwrap(),
                }),
            ),
            (hd(), 12, Ok(1)),
            (
                FilmParser.parse("Dune.2021.720p.WEB-DL-A").quality,
                3,
                Err(Unmet::NoLevel(Some(Resolution::P720))),
            ),
            (
                FilmParser.parse("Dune.2021.2160p.HDCAM-A").quality,
                40,
                Err(Unmet::PreRelease(Source::Cam)),
            ),
        ];
        for (quality, gb, expected) in cases {
            let fit = profile.fit(&quality, film(gb)).map(|fit| fit.level);
            assert_eq!(fit, expected, "{quality} at {gb} GB");
        }
    }

    /// BEHAVIORS.md 2.16: even a profile that takes any resolution at any size.
    #[test]
    fn a_cinema_recording_is_always_refused() {
        let any = compiled(json!({ "levels": [{ "resolution": "any" }] }));
        for (name, source) in [
            ("Saltmere.2021.HDCAM-A", Source::Cam),
            ("Saltmere.2021.1080p.HDTS-A", Source::Telesync),
            ("Saltmere.2021.TELECINE-A", Source::Telecine),
            ("Saltmere.2021.WORKPRINT-A", Source::Workprint),
        ] {
            let quality = FilmParser.parse(name).quality;
            let fit = any.fit(&quality, film(4)).map(|fit| fit.level);
            assert_eq!(fit, Err(Unmet::PreRelease(source)), "{name}");
        }
    }

    #[test]
    fn sizes_are_per_hour_of_running_time() {
        let profile = four_k();
        let three_hours = Measured {
            bytes: Some(90 * GB),
            running: Running::known(180),
            hdr_unread: false,
        };
        assert_eq!(profile.fit(&uhd(), three_hours).map(|f| f.level), Ok(0));
        assert!(
            profile.fit(&uhd(), film(90)).is_err(),
            "45 GB/h for two hours"
        );
    }

    #[test]
    fn on_target_is_within_the_tolerance() {
        let profile = four_k();
        for (gb, on_target) in [(32, true), (48, true), (40, true), (31, false), (49, false)] {
            let fit = profile.fit(&uhd(), film(gb)).unwrap();
            assert_eq!(fit.on_target, on_target, "{gb} GB");
        }
    }

    #[test]
    fn better_is_a_higher_level_or_a_score_higher_by_the_margin() {
        let profile = four_k();
        // Held, offered, whether it replaces the file: choosing.md's held rows.
        let cases = [
            ((uhd(), 42), (uhd(), 41), false),
            ((uhd(), 26), (uhd(), 39), true),
            ((uhd(), 22), (uhd(), 30), true),
            ((uhd(), 22), (uhd(), 23), false),
            ((hd(), 10), (uhd(), 30), true),
            ((uhd(), 30), (hd(), 10), false),
            ((uhd(), 40), (uhd(), 40), false),
        ];
        for ((held, held_gb), (offered, gb), expected) in cases {
            let fit = profile.fit(&offered, film(gb)).unwrap();
            let upgrade = profile.upgrade(
                (&held, film(held_gb), ORIGINAL),
                (&Quality::default(), &fit, ORIGINAL),
                &UNKNOWN,
                Kind::Film,
            );
            assert_eq!(upgrade.better, expected, "{held_gb} -> {gb}: {upgrade:?}");
        }
    }

    /// `engine.languages: [original, hungarian]`.
    fn spoken(language: bowerbird_core::Language) -> Spoken {
        use bowerbird_core::{Language, Languages, Title};
        let title: Title = serde_json::from_value(json!({
            "id": bowerbird_core::id::TitleId::generate(), "kind": "film", "name": "Made Up",
            "year": null, "ids": {}, "profile_id": null, "locked": false,
            "removed": false, "needs_pick": false, "tags": [],
        }))
        .unwrap();
        Languages::new(&[Language::Original, Language::Hungarian], &title)
            .spoken_of(&[language], false)
    }

    #[test]
    fn inside_a_level_an_earlier_language_betters_the_file_and_a_later_one_does_not() {
        use bowerbird_core::Language::{French, Hungarian, Original};
        let profile = four_k();
        // Held: GB and language; offered: GB and language; whether it replaces the file.
        let cases = [
            ((26, Original), (40, Hungarian), false),
            ((40, Hungarian), (26, Original), true),
            ((40, Hungarian), (40, Original), true),
            ((26, Hungarian), (40, Hungarian), true),
            ((40, French), (40, Hungarian), true),
            ((26, Original), (40, French), false),
        ];
        for ((held_gb, held_in), (gb, offered_in), expected) in cases {
            let fit = profile.fit(&uhd(), film(gb)).unwrap();
            let upgrade = profile.upgrade(
                (&uhd(), film(held_gb), spoken(held_in)),
                (&Quality::default(), &fit, spoken(offered_in)),
                &UNKNOWN,
                Kind::Film,
            );
            assert_eq!(
                upgrade.better, expected,
                "{held_in} {held_gb} -> {offered_in} {gb}: {upgrade:?}"
            );
        }
    }

    /// #3135: each place after the first on `engine.languages` adds `less_preferred_language`
    /// as its own row, for a held file and a Release alike. The first adds none, and a file in a
    /// language off the list counts one place after the last.
    ///
    /// Mutation: `later_by` 0 for a language off the list: the French row reads 0.
    #[test]
    fn the_language_is_its_own_row_of_every_score() {
        use bowerbird_core::Language::{French, Hungarian, Original};
        let row = |profile: &CompiledProfile, language| {
            let score = (profile.facts((&uhd(), film(40), spoken(language)), &UNKNOWN))
                .score
                .unwrap();
            (score.parts.iter())
                .find(|part| part.point == Point::LessPreferredLanguage)
                .map(|part| part.points)
        };
        let profile = four_k();
        assert_eq!(
            [Original, Hungarian, French].map(|language| row(&profile, language)),
            [None, Some(-2000), Some(-4000)]
        );
        let tried = four_k().with_points(Points {
            less_preferred_language: -300,
            ..Points::default()
        });
        assert_eq!(row(&tried, Hungarian), Some(-300));
        let fit = profile.fit(&uhd(), film(40)).unwrap();
        let compared = profile.upgrade(
            (&uhd(), film(40), spoken(Original)),
            (&uhd(), &fit, spoken(Hungarian)),
            &UNKNOWN,
            Kind::Film,
        );
        let offered = compared.release.score.unwrap();
        assert_eq!(offered.of(Point::LessPreferredLanguage), -2000);
        assert_eq!(compared.reason, ComparisonReason::ScoreShort);
    }

    #[test]
    fn a_higher_level_betters_a_file_in_an_earlier_language() {
        use bowerbird_core::Language::{Hungarian, Original};
        let profile = four_k();
        let fit = profile.fit(&uhd(), film(40)).unwrap();
        let held = (&hd(), film(10), spoken(Original));
        let upgrade = profile.upgrade(
            held,
            (&Quality::default(), &fit, spoken(Hungarian)),
            &UNKNOWN,
            Kind::Film,
        );
        assert!(upgrade.better, "{upgrade:?}");
        let done = profile.upgrade_when_done(
            held,
            (&Quality::default(), &fit, spoken(Hungarian)),
            &UNKNOWN,
            LevelOrLanguage,
            Kind::Film,
        );
        assert!(done.better, "{done:?}");
    }

    /// #1585: a file in a later language is not good enough, as one below the top Level is
    /// not. A done Want takes an earlier language, and for a file off target one on target
    /// (#2142).
    #[test]
    fn a_file_in_a_later_language_wants_the_first_one_open_or_done() {
        use bowerbird_core::Language::{French, Hungarian, Original};
        let profile = four_k();
        let on_target = film(40);
        assert!(!profile.wants_better(&uhd(), on_target, spoken(Original)));
        assert!(profile.wants_better(&uhd(), on_target, spoken(Hungarian)));
        assert!(
            !profile.wants_better(&uhd(), on_target, spoken(French)),
            "not listed"
        );
        assert!(!profile.wants_better_when_done(
            &uhd(),
            on_target,
            spoken(Original),
            LevelOrLanguage
        ));
        assert!(profile.wants_better_when_done(
            &uhd(),
            on_target,
            spoken(Hungarian),
            LevelOrLanguage
        ));
        let fit = profile.fit(&uhd(), on_target).unwrap();
        let dub = (&uhd(), on_target, spoken(Hungarian));
        let done = profile.upgrade_when_done(
            dub,
            (&Quality::default(), &fit, spoken(Original)),
            &UNKNOWN,
            LevelOrLanguage,
            Kind::Film,
        );
        assert!(done.better, "{done:?}");
        let off_target = (&uhd(), film(26), spoken(Original));
        let done = profile.upgrade_when_done(
            off_target,
            (&Quality::default(), &fit, spoken(Original)),
            &UNKNOWN,
            LevelOrLanguage,
            Kind::Film,
        );
        assert!(done.better, "{done:?}");
        let lower = profile.fit(&hd(), film(10)).unwrap();
        let done = profile.upgrade_when_done(
            dub,
            (&Quality::default(), &lower, spoken(Original)),
            &UNKNOWN,
            LevelOrLanguage,
            Kind::Film,
        );
        assert!(!done.better, "{done:?}");
    }

    /// #2103: with `engine.upgrade_language_when_done` off, a done Want takes no language swap,
    /// an earlier language nor the same one alone, but still a higher Level.
    ///
    /// Mutation: `better_language` not reading `when_done`: both language upgrades are taken off.
    #[test]
    fn a_done_want_swaps_for_a_language_only_with_the_switch() {
        use bowerbird_core::Language::{Hungarian, Original};
        let profile = four_k();
        let on_target = film(40);
        let fit = profile.fit(&uhd(), on_target).unwrap();
        let beside = Spoken {
            alone: false,
            ..spoken(Original)
        };
        for held_in in [spoken(Hungarian), beside] {
            let held = (&uhd(), on_target, held_in);
            for (when_done, takes) in [(LevelOrLanguage, true), (LevelOnly, false)] {
                let done = profile.upgrade_when_done(
                    held,
                    (&Quality::default(), &fit, spoken(Original)),
                    &UNKNOWN,
                    when_done,
                    Kind::Film,
                );
                assert_eq!(done.better, takes, "{held_in:?} {when_done:?}: {done:?}");
                assert_eq!(
                    profile.wants_better_when_done(&uhd(), on_target, held_in, when_done),
                    takes
                );
            }
        }
        let below = (&hd(), film(10), beside);
        let done = profile.upgrade_when_done(
            below,
            (&Quality::default(), &fit, beside),
            &UNKNOWN,
            LevelOnly,
            Kind::Film,
        );
        assert!(done.better, "{done:?}");
    }

    /// #2142: a done Want's file off target still wants a Release scoring higher by the
    /// minimum increase at its Level; one on target, or at a Level with no target, wants
    /// nothing there. A Release that comes takes a file on target by score too (#2756).
    ///
    /// Mutation: `off_target` always false: the 11 GB/h rows fail. `upgrade_when_done`
    /// keeping a file on target: the 42 GB row fails.
    #[test]
    fn a_done_wants_file_takes_one_scoring_higher_by_the_minimum_increase() {
        let profile = four_k();
        // Target 20 GB/h, band 16 to 24: film(22) is 11 GB/h, film(40) 20, film(31) 15.5.
        let wants = |gb| profile.wants_better_when_done(&uhd(), film(gb), ORIGINAL, LevelOnly);
        assert!(wants(22), "off target");
        assert!(!wants(40), "on target");
        let takes = |held: u64, offered: u64| {
            let fit = profile.fit(&uhd(), film(offered)).unwrap();
            let held = (&uhd(), film(held), ORIGINAL);
            (profile.upgrade_when_done(
                held,
                (&Quality::default(), &fit, ORIGINAL),
                &UNKNOWN,
                LevelOnly,
                Kind::Film,
            ))
            .better
        };
        assert!(takes(22, 40), "on target replaces off target");
        assert!(takes(22, 31), "550 over 100");
        assert!(takes(22, 28), "400 over 100");
        assert!(!takes(22, 23), "150 over 100: short of 100 more");
        assert!(takes(42, 40), "on target: 1000 over 900");
        assert!(!takes(40, 42), "on target: 900 under 1000");
        let plain = plain();
        assert!(!plain.off_target(&hd(), at(3.0)), "no target");
        assert!(!plain.wants_better_when_done(&hd(), at(3.0), ORIGINAL, LevelOnly));
    }

    /// #2642: a held file at `4k-bluray`'s Level 2, on its target and HDR, is still searched
    /// for Level 1, open or done.
    #[test]
    fn a_held_4k_bluray_level_2_file_on_target_still_wants_better() {
        let profile = (crate::Profiles::builtin())
            .compiled(&ProfileId::new("4k-bluray"))
            .unwrap();
        let web = FilmParser
            .parse("Dune.2021.2160p.WEB-DL.DDP5.1.HDR.H.265-GRP")
            .quality;
        let fit = profile.fit(&web, film(20)).unwrap();
        assert_eq!(
            (fit.level, fit.on_target, fit.hdr_preferred),
            (1, true, true)
        );
        assert!(profile.wants_better(&web, film(20), ORIGINAL));
        assert!(profile.wants_better_when_done(&web, film(20), ORIGINAL, LevelOnly));
        let disc = FilmParser
            .parse("Dune.2021.2160p.UHD.BluRay.HDR.x265-GRP")
            .quality;
        assert!(!profile.wants_better(&disc, film(60), ORIGINAL));
    }

    /// #2756: a file on target wants nothing better, but a copy at its Level scoring 100 more
    /// replaces it, open or done, and one 99 more does not.
    ///
    /// Mutation: `Score::replaces` with `>` for `>=`: the 100 row is kept. `upgrade` keeping
    /// a file on target: every row is kept.
    #[test]
    fn a_file_on_target_is_replaced_by_a_copy_scoring_100_more_and_kept_by_99() {
        let profile = four_k();
        let held = (&uhd(), film(40), ORIGINAL);
        assert!(
            !profile.wants_better(&uhd(), film(40), ORIGINAL),
            "on target"
        );
        let fit = profile.fit(&uhd(), film(40)).unwrap();
        let offered = (&Quality::default(), &fit, ORIGINAL);
        for (more, expected) in [(100, true), (99, false)] {
            let upgrade = profile.upgrade(held, offered, &pref(0, more), Kind::Film);
            assert_eq!(upgrade.better, expected, "{more}: {upgrade:?}");
            let done =
                profile.upgrade_when_done(held, offered, &pref(0, more), LevelOnly, Kind::Film);
            assert_eq!(done.better, expected, "done, {more}: {done:?}");
        }
    }

    /// #2756: HDR is points like any other. At a Level that prefers it, against a file read
    /// as without HDR on target, 1000, an HDR10 copy at 21.5 GB/h, 1050, is kept out and one
    /// at 21 GB/h, 1100, replaces it.
    ///
    /// Mutation: `upgrade` answering `score_up` for HDR over a file without it at a Level
    /// that prefers it: the 43 GB copy replaces.
    #[test]
    fn an_hdr_copy_less_than_100_above_a_file_without_hdr_does_not_replace_it() {
        let profile = compiled(json!({ "levels": [
            { "resolution": "2160p", "min": "10GB/h", "max": "30GB/h", "target": "20GB/h",
              "prefer_hdr": true },
        ] }));
        let hdr10 = FilmParser.parse("Dune.2021.2160p.WEB-DL.HDR10-A").quality;
        for (gb, expected) in [(43, false), (42, true)] {
            let fit = profile.fit(&hdr10, film(gb)).unwrap();
            let upgrade = profile.upgrade(
                (&uhd(), film(40), ORIGINAL),
                (&hdr10, &fit, ORIGINAL),
                &UNKNOWN,
                Kind::Film,
            );
            assert_eq!(upgrade.better, expected, "{gb} GB: {upgrade:?}");
        }
    }

    /// #2756: the minimum increase is the Title's Kind's: 100 for films, 300 for shows, a
    /// copy 200 more replaces a film and not an episode.
    ///
    /// Mutation: `min_increase` reading the film's number for every Kind: the show row
    /// replaces.
    #[test]
    fn films_and_shows_each_use_their_own_minimum_increase() {
        let increase: MinIncrease =
            serde_json::from_value(json!({ "film": 100, "show": 300 })).unwrap();
        let profile = four_k().with_min_increase(increase);
        let fit = profile.fit(&uhd(), film(40)).unwrap();
        for (kind, expected) in [(Kind::Film, true), (Kind::Show, false)] {
            let upgrade = profile.upgrade(
                (&uhd(), film(40), ORIGINAL),
                (&Quality::default(), &fit, ORIGINAL),
                &pref(0, 200),
                kind,
            );
            assert_eq!(upgrade.better, expected, "{kind}: {upgrade:?}");
        }
    }

    /// #2756, BEHAVIORS 2.3: a higher Level replaces a lower one whatever the scores, and a
    /// lower Level never replaces a higher one.
    ///
    /// Mutation: `upgrade` judging the score before the Level: the 1080p file at 3000 keeps
    /// the 4K copy out.
    #[test]
    fn a_higher_level_replaces_a_lower_one_whatever_the_scores() {
        let profile = four_k();
        let uhd_fit = profile.fit(&uhd(), film(22)).unwrap();
        let hd_fit = profile.fit(&hd(), at(5.0)).unwrap();
        let up = profile.upgrade(
            (&hd(), at(5.0), ORIGINAL),
            (&Quality::default(), &uhd_fit, ORIGINAL),
            &pref(2000, -1000),
            Kind::Film,
        );
        assert_eq!(up.reason, ComparisonReason::LevelUp, "{up:?}");
        let down = profile.upgrade(
            (&uhd(), film(22), ORIGINAL),
            (&Quality::default(), &hd_fit, ORIGINAL),
            &pref(-1000, 2000),
            Kind::Film,
        );
        assert_eq!(down.reason, ComparisonReason::LevelDown, "{down:?}");
    }

    #[test]
    fn nothing_outside_every_levels_range_meets_one() {
        let profile = four_k();
        for gb in 1..=200 {
            for quality in [uhd(), hd()] {
                let per_hour = gb as f64 / 2.0;
                let in_range = match quality.resolution {
                    Some(Resolution::P2160) => (10.0..=30.0).contains(&per_hour),
                    _ => (2.5..=10.0).contains(&per_hour),
                };
                assert_eq!(profile.fit(&quality, film(gb)).is_ok(), in_range, "{gb}");
            }
        }
    }

    #[test]
    fn a_level_without_a_target_has_no_on_target_zone() {
        let any = compiled(json!({ "levels": [{ "resolution": "any" }] }));
        let held = hd();
        assert!(!any.wants_better(&held, film(10), ORIGINAL));
        let fit = any.fit(&uhd(), film(40)).unwrap();
        assert!(
            !any.upgrade(
                (&held, film(10), ORIGINAL),
                (&Quality::default(), &fit, ORIGINAL),
                &UNKNOWN,
                Kind::Film
            )
            .better
        );
        let unsized_ = Measured {
            bytes: None,
            running: Running::known(120),
            hdr_unread: false,
        };
        assert!(any.fit(&uhd(), unsized_).is_ok(), "no range, so any size");
        let cam = FilmParser.parse("Dune.2021.HDCAM-A").quality;
        assert!(
            any.wants_better(&cam, film(1), ORIGINAL),
            "a cam is replaced"
        );
        assert!(
            any.upgrade(
                (&cam, film(1), ORIGINAL),
                (&Quality::default(), &fit, ORIGINAL),
                &UNKNOWN,
                Kind::Film
            )
            .better
        );
    }

    /// Its target is past its max, so a held file is never searched for again but a cam.
    #[test]
    fn the_builtin_any_stops_wanting_better_once_it_holds_a_file() {
        let id = ProfileId::new("any");
        let any = CompiledProfile::new(&id, &builtin_profiles()[&id]).unwrap();
        assert!(
            !any.wants_better(&hd(), film(10), ORIGINAL),
            "1080p web at 5 GB/h"
        );
        let remux = FilmParser.parse("Dune.2021.2160p.BluRay.REMUX-A").quality;
        let largest = any.fit(&remux, film(100)).unwrap();
        assert!(
            !any.upgrade(
                (&hd(), film(10), ORIGINAL),
                (&Quality::default(), &largest, ORIGINAL),
                &UNKNOWN,
                Kind::Film
            )
            .better
        );
        let cam = FilmParser.parse("Dune.2021.HDCAM-A").quality;
        assert!(any.wants_better(&cam, film(2), ORIGINAL));
        let small = any.fit(&hd(), film(4)).unwrap();
        assert!(
            any.on_target_points(&largest) > any.on_target_points(&small),
            "the largest is closest (#311)"
        );
    }

    /// #1005's Profile: 1080p 0.9 to 10 GB/h and 720p 0.7 to 8, neither with a target.
    fn plain() -> CompiledProfile {
        compiled(json!({ "levels": [
            { "resolution": "1080p", "min": "0.9GB/h", "max": "10GB/h" },
            { "resolution": "720p", "min": "0.7GB/h", "max": "8GB/h" },
        ] }))
    }

    /// A two-hour film at `gb_per_hour`.
    fn at(gb_per_hour: f64) -> Measured {
        Measured {
            bytes: Some(bytes(gb_per_hour * 2.0)),
            running: Running::known(120),
            hdr_unread: false,
        }
    }

    /// The best of `sizes` in GB/h, offered as 1080p films; the smaller have more seeders.
    fn best_of(profile: &CompiledProfile, sizes: &[f64]) -> f64 {
        use crate::rank::Rank;
        use bowerbird_core::id::{IndexerId, ReleaseId};
        let ranked = sizes.iter().enumerate().map(|(index, &size)| {
            let quality = hd();
            let fit = profile.fit(&quality, at(size)).unwrap();
            let scored = Scored {
                quality: &quality,
                fit: &fit,
                spoken: ORIGINAL,
                full_season: false,
                tracker: 0,
            };
            let listed = crate::rank::Listed {
                revision: 1,
                seeders: Some(10_u32.pow(4 - u32::try_from(index).unwrap())),
                release_id: ReleaseId::of(&IndexerId::new("a"), &index.to_string()),
            };
            let rank = Rank::new(profile, scored, listed);
            (rank, size)
        });
        ranked.max_by(|a, b| a.0.cmp(&b.0)).unwrap().1
    }

    #[test]
    fn without_a_target_the_largest_in_range_wins() {
        let profile = plain();
        assert_eq!(best_of(&profile, &[1.4, 2.7, 6.0]), 6.0);
        assert!(profile.takes_largest(0) && profile.takes_largest(1));
    }

    #[test]
    fn with_a_target_the_closest_still_wins() {
        let profile = four_k();
        assert_eq!(best_of(&profile, &[2.7, 6.0, 9.0]), 6.0, "closest");
        assert_eq!(best_of(&profile, &[4.7, 6.0, 9.0]), 4.7, "on target");
        assert_eq!(best_of(&profile, &[3.0, 7.0]), 7.0, "same distance");
        assert!(!profile.takes_largest(0) && !profile.takes_largest(1));
    }

    /// #2756: at a Level with no target a file in range wants nothing better, and a copy
    /// replaces it by the score and the minimum increase alone: larger alone is no better.
    ///
    /// Mutation: `upgrade` keeping a file at a Level with no target: the tracker row reads
    /// `score_short`.
    #[test]
    fn without_a_target_the_score_and_the_minimum_increase_decide() {
        let profile = plain();
        assert!(!profile.wants_better(&hd(), at(2.7), ORIGINAL));
        let larger = profile.fit(&hd(), at(6.0)).unwrap();
        let judged = |offered_tracker| {
            profile.upgrade(
                (&hd(), at(2.7), ORIGINAL),
                (&Quality::default(), &larger, ORIGINAL),
                &pref(0, offered_tracker),
                Kind::Film,
            )
        };
        assert_eq!(judged(0).reason, ComparisonReason::ScoreShort);
        assert_eq!(judged(100).reason, ComparisonReason::ScoreUp);
        // #3080: the table shows the minimum it was judged by.
        assert_eq!(judged(100).min_increase, Some(MinIncrease::DEFAULT));
    }

    /// #2106's table: 1080p of 1.8 to 10 GB/h, target 5, the default tolerance: the band is 4
    /// to 6 GB/h. A Release scoring higher by the minimum increase replaces the file.
    #[test]
    fn outside_the_band_a_release_scoring_higher_by_the_margin_replaces() {
        let level = |target: Option<&str>| {
            let mut level = json!({ "resolution": "1080p", "min": "1.8GB/h", "max": "10GB/h" });
            if let Some(target) = target {
                level["target"] = json!(target);
            }
            compiled(json!({ "levels": [level] }))
        };
        let cases = [
            (5.3, 5.0, Some("5GB/h"), false),
            (2.0, 3.5, Some("5GB/h"), true),
            (3.0, 3.3, Some("5GB/h"), false),
            (9.0, 6.0, Some("5GB/h"), true),
            (3.0, 8.0, None, false),
            // 375 over 62.
            (2.0, 3.0, Some("5GB/h"), true),
        ];
        for (held, offered, target, expected) in cases {
            let profile = level(target);
            let fit = profile.fit(&hd(), at(offered)).unwrap();
            let upgrade = profile.upgrade(
                (&hd(), at(held), ORIGINAL),
                (&Quality::default(), &fit, ORIGINAL),
                &UNKNOWN,
                Kind::Film,
            );
            assert_eq!(upgrade.better, expected, "{held} -> {offered}: {upgrade:?}");
        }
        let profile = level(Some("5GB/h"));
        let fit = profile.fit(&hd(), at(3.5)).unwrap();
        let upgrade = profile.upgrade(
            (&hd(), at(2.0), ORIGINAL),
            (&Quality::default(), &fit, ORIGINAL),
            &UNKNOWN,
            Kind::Film,
        );
        assert_eq!(upgrade.reason, ComparisonReason::ScoreUp);
        assert_eq!(
            bowerbird_core::words::comparison_line(&upgrade),
            "score_up · 62 → 531"
        );
        assert_eq!(
            upgrade.held.target.map(|t| t.rate.to_string()),
            Some("5GB/h".into())
        );
    }

    /// #1664, #2657: at the same Level and language each side's Tracker number adds to its score,
    /// as `Rank` adds it. A file on target is judged by score too (#2756).
    #[test]
    fn at_a_level_and_language_a_trackers_number_adds_to_the_score() {
        use bowerbird_core::Language::{Hungarian, Original};
        let profile = four_k();
        let on_target = profile.fit(&hd(), at(5.0)).unwrap();
        let off_target = profile.fit(&hd(), at(3.0)).unwrap();
        let preferred = pref;
        // 1080p, target 5: 3 GB/h is 200, 5 GB/h 1000.
        let cases = [
            ((at(3.0), 1000), (on_target, 0), false),
            ((at(5.0), 0), (off_target, 1000), true),
            ((at(3.0), 0), (on_target, 0), true),
            ((at(3.0), 1000), (on_target, 1000), true),
            ((at(5.0), 1000), (off_target, 1000), false),
        ];
        for ((held, held_preferred), (offered, offered_preferred), expected) in cases {
            let upgrade = profile.upgrade(
                (&hd(), held, ORIGINAL),
                (&Quality::default(), &offered, ORIGINAL),
                &preferred(held_preferred, offered_preferred),
                Kind::Film,
            );
            assert_eq!(upgrade.better, expected, "{upgrade:?}");
        }
        let higher = profile.fit(&uhd(), film(40)).unwrap();
        let upgrade = profile.upgrade(
            (&hd(), at(3.0), ORIGINAL),
            (&Quality::default(), &higher, ORIGINAL),
            &preferred(1000, 0),
            Kind::Film,
        );
        assert!(upgrade.better, "a higher Level from any Tracker");
        let upgrade = profile.upgrade(
            (&hd(), at(3.0), spoken(Hungarian)),
            (&Quality::default(), &on_target, spoken(Original)),
            &preferred(1000, 0),
            Kind::Film,
        );
        assert!(upgrade.better, "an earlier language from any Tracker");
        let done = profile.upgrade_when_done(
            (&hd(), at(5.0), ORIGINAL),
            (&Quality::default(), &off_target, ORIGINAL),
            &preferred(0, 1000),
            LevelOrLanguage,
            Kind::Film,
        );
        assert!(done.better, "a done Want takes 1200 over 1000 too");
    }

    #[test]
    fn without_a_target_a_higher_level_still_replaces() {
        let profile = plain();
        let held = FilmParser.parse("Dune.2021.720p.WEB-DL-A").quality;
        assert!(profile.wants_better(&held, at(3.0), ORIGINAL));
        let offered = profile.fit(&hd(), at(2.0)).unwrap();
        assert!(
            profile
                .upgrade(
                    (&held, at(3.0), ORIGINAL),
                    (&Quality::default(), &offered, ORIGINAL),
                    &UNKNOWN,
                    Kind::Film
                )
                .better
        );
    }

    /// #1057, question C: a file that meets no Level is replaced by one that meets any, by an
    /// open Want and a done one alike.
    #[test]
    fn a_file_outside_every_level_is_replaced_by_any_level() {
        let profile = plain();
        let low = profile.fit(
            &FilmParser.parse("Dune.2021.720p.WEB-DL-A").quality,
            at(2.0),
        );
        let offered = low.unwrap();
        for size in [0.5, 12.0] {
            assert!(profile.wants_better(&hd(), at(size), ORIGINAL), "{size}");
            assert!(
                profile.wants_better_when_done(&hd(), at(size), ORIGINAL, LevelOrLanguage),
                "{size}"
            );
            let upgrade = profile.upgrade(
                (&hd(), at(size), ORIGINAL),
                (&Quality::default(), &offered, ORIGINAL),
                &UNKNOWN,
                Kind::Film,
            );
            assert!(upgrade.better, "{size}");
            assert_eq!(upgrade.reason, ComparisonReason::HeldNoLevel, "{upgrade:?}");
            assert!(
                profile
                    .upgrade_when_done(
                        (&hd(), at(size), ORIGINAL),
                        (&Quality::default(), &offered, ORIGINAL),
                        &UNKNOWN,
                        LevelOrLanguage,
                        Kind::Film
                    )
                    .better
            );
        }
        let held = profile.fit(&hd(), at(2.7)).unwrap();
        assert!(
            !profile.wants_better_when_done(&hd(), at(2.7), ORIGINAL, LevelOrLanguage),
            "top Level"
        );
        assert!(
            !profile
                .upgrade_when_done(
                    (&hd(), at(2.7), ORIGINAL),
                    (&Quality::default(), &held, ORIGINAL),
                    &UNKNOWN,
                    LevelOrLanguage,
                    Kind::Film
                )
                .better
        );
    }

    #[test]
    fn a_met_level_reads_its_target_or_that_the_largest_wins() {
        let why = |profile: &CompiledProfile, size: f64| {
            profile.explain(&hd(), at(size)).swap_remove(0).why
        };
        assert_eq!(why(&plain(), 5.0), "meets it; the largest in range wins");
        let aimed = compiled(json!({ "levels": [
            { "resolution": "1080p", "min": "2.5GB/h", "max": "10GB/h",
              "target": "5GB/h" },
        ] }));
        assert_eq!(
            why(&aimed, 5.0),
            "meets it, on target (5GB/h, 10GB for 2 hrs)"
        );
        assert_eq!(
            why(&aimed, 8.0),
            "meets it, off target (5GB/h, 10GB for 2 hrs)"
        );
    }

    #[test]
    fn a_miss_says_why_with_the_numbers_for_the_title() {
        let profile = four_k();
        let measured = film(66);
        let unmet = profile.fit(&uhd(), measured).unwrap_err();
        assert_eq!(profile.unmet_words(unmet, measured), "33GB/h, max 30GB/h");
        let assumed = Measured {
            bytes: Some(GB),
            running: Running::assumed_for(Kind::Show, 1),
            hdr_unread: false,
        };
        let unmet = profile.fit(&hd(), assumed).unwrap_err();
        assert_eq!(
            profile.unmet_words(unmet, assumed),
            "1.33GB/h, min 2.5GB/h, running time assumed"
        );
        let unmet = profile
            .fit(
                &FilmParser.parse("Dune.2021.720p.WEB-DL-A").quality,
                measured,
            )
            .unwrap_err();
        assert_eq!(profile.unmet_words(unmet, measured), "no Level for 720p");
    }

    #[test]
    fn a_level_behind_one_that_takes_all_it_would_is_warned_about() {
        let profile = compiled(json!({ "levels": [
            { "resolution": "any" },
            { "resolution": "1080p", "target": "4GB/h" },
        ] }));
        assert_eq!(
            profile.unreachable(),
            ["Level 2, 1080p is never met: Level 1, any takes everything it would"]
        );
    }

    /// `profile`'s score for `quality` measured as `measured`, alone in the original language,
    /// from no Tracker.
    fn scored(profile: &CompiledProfile, quality: &Quality, measured: Measured) -> Score {
        let fit = profile.fit(quality, measured).unwrap();
        profile.score(Scored {
            quality,
            fit: &fit,
            spoken: ORIGINAL,
            full_season: false,
            tracker: 0,
        })
    }

    /// #2657: `on_target` in full at the target, falling in a straight line to 0 at the min
    /// and at the max. In a Level of 4 to 45 GB/h near 10, 7 and 27.5 each get half.
    ///
    /// Mutation: the share measured from the min on both sides: 27.5 GB/h reads 1000.
    #[test]
    fn on_target_is_graded_down_to_the_levels_ends() {
        let level = |target: Option<&str>| {
            let mut level = json!({ "resolution": "2160p", "min": "4GB/h", "max": "45GB/h" });
            if let Some(target) = target {
                level["target"] = json!(target);
            }
            compiled(json!({ "levels": [level] }))
        };
        let profile = level(Some("10GB/h"));
        let on_target =
            |gb_per_hour: f64| scored(&profile, &uhd(), at(gb_per_hour)).of(Point::OnTarget);
        assert_eq!(
            [10.0, 7.0, 27.5, 4.0, 45.0].map(on_target),
            [1000, 500, 500, 0, 0]
        );
        let no_target = level(None);
        assert_eq!(scored(&no_target, &uhd(), at(10.0)), Score::default());
    }

    /// #2657: under `4k-web`, 2160p Dolby Vision over HDR10 at 12.97 GB/h scores
    /// 1165 (915 + 200 + 50) and ranks first; plain HDR10 at 9.6 GB/h scores 1133 (933 + 200).
    ///
    /// Mutation: `dolby_vision` read as 0: 1115 ranks second.
    #[test]
    fn dolby_vision_ranks_over_hdr10_by_its_score() {
        let profile = (crate::Profiles::builtin())
            .compiled(&ProfileId::new("4k-web"))
            .unwrap();
        let q = |name: &str| FilmParser.parse(name).quality;
        let dolby_vision = q("Glass.Orchard.2019.2160p.WEB-DL.DV.HDR10.H.265-GRP");
        let hdr10 = q("Glass.Orchard.2019.2160p.WEB-DL.HDR10.H.265-GRP");
        let (dv, plain) = (
            scored(&profile, &dolby_vision, at(12.97)),
            scored(&profile, &hdr10, at(9.6)),
        );
        assert_eq!((dv.total, plain.total), (11165, 11133), "{dv:?} {plain:?}");
        assert_eq!(dv.of(Point::DolbyVision), 50);
    }

    /// #2886: `DV HDR10P` scores the HDR10+ base, not Dolby Vision alone.
    ///
    /// Mutation: `HDR10P` unread in the parser: `dolby_vision_alone` scores, `hdr10_plus` does not.
    #[test]
    fn a_dolby_vision_hdr10p_release_scores_its_hdr10_plus_base() {
        let profile = (crate::Profiles::builtin())
            .compiled(&ProfileId::new("4k-web"))
            .unwrap();
        let quality = FilmParser
            .parse("Glass Orchard 2019 Hybrid 2160p UHD BluRay DTS-HD MA 5 1 DV HDR10P x265-GRP")
            .quality;
        let score = scored(&profile, &quality, at(12.97));
        assert_eq!(score.of(Point::Hdr), 200, "{score:?}");
        assert_eq!(score.of(Point::DolbyVision), 50, "{score:?}");
        assert_eq!(score.of(Point::Hdr10Plus), 10, "{score:?}");
        assert_eq!(score.of(Point::DolbyVisionAlone), 0, "{score:?}");
    }

    /// #2657: each number may be negative or positive, and 0 turns its row off.
    ///
    /// Mutation: `Score::add` keeping a row of 0: the 0 case lists `hdr`.
    #[test]
    fn each_number_is_signed_and_zero_turns_its_row_off() {
        let hdr10 = FilmParser.parse("Dune.2021.2160p.WEB-DL.HDR10-A").quality;
        for hdr in [-200, 300, 0] {
            let profile =
                compiled(json!({ "levels": [{ "resolution": "2160p", "prefer_hdr": true }] }))
                    .with_points(Points {
                        hdr,
                        ..Points::default()
                    });
            let score = scored(&profile, &hdr10, film(40));
            assert_eq!(score.total, i64::from(hdr), "{score:?}");
            let rows: Vec<Point> = score.parts.iter().map(|part| part.point).collect();
            assert_eq!(rows.contains(&Point::Hdr), hdr != 0, "{score:?}");
        }
    }

    /// One score, Level a part of it: each Level above the Profile's lowest adds 10,000. The
    /// One Level adds no row.
    ///
    /// Mutation: the Level row counted from the highest Level: the three-Level case reads
    /// [0, 10000, 20000].
    #[test]
    fn each_level_above_the_lowest_adds_ten_thousand() {
        let sd = FilmParser.parse("Dune.2021.720p.WEB-DL-A").quality;
        let level = |levels: serde_json::Value, quality: &Quality| {
            scored(&compiled(json!({ "levels": levels })), quality, film(40)).of(Point::Level)
        };
        let three =
            json!([{ "resolution": "2160p" }, { "resolution": "1080p" }, { "resolution": "720p" }]);
        assert_eq!(
            [&uhd(), &hd(), &sd].map(|quality| level(three.clone(), quality)),
            [20_000, 10_000, 0]
        );
        let two = json!([{ "resolution": "2160p" }, { "resolution": "1080p" }]);
        assert_eq!([&uhd(), &hd()].map(|q| level(two.clone(), q)), [10_000, 0]);
        let one = compiled(json!({ "levels": [{ "resolution": "2160p" }] }));
        let score = scored(&one, &uhd(), film(40));
        assert!(
            !score.parts.iter().any(|part| part.point == Point::Level),
            "{score:?}"
        );
    }

    /// A Tracker number past 4,999 is held there, so a 1080p Release with +20,000 from its
    /// Tracker still scores below a 2160p one with -20,000.
    ///
    /// Mutation: no cap: the 1080p one scores 20,000 against -10,000.
    #[test]
    fn the_other_points_are_capped_so_a_level_below_never_outscores() {
        let profile = compiled(json!({ "levels": [
            { "resolution": "2160p" }, { "resolution": "1080p" },
        ] }));
        let with = |quality: &Quality, tracker: i64| {
            let fit = profile.fit(quality, film(40)).unwrap();
            profile.score(Scored {
                quality,
                fit: &fit,
                spoken: ORIGINAL,
                full_season: false,
                tracker,
            })
        };
        let (liked, disliked) = (with(&hd(), 20_000), with(&uhd(), -20_000));
        assert_eq!((liked.total, disliked.total), (4_999, 5_001));
        assert_eq!(liked.of(Point::Capped), 4_999 - 20_000, "{liked:?}");
    }

    /// A held 1080p file is replaced by a 2160p Release whatever the minimum increase: the
    /// Level decides, as before Level was points.
    #[test]
    fn a_held_file_a_level_down_is_replaced_whatever_the_minimum_increase() {
        let profile = four_k().with_min_increase(MinIncrease {
            film: 50_000,
            show: 50_000,
        });
        let fit = profile.fit(&uhd(), film(40)).unwrap();
        let compared = profile.upgrade(
            (&hd(), film(10), ORIGINAL),
            (&uhd(), &fit, ORIGINAL),
            &UNKNOWN,
            Kind::Film,
        );
        assert_eq!(compared.reason, ComparisonReason::LevelUp, "{compared:?}");
    }

    /// #2253, #2657: at a Level that prefers HDR, a base under Dolby Vision scores 250 and
    /// Dolby Vision alone 150, still above no HDR. A Level that does not prefer HDR scores
    /// neither.
    ///
    /// Mutation: `dolby_vision_alone` added with a base too: the first total reads 150.
    #[test]
    fn a_base_ranks_before_dolby_vision_alone_only_inside_the_hdr_line() {
        let q = |name: &str| FilmParser.parse(name).quality;
        let over_base = q("Dune.2021.2160p.WEB-DL.DV.HDR10-A");
        let alone = q("Dune.2021.2160p.WEB-DL.DV-A");
        let level = |prefer_hdr: bool| {
            compiled(json!({ "levels": [{ "resolution": "2160p", "prefer_hdr": prefer_hdr }] }))
        };
        let totals = |profile: &CompiledProfile| {
            [&over_base, &alone, &uhd()].map(|quality| scored(profile, quality, film(40)).total)
        };
        assert_eq!(totals(&level(true)), [250, 150, 0]);
        assert_eq!(totals(&level(false)), [0, 0, 0]);
    }

    /// #2889: each side of a comparison reads its own Level's target and band, held and
    /// Release, as the score measured it.
    fn targets(held: (&str, f64), offered: (&str, f64)) -> [Option<(String, String)>; 2] {
        let profile = (crate::Profiles::builtin())
            .compiled(&ProfileId::new("4k-web"))
            .unwrap();
        let q = |name: &str| ShowParser.parse(name).quality;
        let held_quality = q(held.0);
        let offered_quality = q(offered.0);
        let fit = profile.fit(&offered_quality, at(offered.1)).unwrap();
        let compared = profile.upgrade(
            (&held_quality, at(held.1), ORIGINAL),
            (&offered_quality, &fit, ORIGINAL),
            &UNKNOWN,
            Kind::Show,
        );
        [compared.held.target, compared.release.target]
            .map(|t| t.map(|t| (t.rate.to_string(), t.tolerance.to_string())))
    }

    fn target(rate: &str) -> Option<(String, String)> {
        Some((rate.into(), "20%".into()))
    }

    /// #2889: a 1080p file at 4 GB/h against a 2160p Release at 9.5 GB/h
    /// under `4k-web`: 3 GB/h on the held side, 10 GB/h on the Release's.
    ///
    /// Mutation: the Release side given the held Level's target: it reads 3 GB/h.
    #[test]
    fn each_side_reads_against_its_own_levels_target() {
        assert_eq!(
            targets(
                ("Cinder.Coast.S01E01.1080p.WEB-DL.H.264-GRP", 4.0),
                (
                    "Cinder.Coast.S01E01.Low.Tide.DV.HDR.2160p.HMAX.WEB-DL.DDPA5.1.H.265-NTb",
                    9.998
                ),
            ),
            [target("3GB/h"), target("10GB/h")]
        );
    }

    /// #2889, Paper Boats: an incomplete file meets no Level, so it has no target; the Release
    /// keeps its own.
    ///
    /// Mutation: the Release side's target taken from the held fit: it reads none.
    #[test]
    fn an_incomplete_held_file_has_no_target_and_the_release_keeps_its_own() {
        assert_eq!(
            targets(
                ("Paper.Boats.1988.1080p.BluRay.x264-GRP", 0.2),
                (
                    "Paper.Boats.1988.1080p.Bluray.x264.DTS-HD.2.0.JPN-HUN-GRP",
                    4.0
                ),
            ),
            [None, target("3GB/h")]
        );
    }

    /// #2889, Quiet Meadow: at one Level both sides read the same target.
    ///
    /// Mutation: the held side's target dropped from `facts`: it reads none.
    #[test]
    fn a_same_level_comparison_shows_one_target_on_both_sides() {
        assert_eq!(
            targets(
                ("Quiet.Meadow.2019.2160p.WEB-DL.H.265-GRP", 7.0),
                ("Quiet Meadow 2019 HDR 2160p WEB h265-OTHER", 11.0),
            ),
            [target("10GB/h"), target("10GB/h")]
        );
    }
}
