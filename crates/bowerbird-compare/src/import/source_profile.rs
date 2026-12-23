//! A Radarr or Sonarr quality profile, and the Profile its items take.

use std::collections::BTreeSet;

use bowerbird_core::LevelResolution::{self, Any, P720, P1080, P2160, Sd};
use bowerbird_core::id::ProfileId;
use bowerbird_profiles::Profiles;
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
    #[serde(default)]
    pub name: String,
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
    /// The source upgrades a file it holds. Off, `lock_never_upgraded` says how its items come in.
    pub upgrades: bool,
}

impl Quality {
    /// `Remux-1080p`, `Bluray-1080p Remux` or `BR-DISK`.
    fn lossless(&self) -> bool {
        let name = self.name.to_ascii_lowercase();
        name.contains("remux") || name == "br-disk"
    }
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
    /// The shipped Profile that fits, or the nearest with how it differs as its Levels are
    /// now; none when it was renamed or removed. The cutoff counts only when upgrades are on:
    /// past it the source stops looking.
    pub(crate) fn mapped(&self, profiles: &Profiles) -> (Option<ProfileId>, Option<String>) {
        let allowed = allowed(&self.items, None);
        let levels: BTreeSet<LevelResolution> =
            allowed.iter().filter_map(|q| level(q.resolution)).collect();
        let Some(&top) = levels.first() else {
            return (None, Some("allows no quality with a resolution".to_owned()));
        };
        let cutoff = (self.cutoff)
            .filter(|_| self.upgrade_allowed)
            .and_then(|id| cutoff(&self.items, id))
            .unwrap_or_default();
        let cutoff_level = cutoff.iter().filter_map(|q| level(q.resolution)).min();
        let aim = cutoff_level.map_or(top, |cutoff| cutoff.max(top));
        let aimed = if cutoff_level == Some(aim) {
            &cutoff
        } else {
            &allowed
        };
        let lossless = (aimed.iter())
            .filter(|q| level(q.resolution) == Some(aim))
            .all(|q| q.lossless());
        // The second name is an older install's.
        let ids: &[&str] = if levels.contains(&Sd) {
            &["any"]
        } else {
            match (aim == P2160, lossless) {
                (true, true) => &["2160p-lossless", "4k-web"],
                (true, false) => &["2160p-compressed", "4k-web"],
                (false, true) => &["1080p-lossless", "1080p-web"],
                (false, false) => &["1080p-compressed", "1080p-web"],
            }
        };
        let found = ids.iter().find_map(|id| {
            let id = ProfileId::new(*id);
            profiles.get(&id).ok().map(|profile| (id, profile))
        });
        let Some((id, profile)) = found else {
            return (None, Some(format!("no Profile named {}", ids[0])));
        };
        let takes = |one: &LevelResolution| {
            (profile.levels.iter()).any(|l| l.resolution == *one || l.resolution == Any)
        };
        let unlike: Vec<String> = LEVELS
            .iter()
            .filter_map(|l| match (levels.contains(l), takes(l)) {
                (true, false) => Some(format!("{id} never takes {l}")),
                (false, true) => Some(format!("{id} also takes {l}")),
                _ => None,
            })
            .collect();
        let unlike = (!unlike.is_empty()).then(|| unlike.join("; "));
        (Some(id), unlike)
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

/// The quality the cutoff names, or its group's.
fn cutoff(items: &[ProfileItem], id: u64) -> Option<Vec<&Quality>> {
    for item in items {
        let is_group = item.quality.is_none() && item.id == Some(id);
        let is_quality = item.quality.as_ref().is_some_and(|q| q.id == id);
        if is_group || is_quality {
            let members = item.items.iter().filter_map(|i| i.quality.as_ref());
            return Some(item.quality.iter().chain(members).collect());
        }
        if let Some(found) = cutoff(&item.items, id) {
            return Some(found);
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
            quality: Some(Quality {
                id,
                name: if matches!(id, 30 | 31) { "Remux" } else { "" }.to_owned(),
                resolution,
            }),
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
        let (id, unlike) = profile.mapped(&Profiles::shipped());
        let id = id.map_or_else(|| "none".to_owned(), |id| id.as_str().to_owned());
        match unlike {
            Some(unlike) => format!("{id}: {unlike}"),
            None => id,
        }
    }

    #[test]
    fn each_shape_maps_to_its_profile() {
        let four_k_and_hd = profile("Ultra or Full", &[9, 7, 1002, 30, 1001, 19, 31], 19, true);
        assert_eq!(
            mapped(&four_k_and_hd),
            "2160p-compressed: 2160p-compressed never takes 1080p"
        );

        let remux_only = profile("Disc Only", &[19, 31], 31, true);
        assert_eq!(mapped(&remux_only), "2160p-lossless");
        let hd_remux = profile("Full Disc", &[7, 30], 30, true);
        assert_eq!(mapped(&hd_remux), "1080p-lossless");

        let four_k = profile("Ultra Only", &[16, 1001, 19, 31], 19, true);
        assert_eq!(mapped(&four_k), "2160p-compressed");

        let hd = profile("Plain HD", &[4, 5, 9, 7, 1002, 30], 7, true);
        assert_eq!(
            mapped(&hd),
            "1080p-compressed: 1080p-compressed never takes 720p"
        );

        let all = [0, 1, 4, 5, 9, 7, 1002, 30, 16, 1001, 19, 31];
        let any = profile("Whatever", &all, 1, false);
        assert_eq!(mapped(&any), "any");
    }

    #[test]
    fn a_profile_unlike_every_shipped_one_says_how() {
        let only_1080 = profile("Full Only", &[9, 7, 1002, 30], 7, true);
        assert_eq!(mapped(&only_1080), "1080p-compressed");

        // Takes 4K when found first, but stops looking at 1080p.
        let capped = profile("Full Then Stop", &[9, 7, 1002, 30, 1001, 19], 1002, true);
        assert_eq!(
            mapped(&capped),
            "1080p-compressed: 1080p-compressed never takes 2160p"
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
        assert_eq!(mapped(&hd), "1080p-compressed");
    }

    #[test]
    fn an_older_installs_profiles_are_mapped_to_as_before() {
        let to = |on: &[u64], cutoff| {
            profile("Some", on, cutoff, true)
                .mapped(&Profiles::older())
                .0
        };
        assert_eq!(to(&[19, 31], 31), Some(ProfileId::new("4k-web")));
        assert_eq!(to(&[7, 30], 7), Some(ProfileId::new("1080p-web")));
    }

    /// The item then takes the import's own Profile.
    #[test]
    fn one_whose_profile_was_renamed_or_removed_maps_to_none() {
        let mut saved = bowerbird_profiles::shipped_profiles();
        saved.remove(&ProfileId::new("2160p-compressed"));
        let (_, config) = tokio::sync::watch::channel(std::sync::Arc::new(saved));
        let mapped = profile("Ultra Only", &[19, 31], 19, true).mapped(&Profiles::new(config));
        assert_eq!(
            mapped,
            (None, Some("no Profile named 2160p-compressed".to_owned()))
        );
    }

    #[test]
    fn every_profile_it_names_is_shipped() {
        let shipped = bowerbird_profiles::shipped_profiles();
        for on in [&[1][..], &[7, 19], &[19], &[7]] {
            let (id, _) = profile("Some", on, 7, false).mapped(&Profiles::shipped());
            let id = id.unwrap();
            assert!(shipped.contains_key(&id), "{id:?}");
        }
    }

    #[test]
    fn a_cutoff_without_upgrades_is_ignored() {
        let kept = profile("First Found", &[9, 7, 1002, 30, 1001, 19], 7, false);
        assert_eq!(
            mapped(&kept),
            "2160p-compressed: 2160p-compressed never takes 1080p"
        );
    }
}
