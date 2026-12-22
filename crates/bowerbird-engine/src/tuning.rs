//! What a save of the Tuner's numbers, languages or Profiles can change (#2792): the Titles
//! it judges anew, read from the store before it is written. The save searches for none: it
//! offers to (library_search.rs). No Tracker is asked, so what would be replaced is an estimate
//! from each Title's last search.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use bowerbird_core::id::{IndexerId, PartId, ProfileId, TitleId};
use bowerbird_core::store::StoreError;
use bowerbird_core::{ErrorKind, OperationError, Profile, Release, Scoring, Title};
use bowerbird_library::media_file;
use bowerbird_rules::{CompiledProfile, Provenance};
use bowerbird_wants::want;
use futures::StreamExt;
use rusqlite::Connection;
use serde_json::{Map, Value};

use crate::engine::{Engine, HeldJudgment, Looking, held_on_disk};
use crate::pick::{RankedBy, stored};
use crate::release_rank::{
    RankedRelease, TrackerPoints, Tried, held_row, last_searched, ranked_row,
};
use crate::{last_search, library_search};

/// Titles judged at once for the estimate.
const JUDGED_AT_ONCE: usize = 4;

/// A save's values, whole, over what is saved now.
#[derive(Debug, Default)]
pub struct Tuning {
    /// The `engine` section.
    pub engine: Map<String, Value>,
    /// The `scoring` section.
    pub scoring: Map<String, Value>,
    /// Each edited Tracker's points for films and for shows.
    pub trackers: BTreeMap<IndexerId, (i64, i64)>,
    /// Each edited Profile that judges anew.
    pub profiles: BTreeMap<ProfileId, Profile>,
    /// A language, a point, an upgrade threshold or a Tracker's points changed: Titles under
    /// every Profile are read.
    pub numbers: bool,
}

/// What a [`Tuning`] changes.
#[derive(Debug, Default)]
pub struct TuningWork {
    /// The Titles a search of the Library would search.
    pub searches: Vec<TitleId>,
    pub estimate: Estimate,
}

/// What the last searches say of the Titles.
#[derive(Debug, Default)]
pub struct Estimate {
    /// Each held file a Release of its last search would now replace, by Title.
    pub replacements: Vec<Replacement>,
    /// Titles never searched.
    pub unknown: u32,
}

#[derive(Debug)]
pub struct Replacement {
    pub title: Title,
    /// `S03`, `S03E07`; none for a film.
    pub parts: Option<String>,
    pub held: Option<RankedRelease>,
    pub release: RankedRelease,
    /// Unix seconds: how old the answer is.
    pub searched_at: i64,
}

type Judging = (CompiledProfile, RankedBy);

/// A Title judged as saved and as the save would have it.
struct Reach {
    title: Title,
    before: Judging,
    after: Judging,
    /// Its Profile's Levels changed: any file or missing Part may be judged anew.
    levels: bool,
}

impl Engine {
    /// The Titles `tuning` judges anew, and with `estimate` the replacements a search may bring.
    pub async fn tuning_work(
        &self,
        tuning: Tuning,
        estimate: bool,
    ) -> Result<TuningWork, OperationError> {
        let reaches = self.reaches(tuning).await?;
        let affected = (self.inner.store)
            .call(move |c| {
                let mut affected = Vec::new();
                for reach in reaches {
                    if reach.levels || opens_a_file(c, &reach)? {
                        affected.push(reach);
                    }
                }
                Ok(affected)
            })
            .await?;
        let title_ids = affected.iter().map(|reach| reach.title.id.clone());
        let searches = self.searching_titles(title_ids.collect()).await?;
        let mut estimated = Estimate::default();
        if estimate {
            let searched: BTreeSet<&TitleId> = searches.iter().collect();
            let affected = (affected.into_iter())
                .filter(|reach| searched.contains(&reach.title.id))
                .collect();
            estimated = self.estimate(affected).await?;
        }
        Ok(TuningWork {
            searches,
            estimate: estimated,
        })
    }

