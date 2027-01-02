//! The Tuner's preview: a Title's last stored search ranked by Decide's own code under
//! the points, Tracker numbers and Profiles a person is trying, beside what the saved ones pick.
//! A ranking reads stored searches only, so an edit asks no Tracker. A card asks once with
//! `search`: a Title with no search younger than 12 hours is searched then, in a task
//! of its own that outlives the ask. Every search is kept (last_search.rs).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::PoisonError;

use bowerbird_core::id::{PartId, ProfileId, TitleId, TrackerId};
use bowerbird_core::store::StoreError;
use bowerbird_core::{
    Caller, ErrorKind, Languages, Nudge, OperationError, Profile, Quality, RuledOut, Score,
    SearchTerms, blocking, date,
};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::decide::Judged;
use crate::engine::Engine;
use crate::job::{self, JobState, Stage};
use crate::last_search::{self, LastSearch};
use crate::pick::{RankedBy, Subject, judge, ruled_out_words, ruling_rule, stored, tuner_parts};
use crate::{EngineSettings, ScoringSettings};
use bowerbird_config::SettingsSection;
use bowerbird_library::media_file;
use bowerbird_profiles::{CompiledProfile, Fit, Scored};
use bowerbird_titles::want;

use crate::engine::held_on_disk;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReleaseRankInput {
    pub title_id: TitleId,
    /// As settings_get describes them; a key left out reads as saved.
    #[serde(default)]
    pub engine: Map<String, Value>,
    /// As `engine`.
    #[serde(default)]
    pub scoring: Map<String, Value>,
    /// Points to try, by tracker.
    #[serde(default)]
    pub trackers: BTreeMap<TrackerId, TrackerPoints>,
    /// Whole, as config_schema describes them.
    #[serde(default)]
    pub profiles: BTreeMap<ProfileId, Value>,
    /// Search every tracker as title_list_releases does, unless the title has a search under
    /// 12 hours old. Starts no job.
    #[serde(default)]
    pub search: bool,
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TrackerPoints {
    #[serde(default)]
    pub film_points: i64,
    #[serde(default)]
    pub show_points: i64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ReleaseRankOutput {
    /// The profile it is ranked under.
    pub profile_id: ProfileId,
    /// RFC 3339, UTC: when the search ran; null when the title was never searched.
    pub searched_at: Option<String>,
    /// A job's or the tuner's search of the title runs now; a `tuner_search` nudge tells
    /// when the tuner's ends.
    pub searching: bool,
    /// The tuner's last search of the title failed, and none ran since.
    pub search_failed: Option<SearchFailed>,
    /// One row per release name, as `decide` ranks them under what is tried: the one it takes,
    /// the rest it accepts, those only no better than the held file, then those ruled out. What
    /// is held is one row at its score's place, instead of the release it came from.
    pub releases: Vec<RankedRelease>,
    /// What is ranked is for several episodes of a show, so the held row stands for their files.
    pub season: bool,
    /// The release the saved settings take; null when they take none.
    pub saved_best: Option<String>,
    /// The pick under what is tried is another release than `saved_best`, one of the same
    /// name from another tracker included.
    pub differs: bool,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SearchFailed {
    /// The trackers that failed; empty when the search could not run.
    pub tracker_ids: Vec<TrackerId>,
    /// What each search asked, and how many releases it brought or why it failed.
    pub terms: Vec<SearchTerms>,
    pub error: Box<OperationError>,
}

/// A Title's Tuner search, in memory.
pub(crate) enum TunerSearching {
    Running,
    Failed(SearchFailed),
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RankedRelease {
    /// A held file with no known release is named by its file, or by the folder of several.
    pub name: String,
    /// Null for a held file with no known release.
    pub tracker_id: Option<TrackerId>,
    /// Size per part included.
    pub quality: Quality,
    /// The whole size; null when its tracker gave none.
    pub bytes: Option<u64>,
    /// Bytes per hour of running time; null without a size or a running time.
    pub per_hour: Option<u64>,
    /// Null when its tracker gave none.
    pub seeders: Option<u32>,
    /// The level its size and resolution meet, 1 being best.
    pub level: Option<usize>,
    /// Every row's, ruled out or not. One that meets no level has no `on_target` or HDR rows.
    pub score: Score,
    /// The one `decide` takes.
    pub best: bool,
    /// The title's held file, or its files as one.
    pub held: bool,
    /// Its size and facts are the held file's, and its file list is not read yet: never taken.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub maybe_held: bool,
    /// Why it is ruled out, in a word or two.
    pub ruled_out: Option<String>,
    /// Why it is ruled out; `not_upgrade` is no worse than the rest, only no better than the
    /// held file.
    pub cause: Option<RuledOut>,
    /// The rule that rules it out, like `min_seeders`; null when no rule does.
    pub rule: Option<String>,
}

/// What a person is trying, over what is saved: [`ReleaseRankInput`]'s, and a save's before it
/// is written.
#[derive(Debug, Clone, Default)]
pub(crate) struct Tried {
    pub engine: Map<String, Value>,
    pub scoring: Map<String, Value>,
    pub trackers: BTreeMap<TrackerId, TrackerPoints>,
    pub profiles: BTreeMap<ProfileId, Value>,
}

/// `one`, judged for `subject` under `profile`, as a row.
pub(crate) fn ranked_row(
    one: &Judged,
    profile: &CompiledProfile,
    subject: &Subject,
    best: bool,
) -> RankedRelease {
    // A row refused before its Profile read it still shows the Level its size meets.
    let fit = one
        .fit
        .or_else(|| profile.fit(&one.quality, one.measured).ok());
    RankedRelease {
        name: one.release.name.clone(),
        tracker_id: Some(one.release.tracker_id.clone()),
        quality: one.quality,
        bytes: one.release.bytes,
        per_hour: one.measured.bytes_per_hour(),
        seeders: one.release.seeders,
        level: fit.map(|fit| fit.level + 1),
        score: one.score.clone(),
        best,
        held: false,
        maybe_held: one.maybe_held(),
        ruled_out: ruled_out_words(one, subject),
        cause: one.ruled_out,
        rule: ruling_rule(one).map(str::to_owned),
    }
}

fn invalid(message: String) -> OperationError {
    OperationError::new(ErrorKind::InvalidInput, message)
}

impl Engine {
    /// [`ReleaseRankInput`]: the Title's last stored search, ranked under what is tried.
    pub(crate) async fn rank_releases(
        &self,
        caller: &Caller,
        input: ReleaseRankInput,
    ) -> Result<ReleaseRankOutput, OperationError> {
        if input.search {
            self.start_tuner_search(&input.title_id).await?;
        }
        let title_id = input.title_id.clone();
        let read = move |c: &mut rusqlite::Connection| {
            let subject = stored(c, &title_id, None)?;
            let last = last_search::of_title(c, &title_id)?.into_iter().next();
            let filter = job::Filter {
                title_id: Some(title_id.clone()),
                state: Some(JobState::Running),
                limit: u32::MAX,
                ..job::Filter::default()
            };
            let (running, _) = job::list(c, &filter)?;
            let searching = (running.iter())
                .any(|row| row.job.stage == Stage::Search && row.job.choose_at.is_none());
            Ok((subject, last, searching))
        };
        let (mut subject, last, job_searching) = self.inner.store.read(read).await?;
        let (tuner_searching, search_failed) = {
            let all = (self.inner.tuner_searches.lock()).unwrap_or_else(PoisonError::into_inner);
            match all.get(&input.title_id) {
                Some(TunerSearching::Running) => (true, None),
                Some(TunerSearching::Failed(failed)) => (false, Some(failed.clone())),
                None => (false, None),
            }
        };
        let profile_id = self.profile_of(&subject.title, Some(caller)).await?;
        let mut answer = ReleaseRankOutput {
            profile_id: profile_id.clone(),
            searched_at: None,
            searching: job_searching || tuner_searching,
            search_failed,
            releases: Vec::new(),
            season: false,
            saved_best: None,
            differs: false,
        };
        let tried = Tried {
            engine: input.engine,
            scoring: input.scoring,
            trackers: input.trackers,
            profiles: input.profiles,
        };
        let tried = self.tried(&tried, &profile_id, &subject.title)?;
        let (asked, releases) = match last {
            Some(LastSearch {
                at,
                part_ids,
                releases,
                ..
            }) => {
                answer.searched_at = Some(date::timestamp(at));
                (part_ids, releases)
            }
            None => (tuner_parts(&subject)?, Vec::new()),
        };
        answer.season = subject.title.kind.is_show() && asked.len() > 1;
        // A running Download changes nothing Decide makes of a Release: its Parts are judged as
        // the searching Job's own, as release_explain judges them.
        subject.elsewhere.clear();
        subject.unskip_asked(&asked);
        let job_parts = subject.job_parts(&asked);
        let saved = self.inner.plugins.profiles.compiled(&profile_id)?;
        let saved_by = self.ranked_by(&subject.title);
        let held_from = self.held_from(&subject, &asked).await?;
        let (profile, by) = tried;
        // CPU work: a search can find thousands.
        let judging = blocking(move || {
            let (judged, best) = judge(
                &subject,
                &saved,
                &saved_by,
                &asked,
                &job_parts,
                releases.clone(),
            );
            answer.saved_best = best.map(|index| judged[index].release.name.clone());
            let saved_pick = best.map(|index| judged[index].release.id.clone());
            let (judged, best) = judge(&subject, &profile, &by, &asked, &job_parts, releases);
            answer.differs = best.map(|index| &judged[index].release.id) != saved_pick.as_ref();
            for (index, one) in judged.iter().enumerate() {
                let name = &one.release.name;
                let best = best == Some(index);
                // The held file's own row stands for it. One of its name at another size is
                // another file, and can be the one taken.
                let held = one.held_file()
                    || (held_from.iter()).any(|held| held.eq_ignore_ascii_case(name));
                let listed =
                    (answer.releases.iter()).any(|row| row.name.eq_ignore_ascii_case(name));
                if listed || (held && !best) {
                    continue;
                }
                (answer.releases).push(ranked_row(one, &profile, &subject, best));
            }
            // Stable: each side keeps Decide's order.
            (answer.releases)
                .sort_by_key(|row| row.cause.is_some_and(|cause| cause != RuledOut::NotUpgrade));
            (answer, subject, asked, (profile, by))
        });
        let (mut answer, subject, asked, (profile, by)) = judging.await?;
        // Placed as Decide ranks, by score, among the rows not ruled out.
        if let Some(row) = self.held(&subject.title, asked, (profile, by)).await? {
            let key = |row: &RankedRelease| (row.level.is_none(), -row.score.total);
            let at = (answer.releases.iter())
                .position(|other| {
                    other
                        .cause
                        .is_some_and(|cause| cause != RuledOut::NotUpgrade)
                        || key(other) > key(&row)
                })
                .unwrap_or(answer.releases.len());
            answer.releases.insert(at, row);
        }
        Ok(answer)
    }

    /// [`held_row`], read on a store reader.
    pub(crate) async fn held(
        &self,
        title: &bowerbird_core::Title,
        asked: Vec<PartId>,
        judging: (CompiledProfile, RankedBy),
    ) -> Result<Option<RankedRelease>, StoreError> {
        let title = title.clone();
        let read = move |c: &mut Connection| {
            let (profile, by) = &judging;
            held_row(c, &title, &asked, (profile, by))
        };
        self.inner.store.read(read).await
    }

    /// Starts the Title's Tuner search as a task of its own, so it outlives the ask:
    /// none while one runs, while a Job searches, or while a search under 12 hours old stands.
    async fn start_tuner_search(&self, title_id: &TitleId) -> Result<(), OperationError> {
        let now = self.inner.task_clock.now();
        let id = title_id.clone();
        let read = move |c: &mut Connection| {
            let title = want::title(c, &id)?;
            let last = last_search::of_title(c, &id)?.into_iter().next();
            // Its Job's search, not the Tuner's own.
            let by_job = match &last {
                Some(last) => (last.part_ids.first())
                    .map(|part| job::answered_since(c, part, last.at - 1))
                    .transpose()?
                    .is_some_and(|answered| !answered.is_empty()),
                None => false,
            };
            Ok((title, last, by_job, job::searching(c, &id)?))
        };
        let (title, last, by_job, searching) = self.inner.store.call(read).await?;
        let used = self.searched_trackers(&title);
        // A Tuner search a Tracker did not answer does not stand: its short list would for 12 hours.
        let stands = last.is_some_and(|last| {
            now - last.at < last_search::FRESH_FOR && (by_job || used.is_subset(&last.answered))
        });
        {
            let mut all =
                (self.inner.tuner_searches.lock()).unwrap_or_else(PoisonError::into_inner);
            if matches!(all.get(title_id), Some(TunerSearching::Running)) {
                return Ok(());
            }
            if searching || stands {
                // A search since stands over an older failure.
                all.remove(title_id);
                return Ok(());
            }
            all.insert(title_id.clone(), TunerSearching::Running);
        }
        let (engine, id) = (self.clone(), title_id.clone());
        tokio::spawn(async move {
            // Run apart so a panic still clears `Running`; else the card spins until a restart.
            let (search, searched) = (engine.clone(), id.clone());
            let ended = tokio::spawn(async move { search.tuner_search(&searched).await })
                .await
                .unwrap_or_else(|panicked| {
                    Err(SearchFailed {
                        tracker_ids: Vec::new(),
                        terms: Vec::new(),
                        error: OperationError::new(ErrorKind::Internal, panicked.to_string())
                            .into(),
                    })
                });
            {
                let mut all =
                    (engine.inner.tuner_searches.lock()).unwrap_or_else(PoisonError::into_inner);
                match ended {
                    Ok(()) => all.remove(&id),
                    Err(failed) => all.insert(id.clone(), TunerSearching::Failed(failed)),
                };
            }
            engine
                .inner
                .store
                .bus()
                .nudge(Nudge::TunerSearch { title_id: id });
        });
        Ok(())
    }

    /// Asks the Trackers, whose answers are kept as every search's.
    async fn tuner_search(&self, title_id: &TitleId) -> Result<(), SearchFailed> {
        let (unsearched, terms) =
            (self.tuner_answers(title_id.clone()).await).map_err(|error| SearchFailed {
                tracker_ids: Vec::new(),
                terms: Vec::new(),
                error: error.into(),
            })?;
        if unsearched.is_empty() {
            return Ok(());
        }
        let names: Vec<&str> = unsearched.iter().map(TrackerId::as_str).collect();
        let error = OperationError::new(
            ErrorKind::Unavailable,
            format!("not searched: {}", names.join(", ")),
        );
        Err(SearchFailed {
            tracker_ids: unsearched,
            terms,
            error: error.into(),
        })
    }

    /// The Trackers a search for the Title asks.
    pub(crate) fn searched_trackers(&self, title: &bowerbird_core::Title) -> BTreeSet<TrackerId> {
        crate::plugins::searched_trackers(self.inner.plugins.trackers.as_ref(), title)
    }

    /// The Title's Profile and what Decide ranks by, under what the input tries.
    pub(crate) fn tried(
        &self,
        input: &Tried,
        profile_id: &ProfileId,
        title: &bowerbird_core::Title,
    ) -> Result<(bowerbird_profiles::CompiledProfile, RankedBy), OperationError> {
        let settings: EngineSettings = overlaid(
            &*self.inner.settings.get(),
            &input.engine,
            EngineSettings::KEY,
        )?;
        let profiles = &self.inner.plugins.profiles;
        let profile = match input.profiles.get(profile_id) {
            Some(tried) => serde_json::from_value::<Profile>(tried.clone())
                .map_err(|error| invalid(format!("Profile {profile_id}: {error}")))?,
            None => profiles.get(profile_id)?,
        };
        let profile = profiles.compile(profile_id, &profile)?;
        let scoring = overlaid(&profile.scoring(), &input.scoring, ScoringSettings::KEY)?;
        let profile = profile.with_scoring(scoring);
        let mut by = self.ranked_by(title);
        for (id, numbers) in &input.trackers {
            let points = if title.kind.is_show() {
                numbers.show_points
            } else {
                numbers.film_points
            };
            if points == 0 {
                by.order.points.remove(id);
            } else {
                by.order.points.insert(id.clone(), points);
            }
        }
        by.read.languages = Languages::new(&settings.languages, title);
        Ok((profile, by))
    }
}

/// `saved`, the section `key`, with `tried` over it.
fn overlaid<T: Serialize + DeserializeOwned>(
    saved: &T,
    tried: &Map<String, Value>,
    key: &str,
) -> Result<T, OperationError> {
    let mut section = serde_json::to_value(saved)
        .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))?;
    if let Value::Object(section) = &mut section {
        section.extend(tried.clone());
    }
    serde_json::from_value(section).map_err(|error| invalid(format!("{key}: {error}")))
}

/// The held files of `asked` as one row scored under `profile`: a film's file, or a show's
/// files read as their first. None when nothing is held. Named by their one Release, else by
/// the file or its folder. The store's thread only.
pub(crate) fn held_row(
    c: &Connection,
    title: &bowerbird_core::Title,
    asked: &[PartId],
    (profile, by): (&CompiledProfile, &RankedBy),
) -> Result<Option<RankedRelease>, StoreError> {
    let running = want::running_minutes(c, &title.id)?;
    let mut files = Vec::new();
    for part_id in asked {
        let part = want::part(c, part_id)?;
        for file in media_file::live(c, part_id)? {
            let held = held_on_disk(c, &part, &file, title.kind, &running)?;
            files.push((file, held));
        }
    }
    let Some((first, held)) = files.first() else {
        return Ok(None);
    };
    let spoken = held.spoken(&by.read.languages);
    let fit = profile.fit_held(&held.quality, held.measured).ok();
    // One below every Level is scored as Decide scores a Release that meets none.
    let scored_fit = fit.unwrap_or(Fit {
        level: profile.level_count(),
        on_target: false,
        bytes_per_hour: held.measured.bytes_per_hour(),
        hdr_preferred: false,
    });
    let score = profile.score(Scored {
        quality: &held.quality,
        fit: &scored_fit,
        spoken,
        full_season: false,
        tracker: by.order.points(held.tracker_id.as_ref()),
    });
    let one_release = (files.iter()).all(|(file, _)| file.from_release() == first.from_release());
    let name = match first.from_release() {
        Some(name) if one_release => name.to_owned(),
        _ => held_name(files.iter().map(|(file, _)| file.path.as_str())),
    };
    Ok(Some(RankedRelease {
        name,
        tracker_id: held.tracker_id.clone(),
        quality: held.quality,
        bytes: Some(files.iter().map(|(file, _)| file.bytes).sum()),
        per_hour: held.measured.bytes_per_hour(),
        seeders: None,
        level: fit.map(|fit| fit.level + 1),
        score,
        best: false,
        held: true,
        maybe_held: false,
        ruled_out: None,
        cause: None,
        rule: None,
    }))
}

/// A held row's name: the one file's name, else the folder the files share.
fn held_name<'a>(mut paths: impl Iterator<Item = &'a str>) -> String {
    let Some(first) = paths.next() else {
        return String::new();
    };
    let mut shared = first;
    let mut several = false;
    for path in paths {
        several = true;
        while !path.starts_with(shared) {
            shared = shared.rsplit_once('/').map_or("", |(folder, _)| folder);
        }
    }
    if several {
        shared.trim_end_matches('/').to_owned()
    } else {
        first.rsplit('/').next().unwrap_or(first).to_owned()
    }
}
