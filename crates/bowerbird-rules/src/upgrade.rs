//! Whether a Release replaces the media file already in the Library.

use bowerbird_core::{ParsedRelease, Profile, Quality, Revision};
use schemars::JsonSchema;
use serde::Serialize;

/// A media file's Quality and Revision: what an upgrade is measured against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OnDisk {
    pub quality: Quality,
    pub revision: Revision,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Upgrade {
    pub is_upgrade: bool,
    pub reason: String,
}

impl Upgrade {
    /// Why a Release the chain accepted is still refused: Decide and `release_explain` say
    /// it the same way.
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

/// Whether the Profile still looks for something better than this file. A file on no rung
/// has an unknown Quality and is never upgraded: replacing it would delete what may be a
/// remux named plainly.
pub fn below_cutoff(profile: &Profile, on_disk: &OnDisk) -> bool {
    profile.upgrade.allowed
        && profile
            .ladder()
            .rank(&on_disk.quality)
            .is_some_and(|rank| rank < cutoff(profile))
}

/// The lowest rung the cutoff names. Without one, upgrading stops at the maximum, or the
/// top of the ladder.
fn cutoff(profile: &Profile) -> usize {
    let ladder = profile.ladder();
    if let Some(rank) = profile
        .upgrade
        .cutoff
        .as_ref()
        .and_then(|c| ladder.lowest(c))
    {
        return rank;
    }
    profile
        .maximum
        .as_ref()
        .and_then(|maximum| ladder.highest(maximum))
        .unwrap_or(ladder.rungs().len().saturating_sub(1))
}

/// Bounds are not checked here; the rule chain refuses a Release outside them.
///
/// A higher Revision of the file's own rung (PROPER, REPACK) is an upgrade up to and
/// including the cutoff: it fixes the file the Profile settled on. Above the cutoff the
/// file is already more than asked for, and churning it is not worth a download.
pub fn upgrade(profile: &Profile, on_disk: &OnDisk, candidate: &ParsedRelease) -> Upgrade {
    if !profile.upgrade.allowed {
        return Upgrade::no("the Profile does not upgrade".into());
    }
    let ladder = profile.ladder();
    let new_quality = candidate.quality;
    let old_quality = on_disk.quality;
    let Some(new) = ladder.rank(&new_quality) else {
        return Upgrade::no(format!("{new_quality} is on no rung of the ladder"));
    };
    let cutoff = cutoff(profile);
    let Some(old) = ladder.rank(&old_quality) else {
        return Upgrade::no(format!(
            "{old_quality} on disk is on no rung; its quality is unknown"
        ));
    };
    let cutoff_name = || match profile.upgrade.cutoff {
        Some(cutoff) => cutoff.to_string(),
        None => "the top".to_owned(),
    };
    if new == old && candidate.revision.version > on_disk.revision.version {
        return if old <= cutoff {
            Upgrade::yes(format!(
                "revision {} of {old_quality}, on disk is revision {}",
                candidate.revision.version, on_disk.revision.version
            ))
        } else {
            Upgrade::no(format!(
                "{old_quality} on disk is above the cutoff {}; revisions are not taken",
                cutoff_name()
            ))
        };
    }
    if old >= cutoff {
        return Upgrade::no(format!(
            "{old_quality} on disk meets the cutoff {}",
            cutoff_name()
        ));
    }
    if new > old {
        Upgrade::yes(format!(
            "{new_quality} is better than {old_quality} on disk, which is below the cutoff {}",
            cutoff_name()
        ))
    } else {
        Upgrade::no(format!(
            "{new_quality} is not better than {old_quality} on disk"
        ))
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::plugin::Parser;
    use bowerbird_parser::FilmParser;
    use serde_json::json;

    use super::*;

    /// 720p to 1080p, upgrading until 1080p Blu-ray.
    fn profile() -> Profile {
        serde_json::from_value(json!({
            "rules": [{ "rule": "title_match" }],
            "minimum": { "resolution": "720p" },
            "maximum": { "resolution": "1080p" },
            "upgrade": { "allowed": true, "cutoff": { "source": "blu_ray", "resolution": "1080p" } },
        }))
        .unwrap()
    }

    fn on_disk(name: &str) -> OnDisk {
        let parsed = FilmParser.parse(name);
        OnDisk {
            quality: parsed.quality,
            revision: parsed.revision,
        }
    }

    fn upgrades(profile: &Profile, disk: &str, release: &str) -> bool {
        let decision = upgrade(profile, &on_disk(disk), &FilmParser.parse(release));
        decision.is_upgrade
    }

    #[test]
    fn climbs_to_the_cutoff_and_stops() {
        let profile = profile();
        let mut disk = "Dune.2021.720p.WEB-DL.x264-A";
        assert!(below_cutoff(&profile, &on_disk(disk)));
        assert!(upgrades(&profile, disk, "Dune.2021.1080p.WEB-DL.x264-B"));

        disk = "Dune.2021.1080p.WEB-DL.x264-B";
        assert!(below_cutoff(&profile, &on_disk(disk)));
        assert!(upgrades(&profile, disk, "Dune.2021.1080p.BluRay.x264-C"));
        assert!(
            !upgrades(&profile, disk, "Dune.2021.1080p.WEBRip.x264-D"),
            "worse"
        );
        assert!(
            !upgrades(&profile, disk, "Dune.2021.1080p.WEB-DL.x264-E"),
            "the same"
        );

        disk = "Dune.2021.1080p.BluRay.x264-C";
        assert!(!below_cutoff(&profile, &on_disk(disk)));
        let at_cutoff = upgrade(
            &profile,
            &on_disk(disk),
            &FilmParser.parse("Dune.2021.1080p.BluRay.REMUX.AVC-F"),
        );
        assert!(!at_cutoff.is_upgrade, "{at_cutoff:?}");
        assert!(
            at_cutoff.reason.contains("meets the cutoff"),
            "{}",
            at_cutoff.reason
        );
    }

    #[test]
    fn a_proper_upgrades_up_to_the_cutoff() {
        let profile = profile();
        assert!(upgrades(
            &profile,
            "Dune.2021.1080p.WEB-DL.x264-A",
            "Dune.2021.PROPER.1080p.WEB-DL.x264-A"
        ));
        assert!(
            upgrades(
                &profile,
                "Dune.2021.1080p.BluRay.x264-A",
                "Dune.2021.REPACK.1080p.BluRay.x264-A"
            ),
            "at the cutoff a fix is still taken"
        );
        assert!(
            !upgrades(
                &profile,
                "Dune.2021.1080p.BluRay.REMUX.AVC-A",
                "Dune.2021.PROPER.1080p.BluRay.REMUX.AVC-A"
            ),
            "above the cutoff it is not"
        );
        assert!(
            !upgrades(
                &profile,
                "Dune.2021.PROPER.1080p.WEB-DL.x264-A",
                "Dune.2021.PROPER.1080p.WEB-DL.x264-B"
            ),
            "the same revision"
        );
    }

    #[test]
    fn a_profile_without_upgrades_keeps_the_file() {
        let mut profile = profile();
        profile.upgrade.allowed = false;
        let disk = "Dune.2021.720p.WEB-DL.x264-A";
        assert!(!below_cutoff(&profile, &on_disk(disk)));
        assert!(!upgrades(&profile, disk, "Dune.2021.1080p.BluRay.x264-B"));
    }

    #[test]
    fn a_file_of_unknown_quality_is_kept() {
        let profile = profile();
        let disk = "Dune (2021).mkv";
        assert!(!below_cutoff(&profile, &on_disk(disk)));
        assert!(!upgrades(&profile, disk, "Dune.2021.1080p.BluRay.x264-B"));
    }

    #[test]
    fn without_a_cutoff_upgrades_run_to_the_maximum() {
        let mut profile = profile();
        profile.upgrade.cutoff = None;
        assert!(below_cutoff(
            &profile,
            &on_disk("Dune.2021.1080p.BluRay.x264-A")
        ));
        assert!(!below_cutoff(
            &profile,
            &on_disk("Dune.2021.1080p.BluRay.REMUX.AVC-A")
        ));
    }
}
