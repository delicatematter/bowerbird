//! Housekeeping: the runs of the `retention` Schedule. Apart from the Engine, since it
//! never touches a Job's progress.

use bowerbird_core::{Event, EventBus};

use crate::event_log;
use crate::retention;
use crate::retention_settings::{EventLogSettings, JobHistorySettings};
use crate::store::{Store, StoreError};

#[derive(Debug, Clone)]
pub struct Housekeeping {
    store: Store,
    bus: EventBus,
    events: EventLogSettings,
    jobs: JobHistorySettings,
}

/// What a `retention` run deleted.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Pruned {
    pub events: u64,
    pub jobs: u64,
}

impl Housekeeping {
    pub fn new(
        store: Store,
        bus: EventBus,
        events: EventLogSettings,
        jobs: JobHistorySettings,
    ) -> Self {
        Self {
            store,
            bus,
            events,
            jobs,
        }
    }

    /// Deletes what `events.keep_days` and `jobs.keep_days` let go, and logs
    /// `history_pruned` when anything went.
    pub async fn prune(&self, now: i64) -> Result<Pruned, StoreError> {
        let pruned = self.prune_batches(now).await?;
        if pruned.events + pruned.jobs > 0 {
            let event = Event::HistoryPruned {
                events: pruned.events,
                jobs: pruned.jobs,
            };
            let logged = self
                .store
                .call(move |connection| event_log::append(connection, &event))
                .await?;
            self.bus.publish(logged);
        }
        Ok(pruned)
    }

    /// Batch by batch, each its own store call, so Jobs and requests get the lock between.
    async fn prune_batches(&self, now: i64) -> Result<Pruned, StoreError> {
        let mut pruned = Pruned::default();
        if let Some(before) = cutoff(now, self.jobs.keep_days) {
            loop {
                let deleted = self
                    .store
                    .call(move |c| retention::prune_jobs(c, before, retention::BATCH))
                    .await?;
                pruned.jobs += deleted;
                if deleted < u64::from(retention::BATCH) {
                    break;
                }
            }
        }
        if let Some(before) = cutoff(now, self.events.keep_days) {
            loop {
                let deleted = self
                    .store
                    .call(move |c| retention::prune_events(c, before, retention::BATCH))
                    .await?;
                pruned.events += deleted;
                if deleted < u64::from(retention::BATCH) {
                    break;
                }
            }
        }
        Ok(pruned)
    }
}

/// `None` keeps everything.
fn cutoff(now: i64, keep_days: u32) -> Option<i64> {
    (keep_days > 0).then(|| now - i64::from(keep_days) * 86_400)
}

#[cfg(test)]
mod tests {
    use bowerbird_core::{EventBus, date};

    use super::*;
    use crate::testing::{event_at, ids, store};

    fn housekeeping(dir: &tempfile::TempDir) -> Housekeeping {
        Housekeeping::new(
            store(dir),
            EventBus::default(),
            EventLogSettings::default(),
            JobHistorySettings::default(),
        )
    }

    #[tokio::test]
    async fn retention_logs_what_it_pruned() {
        let dir = tempfile::tempdir().unwrap();
        let housekeeping = housekeeping(&dir);
        let now = date::now_seconds();
        housekeeping
            .store
            .call(move |c| {
                event_at(c, now - 400 * 86_400, &[]);
                event_at(c, now - 2 * 86_400, &[]);
                Ok(())
            })
            .await
            .unwrap();
        let pruned = housekeeping.prune(now).await.unwrap();
        assert_eq!(pruned, Pruned { events: 1, jobs: 0 });
        let again = housekeeping.prune(now + 60).await.unwrap();
        assert_eq!(again, Pruned::default(), "nothing more to prune");
        let names = housekeeping
            .store
            .call(|c| Ok(ids(c, "SELECT name FROM event ORDER BY seq")))
            .await
            .unwrap();
        assert_eq!(names, ["feed_gap", "history_pruned"]);
    }
}
