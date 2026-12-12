use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use bowerbird_core::id::ProfileId;
use bowerbird_core::{
    Audio, Codec, Hdr, Lacked, Modifier, Profile, Quality, Resolution, Source, ValidationError,
};
use bowerbird_script::{Script, ScriptError, ScriptHost};
use schemars::JsonSchema;
use serde::Serialize;

use crate::expression::{self, FUNCTION};

/// Runtime errors already logged, so a broken Tier says so once rather than per Release.
pub(crate) type Logged = Arc<Mutex<HashSet<String>>>;

/// A Profile with its Tiers and Cutoff compiled, ready to judge a Quality.
pub struct CompiledProfile {
    id: ProfileId,
    tiers: Vec<Compiled>,
    cutoff: Option<Compiled>,
    host: Arc<ScriptHost>,
    logged: Logged,
}

struct Compiled {
    name: String,
    matches: String,
    script: Script,
}

/// One Tier's or the Cutoff's answer for one Quality.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Evaluated {
    pub name: String,
    pub matches: String,
    pub matched: bool,
    /// In words, without the expression: `matches`, `does not match`, or why it failed.
    pub why: String,
    /// The first part of a `&&` expression that was false, when there is more than one.
    pub false_part: Option<String>,
}

/// Every Tier's answer, best first, and the Cutoff's.
pub struct Explained {
    pub tiers: Vec<Evaluated>,
    pub cutoff: Option<Evaluated>,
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
        (!self.is_upgrade).then(|| format!("not an upgrade: {}", self.reason))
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

/// For `Config::kind_validated`: a Profile whose expressions do not compile, or fail on a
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

impl CompiledProfile {
    pub fn new(
        id: &ProfileId,
        profile: &Profile,
        host: &Arc<ScriptHost>,
    ) -> Result<Self, Vec<ValidationError>> {
        Self::with_log(id, profile, host, &Logged::default())
    }

    /// `logged` is shared, so a Tier failing the same way across lookups logs once.
    pub(crate) fn with_log(
        id: &ProfileId,
        profile: &Profile,
        host: &Arc<ScriptHost>,
        logged: &Logged,
    ) -> Result<Self, Vec<ValidationError>> {
        let mut errors = Vec::new();
        let mut compile = |field: String, name: &str, matches: &str| match compile(host, matches) {
            Ok(script) => Some(Compiled {
                name: name.to_owned(),
                matches: matches.to_owned(),
                script,
            }),
            Err(error) => {
                errors.push(ValidationError::new(field, format!("{name}: {error}")));
                None
            }
        };
        let tiers: Vec<Option<Compiled>> = profile
            .tiers
            .iter()
            .enumerate()
            .map(|(index, tier)| {
                compile(format!("tiers.{index}.matches"), &tier.name, &tier.matches)
            })
            .collect();
        let cutoff = profile
            .cutoff
            .as_deref()
            .map(|cutoff| compile("cutoff".to_owned(), "Cutoff", cutoff));
        if !errors.is_empty() {
            return Err(errors);
        }
        Ok(Self {
            id: id.clone(),
            tiers: tiers.into_iter().flatten().collect(),
            cutoff: cutoff.flatten(),
            host: Arc::clone(host),
            logged: Arc::clone(logged),
        })
    }

    pub fn id(&self) -> &ProfileId {
        &self.id
    }

    pub fn tier_count(&self) -> usize {
        self.tiers.len()
    }

    pub fn tier_name(&self, index: usize) -> &str {
        self.tiers.get(index).map_or("", |tier| tier.name.as_str())
    }

    /// The index of the first Tier the Quality matches, best being 0.
    pub fn tier(&self, quality: &Quality) -> Option<usize> {
        self.tiers.iter().position(|tier| self.run(tier, quality))
    }

    pub fn cutoff_met(&self, quality: &Quality) -> bool {
        self.cutoff
            .as_ref()
            .is_some_and(|cutoff| self.run(cutoff, quality))
    }

