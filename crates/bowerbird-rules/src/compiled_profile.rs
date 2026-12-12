use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use bowerbird_core::id::ProfileId;
use bowerbird_core::words;
use bowerbird_core::{
    Audio, Codec, Hdr, Level, LevelResolution, Modifier, Profile, Quality, Resolution, Source,
    ValidationError,
};
use bowerbird_script::{Script, ScriptError, ScriptHost};
use schemars::JsonSchema;
use serde::Serialize;

use crate::expression::{self, FUNCTION};
use crate::running::Measured;

/// Runtime errors already logged, so a broken `except` says so once rather than per Release.
pub(crate) type Logged = Arc<Mutex<HashSet<String>>>;

const BYTES_PER_GB: f64 = 1e9;

/// A Profile with its numbers resolved and `except` compiled, ready to judge a Quality.
pub struct CompiledProfile {
    id: ProfileId,
    levels: Vec<Level>,
    tolerance_percent: f64,
    choose_after_hours: f64,
    except: Option<(String, Script)>,
    host: Arc<ScriptHost>,
    logged: Logged,
}

/// The Level a release or file meets, and how it sits against the Level's target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fit {
    /// Best being 0.
    pub level: usize,
    pub on_target: bool,
    /// From the target in bytes per hour; `None` when the Level has no target.
    pub distance: Option<u64>,
    pub bytes_per_hour: Option<u64>,
}

/// Why a release or file meets no Level.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Unmet {
    /// A cam, telesync, telecine or workprint: always refused.
    PreRelease(Source),
    /// The Profile's `except` is true for it.
    Except,
    /// No Level has its resolution.
    NoLevel(Option<Resolution>),
    /// Over the max of the nearest Level of its resolution, best being 0.
    Over {
        level: usize,
        max: f64,
    },
    Under {
        level: usize,
        min: f64,
    },
    /// Its size is unknown, and every Level of its resolution has a range.
    Unsized {
        level: usize,
    },
}

/// Whether a Release replaces the file on disk, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Upgrade {
    pub is_upgrade: bool,
    pub reason: String,
}

impl Upgrade {
    /// Decide and `release_explain` word a refusal the same way.
    pub fn refusal(&self) -> Option<String> {
        (!self.is_upgrade).then(|| format!("not better: {}", self.reason))
    }

    fn yes(reason: String) -> Self {
        Self {
            is_upgrade: true,
            reason,
        }
    }

    fn no(reason: String) -> Self {
        Self {
            is_upgrade: false,
            reason,
        }
    }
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

/// For `Config::kind_validated`: a Profile whose `except` does not compile, or fails on a
/// fully known Quality, is refused at plan time.
pub fn validate_profile(
    scripts: &Arc<ScriptHost>,
) -> impl Fn(&Profile) -> Vec<ValidationError> + Send + Sync + 'static {
    let scripts = Arc::clone(scripts);
    move |profile| {
        CompiledProfile::new(&ProfileId::new("checked"), profile, &scripts)
            .err()
            .unwrap_or_default()
    }
}

