//! `shadow_plan`: what switching to Active would download, from every waiting Shadow choice.
//! A forecast: in Active each choice is searched again before it downloads (BEHAVIORS 5.11).

use std::collections::{BTreeMap, HashSet};

use bowerbird_core::comparison::episode_runs;
use bowerbird_core::id::{IndexerId, JobId, MediaFileId, TitleId};
use bowerbird_core::store::{Store, StoreError, record};
use bowerbird_core::{CallContext, Event, NoInput, Operation, OperationError, date};
use bowerbird_library::media_file::{self, WasOnDisk};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::Serialize;

use crate::ChoiceKind;
use crate::compare_list::{chosen_steps, held_parts, replacing, withdrawn};

#[derive(Debug, Default, Serialize, JsonSchema)]
pub struct ShadowPlanOutput {
    /// Newest first.
    pub choices: Vec<PlannedChoice>,
    pub missing: PlanTotal,
    pub higher_level: PlanTotal,
    pub same_level: PlanTotal,
    /// Most bytes first.
    pub trackers: Vec<TrackerTotal>,
}

/// One waiting choice: a download Active would start.
#[derive(Debug, Serialize, JsonSchema)]
pub struct PlannedChoice {
    /// What most of its Parts get; a held file with no comparison reads `same_level`.
    pub kind: ChoiceKind,
    pub job_id: JobId,
    pub title_id: TitleId,
    pub name: String,
    pub year: Option<u16>,
    /// `S02E01–E03`; absent for a film.
    pub parts: Option<String>,
    pub release: String,
    /// Absent when the Tracker did not say.
    pub bytes: Option<u64>,
    pub indexer_id: IndexerId,
    /// The held files it would replace, each counted once in the whole plan.
    pub replaced_bytes: u64,
}

#[derive(Debug, Default, Serialize, JsonSchema)]
pub struct PlanTotal {
    pub count: u32,
    /// A Release of unknown size adds none.
    pub bytes: u64,
    pub replaced_bytes: u64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TrackerTotal {
    pub indexer_id: IndexerId,
    pub count: u32,
    pub bytes: u64,
}

pub(crate) struct ShadowPlan {
    pub(crate) store: Store,
}

impl Operation for ShadowPlan {
    const NAME: &'static str = "shadow_plan";
    const DESCRIPTION: &'static str = "What Go Active would download: every waiting Shadow \
        choice, with sizes, the bytes of the files it replaces, and totals by kind and Tracker.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = ShadowPlanOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<ShadowPlanOutput, OperationError> {
        Ok(self.store.read(|connection| plan(connection)).await?)
    }
}

fn plan(connection: &Connection) -> Result<ShadowPlanOutput, StoreError> {
    let choices = waiting(connection)?;
    let job_ids: Vec<&JobId> = choices.iter().map(|(job_id, _)| job_id).collect();
    let job_ids = serde_json::to_string(&job_ids)?;
    let chose: Vec<(&JobId, &str)> = (choices.iter())
        .filter_map(|(job_id, event)| match event {
            Event::ReleaseShadowed { release_name, .. } => Some((job_id, release_name.as_str())),
            _ => None,
        })
        .collect();
    let steps = chosen_steps(connection, &chose)?;
    let gone = withdrawn(connection, &job_ids)?;
    let held_by_job = held_parts(connection, &job_ids)?;
    let now = date::now_seconds();
    let mut replaced: HashSet<MediaFileId> = HashSet::new();
    let mut out = ShadowPlanOutput::default();
    let mut was_on_disk = WasOnDisk::prepare(connection)?;
    let mut trackers: BTreeMap<IndexerId, (u32, u64)> = BTreeMap::new();
    for (job_id, event) in choices {
        let Event::ReleaseShadowed {
            title,
            parts,
            release_name,
            indexer_id,
            size,
            ..
        } = event
        else {
            continue;
        };
        let key = (job_id.clone(), release_name.clone());
        if gone.contains(&key) {
            continue;
        }
        let compared = steps.get(&key).map_or(&[][..], |step| &step.compared);
        let held = held_by_job.get(&job_id);
        let parts: Vec<_> = (parts.into_iter())
            .filter(|part| held.is_none_or(|held| held.contains(&part.id)))
            .collect();
        if parts.is_empty() {
            continue;
        }
        let mut kinds = [0u32; 3];
        let mut replaced_bytes = 0u64;
        for part in &parts {
            let file = media_file::on_disk(connection, &part.id)?;
            let kind = match replacing(&mut was_on_disk, part, now, compared)? {
                Some(kind) => kind,
                None if file.is_some() => ChoiceKind::SameLevel,
                None => ChoiceKind::Missing,
            };
            kinds[rank(kind)] += 1;
            if let Some(file) = file
                && replaced.insert(file.id)
            {
                replaced_bytes = replaced_bytes.saturating_add(file.bytes);
            }
        }
        // The first kind most Parts have, in `KINDS` order.
        let most = (0..KINDS.len()).fold(
            0,
            |best, at| if kinds[at] > kinds[best] { at } else { best },
        );
        let kind = KINDS[most];
        let total = match kind {
            ChoiceKind::Missing => &mut out.missing,
            ChoiceKind::HigherLevel => &mut out.higher_level,
            ChoiceKind::SameLevel => &mut out.same_level,
        };
        let bytes = size.unwrap_or(0);
        total.count += 1;
        total.bytes = total.bytes.saturating_add(bytes);
        total.replaced_bytes = total.replaced_bytes.saturating_add(replaced_bytes);
        let tracker = trackers.entry(indexer_id.clone()).or_default();
        tracker.0 += 1;
        tracker.1 = tracker.1.saturating_add(bytes);
        let numbers = (parts.iter())
            .filter_map(|part| Some((part.season?, part.number?)))
            .collect();
        out.choices.push(PlannedChoice {
            kind,
            job_id,
            title_id: title.id,
            name: title.name,
            year: title.year,
            parts: episode_runs(numbers),
            release: release_name,
            bytes: size,
            indexer_id,
            replaced_bytes,
        });
    }
    out.trackers = (trackers.into_iter())
        .map(|(indexer_id, (count, bytes))| TrackerTotal {
            indexer_id,
            count,
            bytes,
        })
        .collect();
    out.trackers
        .sort_by_key(|tracker| std::cmp::Reverse(tracker.bytes));
    Ok(out)
}

const KINDS: [ChoiceKind; 3] = [
    ChoiceKind::Missing,
    ChoiceKind::HigherLevel,
    ChoiceKind::SameLevel,
];

fn rank(kind: ChoiceKind) -> usize {
    match kind {
        ChoiceKind::Missing => 0,
        ChoiceKind::HigherLevel => 1,
        ChoiceKind::SameLevel => 2,
    }
}

/// Each running Job holding a Shadow choice, with its latest `release_shadowed`, newest first.
fn waiting(connection: &Connection) -> Result<Vec<(JobId, Event)>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT event.id, event.payload FROM event
         JOIN job ON job.id = json_extract(event.payload, '$.job_id')
         WHERE event.name = 'release_shadowed'
             AND json_extract(job.body, '$.state') = 'running'
             AND json_extract(job.body, '$.shadowed_at') IS NOT NULL
         ORDER BY event.seq DESC",
    )?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut seen: HashSet<JobId> = HashSet::new();
    Ok(rows
        .into_iter()
        .filter_map(|(id, payload)| record::decode_listed("event", &id, &payload))
        .filter_map(|event| match &event {
            Event::ReleaseShadowed { job_id, .. } if seen.insert(job_id.clone()) => {
                Some((job_id.clone(), event))
            }
            _ => None,
        })
        .collect())
}
