//! What is said before a person or an agent stops a Download past the share its Tracker makes it
//! finish from ([`crate::plugins::HitAndRunThreshold`]). Bowerbird's own choice never stops one.

use std::sync::Arc;

use bowerbird_core::id::{IndexerId, JobId, TitleId};
use bowerbird_core::plugin::DownloadFigures;
use bowerbird_core::store::StoreError;
use bowerbird_titles::want::{self, TitleChange};
use rusqlite::Connection;

use crate::engine::{Engine, stops_now};
use crate::job::{self, Stage};
use crate::plugins::HitAndRunThreshold;

/// The lines, read on the store's thread.
#[derive(Clone)]
pub(crate) struct HitAndRuns(Arc<HitAndRunThreshold>);

impl HitAndRuns {
    /// The line for the Job's Download as its client last reported it; `None` for one that
    /// may be stopped, or that another Job keeps in the client.
    pub(crate) fn of(
        &self,
        connection: &Connection,
        job_id: &JobId,
    ) -> Result<Option<String>, StoreError> {
        let row = job::get(connection, job_id)?;
        let (Some(release), Some(id)) = (row.release, row.job.client_download_id) else {
            return Ok(None);
        };
        let Some(must_finish) = (self.0)(&release.indexer_id) else {
            return Ok(None);
        };
        if row.job.stage != Stage::Fetch {
            return Ok(None);
        }
        let past = want::download_of(connection, &row.job.part_ids)?
            .filter(|download| download.client_download_id == id)
            .is_some_and(|download| download.figures.is_past(must_finish.at));
        let kept = || -> Result<bool, StoreError> {
            let holders = job::download_holders(connection, &id)?;
            Ok((holders.iter()).any(|holder| holder.job_id != *job_id && holder.in_client()))
        };
        Ok((past && !kept()?).then(|| line(&must_finish.tracker)))
    }

    /// The line for a Download of `indexer_id` with these `figures`.
    pub(crate) fn on(&self, indexer_id: &IndexerId, figures: &DownloadFigures) -> Option<String> {
        (self.0)(indexer_id)
            .filter(|must_finish| figures.is_past(must_finish.at))
            .map(|must_finish| line(&must_finish.tracker))
    }

    /// Each line once, for the Title's running Jobs that `stops`.
    pub(crate) fn of_title(
        &self,
        connection: &Connection,
        title_id: &TitleId,
        stops: impl Fn(&Connection, &job::Job) -> Result<bool, StoreError>,
    ) -> Result<Vec<String>, StoreError> {
        let mut lines = Vec::new();
        for row in job::running(connection)? {
            if row.job.title_id == *title_id
                && stops(connection, &row.job)?
                && let Some(line) = self.of(connection, &row.job.id)?
                && !lines.contains(&line)
            {
                lines.push(line);
            }
        }
        Ok(lines)
    }
}

fn line(tracker: &str) -> String {
    format!("Counts as a Hit&Run on {tracker}")
}

impl Engine {
    pub(crate) fn hit_and_runs(&self) -> HitAndRuns {
        HitAndRuns(Arc::clone(&self.inner.plugins.hit_and_run_threshold))
    }

    /// The lines for what locking the Title stops: a Job bettering a held file.
    pub(crate) async fn locked_hit_and_runs(
        &self,
        title_id: &TitleId,
        locked: bool,
    ) -> Result<Vec<String>, StoreError> {
        if !locked {
            return Ok(Vec::new());
        }
        let (id, lines) = (title_id.clone(), self.hit_and_runs());
        (self.inner.store)
            .call(move |c| {
                // Dropping the transaction rolls it back.
                let transaction = c.transaction()?;
                let change = TitleChange {
                    profile_id: None,
                    locked: Some(true),
                };
                want::set_title_in(&transaction, &id, &change)?;
                lines.of_title(&transaction, &id, stops_now)
            })
            .await
    }
}