/// Every field known, so an expression that fails on it is wrong, not unlucky.
fn sample() -> Quality {
    Quality {
        source: Some(Source::BluRay),
        resolution: Some(Resolution::P2160),
        modifier: Some(Modifier::Remux),
        codec: Some(Codec::H265),
        hdr: Some(Hdr::DolbyVision),
        audio: Some(Audio::TrueHd),
        size: Some(20_000_000_000),
    }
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
    pub fn new(
        id: &ProfileId,
        profile: &Profile,
        host: &Arc<ScriptHost>,
    ) -> Result<Self, Vec<ValidationError>> {
        Self::with_log(id, profile, host, &Logged::default())
    }

    /// `logged` is shared, so `except` failing the same way across lookups logs once.
    pub(crate) fn with_log(
        id: &ProfileId,
        profile: &Profile,
        host: &Arc<ScriptHost>,
        logged: &Logged,
    ) -> Result<Self, Vec<ValidationError>> {
        use bowerbird_core::ConfigKind as _;
        let mut errors = profile.validate();
        let except = match profile.except.as_deref() {
            Some(except) if !except.trim().is_empty() => match compile(host, except) {
                Ok(script) => Some((except.to_owned(), script)),
                Err(error) => {
                    errors.push(ValidationError::new("except", error.to_string()));
                    None
                }
            },
            _ => None,
        };
        if !errors.is_empty() {
            return Err(errors);
        }
        Ok(Self {
            id: id.clone(),
            levels: profile.levels.clone(),
            tolerance_percent: profile.tolerance_percent(),
            choose_after_hours: profile.choose_after_hours(),
            except,
            host: Arc::clone(host),
            logged: Arc::clone(logged),
        })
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

    /// `level 1, 2160p`.
    pub fn level_name(&self, index: usize) -> String {
        match self.levels.get(index) {
            Some(level) => format!("level {}, {}", index + 1, level.resolution),
            None => format!("level {}", index + 1),
        }
    }

    /// Seconds after a better release's publish time at which to choose.
    pub fn choose_after_seconds(&self) -> i64 {
        #[allow(
            clippy::cast_possible_truncation,
            reason = "validated finite and not negative; saturates"
        )]
        let seconds = (self.choose_after_hours * 3600.0).round() as i64;
        seconds
    }

    /// The first Level the release or file meets, or why it meets none.
    pub fn fit(&self, quality: &Quality, measured: Measured) -> Result<Fit, Unmet> {
        if let Some(source) = pre_release(quality) {
            return Err(Unmet::PreRelease(source));
        }
        if self.excepted(quality) {
            return Err(Unmet::Except);
        }
        let bytes_per_hour = measured.bytes_per_hour();
        let mut nearest: Option<(f64, Unmet)> = None;
        for (index, level) in self.levels.iter().enumerate() {
            if !level.resolution.takes(quality.resolution, quality.source) {
                continue;
            }
            let (min, max) = level.range();
            let Some(per_hour) = measured.gb_per_hour() else {
                if min.is_none() && max.is_none() {
                    return Ok(self.fitted(index, None));
                }
                nearest.get_or_insert((f64::INFINITY, Unmet::Unsized { level: index }));
                continue;
            };
            let over = max.filter(|max| per_hour > *max + EPSILON);
            let under = min.filter(|min| per_hour < *min - EPSILON);
            let missed = match (over, under) {
                (Some(max), _) => Some((per_hour - max, Unmet::Over { level: index, max })),
                (None, Some(min)) => Some((min - per_hour, Unmet::Under { level: index, min })),
                (None, None) => None,
            };
            match missed {
                None => return Ok(self.fitted(index, bytes_per_hour)),
                Some((by, unmet)) => {
                    if nearest.is_none_or(|(least, _)| by < least) {
                        nearest = Some((by, unmet));
                    }
                }
            }
        }
        Err(nearest.map_or(Unmet::NoLevel(quality.resolution), |(_, unmet)| unmet))
    }

    fn fitted(&self, index: usize, bytes_per_hour: Option<u64>) -> Fit {
        let target = self.levels[index].target_gb_per_hour;
        let (on_target, distance) = match (target, bytes_per_hour) {
            (Some(target), Some(bytes)) => {
                let distance = bytes.abs_diff(self::bytes(target));
                #[allow(clippy::cast_precision_loss, reason = "bytes per hour fit an f64")]
                let off = distance as f64 / BYTES_PER_GB;
                (
                    off <= target * self.tolerance_percent / 100.0 + EPSILON,
                    Some(distance),
                )
            }
            _ => (false, None),
        };
        Fit {
            level: index,
            on_target,
            distance,
            bytes_per_hour,
        }
    }

    /// Whether a better release is still looked for. Never for a file that meets no Level:
    /// a scan may have taken a remux in under a plain name, and replacing deletes it.
    pub fn wants_better(&self, on_disk: &Quality, measured: Measured) -> bool {
        if pre_release(on_disk).is_some() {
            return true;
        }
        match self.fit(on_disk, measured) {
            Ok(fit) => fit.level > 0 || (!fit.on_target && self.can_be_on_target(fit.level)),
            Err(_) => false,
        }
    }

    fn can_be_on_target(&self, level: usize) -> bool {
        self.levels
            .get(level)
            .is_some_and(|l| l.can_be_on_target(self.tolerance_percent))
    }

    /// Better is a higher Level, or the same Level and on target while the file is not.
    pub fn upgrade(&self, on_disk: &Quality, measured: Measured, candidate: &Fit) -> Upgrade {
        let new_name = self.level_name(candidate.level);
        if let Some(source) = pre_release(on_disk) {
            return Upgrade::yes(format!("{new_name} replaces a {source}"));
        }
        let held = match self.fit(on_disk, measured) {
            Ok(held) => held,
            Err(unmet) => {
                return Upgrade::no(format!(
                    "the file on disk ({on_disk}) meets no Level of {}, so it is kept: {}",
                    self.id,
                    self.unmet_words(unmet, measured)
                ));
            }
        };
        let old_name = self.level_name(held.level);
        let per_hour = |fit: &Fit| fit.bytes_per_hour.map(words::per_hour).unwrap_or_default();
        if candidate.level < held.level {
            Upgrade::yes(format!("{new_name} is above {old_name} on disk"))
        } else if candidate.level > held.level {
            Upgrade::no(format!("{new_name} is below {old_name} on disk"))
        } else if held.distance.is_none() || !self.can_be_on_target(held.level) {
            Upgrade::no(format!(
                "{new_name}, as on disk, and nothing in it can be on target"
            ))
        } else if held.on_target {
            Upgrade::no(format!(
                "{new_name}, as on disk, and the file is on target ({})",
                per_hour(&held)
            ))
        } else if candidate.on_target {
            Upgrade::yes(format!(
                "on target at {} where the file on disk is not ({})",
                per_hour(candidate),
                per_hour(&held)
            ))
        } else {
            Upgrade::no(format!(
                "{new_name}, as on disk, and neither is on target ({} against {} on disk)",
                per_hour(candidate),
                per_hour(&held)
            ))
        }
    }

    /// Read after the Quality: `32.9 GB/h, over this Profile's 2160p max of 30 GB/h (60 GB
    /// for 2 h)`.
    pub fn unmet_words(&self, unmet: Unmet, measured: Measured) -> String {
        let hours = measured.running.hours();
        let running = measured.running.words();
        let size = measured
            .bytes_per_hour()
            .map(|bytes| format!("{}, ", words::per_hour(bytes)))
            .unwrap_or_default();
        let resolution = |level: usize| self.levels.get(level).map(|l| l.resolution);
        match unmet {
            Unmet::PreRelease(source) => format!("a {source}: always refused"),
            Unmet::Except => "refused by this Profile's except".to_owned(),
            Unmet::NoLevel(Some(resolution)) => format!("no level for {resolution}"),
            Unmet::NoLevel(None) => "of unknown resolution, which no level takes".to_owned(),
            Unmet::Over { level, max } => format!(
                "{size}over this Profile's {} max of {} ({} for {running})",
                resolution(level).map(|r| r.as_str()).unwrap_or_default(),
                words::per_hour(bytes(max)),
                words::size(bytes(max * hours))
            ),
            Unmet::Under { level, min } => format!(
                "{size}under this Profile's {} min of {} ({} for {running})",
                resolution(level).map(|r| r.as_str()).unwrap_or_default(),
                words::per_hour(bytes(min)),
                words::size(bytes(min * hours))
            ),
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
            Err(unmet @ (Unmet::PreRelease(_) | Unmet::Except)) => {
                Some(self.unmet_words(unmet, measured))
            }
            _ => None,
        };
        self.levels
            .iter()
            .enumerate()
            .map(|(index, level)| {
                let met = fit.is_ok_and(|fit| fit.level == index);
                let on_target = met && fit.is_ok_and(|fit| fit.on_target);
                let (min, max) = level.range();
                let why = if let Some(refused) = &refused {
                    refused.clone()
                } else if met && level.takes_largest() {
                    "meets it; it takes the largest on offer".to_owned()
                } else if met {
                    match (level.target_gb_per_hour, on_target) {
                        (None, _) => "meets it; it has no target".to_owned(),
                        (Some(target), true) => format!(
                            "meets it, on target ({}, {} for {running})",
                            words::per_hour(bytes(target)),
                            words::size(bytes(target * hours))
                        ),
                        (Some(target), false) => format!(
                            "meets it, off target ({}, {} for {running})",
                            words::per_hour(bytes(target)),
                            words::size(bytes(target * hours))
                        ),
                    }
                } else if fit.is_ok_and(|fit| fit.level < index) {
                    "a better level is met first".to_owned()
                } else if !level.resolution.takes(quality.resolution, quality.source) {
                    match quality.resolution {
                        Some(resolution) => format!("{resolution} is not {}", level.resolution),
                        None => format!("of unknown resolution, not {}", level.resolution),
                    }
                } else if let (None, true) = (per_hour, min.is_some() || max.is_some()) {
                    "of unknown size, and it has a size range".to_owned()
                } else if let (Some(size), Some(max)) = (per_hour, max)
                    && size > max
                {
                    format!(
                        "over its max of {} ({} for {running})",
                        words::per_hour(bytes(max)),
                        words::size(bytes(max * hours))
                    )
                } else if let (Some(size), Some(min)) = (per_hour, min)
                    && size < min
                {
                    format!(
                        "under its min of {} ({} for {running})",
                        words::per_hour(bytes(min)),
                        words::size(bytes(min * hours))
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

    /// An error is no refusal, logged once per Profile and message.
    fn excepted(&self, quality: &Quality) -> bool {
        let Some((_, script)) = &self.except else {
            return false;
        };
        match self.host.call::<Quality, bool>(script, FUNCTION, quality) {
            Ok(refused) => refused,
            Err(error) => {
                let key = format!("{}/except: {error}", self.id);
                let first = self.logged.lock().is_ok_and(|mut seen| seen.insert(key));
                if first {
                    tracing::warn!(profile = %self.id, %quality,
                        "except failed, so it refuses nothing: {error}");
                }
                false
            }
        }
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

/// Compiles and checks the expression against a sample Quality, so a typo is caught when
/// Config is planned rather than at the first Release. Lines are the expression's own.
fn compile(host: &ScriptHost, matches: &str) -> Result<Script, ScriptError> {
    let located = |mut error: ScriptError| {
        error.line = error
            .line
            .map(|line| line.saturating_sub(1))
            .filter(|l| *l > 0);
        error
    };
    let script = host
        .compile(&expression::source(matches))
        .map_err(located)?;
    host.call::<Quality, bool>(&script, FUNCTION, &sample())
        .map_err(located)?;
    Ok(script)
}

#[cfg(test)]
mod tests {
    use bowerbird_core::ConfigKind;
    use bowerbird_core::plugin::Parser;
    use bowerbird_parser::FilmParser;
    use serde_json::json;

    use super::*;
    use crate::builtin_profiles;
    use crate::running::Running;
    use bowerbird_core::Kind;

    const GB: u64 = 1_000_000_000;

    fn compiled(profile: serde_json::Value) -> CompiledProfile {
        let profile: Profile = serde_json::from_value(profile).unwrap();
        let host = Arc::new(ScriptHost::new(Default::default()));
        CompiledProfile::new(&ProfileId::new("test"), &profile, &host).unwrap()
    }

    /// The Profile of choosing.md's examples.
    fn four_k() -> CompiledProfile {
        compiled(json!({ "levels": [
            { "resolution": "2160p", "min_gb_per_hour": 10, "max_gb_per_hour": 30,
              "target_gb_per_hour": 20 },
            { "resolution": "1080p", "min_gb_per_hour": 2.5, "max_gb_per_hour": 10,
              "target_gb_per_hour": 5 },
        ] }))
    }

    fn film(gb: u64) -> Measured {
        Measured {
            bytes: Some(gb * GB),
            running: Running::known(120),
        }
    }

    fn uhd() -> Quality {
        FilmParser.parse("Dune.2021.2160p.WEB-DL-A").quality
    }

    fn hd() -> Quality {
        FilmParser.parse("Dune.2021.1080p.WEB-DL-A").quality
    }

    #[test]
    fn builtin_profiles_compile() {
        let host = Arc::new(ScriptHost::new(Default::default()));
        let profiles = builtin_profiles();
        assert_eq!(profiles.len(), 4, "4k-preferred, 4k-bluray, 1080p, any");
        for (id, profile) in &profiles {
            assert_eq!(profile.validate(), [], "{id}");
            assert!(
                profile.description.is_some(),
                "{id} says in words what it takes"
            );
            let compiled = CompiledProfile::new(id, profile, &host).unwrap();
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
                    max: 30.0,
                }),
            ),
            (
                uhd(),
                19,
                Err(Unmet::Under {
                    level: 0,
                    min: 10.0,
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

    #[test]
    fn sizes_are_per_hour_of_running_time() {
        let profile = four_k();
        let three_hours = Measured {
            bytes: Some(90 * GB),
            running: Running::known(180),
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
        for (gb, on_target) in [(36, true), (44, true), (40, true), (35, false), (45, false)] {
            let fit = profile.fit(&uhd(), film(gb)).unwrap();
            assert_eq!(fit.on_target, on_target, "{gb} GB");
        }
    }

    #[test]
    fn better_is_a_higher_level_or_on_target_where_the_file_is_not() {
        let profile = four_k();
        // Held, offered, whether it replaces the file: choosing.md's held rows.
        let cases = [
            ((uhd(), 42), (uhd(), 41), false),
            ((uhd(), 26), (uhd(), 39), true),
            ((uhd(), 26), (uhd(), 30), false),
            ((hd(), 10), (uhd(), 30), true),
            ((uhd(), 30), (hd(), 10), false),
            ((uhd(), 40), (uhd(), 40), false),
        ];
        for ((held, held_gb), (offered, gb), expected) in cases {
            let fit = profile.fit(&offered, film(gb)).unwrap();
            let upgrade = profile.upgrade(&held, film(held_gb), &fit);
            assert_eq!(
                upgrade.is_upgrade, expected,
                "{held_gb} -> {gb}: {upgrade:?}"
            );
        }
    }

    #[test]
    fn a_file_on_target_is_never_replaced_within_its_level() {
        let profile = four_k();
        for held_gb in 36..=44 {
            assert!(!profile.wants_better(&uhd(), film(held_gb)), "{held_gb}");
            for gb in 1..=200 {
                if let Ok(fit) = profile.fit(&uhd(), film(gb)) {
                    assert!(!profile.upgrade(&uhd(), film(held_gb), &fit).is_upgrade);
                }
            }
        }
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
        assert!(!any.upgrade(&held, film(10), &fit).is_upgrade);
        let unsized_ = Measured {
            bytes: None,
            running: Running::known(120),
        };
        assert!(any.fit(&uhd(), unsized_).is_ok(), "no range, so any size");
        let cam = FilmParser.parse("Dune.2021.HDCAM-A").quality;
        assert!(any.wants_better(&cam, film(1)), "a cam is replaced");
        assert!(any.upgrade(&cam, film(1), &fit).is_upgrade);
    }

    /// Its target is past its max, so a held file is never searched for again but a cam.
    #[test]
    fn the_builtin_any_stops_wanting_better_once_it_holds_a_file() {
        let host = Arc::new(ScriptHost::new(Default::default()));
        let id = ProfileId::new("any");
        let any = CompiledProfile::new(&id, &builtin_profiles()[&id], &host).unwrap();
        assert!(!any.wants_better(&hd(), film(10)), "1080p web at 5 GB/h");
        let remux = FilmParser.parse("Dune.2021.2160p.BluRay.REMUX-A").quality;
        let largest = any.fit(&remux, film(100)).unwrap();
        assert!(!any.upgrade(&hd(), film(10), &largest).is_upgrade);
        let cam = FilmParser.parse("Dune.2021.HDCAM-A").quality;
        assert!(any.wants_better(&cam, film(2)));
        let small = any.fit(&hd(), film(4)).unwrap();
        assert!(
            largest.distance < small.distance,
            "the largest is closest (#311)"
        );
    }

    #[test]
    fn except_refuses_and_a_failing_except_refuses_nothing() {
        let profile = compiled(json!({ "levels": [{ "resolution": "any" }],
            "except": r#"quality.hdr == "dolby_vision""# }));
        let dv = FilmParser.parse("Dune.2021.2160p.WEB-DL.DV.HEVC-A").quality;
        assert_eq!(profile.fit(&dv, film(20)), Err(Unmet::Except));
        assert!(profile.fit(&uhd(), film(20)).is_ok());

        let profile: Profile = serde_json::from_value(json!({ "levels": [{ "resolution": "any" }],
                "except": "qualty.size > 1" }))
        .unwrap();
        let host = Arc::new(ScriptHost::new(Default::default()));
        let errors = CompiledProfile::new(&ProfileId::new("bad"), &profile, &host)
            .err()
            .unwrap();
        assert_eq!(errors[0].field, "except");
    }

    #[test]
    fn a_miss_says_why_with_the_numbers_for_the_title() {
        let profile = four_k();
        let measured = film(66);
        let unmet = profile.fit(&uhd(), measured).unwrap_err();
        assert_eq!(
            profile.unmet_words(unmet, measured),
            "33.0 GB/h, over this Profile's 2160p max of 30.0 GB/h (60.0 GB for 2 h)"
        );
        let assumed = Measured {
            bytes: Some(GB),
            running: Running::assumed_for(Kind::Show, 1),
        };
        let unmet = profile.fit(&hd(), assumed).unwrap_err();
        assert_eq!(
            profile.unmet_words(unmet, assumed),
            "1.3 GB/h, under this Profile's 1080p min of 2.5 GB/h \
             (1.9 GB for 45 min, running time assumed)"
        );
        let unmet = profile
            .fit(
                &FilmParser.parse("Dune.2021.720p.WEB-DL-A").quality,
                measured,
            )
            .unwrap_err();
        assert_eq!(profile.unmet_words(unmet, measured), "no level for 720p");
    }

    #[test]
    fn a_level_behind_one_that_takes_all_it_would_is_warned_about() {
        let profile = compiled(json!({ "levels": [
            { "resolution": "any" },
            { "resolution": "1080p", "target_gb_per_hour": 4 },
        ] }));
        assert_eq!(
            profile.unreachable(),
            ["level 2, 1080p is never met: level 1, any takes everything it would"]
        );
    }
}
