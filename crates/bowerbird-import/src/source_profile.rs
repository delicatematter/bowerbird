//! A Radarr or Sonarr quality profile, and the built-in Profile its items take.

use std::collections::BTreeSet;

use bowerbird_core::LevelResolution::{self, P720, P1080, P2160, Sd};
use bowerbird_core::id::ProfileId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `/api/v3/qualityprofile`, only the fields read.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SourceProfile {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub upgrade_allowed: bool,
    /// A quality's id or a group's.
    pub cutoff: Option<u64>,
    #[serde(default)]
    pub items: Vec<ProfileItem>,
}

/// A quality, or a group of them under one `id`.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct ProfileItem {
    pub id: Option<u64>,
    pub quality: Option<Quality>,
    #[serde(default)]
    pub items: Vec<ProfileItem>,
    #[serde(default)]
    pub allowed: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Quality {
    pub id: u64,
    /// 0 for Unknown.
    #[serde(default)]
    pub resolution: u32,
}

/// A source profile and the Profile its items take, as `import_check` shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ProfileMapped {
    /// The source profile's name.
    pub name: String,
    /// Its films or shows.
    pub titles: u32,
    /// None: it allows no quality with a resolution, and its items take `profile_id`.
    pub profile_id: Option<ProfileId>,
    /// How the Profile differs from it, when it does.
    pub unlike: Option<String>,
    /// The source upgrades a file it holds. Off: its items are never upgraded here.
    pub upgrades: bool,
}

/// None for Unknown (0).
fn level(resolution: u32) -> Option<LevelResolution> {
    match resolution {
        0 => None,
        1..=576 => Some(Sd),
        577..=720 => Some(P720),
        721..=1080 => Some(P1080),
        _ => Some(P2160),
    }
}

/// Highest first, as `LevelResolution` orders them.
const LEVELS: [LevelResolution; 4] = [P2160, P1080, P720, Sd];

impl SourceProfile {
    /// The built-in Profile that fits, or the nearest with how it differs. The cutoff
    /// counts only when upgrades are on: past it the source stops looking.
    pub(crate) fn mapped(&self) -> (Option<ProfileId>, Option<String>) {
        let levels: BTreeSet<LevelResolution> = allowed(&self.items, None)
            .iter()
            .filter_map(|q| level(q.resolution))
            .collect();
        let Some(&top) = levels.first() else {
            return (None, Some("allows no quality with a resolution".to_owned()));
        };
        let cutoff = self
            .cutoff
            .filter(|_| self.upgrade_allowed)
            .and_then(|id| cutoff_level(&self.items, id));
        let aim = cutoff.map_or(top, |cutoff| cutoff.max(top));
        let (id, takes): (&str, &[LevelResolution]) = if levels.contains(&Sd) {
            ("any", &LEVELS)
        } else if aim == P2160 && levels.contains(&P1080) {
            ("4k-preferred", &[P2160, P1080])
        } else if aim == P2160 {
            ("4k", &[P2160])
        } else {
            ("1080p", &[P1080, P720])
        };
        let unlike: Vec<String> = LEVELS
            .iter()
            .filter_map(|l| match (levels.contains(l), takes.contains(l)) {
                (true, false) => Some(format!("{id} never takes {l}")),
                (false, true) => Some(format!("{id} also takes {l}")),
                _ => None,
            })
            .collect();
        let unlike = (!unlike.is_empty()).then(|| unlike.join("; "));
        (Some(ProfileId::new(id)), unlike)
    }
}

/// The qualities allowed. A group's members go by the group's `allowed`, as Radarr does.
fn allowed(items: &[ProfileItem], group_allowed: Option<bool>) -> Vec<&Quality> {
    let mut found = Vec::new();
    for item in items {
        let on = group_allowed.unwrap_or(item.allowed);
        found.extend(item.quality.as_ref().filter(|_| on));
        found.extend(allowed(&item.items, Some(on)));
    }
    found
}

