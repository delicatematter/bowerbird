//! The triggers a Job fires as it moves on, inside the transaction that writes the move, once it
//! is written. None holds a step: a script answers at once, or is ended at its limit.

use bowerbird_automations::{ReleaseValues, Trigger};
use bowerbird_core::id::JobId;
use bowerbird_core::store::StoreError;
use bowerbird_core::{Event, LoggedEvent};
use bowerbird_wants::automation;
use rusqlite::Connection;

use crate::job::{self, Job, Transition};

/// What a move of a Job reaches.
pub(crate) struct Reached {
    chosen: Option<ReleaseValues>,
    grabbed: bool,
    placed: bool,
}

impl Reached {
    pub(crate) fn by(transition: &Transition) -> Self {
        let has = |test: fn(&Event) -> bool| transition.events.iter().any(test);
        let chosen = (transition.events.iter()).find_map(|event| match event {
            Event::TitleMatched { parts, .. } => {
                (transition.release.as_ref()).map(|one| ReleaseValues::new(one, parts.len()))
            }
            _ => None,
        });
        Self {
            chosen,
            grabbed: has(|one| matches!(one, Event::TitleDownloadStarted { .. })),
            placed: has(|one| matches!(one, Event::TitlePlaced { .. })),
        }
    }

    /// `title.matched`, `title.download_started`, and `title.changed` once a file was placed.
    pub(crate) fn fire(
        self,
        transaction: &Connection,
        job: &Job,
    ) -> Result<Vec<LoggedEvent>, StoreError> {
        let mut logged = Vec::new();
        if let Some(release) = self.chosen {
            let trigger = Trigger::TitleMatched;
            let ran = automation::fire(transaction, trigger, &job.title_id, Some(release))?;
            logged.extend(ran);
        }
        if self.grabbed {
            logged.extend(download(
                transaction,
                Trigger::TitleDownloadStarted,
                &job.id,
            )?);
        }
        if self.placed {
            logged.extend(automation::titles_changed(transaction, [&job.title_id])?);
        }
        Ok(logged)
    }
}

/// Fires a Download's trigger.
pub(crate) fn download(
    transaction: &Connection,
    trigger: Trigger,
    job_id: &JobId,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let running = job::get(transaction, job_id)?;
    let read = (running.release.as_ref())
        .map(|release| ReleaseValues::new(release, running.job.part_ids.len()));
    automation::fire(transaction, trigger, &running.job.title_id, read)
}
