//! What `title_list` serves of a held Title's files beyond its summary: their HDR, and their
//! size per hour against the targets of the Levels they meet.

use std::collections::HashMap;

use bowerbird_core::id::TitleId;
use bowerbird_core::store::StoreError;
use bowerbird_core::{HdrSeen, Title};
use bowerbird_profiles::Profiles;
use bowerbird_wants::want::StoredParts;

use crate::engine::{PageFiles, TitleFiles};

/// A held Title's files as its Profile measures them.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HeldRate {
    pub hdr: Option<HdrSeen>,
    /// Bytes per hour, a show's averaged over its held episodes that have one.
    pub per_hour: Option<u64>,
    /// The target per hour of the Levels they meet, averaged over the same episodes.
    pub target: Option<u64>,
}

/// Each of `titles` holding a file, read through `files` and the page's `parts`. The store's
/// thread only.
pub(crate) fn held_rates(
    connection: &rusqlite::Connection,
    profiles: &Profiles,
    titles: &[&Title],
    files: &PageFiles,
    parts: &StoredParts,
) -> Result<HashMap<TitleId, HeldRate>, StoreError> {
    let mut compiled = HashMap::new();
    let mut rates = HashMap::new();
    let mut reads = TitleFiles::of_titles(Some(files), connection, titles, Some(parts))?;
    for title in titles {
        let profile = match &title.profile_id {
            Some(id) => compiled
                .entry(id.clone())
                .or_insert_with(|| profiles.get(id).ok().zip(profiles.compiled(id).ok()))
                .as_ref(),
            None => None,
        };
        let Some(read) = reads.remove(&title.id) else {
            continue;
        };
        let mut hdrs = Vec::new();
        let (mut per_hour, mut target, mut counted) = (0_u128, 0_u128, 0_u128);
        for (part_id, _) in &read.parts {
            let Some((file, held)) = read.on_disk.get(part_id) else {
                continue;
            };
            hdrs.push(HdrSeen::of(file.quality.hdr, file.hdr_unread()));
            let Some((config, compiled)) = profile else {
                continue;
            };
            let Ok(fit) = compiled.fit(&held.quality, held.measured) else {
                continue;
            };
            let aim = config.levels.get(fit.level).and_then(|level| level.target);
            if let (Some(rate), Some(aim)) = (fit.bytes_per_hour, aim) {
                per_hour += u128::from(rate);
                target += u128::from(aim.bytes());
                counted += 1;
            }
        }
        if hdrs.is_empty() {
            continue;
        }
        let mean =
            |sum: u128| (counted > 0).then(|| u64::try_from(sum / counted).unwrap_or(u64::MAX));
        rates.insert(
            title.id.clone(),
            HeldRate {
                hdr: Some(lowest_hdr(&hdrs)),
                per_hour: mean(per_hour),
                target: mean(target),
            },
        );
    }
    Ok(rates)
}

/// Several files read as one: `unread` when one is, else `sdr` when one has none, else the
/// first one's.
fn lowest_hdr(hdrs: &[HdrSeen]) -> HdrSeen {
    if hdrs.contains(&HdrSeen::Unread) {
        HdrSeen::Unread
    } else if hdrs.contains(&HdrSeen::Sdr) {
        HdrSeen::Sdr
    } else {
        hdrs.first().copied().unwrap_or(HdrSeen::Sdr)
    }
}
