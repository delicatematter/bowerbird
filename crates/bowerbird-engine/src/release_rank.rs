//! The Tuner's preview (#2658): a Title's last stored search ranked by Decide's own code under
//! the points, Tracker numbers and Profiles a person is trying, beside what the saved ones pick.
//! It reads stored steps only, so opening the Tuner asks no Tracker.

use std::collections::{BTreeMap, HashSet};

use bowerbird_core::id::{IndexerId, PartId, ProfileId, ReleaseId, TitleId};
use bowerbird_core::{
    Access, Caller, DownloadLink, ErrorKind, Languages, OperationError, Profile, Quality, Release,
    Score,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::EngineSettings;
use crate::engine::Engine;
use crate::job::{self, JobState, Stage, StepDetail, StepResult};
use crate::pick::{RankedBy, judge, ruled_out_words, stored};

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReleaseRankInput {
    pub title_id: TitleId,
    /// `engine` settings to try, as settings_get describes them; a key left out reads as saved.
    #[serde(default)]
    pub engine: Map<String, Value>,
    /// A Tracker's `film_points` and `show_points` to try.
    #[serde(default)]
    pub trackers: BTreeMap<IndexerId, TrackerPoints>,
    /// Profiles to try, whole, as config_schema describes them.
    #[serde(default)]
    pub profiles: BTreeMap<ProfileId, Value>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TrackerPoints {
    #[serde(default)]
    pub film_points: i64,
    #[serde(default)]
    pub show_points: i64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ReleaseRankOutput {
    /// The Profile it is ranked under.
    pub profile_id: ProfileId,
    /// RFC 3339, UTC: when the search ran; null when the Title was never searched.
    pub searched_at: Option<String>,
    /// A Job of the Title is searching now.
    pub searching: bool,
    /// One row per Release name, as Decide ranks them under what is tried: the one it takes,
    /// the rest it accepts, then those ruled out.
    pub releases: Vec<RankedRelease>,
    /// The Release the saved settings take; null when they take none.
    pub saved_best: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RankedRelease {
    pub name: String,
    pub indexer_id: IndexerId,
    /// Size per Part included.
    pub quality: Quality,
    /// Bytes per hour of running time; null without a size or a running time.
    pub per_hour: Option<u64>,
    /// The Level it meets, 1 being best.
    pub level: Option<usize>,
    /// Null when it meets no Level.
    pub score: Option<Score>,
    /// The one Decide takes.
    pub best: bool,
    /// Why it is ruled out, in a word or two.
    pub ruled_out: Option<String>,
}

/// A Release as its `rule chain` step stored what its Tracker said. Its link is never fetched.
fn found(step: StepResult) -> Option<Release> {
    let name = step.release_name?;
    let Some(StepDetail::Judged {
        indexer_id,
        seeders,
        bytes,
        published_at,
        category_language,
        category,
        ids,
        ..
    }) = step.detail
    else {
        return None;
    };
    Some(Release {
        id: ReleaseId::of(&indexer_id, &name),
        indexer_id,
        name,
        link: DownloadLink::marked("", &Access::default()),
        bytes,
        seeders,
        peers: None,
        published_at,
        ids: ids.unwrap_or_default(),
        info_url: None,
        info_hash: None,
        category_language,
        category,
    })
}

/// Each Tracker's sighting of a name once, the newest: a Feed may have judged it again.
fn newest_each(steps: Vec<StepResult>) -> Vec<Release> {
    let mut seen = HashSet::new();
    let mut releases: Vec<Release> = (steps.into_iter().rev())
        .filter_map(found)
        .filter(|release| seen.insert(release.id.clone()))
        .collect();
    releases.reverse();
    releases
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
        let title_id = input.title_id.clone();
        let read = move |c: &mut rusqlite::Connection| {
            let subject = stored(c, &title_id, None)?;
            let last = job::last_search(c, &title_id)?;
            let asked: Vec<PartId> = match &last {
                Some((job_id, ..)) => job::get(c, job_id)?.job.part_ids,
                None => Vec::new(),
            };
            let filter = job::Filter {
                title_id: Some(title_id.clone()),
                state: Some(JobState::Running),
                limit: u32::MAX,
                ..job::Filter::default()
            };
            let (running, _) = job::list(c, &filter)?;
            let searching = (running.iter())
                .any(|row| row.job.stage == Stage::Search && row.job.choose_at.is_none());
            Ok((subject, last, asked, searching))
        };
        let (mut subject, last, asked, searching) = self.inner.store.call(read).await?;
        let profile_id = self.profile_of(&subject.title, Some(caller)).await?;
        let mut answer = ReleaseRankOutput {
            profile_id: profile_id.clone(),
            searched_at: None,
            searching,
            releases: Vec::new(),
            saved_best: None,
        };
        let tried = self.tried(&input, &profile_id, &subject.title)?;
        let Some((_, searched_at, steps)) = last else {
            return Ok(answer);
        };
        answer.searched_at = Some(searched_at);
        let releases = newest_each(steps);
        // A running Download changes nothing Decide makes of a Release: its Parts are judged as
        // the searching Job's own, as release_explain judges them.
        subject.elsewhere.clear();
        subject.unskip_asked(&asked);
        let job_parts = subject.job_parts(&asked);
        let saved = self.inner.plugins.profiles.compiled(&profile_id)?;
        let saved_by = self.ranked_by(&subject.title);
        let (judged, best) = judge(
            &subject,
            &saved,
            &saved_by,
            &asked,
            &job_parts,
            releases.clone(),
        );
        answer.saved_best = best.map(|index| judged[index].release.name.clone());
        let (profile, by) = tried;
        let (judged, best) = judge(&subject, &profile, &by, &asked, &job_parts, releases);
        for (index, one) in judged.iter().enumerate() {
            let name = &one.release.name;
            if (answer.releases.iter()).any(|row| row.name.eq_ignore_ascii_case(name)) {
                continue;
            }
            answer.releases.push(RankedRelease {
                name: name.clone(),
                indexer_id: one.release.indexer_id.clone(),
                quality: one.quality,
                per_hour: one.measured.bytes_per_hour(),
                level: one.fit.map(|fit| fit.level + 1),
                score: one.score.clone(),
                best: best == Some(index),
                ruled_out: ruled_out_words(one, &subject),
            });
        }
        Ok(answer)
    }

    /// The Title's Profile and what Decide ranks by, under what the input tries.
    fn tried(
        &self,
        input: &ReleaseRankInput,
        profile_id: &ProfileId,
        title: &bowerbird_core::Title,
    ) -> Result<(bowerbird_rules::CompiledProfile, RankedBy), OperationError> {
        let mut engine = serde_json::to_value(&*self.inner.settings.get())
            .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))?;
        if let Value::Object(saved) = &mut engine {
            saved.extend(input.engine.clone());
        }
        let settings: EngineSettings =
            serde_json::from_value(engine).map_err(|error| invalid(format!("engine: {error}")))?;
        let profiles = &self.inner.plugins.profiles;
        let profile = match input.profiles.get(profile_id) {
            Some(tried) => serde_json::from_value::<Profile>(tried.clone())
                .map_err(|error| invalid(format!("Profile {profile_id}: {error}")))?,
            None => profiles.get(profile_id)?,
        };
        let profile = profiles
            .compile(profile_id, &profile)?
            .with_points(settings.points)
            .with_min_increase(settings.min_increase);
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
        by.languages = Languages::new(&settings.languages, title);
        by.when_done = settings.when_done();
        Ok((profile, by))
    }
}