    /// Every unlocked Title under a Profile `tuning` reads, under both sets of values. One
    /// whose values do not compile is left out: the save is refused at its field.
    async fn reaches(&self, tuning: Tuning) -> Result<Vec<Reach>, OperationError> {
        let edited: BTreeSet<ProfileId> = tuning.profiles.keys().cloned().collect();
        let numbers = tuning.numbers;
        let titles = (self.inner.store)
            .call(move |c| {
                let mut titles = Vec::new();
                for profile_id in want::titles_by_profile(c)?.into_keys() {
                    if numbers || edited.contains(&profile_id) {
                        titles.extend(want::titles_with_profile(c, &profile_id)?);
                    }
                }
                Ok(titles)
            })
            .await?;
        let profiles = &self.inner.plugins.profiles;
        let mut relevelled = BTreeSet::new();
        let mut tried_profiles = BTreeMap::new();
        for (id, edited) in tuning.profiles {
            if profiles.get(&id)?.levels != edited.levels {
                relevelled.insert(id.clone());
            }
            if let Ok(edited) = serde_json::to_value(edited) {
                tried_profiles.insert(id, edited);
            }
        }
        // The section's other settings, such as `wait_for_better`, are no points.
        let points = serde_json::to_value(Scoring::default()).unwrap_or_default();
        let trackers = tuning.trackers.into_iter();
        let tried = Tried {
            engine: tuning.engine,
            scoring: (tuning.scoring.into_iter())
                .filter(|(key, _)| points.get(key).is_some())
                .collect(),
            trackers: trackers
                .map(|(id, (film_points, show_points))| {
                    let points = TrackerPoints {
                        film_points,
                        show_points,
                    };
                    (id, points)
                })
                .collect(),
            profiles: tried_profiles,
        };
        let mut reaches = Vec::new();
        for title in titles {
            let Some(id) = title.profile_id.as_ref().filter(|_| !title.locked) else {
                continue;
            };
            let (Ok(saved), Ok(after)) = (profiles.compiled(id), self.tried(&tried, id, &title))
            else {
                continue;
            };
            reaches.push(Reach {
                levels: relevelled.contains(id),
                before: (saved, self.ranked_by(&title)),
                after,
                title,
            });
        }
        Ok(reaches)
    }

    /// Each held file that a Release of the Titles' last searches replaces under the new values.
    /// One it would have replaced before counts too: the search takes it.
    async fn estimate(&self, affected: Vec<Reach>) -> Result<Estimate, OperationError> {
        let judging = affected.into_iter().map(|reach| self.estimated(reach));
        let mut judged = futures::stream::iter(judging).buffered(JUDGED_AT_ONCE);
        let mut estimate = Estimate::default();
        while let Some(replacements) = judged.next().await {
            match replacements? {
                Some(replacements) => estimate.replacements.extend(replacements),
                None => estimate.unknown += 1,
            }
        }
        Ok(estimate)
    }