    /// Whether a better file is still looked for. Never for a file of partly unknown
    /// quality or in no Tier: it may be a remux a scan took in under a plain name, and an
    /// upgrade deletes it.
    pub fn wants_upgrade(&self, on_disk: &Quality) -> bool {
        !partly_unknown(on_disk)
            && self.tier(on_disk).is_some_and(|tier| tier > 0)
            && !self.cutoff_met(on_disk)
    }

    /// Only a higher Tier replaces a file: two Releases in one Tier are near-identical.
    pub fn upgrade(&self, on_disk: &Quality, candidate: &Quality) -> Upgrade {
        if partly_unknown(on_disk) {
            return Upgrade::no(format!(
                "the file on disk ({on_disk}) is of partly unknown quality; it is kept"
            ));
        }
        if self.cutoff_met(on_disk) {
            return Upgrade::no(format!(
                "the file on disk ({on_disk}) is good enough to stop upgrading"
            ));
        }
        let Some(new) = self.tier(candidate) else {
            return Upgrade::no(format!("{candidate} is in no Tier"));
        };
        let new_name = self.tier_name(new);
        match self.tier(on_disk) {
            None => Upgrade::no(format!(
                "the file on disk ({on_disk}) is in no Tier; it is kept"
            )),
            Some(old) if new < old => Upgrade::yes(format!(
                "{new_name} is above {} on disk",
                self.tier_name(old)
            )),
            Some(old) if new == old => Upgrade::no(format!(
                "{new_name}, the same Tier as on disk: near-identical"
            )),
            Some(old) => Upgrade::no(format!(
                "{new_name} is below {} on disk",
                self.tier_name(old)
            )),
        }
    }

    /// One warning per Tier that takes Releases of clearly different resolutions, since the
    /// tie-break then prefers the smaller file among them. Judged on a fixed grid of usual
    /// qualities, each landing in the first Tier it matches, as a Release would.
    pub fn mixed_resolutions(&self) -> Vec<String> {
        let mut landed: Vec<Vec<Resolution>> = vec![Vec::new(); self.tiers.len()];
        for quality in grid() {
            if let (Some(tier), Some(resolution)) = (self.tier(&quality), quality.resolution)
                && let Some(seen) = landed.get_mut(tier)
                && !seen.iter().any(|r| same_class(*r, resolution))
            {
                seen.push(resolution);
            }
        }
        landed
            .into_iter()
            .enumerate()
            .filter(|(_, seen)| seen.len() > 1)
            .map(|(tier, mut seen)| {
                seen.sort();
                let names: Vec<&str> = seen.iter().map(|r| r.as_str()).collect();
                format!(
                    "Tier {} takes {}: among them the smaller file wins, whatever its resolution",
                    self.tier_name(tier),
                    names.join(", ")
                )
            })
            .collect()
    }

    /// Every Tier's answer, and the Cutoff's, saying for each false one which part was false.
    pub fn explain(&self, quality: &Quality) -> Explained {
        let tiers = self
            .tiers
            .iter()
            .map(|t| self.evaluate(t, quality))
            .collect();
        let cutoff = self.cutoff.as_ref().map(|c| self.evaluate(c, quality));
        Explained { tiers, cutoff }
    }

    /// For a Quality in no Tier, what the nearest Tier lacked: the Tier with the fewest
    /// false parts, the better on a tie, and its first false part. `None` when it is in a
    /// Tier, or no part of any Tier could be judged.
    pub fn lacked(&self, quality: &Quality) -> Option<Lacked> {
        if self.tier(quality).is_some() {
            return None;
        }
        let mut nearest: Option<(usize, &Compiled, &str)> = None;
        for tier in &self.tiers {
            let false_parts: Vec<&str> = expression::conjuncts(&tier.matches)
                .into_iter()
                .filter(|part| {
                    compile(&self.host, part)
                        .and_then(|script| self.call(&script, quality))
                        .is_ok_and(|matched| !matched)
                })
                .collect();
            let Some(first) = false_parts.first() else {
                continue;
            };
            if nearest.is_none_or(|(fewest, ..)| false_parts.len() < fewest) {
                nearest = Some((false_parts.len(), tier, first));
            }
        }
        let (_, tier, false_part) = nearest?;
        Some(Lacked {
            tier: tier.name.clone(),
            false_part: false_part.to_owned(),
            words: expression::lacked_words(false_part),
        })
    }

