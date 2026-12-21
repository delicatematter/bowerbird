//! What a save of the Tuner's numbers, languages or Profiles starts (#2792): the Titles it can
//! change the judgment of, one search each, read from the store before it is written. No
//! Tracker is asked: only a search says what the Trackers list now, so the replacements are an
//! estimate from each Title's last search.

use std::collections::{BTreeMap, BTreeSet};

use bowerbird_core::id::{IndexerId, ProfileId, TitleId};
use bowerbird_core::store::StoreError;
use bowerbird_core::{OperationError, Profile, Scoring, Title};
use bowerbird_library::media_file;
use bowerbird_rules::{CompiledProfile, Provenance};
use bowerbird_wants::want;
use rusqlite::Connection;
use serde_json::{Map, Value};

use crate::engine::{Engine, HeldJudgment, Looking, held_on_disk};
use crate::pick::{RankedBy, judge, stored};
use crate::release_rank::{Searched, TrackerPoints, Tried, last_searched};

/// At most this many Titles' last searches are judged for the estimate, spread over all.
const SAMPLED: usize = 200;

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

/// What a [`Tuning`] starts.
#[derive(Debug, Default)]
pub struct TuningWork {
    /// Searched once each.
    pub searches: Vec<TitleId>,
    /// About how many of those a Release already known would now replace a held file of.
    pub replacements: u32,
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
    /// The searches `tuning` queues, and with `estimate` the replacements they may bring.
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
        let mut replacements = 0;
        if estimate {
            let searched: BTreeSet<&TitleId> = searches.iter().collect();
            let affected = (affected.into_iter())
                .filter(|reach| searched.contains(&reach.title.id))
                .collect();
            replacements = self.replacements(affected).await?;
        }
        Ok(TuningWork {
            searches,
            replacements,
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

    /// About how many of the Titles hold a file that a Release of their last search replaces
    /// under the new values. One it would have replaced before counts too: the search takes it.
    async fn replacements(&self, affected: Vec<Reach>) -> Result<u32, OperationError> {
        let all = affected.len();
        let step = all.div_ceil(SAMPLED).max(1);
        let (mut sampled, mut replaced) = (0_usize, 0_usize);
        for reach in affected.into_iter().step_by(step) {
            sampled += 1;
            let title_id = reach.title.id.clone();
            let read = move |c: &mut Connection| {
                let Some(last) = last_searched(c, &title_id)? else {
                    return Ok(None);
                };
                for part_id in &last.asked {
                    if media_file::on_disk(c, part_id)?.is_some() {
                        return Ok(Some((stored(c, &title_id, None)?, last)));
                    }
                }
                Ok(None)
            };
            let Some((mut subject, last)) = self.inner.store.call(read).await? else {
                continue;
            };
            let Searched {
                asked, releases, ..
            } = last;
            // As `rank_releases` reads a Title.
            subject.elsewhere.clear();
            subject.unskip_asked(&asked);
            let job_parts = subject.job_parts(&asked);
            let (profile, by) = &reach.after;
            let (_, best) = judge(&subject, profile, by, &asked, &job_parts, releases);
            if best.is_some() {
                replaced += 1;
            }
        }
        let estimate = (replaced * all).checked_div(sampled).unwrap_or(0);
        Ok(u32::try_from(estimate).unwrap_or(u32::MAX))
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