/// The highest Level resolution in the quality or group the cutoff names.
fn cutoff_level(items: &[ProfileItem], id: u64) -> Option<LevelResolution> {
    for item in items {
        let is_group = item.quality.is_none() && item.id == Some(id);
        let is_quality = item.quality.as_ref().is_some_and(|q| q.id == id);
        if is_group || is_quality {
            let qualities = item
                .quality
                .iter()
                .chain(item.items.iter().filter_map(|i| i.quality.as_ref()));
            return qualities.filter_map(|q| level(q.resolution)).min();
        }
        if let Some(level) = cutoff_level(&item.items, id) {
            return Some(level);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quality(id: u64, resolution: u32, allowed: bool) -> ProfileItem {
        ProfileItem {
            id: None,
            quality: Some(Quality { id, resolution }),
            items: Vec::new(),
            allowed,
        }
    }

    fn group(id: u64, members: Vec<ProfileItem>, allowed: bool) -> ProfileItem {
        ProfileItem {
            id: Some(id),
            quality: None,
            items: members,
            allowed,
        }
    }

    /// Radarr's qualities, lowest first as it lists them, with the ones `on` allowed.
    fn radarr(on: &[u64]) -> Vec<ProfileItem> {
        let q = |id, resolution| quality(id, resolution, on.contains(&id));
        vec![
            q(0, 0),
            q(1, 480),
            q(4, 720),
            q(5, 720),
            q(9, 1080),
            q(7, 1080),
            group(1002, vec![q(3, 1080), q(15, 1080)], on.contains(&1002)),
            q(30, 1080),
            q(16, 2160),
            group(1001, vec![q(18, 2160), q(17, 2160)], on.contains(&1001)),
            q(19, 2160),
            q(31, 2160),
        ]
    }

    fn profile(name: &str, on: &[u64], cutoff: u64, upgrade_allowed: bool) -> SourceProfile {
        SourceProfile {
            id: 1,
            name: name.to_owned(),
            upgrade_allowed,
            cutoff: Some(cutoff),
            items: radarr(on),
        }
    }

    /// `<profile id>`, then `: <unlike>` when it differs.
    fn mapped(profile: &SourceProfile) -> String {
        let (id, unlike) = profile.mapped();
        let id = id.map_or_else(|| "none".to_owned(), |id| id.as_str().to_owned());
        match unlike {
            Some(unlike) => format!("{id}: {unlike}"),
            None => id,
        }
    }

    #[test]
    fn each_shape_maps_to_its_profile() {
        let four_k_and_hd = profile("Ultra or Full", &[9, 7, 1002, 30, 1001, 19, 31], 19, true);
        assert_eq!(mapped(&four_k_and_hd), "4k-preferred");

        let remux_only = profile("Disc Only", &[19, 31], 31, true);
        assert_eq!(mapped(&remux_only), "4k");

        let four_k = profile("Ultra Only", &[16, 1001, 19, 31], 19, true);
        assert_eq!(mapped(&four_k), "4k");

        let hd = profile("Plain HD", &[4, 5, 9, 7, 1002, 30], 7, true);
        assert_eq!(mapped(&hd), "1080p");

        let all = [0, 1, 4, 5, 9, 7, 1002, 30, 16, 1001, 19, 31];
        let any = profile("Whatever", &all, 1, false);
        assert_eq!(mapped(&any), "any");
    }

    #[test]
    fn a_profile_unlike_every_builtin_says_how() {
        let only_1080 = profile("Full Only", &[9, 7, 1002, 30], 7, true);
        assert_eq!(mapped(&only_1080), "1080p: 1080p also takes 720p");

        // Takes 4K when found first, but stops looking at 1080p.
        let capped = profile("Full Then Stop", &[9, 7, 1002, 30, 1001, 19], 1002, true);
        assert_eq!(
            mapped(&capped),
            "1080p: 1080p never takes 2160p; 1080p also takes 720p"
        );

        let nothing = profile("Empty", &[0], 0, true);
        assert_eq!(
            mapped(&nothing),
            "none: allows no quality with a resolution"
        );
    }

    #[test]
    fn a_member_goes_by_its_group() {
        let mut hd = profile("HD Web Off", &[7], 7, true);
        if let Some(web) = hd.items.iter_mut().find(|i| i.id == Some(1001)) {
            web.items[0].allowed = true;
        }
        assert_eq!(mapped(&hd), "1080p: 1080p also takes 720p");
    }

    #[test]
    fn every_profile_it_names_is_built_in() {
        let builtin = bowerbird_rules::builtin_profiles();
        for on in [&[1][..], &[7, 19], &[19], &[7]] {
            let (id, _) = profile("Some", on, 7, false).mapped();
            let id = id.unwrap();
            assert!(builtin.contains_key(&id), "{id:?}");
        }
    }

    #[test]
    fn a_cutoff_without_upgrades_is_ignored() {
        let kept = profile("First Found", &[9, 7, 1002, 30, 1001, 19], 7, false);
        assert_eq!(mapped(&kept), "4k-preferred");
    }
}