    fn evaluate(&self, compiled: &Compiled, quality: &Quality) -> Evaluated {
        let result = |matched: bool, why: String, false_part: Option<String>| Evaluated {
            name: compiled.name.clone(),
            matches: compiled.matches.clone(),
            matched,
            why,
            false_part,
        };
        match self.call(&compiled.script, quality) {
            Ok(true) => result(true, "matches".to_owned(), None),
            Err(error) => result(false, format!("could not be judged: {error}"), None),
            Ok(false) => {
                let parts = expression::conjuncts(&compiled.matches);
                let false_part = parts.iter().find(|part| {
                    compile(&self.host, part)
                        .and_then(|script| self.call(&script, quality))
                        .is_ok_and(|matched| !matched)
                });
                let false_part = false_part.filter(|_| parts.len() > 1);
                let why = if false_part.is_some() {
                    "does not match: this part is false"
                } else {
                    "does not match"
                };
                result(
                    false,
                    why.to_owned(),
                    false_part.map(|part| (*part).to_owned()),
                )
            }
        }
    }

    /// An error is a no, logged once per Profile, Tier and message.
    fn run(&self, compiled: &Compiled, quality: &Quality) -> bool {
        match self.call(&compiled.script, quality) {
            Ok(matched) => matched,
            Err(error) => {
                let key = format!("{}/{}: {error}", self.id, compiled.name);
                let first = self.logged.lock().is_ok_and(|mut seen| seen.insert(key));
                if first {
                    tracing::warn!(
                        profile = %self.id,
                        tier = compiled.name,
                        %quality,
                        "expression failed, so it does not match: {error}"
                    );
                }
                false
            }
        }
    }

