use bowerbird_core::id::{IndexerId, ProfileId};
use bowerbird_core::words;
use bowerbird_core::{
    Comparison, ComparisonReason, Compression, Facts, Hdr, HdrSeen, Kind, Language, Level,
    LevelResolution, Percent, Point, Profile, Quality, Rate, Resolution, RuledOut, Score, Scoring,
    Size, Source, Spoken, Target, ValidationError,
};
use schemars::JsonSchema;
use serde::Serialize;

use crate::rank::{Scored, capture};
use crate::running::Measured;

const BYTES_PER_GB: f64 = 1e9;

/// A Profile with its numbers resolved, ready to judge a Quality.
#[derive(Debug, Clone)]
pub struct CompiledProfile {
    id: ProfileId,
    levels: Vec<Level>,
    tolerance_percent: f64,
    scoring: Scoring,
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
    /// No Level has its resolution, or none of those takes its compression, then given.
    NoLevel(Option<Resolution>, Option<Compression>),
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
            Self::PreRelease(_) | Self::NoLevel(..) => None,
        }
    }

    /// In a few words, as a pill: `Too big for its Level`, `Cam`.
    pub fn short(self) -> String {
        let words = match self {
            Self::PreRelease(source) => return words::capitalized(source.as_str()),
            Self::NoLevel(..) => RuledOut::NoLevel.short(None),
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

/// A held file against one at its Profile's target ([`CompiledProfile::at_target`]).
#[derive(Debug, Clone, PartialEq)]
pub struct AtTarget {
    /// Whether that file would replace it.
    pub better: bool,
    /// Whether the held one's resolution and compression are the first Level's, or it takes that
    /// Level by its size ([`CompiledProfile::fit_held`]).
    pub quality_met: bool,
    /// The size aimed for; with no target there, the held one's brought into the Level's range,
    /// and `None` when its quality is another.
    pub rate: Option<Rate>,
}

/// One Level's answer for one release, for `profile_check`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct LevelCheck {
    /// 1 is best.
    pub level: usize,
    pub resolution: LevelResolution,
    /// Absent when it takes both.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compression: Option<Compression>,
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
            scoring: Scoring::default(),
        })
    }

    /// Ranks by `scoring` in place of the defaults.
    #[must_use]
    pub fn with_scoring(self, scoring: Scoring) -> Self {
        Self { scoring, ..self }
    }

    pub fn scoring(&self) -> Scoring {
        self.scoring
    }

    /// The sum of the points that apply (BEHAVIORS 4.3): every reader's one score.
    pub fn score(&self, scored: Scored<'_>) -> Score {
        let (points, quality) = (&self.scoring, scored.quality);
        let mut score = Score::default();
        // One that meets no Level ranks below the lowest; it gets none.
        let above_lowest = (self.levels.len().saturating_sub(1)).saturating_sub(scored.fit.level);
        score.add(
            Point::Level,
            i64::from(points.level).saturating_mul(i64::try_from(above_lowest).unwrap_or(0)),
        );
        score.add_language(
            scored.spoken.language,
            i64::from(scored.spoken.points.unwrap_or(0)),
        );
        let mut add = |point, applies: bool, value: i32| {
            if applies {
                score.add(point, i64::from(value));
            }
        };
        add(Point::FullSeason, scored.full_season, points.full_season);
        add(Point::Upscaled, quality.upscaled, points.upscaled);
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
        }
        score.add(Point::OnTarget, self.on_target_points(scored.fit));
        score.add(Point::Tracker, scored.tracker);
        score
    }

    /// The most a Release's score can rise when `before` becomes this Profile's points, its
    /// Tracker's and its language's left out.
    pub fn most_gained(&self, before: &Scoring) -> i64 {
        // Every field named: a new row must be counted here.
        let Scoring {
            level,
            // Never counts against a held file.
            full_season: _,
            upscaled,
            recorded_from_tv,
            hdr,
            dolby_vision,
            hdr10_plus,
            on_target,
            films_upgrade_threshold: _,
            shows_upgrade_threshold: _,
        } = self.scoring;
        let rise = |after: i32, before: i32| i64::from(after).saturating_sub(before.into()).max(0);
        let above_lowest = i64::try_from(self.levels.len().saturating_sub(1)).unwrap_or(0);
        let mut most = rise(level, before.level).saturating_mul(above_lowest)
            + rise(upscaled, before.upscaled)
            + rise(recorded_from_tv, before.recorded_from_tv);
        if self.levels.iter().any(|level| level.prefer_hdr) {
            most += rise(hdr, before.hdr)
                + rise(dolby_vision, before.dolby_vision)
                + rise(hdr10_plus, before.hdr10_plus);
        }
        if self.levels.iter().any(|level| level.target.is_some()) {
            most += rise(on_target, before.on_target);
        }
        most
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
        let points = (f64::from(self.scoring.on_target) * share).round() as i64;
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
            Some(level) => format!("Level {}, {}", index + 1, level.kind()),
            None => format!("Level {}", index + 1),
        }
    }

    /// `Level 1, 2160p, on target`.
    pub fn fit_words(&self, fit: &Fit) -> String {
        let mut words = self.level_name(fit.level);
        if fit.on_target {
            words.push_str(", on target");
        }
        words
    }

    /// Measured bytes per hour, written to compare with `level`'s range, as in the UI.
    pub fn per_hour(&self, level: Option<usize>, bytes_per_hour: u64) -> String {
        let ends =
            (level.and_then(|index| self.levels.get(index))).map_or((None, None), Level::ends);
        words::per_hour(bytes_per_hour, ends).to_string()
    }

    /// The first Level a Release meets by its name and size, or why it meets none.
    pub fn fit(&self, quality: &Quality, measured: Measured) -> Result<Fit, Unmet> {
        self.fit_where(quality, measured, |level| level.takes(quality))
    }

    /// [`Self::fit`] for a file on disk. It also meets a Level of its resolution whose target its
    /// size is on, whatever compression its name gives: a file is not replaced only because its
    /// name does not say what it is. One that meets none takes the first Level of its resolution
    /// whose min it meets, so a file too large for its Level is off target there. The rest are
    /// below every Level.
    pub fn fit_held(&self, on_disk: &Quality, measured: Measured) -> Result<Fit, Unmet> {
        let met = self.fit_where(on_disk, measured, |level| {
            self.takes_held(level, on_disk, measured)
        });
        if matches!(met, Ok(_) | Err(Unmet::PreRelease(_))) {
            return met;
        }
        let per_hour = measured.gb_per_hour();
        let of_resolution =
            |level: &Level| (level.resolution).takes(on_disk.resolution, on_disk.source);
        let without_max = self.levels.iter().position(|level| {
            let (min, _) = level.ends();
            of_resolution(level)
                && min.is_none_or(|min| {
                    per_hour.is_some_and(|size| size >= min.gb_per_hour() - EPSILON)
                })
        });
        match without_max {
            Some(index) => Ok(self.fitted(index, measured.bytes_per_hour(), on_disk)),
            None => self.fit_where(on_disk, measured, of_resolution),
        }
    }

    fn takes_held(&self, level: &Level, on_disk: &Quality, measured: Measured) -> bool {
        level.takes(on_disk)
            || (level.resolution.takes(on_disk.resolution, on_disk.source)
                && self.is_size_on_target(level, measured))
    }

    /// In the Level's range, and in the band around its target.
    fn is_size_on_target(&self, level: &Level, measured: Measured) -> bool {
        let (Some(target), Some(per_hour)) = (level.target_gb(), measured.gb_per_hour()) else {
            return false;
        };
        let (min, max) = level.range();
        (per_hour - target).abs() <= self.band(target) + EPSILON
            && min.is_none_or(|min| per_hour >= min - EPSILON)
            && max.is_none_or(|max| per_hour <= max + EPSILON)
    }

    fn fit_where(
        &self,
        quality: &Quality,
        measured: Measured,
        takes: impl Fn(&Level) -> bool,
    ) -> Result<Fit, Unmet> {
        if let Some(source) = pre_release(quality) {
            return Err(Unmet::PreRelease(source));
        }
        let bytes_per_hour = measured.bytes_per_hour();
        let mut nearest: Option<(f64, Unmet)> = None;
        for (index, level) in self.levels.iter().enumerate() {
            if !takes(level) {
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
        Err(match nearest {
            Some((_, unmet)) => unmet,
            None => Unmet::NoLevel(quality.resolution, self.compression_missed(quality)),
        })
    }

    /// What kept `quality` from every Level of its resolution, when there is one.
    fn compression_missed(&self, quality: &Quality) -> Option<Compression> {
        (self.levels.iter())
            .any(|level| level.resolution.takes(quality.resolution, quality.source))
            .then(|| Compression::of(quality))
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

    /// Whether a better release is still looked for. A file below every Level, a cam among
    /// them, always wants better. Points never make a file want better: HDR
    /// and language are points like any other.
    pub fn wants_better(&self, on_disk: &Quality, measured: Measured) -> bool {
        match self.fit_held(on_disk, measured) {
            Ok(fit) => fit.level > 0 || (!fit.on_target && self.can_be_on_target(fit.level)),
            Err(_) => true,
        }
    }

    /// The file meets a Level whose band it could be in, and is outside it: its Want is not
    /// done, only fulfilled. A Level with no target, or one no size in range is on
    /// target for, has nothing to be off.
    pub fn off_target(&self, on_disk: &Quality, measured: Measured) -> bool {
        self.fit_held(on_disk, measured)
            .is_ok_and(|fit| !fit.on_target && self.can_be_on_target(fit.level))
    }

    /// [`Self::off_target`], and whether its size is over the target.
    pub fn over_target(&self, on_disk: &Quality, measured: Measured) -> Option<bool> {
        let fit = self.fit_held(on_disk, measured).ok()?;
        let target = self.levels.get(fit.level)?.target?;
        let off = !fit.on_target && self.can_be_on_target(fit.level);
        off.then_some(fit.bytes_per_hour? > target.bytes())
    }

    fn can_be_on_target(&self, level: usize) -> bool {
        self.levels
            .get(level)
            .is_some_and(|l| l.can_be_on_target(self.tolerance_percent))
    }

    /// A held file's facts as a comparison shows them, with its score where it meets a Level.
    pub fn facts(&self, held: HeldFile<'_>, provenance: &Provenance) -> Facts {
        let (quality, measured, _) = held;
        self.facts_at(held, self.fit_held(quality, measured).ok(), provenance)
    }

    fn facts_at(&self, held: HeldFile<'_>, fit: Option<Fit>, provenance: &Provenance) -> Facts {
        let (quality, measured, spoken) = held;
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
            over_max: fit.and_then(|fit| self.max_passed(&fit)),
        }
    }

    /// The max of the Level a file has, when its size is over it.
    fn max_passed(&self, fit: &Fit) -> Option<Rate> {
        let (_, max) = self.levels.get(fit.level)?.ends();
        max.filter(|max| fit.bytes_per_hour.is_some_and(|bytes| bytes > max.bytes()))
    }

    /// Better as a Release ranks (BEHAVIORS 2.3), by its score, Level and language among its
    /// points: from a higher Level any higher score, else one higher than the file's by
    /// `scoring`'s upgrade threshold for `kind`. Neither side counts `full_season`: an episode is no better for
    /// coming in a pack (4.5). A language the list does not take betters nothing, not even a
    /// CAM.
    pub fn upgrade(
        &self,
        held: HeldFile<'_>,
        offered: OfferedFit<'_>,
        provenance: &Provenance,
        kind: Kind,
    ) -> Comparison {
        let (on_disk, measured, _) = held;
        let fitted = self.fit_held(on_disk, measured).ok();
        self.compared(held, fitted, offered, provenance, kind)
    }

    /// [`Self::upgrade`] of a Release chosen and not downloaded yet: both sides go by their names.
    pub fn outranks(
        &self,
        chosen: HeldFile<'_>,
        offered: OfferedFit<'_>,
        provenance: &Provenance,
        kind: Kind,
    ) -> Comparison {
        let (quality, measured, _) = chosen;
        let fitted = self.fit(quality, measured).ok();
        self.compared(chosen, fitted, offered, provenance, kind)
    }

    fn compared(
        &self,
        held: HeldFile<'_>,
        fitted: Option<Fit>,
        (quality, candidate, candidate_in): OfferedFit<'_>,
        provenance: &Provenance,
        kind: Kind,
    ) -> Comparison {
        let (on_disk, _, _) = held;
        let held_facts = self.facts_at(held, fitted, provenance);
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
            over_max: None,
        };
        let reason = if candidate_in.points.is_none() {
            ComparisonReason::LanguageUnlisted
        } else if pre_release(on_disk).is_some() {
            ComparisonReason::HeldPreRelease
        } else if let (Some(held), Some(held_score)) = (fitted, &held_facts.score) {
            // Rank's own order, so choosing and replacing cannot disagree.
            if candidate.level < held.level && score.total > held_score.total {
                ComparisonReason::LevelUp
            } else if score.replaces(held_score, self.scoring.upgrade_threshold(kind)) {
                ComparisonReason::ScoreUp
            } else if candidate.level > held.level {
                ComparisonReason::LevelDown
            } else {
                ComparisonReason::ScoreShort
            }
        } else {
            ComparisonReason::HeldNoLevel
        };
        Comparison {
            min_increase: Some(self.scoring.upgrade_threshold(kind)),
            ..Comparison::new(reason, held_facts, candidate_facts)
        }
        .with_reason(reason)
    }

    /// The first Level's resolution, and its compression unless it takes both.
    pub fn first_level(&self) -> Option<(LevelResolution, Option<Compression>)> {
        (self.levels.first()).map(|level| (level.resolution, level.compression))
    }

    /// The held file against one of the first Level's quality and target size, and otherwise like
    /// it: [`Self::upgrade`] answers, so a file listed here is one a Release at the target
    /// replaces. `None` for a Profile with no Level.
    pub fn at_target(&self, on_disk: &Quality, measured: Measured, kind: Kind) -> Option<AtTarget> {
        let level = self.levels.first()?;
        let quality_met = (self.fit_held(on_disk, measured)).is_ok_and(|fit| fit.level == 0)
            || (pre_release(on_disk).is_none() && self.takes_held(level, on_disk, measured));
        let rate = level.target.or_else(|| {
            let held = Rate::per_hour(Size::from_bytes(measured.bytes_per_hour()?));
            let (min, max) = level.ends();
            let floor = min.map_or(held, |min| held.max(min));
            quality_met.then(|| max.map_or(floor, |max| floor.min(max)))
        });
        let quality = level.nearest(on_disk);
        let fit = self.fitted(0, rate.map(Rate::bytes), &quality);
        // The same on both sides, so neither language nor Tracker decides.
        let spoken = Spoken {
            language: Language::Original,
            points: Some(0),
            alone: true,
        };
        let held = (on_disk, measured, spoken);
        let provenance = Provenance::default();
        let compared = self.upgrade(held, (&quality, &fit, spoken), &provenance, kind);
        Some(AtTarget {
            better: compared.better,
            quality_met,
            rate,
        })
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
            Unmet::NoLevel(Some(resolution), Some(compression)) => {
                format!("no Level for {resolution} {compression}")
            }
            Unmet::NoLevel(Some(resolution), None) => format!("no Level for {resolution}"),
            Unmet::NoLevel(None, _) => "of unknown resolution, which no Level takes".to_owned(),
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
                } else if !level.takes(quality) {
                    match quality.resolution {
                        _ if level.resolution.takes(quality.resolution, quality.source) => {
                            format!("{}, not {}", Compression::of(quality), level.kind())
                        }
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
                    compression: level.compression,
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
            let compression = a.compression.is_none() || a.compression == b.compression;
            resolution && compression && low && high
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

#[cfg(test)]
mod tests {
    use crate::parser::{FilmParser, ShowParser};
    use bowerbird_core::ConfigKind;
    use bowerbird_core::plugin::Parser;
    use serde_json::json;

    use super::*;
    use crate::running::Running;
    use crate::shipped_profiles;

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
        points: Some(0),
        alone: true,
    };

    fn compiled(profile: serde_json::Value) -> CompiledProfile {
        let profile: Profile = serde_json::from_value(profile).unwrap();
        (CompiledProfile::new(&ProfileId::new("test"), &profile).unwrap())
            .with_scoring(examples_scoring())
    }

    /// The upgrade threshold of choosing.md's examples.
    fn examples_scoring() -> Scoring {
        Scoring {
            films_upgrade_threshold: 100,
            shows_upgrade_threshold: 100,
            ..Scoring::default()
        }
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

    /// Each rung of replacing serves its reason, the row that decided, and that row's
    /// held and candidate cells. `file_shared`, `picked` and `locked` are Decide's.
    #[test]
    fn each_reason_serves_its_constant_and_the_deciding_fact() {
        use bowerbird_core::Language::{French, Hungarian, Original};
        use bowerbird_core::words::{comparison_line, fact_cell};
        let hdr_level =
            compiled(json!({ "levels": [{ "resolution": "2160p", "prefer_hdr": true }] }));
        let largest = compiled(json!({ "levels": [
            { "resolution": "2160p", "min": "5GB/h", "max": "30GB/h", "target": "30GB/h" },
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
        // Profile, held, candidate, Trackers, reason, the deciding row's cells.
        type Case<'a> = (
            &'a CompiledProfile,
            HeldFile<'a>,
            HeldFile<'a>,
            Provenance,
            ComparisonReason,
            [&'a str; 2],
        );
        let cases: Vec<Case> = vec![
            (
                &four_k,
                (&cam, film(40), ORIGINAL),
                (&uhd, film(40), ORIGINAL),
                any(),
                ComparisonReason::HeldPreRelease,
                ["CAM", "WEB-DL"],
            ),
            (
                &four_k,
                (&sd, film(3), ORIGINAL),
                (&uhd, film(40), ORIGINAL),
                any(),
                ComparisonReason::HeldNoLevel,
                ["Below, 720p", "Level 1, 2160p"],
            ),
            (
                &four_k,
                (&hd, film(10), ORIGINAL),
                (&uhd, film(40), ORIGINAL),
                any(),
                ComparisonReason::LevelUp,
                ["Level 2, 1080p", "Level 1, 2160p"],
            ),
            (
                &four_k,
                (&uhd, film(40), ORIGINAL),
                (&hd, film(10), ORIGINAL),
                any(),
                ComparisonReason::LevelDown,
                ["Level 1, 2160p", "Level 2, 1080p"],
            ),
            (
                &four_k,
                (&uhd, film(40), ORIGINAL),
                (&uhd, film(40), spoken(French)),
                any(),
                ComparisonReason::LanguageUnlisted,
                ["original", "french"],
            ),
            (
                &four_k,
                (&uhd, film(40), spoken(Hungarian)),
                (&uhd, film(40), spoken(Original)),
                any(),
                ComparisonReason::ScoreUp,
                ["6100", "7000"],
            ),
            (
                &four_k,
                (&uhd, film(40), spoken(Original)),
                (&uhd, film(40), spoken(Hungarian)),
                any(),
                ComparisonReason::ScoreShort,
                ["7000", "6100"],
            ),
            (
                &four_k,
                (&uhd, film(26), ORIGINAL),
                (&uhd, film(26), ORIGINAL),
                pref(0, 200),
                ComparisonReason::ScoreUp,
                ["5300", "5500"],
            ),
            (
                &four_k,
                (&uhd, film(26), ORIGINAL),
                (&uhd, film(26), ORIGINAL),
                pref(200, 0),
                ComparisonReason::ScoreShort,
                ["5500", "5300"],
            ),
            (
                &hdr_level,
                (&uhd, film(40), ORIGINAL),
                (&upscaled, film(40), ORIGINAL),
                any(),
                ComparisonReason::ScoreShort,
                ["0", "-800"],
            ),
            (
                &hdr_level,
                (&uhd, film(40), ORIGINAL),
                (&hdr10, film(40), ORIGINAL),
                any(),
                ComparisonReason::ScoreUp,
                ["0", "200"],
            ),
            (
                &hdr_level,
                (&hdr10, film(40), ORIGINAL),
                (&uhd, film(40), ORIGINAL),
                any(),
                ComparisonReason::ScoreShort,
                ["200", "0"],
            ),
            (
                &hdr_level,
                (&uhd, unread, ORIGINAL),
                (&hdr10, film(40), ORIGINAL),
                any(),
                ComparisonReason::ScoreUp,
                ["0", "200"],
            ),
            (
                &four_k,
                (&uhd, film(26), ORIGINAL),
                (&uhd, film(40), ORIGINAL),
                any(),
                ComparisonReason::ScoreUp,
                ["5300", "6000"],
            ),
            (
                &four_k,
                (&uhd, film(26), ORIGINAL),
                (&uhd, film(27), ORIGINAL),
                any(),
                ComparisonReason::ScoreShort,
                ["5300", "5350"],
            ),
            (
                &four_k,
                (&uhd, film(26), ORIGINAL),
                (&uhd, film(20), ORIGINAL),
                any(),
                ComparisonReason::ScoreShort,
                ["5300", "5000"],
            ),
            (
                &four_k,
                (&uhd, film(40), ORIGINAL),
                (&uhd, film(41), ORIGINAL),
                any(),
                ComparisonReason::ScoreShort,
                ["6000", "5950"],
            ),
            (
                &largest,
                (&uhd, film(16), ORIGINAL),
                (&uhd, film(18), ORIGINAL),
                any(),
                ComparisonReason::ScoreShort,
                ["120", "160"],
            ),
        ];
        let mut seen = Vec::new();
        for (profile, held, (quality, measured, spoken), preferred, reason, cells) in cases {
            let fit = (profile.fit(quality, measured))
                .unwrap_or_else(|unmet| panic!("{reason}: {unmet:?}"));
            let candidate = (quality, &fit, spoken);
            let compared = profile.upgrade(held, candidate, &preferred, Kind::Film);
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
        // Decide's own, and the three no comparison gives any more.
        let decide = [
            ComparisonReason::LanguageUp,
            ComparisonReason::LanguageDown,
            ComparisonReason::Done,
            ComparisonReason::HeldIncomplete,
            ComparisonReason::FileShared,
            ComparisonReason::Picked,
            ComparisonReason::Locked,
            ComparisonReason::SameFile,
            ComparisonReason::MaybeSameFile,
        ];
        for reason in ComparisonReason::ALL
            .iter()
            .filter(|reason| !decide.contains(reason))
        {
            assert!(seen.contains(reason), "{reason} has no case");
        }
    }

    #[test]
    fn shipped_profiles_compile() {
        for (id, profile) in shipped_profiles()
            .into_iter()
            .chain(crate::profiles_at_setup())
        {
            let (id, profile) = (&id, &profile);
            assert_eq!(profile.validate(), [], "{id}");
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
                Err(Unmet::NoLevel(Some(Resolution::P720), None)),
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

    /// 20% unless the Profile states its own; sizes in tenths of a GB/h.
    #[test]
    fn on_target_is_within_the_tolerance() {
        let cases: [(_, _, &[u64], &[u64]); 3] = [
            (None, "20GB/h", &[160, 200, 240], &[155, 245]),
            (None, "9GB/h", &[73, 90, 107], &[71, 109]),
            (Some("10%"), "9GB/h", &[82, 98], &[73, 107]),
        ];
        for (tolerance, target, on, off) in cases {
            let mut profile = json!({ "levels": [{ "resolution": "2160p", "min": "4GB/h",
                                                   "max": "45GB/h", "target": target }] });
            if let Some(tolerance) = tolerance {
                profile["tolerance"] = json!(tolerance);
            }
            let profile = compiled(profile);
            for (sizes, on_target) in [(on, true), (off, false)] {
                for tenths in sizes {
                    let measured = Measured {
                        bytes: Some(tenths * 2 * GB / 10),
                        ..film(0)
                    };
                    let fit = profile.fit(&uhd(), measured).unwrap();
                    assert_eq!(fit.on_target, on_target, "{tolerance:?} {target}: {tenths}");
                }
            }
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

    /// `language` where `original` has 1000 points and `hungarian` 100.
    fn spoken(language: bowerbird_core::Language) -> Spoken {
        use bowerbird_core::{Language, LanguagePoints, Languages, Title};
        let title: Title = serde_json::from_value(json!({
            "id": bowerbird_core::id::TitleId::generate(), "kind": "film", "name": "Made Up",
            "year": null, "ids": {}, "profile_id": null, "locked": false,
            "removed": false, "needs_pick": false, "tags": [],
        }))
        .unwrap();
        let listed = [
            LanguagePoints::new(Language::Original, 1000),
            LanguagePoints::new(Language::Hungarian, 100),
        ];
        Languages::new(&listed, &title).spoken_of(&[language], false)
    }

    #[test]
    fn inside_a_level_a_language_with_more_points_betters_the_file_and_one_with_fewer_does_not() {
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

    /// The points of its language are a row of every score, named by the language, for a
    /// held file and a Release alike. A file in a language off the list gets none.
    #[test]
    fn the_language_is_its_own_row_of_every_score() {
        use bowerbird_core::Language::{French, Hungarian, Original};
        let row = |score: Score| {
            (score.parts.into_iter())
                .find(|part| part.point == Point::Language)
                .map(|part| (part.language, part.points))
        };
        let profile = four_k();
        let held = |language| {
            let facts = profile.facts((&uhd(), film(40), spoken(language)), &UNKNOWN);
            row(facts.score.unwrap())
        };
        assert_eq!(
            [Original, Hungarian, French].map(held),
            [
                Some((Some(Original), 1000)),
                Some((Some(Hungarian), 100)),
                None
            ]
        );
        let fit = profile.fit(&uhd(), film(40)).unwrap();
        let compared = profile.upgrade(
            (&uhd(), film(40), spoken(Original)),
            (&uhd(), &fit, spoken(Hungarian)),
            &UNKNOWN,
            Kind::Film,
        );
        assert_eq!(
            row(compared.release.score.unwrap()),
            Some((Some(Hungarian), 100))
        );
        assert_eq!(compared.reason, ComparisonReason::ScoreShort);
    }

    #[test]
    fn a_higher_level_betters_a_file_in_a_language_with_more_points() {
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
    }

    /// A dub scoring the upgrade threshold more replaces a file in a language with more points.
    #[test]
    fn a_file_is_replaced_for_its_language_by_points_alone() {
        use bowerbird_core::Language::{Hungarian, Original};
        let profile = four_k();
        let fit = profile.fit(&uhd(), film(40)).unwrap();
        let on_target_dub = (&Quality::default(), &fit, spoken(Hungarian));
        for (held, better) in [(20, true), (40, false)] {
            let held = (&uhd(), film(held), spoken(Original));
            let upgrade = profile.upgrade(held, on_target_dub, &UNKNOWN, Kind::Film);
            assert_eq!(upgrade.better, better, "{upgrade:?}");
        }
    }

    /// A file on target takes one in a language with more points, and one off target takes one
    /// on target.
    #[test]
    fn a_file_in_a_language_with_fewer_points_is_bettered_by_the_most() {
        use bowerbird_core::Language::{Hungarian, Original};
        let profile = four_k();
        let on_target = film(40);
        let fit = profile.fit(&uhd(), on_target).unwrap();
        let dub = (&uhd(), on_target, spoken(Hungarian));
        let done = profile.upgrade(
            dub,
            (&Quality::default(), &fit, spoken(Original)),
            &UNKNOWN,
            Kind::Film,
        );
        assert!(done.better, "{done:?}");
        let off_target = (&uhd(), film(26), spoken(Original));
        let done = profile.upgrade(
            off_target,
            (&Quality::default(), &fit, spoken(Original)),
            &UNKNOWN,
            Kind::Film,
        );
        assert!(done.better, "{done:?}");
        let lower = profile.fit(&hd(), film(10)).unwrap();
        let done = profile.upgrade(
            dub,
            (&Quality::default(), &lower, spoken(Original)),
            &UNKNOWN,
            Kind::Film,
        );
        assert!(!done.better, "{done:?}");
    }

    /// A done Want's file off target still wants a Release scoring higher by the
    /// upgrade threshold at its Level; one on target, or at a Level with no target, wants
    /// nothing there. A Release that comes takes a file on target by score too.
    #[test]
    fn a_done_wants_file_takes_one_scoring_higher_by_the_minimum_increase() {
        let profile = four_k();
        // Target 20 GB/h, band 16 to 24: film(22) is 11 GB/h, film(40) 20, film(31) 15.5.
        let wants = |gb| profile.wants_better(&uhd(), film(gb));
        assert!(wants(22), "off target");
        assert!(!wants(40), "on target");
        let takes = |held: u64, offered: u64| {
            let fit = profile.fit(&uhd(), film(offered)).unwrap();
            let held = (&uhd(), film(held), ORIGINAL);
            (profile.upgrade(
                held,
                (&Quality::default(), &fit, ORIGINAL),
                &UNKNOWN,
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
        assert!(!plain.wants_better(&hd(), at(3.0)));
    }

    /// A held file at `4k-bluray`'s Level 2, on its target and HDR, is still searched
    /// for Level 1, open or done.
    #[test]
    fn a_held_4k_bluray_level_2_file_on_target_still_wants_better() {
        let profile = (crate::Profiles::older())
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
        assert!(profile.wants_better(&web, film(20)));
        let disc = FilmParser
            .parse("Dune.2021.2160p.UHD.BluRay.HDR.x265-GRP")
            .quality;
        assert!(!profile.wants_better(&disc, film(60)));
    }

    /// A file on target wants nothing better, but a copy at its Level scoring 100 more
    /// replaces it, open or done, and one 99 more does not.
    #[test]
    fn a_file_on_target_is_replaced_by_a_copy_scoring_100_more_and_kept_by_99() {
        let profile = four_k();
        let held = (&uhd(), film(40), ORIGINAL);
        assert!(!profile.wants_better(&uhd(), film(40)), "on target");
        let fit = profile.fit(&uhd(), film(40)).unwrap();
        let offered = (&Quality::default(), &fit, ORIGINAL);
        for (more, expected) in [(100, true), (99, false)] {
            let upgrade = profile.upgrade(held, offered, &pref(0, more), Kind::Film);
            assert_eq!(upgrade.better, expected, "{more}: {upgrade:?}");
        }
    }

    /// HDR is points like any other. At a Level that prefers it, against a file read
    /// as without HDR on target, 1000, an HDR10 copy at 21.5 GB/h, 1050, is kept out and one
    /// at 21 GB/h, 1100, replaces it.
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

    /// The upgrade threshold is the Title's Kind's: 100 for films, 300 for shows, a
    /// copy 200 more replaces a film and not an episode.
    #[test]
    fn films_and_shows_each_use_their_own_upgrade_threshold() {
        let profile = four_k().with_scoring(Scoring {
            shows_upgrade_threshold: 300,
            ..examples_scoring()
        });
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

    /// BEHAVIORS 2.3: Level is points like any other. At the default 5,000 a higher Level
    /// replaces a lower one and never the other way, and a penalty past it turns both round.
    #[test]
    fn a_higher_level_replaces_a_lower_one_unless_a_penalty_outweighs_it() {
        let profile = four_k();
        let uhd_fit = profile.fit(&uhd(), film(40)).unwrap();
        let hd_fit = profile.fit(&hd(), at(5.0)).unwrap();
        let up = |tracker| {
            let held = (&hd(), at(5.0), ORIGINAL);
            let offered = (&Quality::default(), &uhd_fit, ORIGINAL);
            (profile.upgrade(held, offered, &pref(0, tracker), Kind::Film)).reason
        };
        let down = |tracker| {
            let held = (&uhd(), film(40), ORIGINAL);
            let offered = (&Quality::default(), &hd_fit, ORIGINAL);
            (profile.upgrade(held, offered, &pref(tracker, 0), Kind::Film)).reason
        };
        assert_eq!(up(-4000), ComparisonReason::LevelUp);
        assert_eq!(up(-5000), ComparisonReason::ScoreShort);
        assert_eq!(down(-4000), ComparisonReason::LevelDown);
        assert_eq!(down(-5100), ComparisonReason::ScoreUp);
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
        assert!(!any.wants_better(&held, film(10)));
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
        assert!(any.wants_better(&cam, film(1)), "a cam is replaced");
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

    /// It has no target, so a held file is never searched for again but a cam.
    #[test]
    fn any_stops_wanting_better_once_it_holds_a_file() {
        let id = ProfileId::new("any");
        let any = CompiledProfile::new(&id, &shipped_profiles()[&id]).unwrap();
        assert!(!any.wants_better(&hd(), film(10)), "1080p web at 5 GB/h");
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
        assert!(any.wants_better(&cam, film(2)));
        assert!(any.takes_largest(0), "the largest on offer");
    }

    /// A Profile of 1080p 0.9 to 10 GB/h and 720p 0.7 to 8, neither with a target.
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

    /// At a Level with no target a file in range wants nothing better, and a copy
    /// replaces it by the score and the upgrade threshold alone: larger alone is no better.
    #[test]
    fn without_a_target_the_score_and_the_minimum_increase_decide() {
        let profile = plain();
        assert!(!profile.wants_better(&hd(), at(2.7)));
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
        // The table shows the minimum it was judged by.
        assert_eq!(judged(100).min_increase, Some(100));
    }

    /// 1080p of 1.8 to 10 GB/h, target 5, the default tolerance: the band is 4
    /// to 6 GB/h. A Release scoring higher by the upgrade threshold replaces the file.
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

    /// At the same Level and language each side's Tracker number adds to its score,
    /// as `Rank` adds it. A file on target is judged by score too.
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
        let done = profile.upgrade(
            (&hd(), at(5.0), ORIGINAL),
            (&Quality::default(), &off_target, ORIGINAL),
            &preferred(0, 1000),
            Kind::Film,
        );
        assert!(done.better, "a done Want takes 1200 over 1000 too");
    }

    #[test]
    fn without_a_target_a_higher_level_still_replaces() {
        let profile = plain();
        let held = FilmParser.parse("Dune.2021.720p.WEB-DL-A").quality;
        assert!(profile.wants_better(&held, at(3.0)));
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

    /// 2160p compressed from 3 to 23 GB/h near 9, then 1080p from 0.8 to 30 GB/h near 20, by the
    /// default points.
    fn compressed_4k() -> CompiledProfile {
        compiled(json!({ "levels": [
            { "resolution": "2160p", "compression": "compressed", "prefer_hdr": true,
              "min": "3GB/h", "max": "23GB/h", "target": "9GB/h" },
            { "resolution": "1080p",
              "min": "0.8GB/h", "max": "30GB/h", "target": "20GB/h" },
        ] }))
        .with_scoring(Scoring::default())
    }

    /// A held file that fits no Level takes the first of its resolution whose min it meets, and
    /// with none it is below every Level. A Release over a max still meets none.
    #[test]
    fn a_held_file_over_a_max_keeps_the_level_and_one_under_every_min_is_below() {
        let two = compressed_4k();
        let split = compiled(json!({ "levels": [
            { "resolution": "2160p", "min": "20GB/h", "max": "30GB/h" },
            { "resolution": "2160p", "min": "3GB/h", "max": "15GB/h" },
            { "resolution": "1080p", "min": "2GB/h", "max": "10GB/h" },
        ] }));
        let any = compiled(json!({ "levels": [
            { "resolution": "2160p", "min": "3GB/h", "max": "15GB/h" },
            { "resolution": "any", "min": "2GB/h", "max": "10GB/h" },
        ] }));
        for (case, profile, name, size, level, over_max) in [
            (
                "over the max",
                &two,
                "Dune 2021 2160p DV HDR10",
                32.4,
                Some(0),
                Some("23GB/h"),
            ),
            (
                "a remux over it",
                &two,
                "Dune.2021.2160p.BluRay.REMUX-A",
                60.0,
                Some(0),
                Some("23GB/h"),
            ),
            (
                "a remux in its range",
                &two,
                "Dune.2021.2160p.BluRay.REMUX-A",
                20.0,
                Some(0),
                None,
            ),
            (
                "over the max of the second",
                &two,
                "Dune 2021 1080p",
                40.0,
                Some(1),
                Some("30GB/h"),
            ),
            (
                "over the max of both",
                &split,
                "Dune 2021 2160p",
                40.0,
                Some(0),
                Some("30GB/h"),
            ),
            (
                "under a min, over the next max",
                &split,
                "Dune 2021 2160p",
                17.0,
                Some(1),
                Some("15GB/h"),
            ),
            (
                "under every min of its resolution",
                &split,
                "Dune 2021 2160p",
                2.5,
                None,
                None,
            ),
            ("under every min", &two, "Dune 2021 1080p", 0.7, None, None),
            (
                "a resolution with no Level",
                &two,
                "Dune 2021 720p",
                40.0,
                None,
                None,
            ),
            ("an unknown resolution", &two, "Dune 2021", 32.4, None, None),
            (
                "an unknown resolution, over Any",
                &any,
                "Dune 2021",
                32.4,
                Some(1),
                Some("10GB/h"),
            ),
            (
                "under a min, over Any",
                &any,
                "Dune 2021 2160p",
                2.5,
                Some(1),
                None,
            ),
            ("a cam", &two, "Dune.2021.2160p.HDCAM-A", 32.4, None, None),
        ] {
            let quality = FilmParser.parse(name).quality;
            let held = profile.fit_held(&quality, at(size));
            assert_eq!(held.ok().map(|fit| fit.level), level, "{case}");
            let facts = profile.facts((&quality, at(size), ORIGINAL), &UNKNOWN);
            assert_eq!(facts.level, level.map(|level| level + 1), "{case}");
            assert_eq!(facts.score.is_some(), level.is_some(), "{case}");
            let over = facts.over_max.map(|max| max.to_string());
            assert_eq!(over.as_deref(), over_max, "{case}");
            if over_max.is_some() {
                assert!(
                    profile.fit(&quality, at(size)).is_err(),
                    "{case}: a Release"
                );
            }
        }
        let unsized_file = Measured {
            bytes: None,
            ..at(1.0)
        };
        assert!(two.fit_held(&uhd(), unsized_file).is_err(), "unknown size");
    }

    /// A film and an episode of 32.4 GB/h in Dolby Vision, over the 23 GB/h max of its Level.
    #[test]
    fn a_held_file_over_its_max_is_replaced_by_score_and_one_below_by_any_level() {
        use ComparisonReason::{HeldNoLevel, LevelDown, ScoreShort, ScoreUp};
        let profile = compressed_4k();
        let large = FilmParser.parse("Dune 2021 2160p DV HDR10").quality;
        let sd = FilmParser.parse("Dune 2021 480p").quality;
        let (hd_release, uhd_release) = (hd(), uhd());
        let dolby = FilmParser
            .parse("Dune.2021.2160p.WEB-DL.DV.HDR10-A")
            .quality;
        for (kind, minutes) in [(Kind::Film, 129), (Kind::Show, 47)] {
            let sized = |gb_per_hour: f64| Measured {
                bytes: Some(bytes(gb_per_hour * f64::from(minutes) / 60.0)),
                running: Running::known(minutes),
                hdr_unread: false,
            };
            for (case, held, size, release, release_size, reason) in [
                ("1080p", &large, 32.4, &hd_release, 0.981, LevelDown),
                (
                    "1080p at its target",
                    &large,
                    32.4,
                    &hd_release,
                    20.0,
                    LevelDown,
                ),
                (
                    "small 2160p, no HDR",
                    &large,
                    32.4,
                    &uhd_release,
                    3.26,
                    ScoreShort,
                ),
                ("2160p on target", &large, 32.4, &dolby, 9.0, ScoreUp),
                (
                    "1080p over 2160p under its min",
                    &large,
                    2.0,
                    &hd_release,
                    0.981,
                    HeldNoLevel,
                ),
                ("1080p over 480p", &sd, 1.0, &hd_release, 0.981, HeldNoLevel),
            ] {
                let fit = profile.fit(release, sized(release_size)).unwrap();
                let compared = profile.upgrade(
                    (held, sized(size), ORIGINAL),
                    (release, &fit, ORIGINAL),
                    &UNKNOWN,
                    kind,
                );
                assert_eq!(compared.reason, reason, "{kind}, {case}: {compared:?}");
            }
            assert!(profile.wants_better(&large, sized(32.4)), "{kind}");
            assert_eq!(
                profile.over_target(&large, sized(32.4)),
                Some(true),
                "{kind}"
            );
        }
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

    /// `on_target` in full at the target, falling in a straight line to 0 at the min
    /// and at the max. In a Level of 4 to 45 GB/h near 10, 7 and 27.5 each get half.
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

    /// Under `4k-web`, 2160p Dolby Vision over HDR10 at 12.97 GB/h scores
    /// 1165 (915 + 200 + 50) and ranks first; plain HDR10 at 9.6 GB/h scores 1133 (933 + 200).
    #[test]
    fn dolby_vision_ranks_over_hdr10_by_its_score() {
        let profile = (crate::Profiles::older())
            .compiled(&ProfileId::new("4k-web"))
            .unwrap();
        let q = |name: &str| FilmParser.parse(name).quality;
        let dolby_vision = q("Glass.Orchard.2019.2160p.WEB-DL.DV.HDR10.H.265-GRP");
        let hdr10 = q("Glass.Orchard.2019.2160p.WEB-DL.HDR10.H.265-GRP");
        let (dv, plain) = (
            scored(&profile, &dolby_vision, at(12.97)),
            scored(&profile, &hdr10, at(9.6)),
        );
        assert_eq!((dv.total, plain.total), (6165, 6133), "{dv:?} {plain:?}");
        assert_eq!(dv.of(Point::DolbyVision), 50);
    }

    /// `DV HDR10P` scores the HDR10+ base, beside Dolby Vision.
    #[test]
    fn a_dolby_vision_hdr10p_release_scores_its_hdr10_plus_base() {
        let profile = (crate::Profiles::older())
            .compiled(&ProfileId::new("4k-web"))
            .unwrap();
        let quality = FilmParser
            .parse("Glass Orchard 2019 Hybrid 2160p UHD BluRay DTS-HD MA 5 1 DV HDR10P x265-GRP")
            .quality;
        let score = scored(&profile, &quality, at(12.97));
        assert_eq!(score.of(Point::Hdr), 200, "{score:?}");
        assert_eq!(score.of(Point::DolbyVision), 50, "{score:?}");
        assert_eq!(score.of(Point::Hdr10Plus), 10, "{score:?}");
        assert_eq!(
            score.total - score.of(Point::OnTarget) - score.of(Point::Level),
            260
        );
    }

    /// Each number may be negative or positive, and 0 turns its row off.
    #[test]
    fn each_number_is_signed_and_zero_turns_its_row_off() {
        let hdr10 = FilmParser.parse("Dune.2021.2160p.WEB-DL.HDR10-A").quality;
        for hdr in [-200, 300, 0] {
            let profile =
                compiled(json!({ "levels": [{ "resolution": "2160p", "prefer_hdr": true }] }))
                    .with_scoring(Scoring {
                        hdr,
                        ..Scoring::default()
                    });
            let score = scored(&profile, &hdr10, film(40));
            assert_eq!(score.total, i64::from(hdr), "{score:?}");
            let listed = score.parts.iter().any(|part| part.point == Point::Hdr);
            assert_eq!(listed, hdr != 0, "{score:?}");
        }
    }

    /// One score, Level a part of it: each Level above the Profile's lowest adds `level`,
    /// 5,000. A higher Level wins on points. One Level adds no row.
    #[test]
    fn each_level_above_the_lowest_adds_its_points() {
        let sd = FilmParser.parse("Dune.2021.720p.WEB-DL-A").quality;
        let level = |levels: serde_json::Value, quality: &Quality| {
            scored(&compiled(json!({ "levels": levels })), quality, film(40)).of(Point::Level)
        };
        let three =
            json!([{ "resolution": "2160p" }, { "resolution": "1080p" }, { "resolution": "720p" }]);
        assert_eq!(
            [&uhd(), &hd(), &sd].map(|quality| level(three.clone(), quality)),
            [10_000, 5_000, 0]
        );
        let two = json!([{ "resolution": "2160p" }, { "resolution": "1080p" }]);
        assert_eq!([&uhd(), &hd()].map(|q| level(two.clone(), q)), [5_000, 0]);
        let one = compiled(json!({ "levels": [{ "resolution": "2160p" }] }));
        let score = scored(&one, &uhd(), film(40));
        assert!(
            !score.parts.iter().any(|part| part.point == Point::Level),
            "{score:?}"
        );
    }

    /// No cap: a score is the plain sum of its rows.
    #[test]
    fn a_score_is_the_sum_of_its_rows_however_large() {
        let profile = compiled(json!({ "levels": [
            { "resolution": "2160p" }, { "resolution": "1080p" },
        ] }));
        let with = |quality: &Quality, tracker: i64| {
            let fit = profile.fit(quality, film(40)).unwrap();
            let score = profile.score(Scored {
                quality,
                fit: &fit,
                spoken: ORIGINAL,
                full_season: false,
                tracker,
            });
            score.total
        };
        assert_eq!(with(&hd(), 20_000), 20_000);
        assert_eq!(with(&uhd(), -20_000), 5_000 - 20_000);
    }

    /// A held 1080p file is replaced by a 2160p Release whatever the upgrade threshold.
    #[test]
    fn a_held_file_a_level_down_is_replaced_whatever_the_upgrade_threshold() {
        let profile = four_k().with_scoring(Scoring {
            films_upgrade_threshold: 50_000,
            ..Scoring::default()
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

    /// At a Level that prefers HDR, Dolby Vision scores `hdr` plus `dolby_vision`, 250,
    /// with a base under it or without. A Level that does not prefer HDR scores neither.
    #[test]
    fn dolby_vision_scores_the_same_with_a_base_or_without() {
        let q = |name: &str| FilmParser.parse(name).quality;
        let over_base = q("Dune.2021.2160p.WEB-DL.DV.HDR10-A");
        let alone = q("Dune.2021.2160p.WEB-DL.DV-A");
        let level = |prefer_hdr: bool| {
            compiled(json!({ "levels": [{ "resolution": "2160p", "prefer_hdr": prefer_hdr }] }))
        };
        let totals = |profile: &CompiledProfile| {
            [&over_base, &alone, &uhd()].map(|quality| scored(profile, quality, film(40)).total)
        };
        assert_eq!(totals(&level(true)), [250, 250, 0]);
        assert_eq!(totals(&level(false)), [0, 0, 0]);
    }

    /// Each side of a comparison reads its own Level's target and band, held and
    /// Release, as the score measured it.
    fn targets(held: (&str, f64), offered: (&str, f64)) -> [Option<(String, String)>; 2] {
        let profile = (crate::Profiles::older())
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

    /// A 1080p file against a 2160p Release under `4k-web`, and both sides at one Level.
    #[test]
    fn each_side_reads_against_its_own_levels_target() {
        for (held, release, read) in [
            (
                ("Cinder.Coast.S01E01.1080p.WEB-DL.H.264-GRP", 4.0),
                (
                    "Cinder.Coast.S01E01.Low.Tide.DV.HDR.2160p.HMAX.WEB-DL.DDPA5.1.H.265-GRP",
                    9.5,
                ),
                ["3GB/h", "10GB/h"],
            ),
            (
                ("Quiet.Meadow.2019.2160p.WEB-DL.H.265-GRP", 7.0),
                ("Quiet Meadow 2019 HDR 2160p WEB h265-OTHER", 11.0),
                ["10GB/h", "10GB/h"],
            ),
        ] {
            assert_eq!(targets(held, release), read.map(target), "{release:?}");
        }
    }

    /// An incomplete file meets no Level, so it has no target; the Release
    /// keeps its own.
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

    /// What the page lists is what the upgrade rule does: `at_target` answers as `upgrade` does
    /// for a real Release of the target quality and size, from the same Tracker and in the
    /// same language, for every shipped Profile over files of each quality and size.
    #[test]
    fn a_file_is_listed_exactly_when_a_release_at_the_target_replaces_it() {
        let held = [
            "Dune.2021.480p.WEB-DL-A",
            "Dune.2021.720p.WEB-DL-A",
            "Dune.2021.1080p.WEB-DL-A",
            "Dune.2021.1080p.BluRay.REMUX-A",
            "Dune.2021.2160p.WEB-DL.HDR10-A",
            "Dune.2021.2160p.BluRay.REMUX-A",
            "Dune.2021.1080p.HDCAM-A",
            "Dune 2021 2160p",
        ];
        let mut answers = [0, 0];
        for (id, profile) in shipped_profiles()
            .into_iter()
            .chain(crate::older_profiles())
        {
            let compiled = CompiledProfile::new(&id, &profile).unwrap();
            let level = &profile.levels[0];
            let Some(target) = level.target else {
                continue;
            };
            for name in held {
                let quality = FilmParser.parse(name).quality;
                // The held file's own name, at the Level's resolution and compression.
                let release = Quality {
                    hdr: quality.hdr,
                    ..level.nearest(&FilmParser.parse("Dune.2021.WEB-DL-B").quality)
                };
                let sized = Measured {
                    bytes: Some(target.bytes() * 2),
                    ..film(0)
                };
                let fit = compiled.fit(&release, sized).unwrap();
                assert_eq!(fit.level, 0, "{id}: the target meets the first Level");
                for tenths in 1..=800 {
                    let measured = Measured {
                        bytes: Some(tenths * GB / 5),
                        ..film(0)
                    };
                    for kind in [Kind::Film, Kind::Show] {
                        let real = compiled.upgrade(
                            (&quality, measured, ORIGINAL),
                            (&release, &fit, ORIGINAL),
                            &UNKNOWN,
                            kind,
                        );
                        let at = compiled.at_target(&quality, measured, kind).unwrap();
                        assert_eq!(at.better, real.better, "{id}, {name}, {tenths}");
                        assert_eq!(at.rate, Some(target));
                        answers[usize::from(at.better)] += 1;
                    }
                }
            }
        }
        assert!(answers.iter().all(|&count| count > 0), "{answers:?}");
    }

    /// A file whose name gives no source meets a Level of its resolution by a size on its
    /// target. A Release, or a cam, does not.
    #[test]
    fn a_held_file_counts_as_a_level_of_its_resolution_by_its_size_on_target() {
        let profile = compiled(json!({ "levels": [
            { "resolution": "2160p", "compression": "lossless",
              "min": "20GB/h", "max": "70GB/h", "target": "40GB/h" },
            { "resolution": "2160p", "compression": "compressed",
              "min": "3GB/h", "max": "23GB/h", "target": "9GB/h" },
            { "resolution": "1080p", "compression": "lossless",
              "min": "7GB/h", "max": "30GB/h", "target": "20GB/h" },
        ] }))
        .with_scoring(Scoring::default());
        let remux = FilmParser.parse("Dune.2021.2160p.BluRay.REMUX-B").quality;
        let target = profile.fit(&remux, at(40.0)).unwrap();
        for (name, size, level, listed) in [
            ("Dune 2021 2160p", 39.2, Some(0), false),
            ("Dune 2021 2160p", 32.0, Some(0), false),
            ("Dune 2021 2160p", 48.0, Some(0), false),
            ("Dune.2021.2160p.WEB-DL-A", 40.0, Some(0), false),
            ("Dune 2021 2160p", 29.9, Some(0), true),
            ("Dune 2021 2160p", 55.1, Some(0), true),
            ("Dune 2021 2160p", 20.0, Some(1), true),
            ("Dune 2021 1080p", 20.0, Some(2), true),
            ("Dune 2021 1080p", 25.0, Some(2), true),
            ("Dune 2021", 40.0, None, true),
            ("Dune.2021.2160p.HDCAM-A", 40.0, None, true),
        ] {
            let quality = FilmParser.parse(name).quality;
            let case = format!("{name} at {size}");
            let held = profile.fit_held(&quality, at(size)).ok();
            assert_eq!(held.map(|fit| fit.level), level, "{case}");
            let better = (profile.at_target(&quality, at(size), Kind::Film).unwrap()).better;
            assert_eq!(better, listed, "{case}");
            assert_eq!(profile.wants_better(&quality, at(size)), listed, "{case}");
            let file = (&quality, at(size), ORIGINAL);
            let replaced = profile.upgrade(file, (&remux, &target, ORIGINAL), &UNKNOWN, Kind::Film);
            assert_eq!(replaced.better, listed, "{case}");
        }
        let unsaid = FilmParser.parse("Dune 2021 2160p").quality;
        assert!(profile.fit(&unsaid, at(40.0)).is_err(), "a Release");
        let chosen = (&unsaid, at(40.0), ORIGINAL);
        let outranked = profile.outranks(chosen, (&remux, &target, ORIGINAL), &UNKNOWN, Kind::Film);
        assert!(outranked.better, "a chosen Release");
    }

    /// The default threshold of 500 points, 1080p near 3 GB/h: half way to an end of the range
    /// is replaced. A Profile with no target replaces no file its Level takes, one over its max
    /// among them.
    #[test]
    fn at_target_says_whether_quality_or_size_falls_short() {
        let near =
            json!([{ "resolution": "1080p", "min": "1GB/h", "max": "11GB/h", "target": "3GB/h" }]);
        let largest = json!([{ "resolution": "1080p", "min": "1GB/h", "max": "11GB/h" }]);
        let gb = |gb: u64| Some(Rate::per_hour(Size::from_bytes(gb * GB)));
        for (case, levels, name, size, wanted) in [
            (
                "near its target",
                &near,
                "Dune.2021.1080p.WEB-DL-A",
                12,
                (false, true, gb(3)),
            ),
            (
                "far over its target",
                &near,
                "Dune.2021.1080p.WEB-DL-A",
                16,
                (true, true, gb(3)),
            ),
            (
                "another resolution",
                &near,
                "Dune.2021.720p.WEB-DL-A",
                6,
                (true, false, gb(3)),
            ),
            (
                "a cam",
                &near,
                "Dune.2021.1080p.HDCAM-A",
                6,
                (true, false, gb(3)),
            ),
            (
                "no target, in range",
                &largest,
                "Dune.2021.1080p.WEB-DL-A",
                4,
                (false, true, gb(2)),
            ),
            (
                "no target, over it",
                &largest,
                "Dune.2021.1080p.WEB-DL-A",
                30,
                (false, true, gb(11)),
            ),
            (
                "no target, another",
                &largest,
                "Dune.2021.720p.WEB-DL-A",
                6,
                (true, false, None),
            ),
        ] {
            let profile = compiled(json!({ "levels": levels })).with_scoring(Scoring::default());
            let quality = FilmParser.parse(name).quality;
            let at = profile.at_target(&quality, film(size), Kind::Film).unwrap();
            assert_eq!((at.better, at.quality_met, at.rate), wanted, "{case}");
        }
    }
}