    /// The Title's, or none when it was never searched.
    async fn estimated(&self, reach: Reach) -> Result<Option<Vec<Replacement>>, OperationError> {
        let title_id = reach.title.id.clone();
        let read = move |c: &mut Connection| {
            let mut searches: Vec<(i64, Vec<PartId>, Vec<Release>)> =
                (last_search::of_title(c, &title_id)?.into_iter())
                    .map(|row| (row.at, row.part_ids, row.releases))
                    .collect();
            if searches.is_empty() {
                // One made before every search was kept: its Job's steps hold it.
                let Some(last) = last_searched(c, &title_id)? else {
                    return Ok(None);
                };
                searches.push((last.at, last.asked, last.releases));
            }
            // Newest first, each Part by its newest search.
            let mut seen = HashSet::new();
            for (_, part_ids, _) in &mut searches {
                part_ids.retain(|id| seen.insert(id.clone()));
                *part_ids = library_search::open_parts(c, part_ids)?;
            }
            Ok(Some((stored(c, &title_id, None)?, searches)))
        };
        let Some((subject, searches)) = self.inner.store.call(read).await? else {
            return Ok(None);
        };
        let judge = move || {
            let (profile, by) = &reach.after;
            let mut picked = Vec::new();
            for (searched_at, part_ids, releases) in searches {
                let picks = library_search::picks(&subject, profile, by, &part_ids, releases);
                let replacing = picks.into_iter().filter(|pick| !pick.compared.is_empty());
                picked.extend(replacing.map(|pick| (searched_at, pick)));
            }
            (subject, reach.after, picked)
        };
        // Parses and judges every Release: CPU work.
        let (subject, (profile, by), picked) = (tokio::task::spawn_blocking(judge).await)
            .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))?;
        let read = move |c: &mut Connection| {
            let mut replacements = Vec::new();
            for (searched_at, pick) in picked {
                replacements.push(Replacement {
                    title: subject.title.clone(),
                    parts: library_search::parts_label(&subject, &pick.held),
                    held: held_row(c, &subject.title, &pick.held, (&profile, &by))?
                        .map(|(row, _)| row),
                    release: ranked_row(&pick, &profile, &subject, true, false),
                    searched_at,
                });
            }
            Ok(replacements)
        };
        Ok(Some(self.inner.store.call(read).await?))
    }
}

/// Whether some held file of the Title now wants better and did not, or a Release could now
/// replace it by its score and could not. A missing Part takes whatever fits its Profile, so
/// no number reaches it. The store's thread only.
fn opens_a_file(connection: &Connection, reach: &Reach) -> Result<bool, StoreError> {
    let title = &reach.title;
    let looking = |(_, by): &Judging| Looking::of(connection, &title.id, by.read.when_done);
    let (before, after) = (looking(&reach.before)?, looking(&reach.after)?);
    if after == Looking::Nothing {
        return Ok(false);
    }
    let gained = most_gained(reach);
    let running = want::running_minutes(connection, &title.id)?;
    for part in want::parts(connection, &title.id)? {
        let Some(file) = media_file::on_disk(connection, &part.id)? else {
            continue;
        };
        if want::is_kept_as_is(connection, &part.id)? {
            continue;
        }
        let held = held_on_disk(connection, &part, &file, title.kind, &running)?;
        let wants_better = |(profile, by): &Judging, looking| {
            HeldJudgment::of(profile, &held, held.spoken(&by.read.languages)).wants_better(looking)
        };
        if wants_better(&reach.after, after) && !wants_better(&reach.before, before) {
            return Ok(true);
        }
        // Its language scores the same on both sides: a better language makes a file want
        // better instead.
        let spoken = held.spoken(&reach.before.1.read.languages);
        let score = |(profile, by): &Judging| {
            let provenance = Provenance {
                held_tracker: by.order.points(held.indexer_id.as_ref()),
                ..Provenance::default()
            };
            let facts = profile.facts((&held.quality, held.measured, spoken), &provenance);
            facts.score.map(|score| score.total)
        };
        // One that meets no Level is replaced by any that does, whatever the numbers.
        if let (Some(was), Some(now)) = (score(&reach.before), score(&reach.after))
            && gained > now.saturating_sub(was)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The most a Release can gain on a held file whose own score stays: by the points, by its
/// Tracker's points, and by a lower upgrade threshold.
fn most_gained(reach: &Reach) -> i64 {
    let ((before, before_by), (after, after_by)) = (&reach.before, &reach.after);
    let kind = reach.title.kind;
    let tracker = (after_by.used.iter())
        .map(|id| after_by.order.points(Some(id)) - before_by.order.points(Some(id)))
        .fold(0, i64::max);
    let threshold =
        before.scoring().upgrade_threshold(kind) - after.scoring().upgrade_threshold(kind);
    after.most_gained(&before.scoring()) + tracker + threshold.max(0)
}