    fn call(&self, script: &Script, quality: &Quality) -> Result<bool, ScriptError> {
        self.host.call(script, FUNCTION, quality)
    }
}

/// 480p and 576p are both DVD-sized; mixing them surprises nobody.
fn same_class(a: Resolution, b: Resolution) -> bool {
    let sd = |r| matches!(r, Resolution::P480 | Resolution::P576);
    a == b || (sd(a) && sd(b))
}

/// Usual Release qualities at a usual size each. Pre-release sources (cam and the like) are
/// left out: nobody minds which cam wins.
fn grid() -> Vec<Quality> {
    const GB: u64 = 1_000_000_000;
    let release = |source, resolution, gb| Quality {
        source: Some(source),
        resolution: Some(resolution),
        size: Some(gb * GB),
        ..Quality::default()
    };
    let mut grid = vec![
        release(Source::Dvd, Resolution::P480, 1),
        release(Source::Dvd, Resolution::P576, 2),
    ];
    for (resolution, gb) in [
        (Resolution::P480, 1),
        (Resolution::P576, 2),
        (Resolution::P720, 4),
        (Resolution::P1080, 10),
        (Resolution::P2160, 25),
    ] {
        for source in [Source::BluRay, Source::WebDl, Source::WebRip, Source::Tv] {
            grid.push(release(source, resolution, gb));
        }
    }
    grid
}

/// A name without a source or resolution says too little to judge a file worse.
fn partly_unknown(quality: &Quality) -> bool {
    quality.source.is_none() || quality.resolution.is_none()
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

    const GB: u64 = 1_000_000_000;

    fn compiled(id: &str, profile: &Profile) -> Result<CompiledProfile, Vec<ValidationError>> {
        let host = Arc::new(ScriptHost::new(Default::default()));
        CompiledProfile::new(&ProfileId::new(id), profile, &host)
    }

    fn builtin(id: &str) -> CompiledProfile {
        compiled(id, &builtin_profiles()[&ProfileId::new(id)]).unwrap()
    }

    fn quality(name: &str, gb: u64) -> Quality {
        FilmParser.parse(name).quality.with_size(Some(gb * GB))
    }

    #[test]
    fn builtin_profiles_compile() {
        let profiles = builtin_profiles();
        assert_eq!(profiles.len(), 4, "4k-preferred, 4k-bluray, 1080p, any");
        for (id, profile) in &profiles {
            assert_eq!(profile.validate(), [], "{id}");
            assert!(
                profile.description.is_some(),
                "{id} says in words what it takes"
            );
            assert!(compiled(id.as_str(), profile).is_ok(), "{id}");
        }
    }

    #[test]
    fn a_release_falls_in_the_first_tier_it_matches() {
        // Profile, name, size in GB, the Tier.
        let cases = [
            (
                "4k-preferred",
                "Dune.2021.2160p.UHD.BluRay.x265-A",
                30,
                Some("4K Blu-ray"),
            ),
            (
                "4k-preferred",
                "Dune.2021.2160p.UHD.BluRay.REMUX.HEVC-A",
                70,
                Some("4K Blu-ray"),
            ),
            (
                "4k-preferred",
                "Dune.2021.2160p.WEB-DL.DDP5.1.H.265-A",
                15,
                Some("4K web"),
            ),
            (
                "4k-preferred",
                "Dune.2021.1080p.BluRay.x264-A",
                12,
                Some("1080p Blu-ray"),
            ),
            ("4k-preferred", "Dune.2021.720p.WEB-DL.x264-A", 3, None),
            (
                "4k-bluray",
                "Dune.2021.2160p.UHD.BluRay.x265-A",
                30,
                Some("4K Blu-ray"),
            ),
            ("4k-bluray", "Dune.2021.2160p.UHD.BluRay.x265-A", 18, None),
            (
                "4k-bluray",
                "Dune.2021.2160p.UHD.BluRay.REMUX.HEVC-A",
                70,
                None,
            ),
            ("4k-bluray", "Dune.2021.2160p.WEB-DL.H.265-A", 30, None),
            (
                "1080p",
                "Dune.2021.1080p.WEBRip.x264-A",
                6,
                Some("1080p web"),
            ),
            ("1080p", "Dune.2021.720p.HDTV.x264-A", 2, Some("720p TV")),
            ("1080p", "Dune.2021.2160p.UHD.BluRay.x265-A", 30, None),
            ("any", "Dune.2021.CAM.x264-A", 1, Some("Anything else")),
            ("any", "Dune.2021.DVDRip.XviD-A", 1, Some("SD or DVD")),
            ("any", "Dune.2021.480p.WEB-DL.x264-A", 1, Some("SD or DVD")),
            ("any", "Dune.2021.576p.BluRay.x264-A", 1, Some("SD or DVD")),
            ("any", "Dune.2021.480p.HDTV.x264-A", 1, Some("SD or DVD")),
            ("any", "Dune.2021.720p.WEB-DL.x264-A", 3, Some("720p web")),
            (
                "any",
                "Dune.2021.2160p.UHD.BluRay.REMUX.HEVC-A",
                70,
                Some("2160p Blu-ray"),
            ),
        ];
        for (profile, name, gb, expected) in cases {
            let profile = builtin(profile);
            let tier = profile
                .tier(&quality(name, gb))
                .map(|i| profile.tier_name(i));
            assert_eq!(tier, expected, "{name} at {gb} GB");
        }
    }

    #[test]
    fn only_a_higher_tier_is_better() {
        let profile = builtin("4k-preferred");
        // On disk, the Release, whether it replaces the file.
        let cases = [
            (
                "Dune.2021.1080p.WEB-DL.x264-A",
                "Dune.2021.1080p.BluRay.x264-B",
                true,
            ),
            (
                "Dune.2021.1080p.BluRay.x264-A",
                "Dune.2021.2160p.WEB-DL.H.265-B",
                true,
            ),
            (
                "Dune.2021.1080p.BluRay.x264-A",
                "Dune.2021.1080p.BluRay.x264-B",
                false,
            ),
            (
                "Dune.2021.2160p.WEB-DL.H.265-A",
                "Dune.2021.1080p.BluRay.x264-B",
                false,
            ),
            (
                "Dune.2021.2160p.UHD.BluRay.x265-A",
                "Dune.2021.2160p.UHD.BluRay.REMUX-B",
                false,
            ),
            (
                "Dune.2021.720p.HDTV.x264-A",
                "Dune.2021.1080p.WEB-DL.x264-B",
                false,
            ),
            (
                "Dune (2021) 2160p.mkv",
                "Dune.2021.1080p.WEB-DL.x264-B",
                false,
            ),
            (
                "Dune (2021).mkv",
                "Dune.2021.2160p.UHD.BluRay.x265-B",
                false,
            ),
        ];
        for (disk, release, expected) in cases {
            let upgrade = profile.upgrade(&quality(disk, 20), &quality(release, 20));
            assert_eq!(
                upgrade.is_upgrade, expected,
                "{disk} -> {release}: {upgrade:?}"
            );
        }
    }

    #[test]
    fn a_near_identical_release_never_replaces_the_file() {
        let profile = builtin("4k-preferred");
        let disk = quality("Dune.2021.2160p.WEB-DL.H.265-A", 22);
        let release = quality("Dune.2021.2160p.WEB-DL.H.265-B", 23);
        let upgrade = profile.upgrade(&disk, &release);
        assert_eq!(
            upgrade.refusal().as_deref(),
            Some("not an upgrade: 4K web, the same Tier as on disk: near-identical")
        );
    }

    #[test]
    fn upgrading_stops_at_the_cutoff_or_else_the_top_tier() {
        let top = builtin("4k-preferred");
        assert!(top.wants_upgrade(&quality("Dune.2021.2160p.WEB-DL.H.265-A", 15)));
        assert!(!top.wants_upgrade(&quality("Dune.2021.2160p.UHD.BluRay.x265-A", 30)));
        assert!(
            !top.wants_upgrade(&quality("Dune (2021).mkv", 30)),
            "unknown"
        );

        let profile: Profile = serde_json::from_value(json!({
            "tiers": [
                { "name": "big", "matches": "quality.resolution == \"2160p\" && quality.size > 45GB" },
                { "name": "4K", "matches": "quality.resolution == \"2160p\"" },
                { "name": "HD", "matches": "quality.resolution == \"1080p\"" },
            ],
            "cutoff": "quality.resolution == \"2160p\"",
        }))
        .unwrap();
        let cut = compiled("cut", &profile).unwrap();
        let hd = quality("Dune.2021.1080p.BluRay.x264-A", 12);
        let uhd = quality("Dune.2021.2160p.UHD.BluRay.x265-A", 30);
        assert!(cut.wants_upgrade(&hd));
        assert!(
            !cut.wants_upgrade(&uhd),
            "the Cutoff is met below the top Tier"
        );
        let big = quality("Dune.2021.2160p.UHD.BluRay.REMUX-B", 60);
        assert!(!cut.upgrade(&uhd, &big).is_upgrade);
        assert!(cut.upgrade(&hd, &big).is_upgrade);
        // #159 2.6: an HD Tier fits it, but without a source it may be a remux.
        let sourceless = quality("Dune.2021.1080p.mkv", 30);
        assert!(
            !cut.upgrade(&sourceless, &big).is_upgrade,
            "unknown quality"
        );
    }

    #[test]
    fn nothing_placed_under_any_is_replaced_but_a_cam() {
        let any = builtin("any");
        let uhd = quality("Dune.2021.2160p.UHD.BluRay.REMUX.HEVC-B", 70);
        for disk in [
            "Dune.2021.720p.WEB-DL.x264-A",
            "Dune.2021.DVDRip.XviD-A",
            "Dune.2021.1080p.HDTV.x264-A",
        ] {
            let disk = quality(disk, 3);
            assert!(!any.wants_upgrade(&disk), "{disk}");
            assert!(!any.upgrade(&disk, &uhd).is_upgrade, "{disk}");
        }
        let cam = quality("Dune.2021.720p.HDCAM.x264-A", 1);
        assert!(any.upgrade(&cam, &uhd).is_upgrade);
    }

    #[test]
    fn a_tier_of_mixed_resolutions_is_warned_about() {
        for id in ["4k-preferred", "4k-bluray", "1080p", "any"] {
            assert_eq!(
                builtin(id).mixed_resolutions(),
                Vec::<String>::new(),
                "{id}"
            );
        }
        let profile: Profile = serde_json::from_value(json!({
            "tiers": [
                { "name": "good", "matches": "quality.source in [\"blu_ray\", \"web_dl\"]" },
                { "name": "SD", "matches": "quality.resolution in [\"480p\", \"576p\"]" },
            ],
        }))
        .unwrap();
        assert_eq!(
            compiled("mixed", &profile).unwrap().mixed_resolutions(),
            [
                "Tier good takes 480p, 720p, 1080p, 2160p: among them the smaller \
                 file wins, whatever its resolution"
            ]
        );
    }

    #[test]
    fn errors_name_the_tier_and_a_failing_tier_does_not_match() {
        let profile: Profile = serde_json::from_value(json!({
            "tiers": [
                { "name": "typo", "matches": "qualty.size > 1" },
                { "name": "syntax", "matches": "quality.size >" },
                { "name": "number", "matches": "quality.size" },
            ],
            "cutoff": "quality.size > 1GB",
        }))
        .unwrap();
        let errors = compiled("bad", &profile).err().unwrap();
        let fields: Vec<&str> = errors.iter().map(|e| e.field.as_str()).collect();
        assert_eq!(
            fields,
            ["tiers.0.matches", "tiers.1.matches", "tiers.2.matches"]
        );
        assert!(errors[0].message.starts_with("typo: "), "{errors:?}");

        let profile: Profile = serde_json::from_value(json!({
            "tiers": [
                { "name": "big", "matches": "quality.size > 22GB" },
                { "name": "any", "matches": "true" },
            ],
        }))
        .unwrap();
        let profile = compiled("unknown size", &profile).unwrap();
        let unsized_ = FilmParser.parse("Dune.2021.1080p.BluRay.x264-A").quality;
        assert_eq!(profile.tier(&unsized_), Some(1), "no size, no match");
    }

    #[test]
    fn what_the_nearest_tier_lacked_is_said_in_words_where_it_can_be() {
        let profile = builtin("4k-bluray");
        let remux = quality("Dune.2021.2160p.BluRay.REMUX.HEVC-A", 66);
        let lacked = profile.lacked(&remux).unwrap();
        assert_eq!(lacked.false_part, "quality.size < 55GB");
        assert_eq!(lacked.words.as_deref(), Some("over this Profile's 55 GB"));
        let starved = profile
            .lacked(&quality("Dune.2021.2160p.BluRay.x265-A", 9))
            .unwrap();
        assert_eq!(starved.words.as_deref(), Some("under this Profile's 22 GB"));
        assert_eq!(
            profile.lacked(&quality("Dune.2021.2160p.BluRay.x265-A", 30)),
            None
        );

        // 720p web lacks only its resolution for the 1080p web Tier, two parts for the rest.
        let hd = builtin("1080p");
        let lacked = hd
            .lacked(&quality("Dune.2021.2160p.WEB-DL.x265-A", 9))
            .unwrap();
        assert_eq!(lacked.tier, "1080p web");
        assert_eq!(lacked.false_part, r#"quality.resolution == "1080p""#);
        assert_eq!(lacked.words, None, "no words: the UI shows the expression");
    }

    #[test]
    fn explain_names_the_false_part() {
        let profile = builtin("4k-bluray");
        let Explained { tiers, cutoff } =
            profile.explain(&quality("Dune.2021.2160p.UHD.BluRay.x265-A", 60));
        assert_eq!(tiers[0].why, "does not match: this part is false");
        assert_eq!(tiers[0].false_part.as_deref(), Some("quality.size < 55GB"));
        assert!(!tiers[0].matched);
        assert_eq!(cutoff, None);
    }
}
