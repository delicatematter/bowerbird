//! Housekeeping: the runs of the `backup` and `retention` Schedules. Apart from the
//! Engine, since neither touches a Job's progress.

use bowerbird_core::Event;

use crate::backup::{Backup, BackupName, Backups};
use crate::backup_settings::BackupSettings;
use crate::retention;
use crate::retention_settings::{EventLogSettings, JobHistorySettings};
use crate::store::{Store, StoreError};

#[derive(Debug, Clone)]
pub struct Housekeeping {
    store: Store,
    backups: Backups,
    backup: BackupSettings,
    events: EventLogSettings,
    jobs: JobHistorySettings,
}

/// What a `backup` run did.
#[derive(Debug, PartialEq, Eq)]
pub struct BackedUp {
    pub backup: Backup,
    pub let_go: Vec<BackupName>,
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
        backups: Backups,
        backup: BackupSettings,
        events: EventLogSettings,
        jobs: JobHistorySettings,
    ) -> Self {
        Self {
            store,
            backups,
            backup,
            events,
            jobs,
        }
    }

    /// Makes a Backup and lets the oldest go past `backups.keep`. A failure is logged as
    /// `backup_failed` too, which alerts already watch for. `now` is Unix seconds.
    pub async fn back_up(&self, now: i64) -> Result<BackedUp, StoreError> {
        let backup = match self.backups.create(now, None).await {
            Ok(created) => created.backup,
            Err(error) => {
                tracing::error!(%error, "scheduled backup");
                let reason = error.to_string();
                self.backups.log(Event::BackupFailed { reason }).await?;
                return Err(error);
            }
        };
        let backups = self.backups.list().await?;
        let mut let_go = Vec::new();
        for old in self::let_go(&backups, self.backup.keep) {
            self.backups.remove(&old.name, None).await?;
            let_go.push(old.name.clone());
        }
        Ok(BackedUp { backup, let_go })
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
            self.backups.log(event).await?;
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

/// The Backups past the newest `keep`, from a newest-first list; `keep` 0 keeps all.
pub(crate) fn let_go(backups: &[Backup], keep: u32) -> &[Backup] {
    if keep == 0 {
        return &[];
    }
    backups.get(keep as usize..).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use bowerbird_core::{EventBus, date};

    use super::*;
    use crate::testing::{event_at, ids, store};

    const HOUR: i64 = 3600;

    fn housekeeping(dir: &tempfile::TempDir, keep: u32) -> Housekeeping {
        let store = store(dir);
        let backup = BackupSettings {
            dir: dir.path().join("data/backups"),
            keep,
        };
        let backups = Backups::new(
            &backup,
            store.clone(),
            EventBus::default(),
            dir.path().join("data/config"),
        );
        Housekeeping::new(
            store,
            backups,
            backup,
            EventLogSettings::default(),
            JobHistorySettings::default(),
        )
    }

    #[tokio::test]
    async fn each_backup_lets_the_oldest_go_past_keep() {
        let dir = tempfile::tempdir().unwrap();
        let housekeeping = housekeeping(&dir, 2);
        let start = 1_781_258_115;
        let mut made = Vec::new();
        let mut let_go = Vec::new();
        for day in 0..4 {
            let backed_up = housekeeping.back_up(start + day * 24 * HOUR).await.unwrap();
            made.push(backed_up.backup.name);
            let_go.extend(backed_up.let_go);
        }
        assert_eq!(let_go, [made[0].clone(), made[1].clone()]);
        let left: Vec<BackupName> = housekeeping
            .backups
            .list()
            .await
            .unwrap()
            .into_iter()
            .map(|backup| backup.name)
            .collect();
        assert_eq!(left, [made[3].clone(), made[2].clone()]);
        let names = housekeeping
            .store
            .call(|c| Ok(ids(c, "SELECT name FROM event ORDER BY seq")))
            .await
            .unwrap();
        let count = |wanted: &str| names.iter().filter(|name| *name == wanted).count();
        assert_eq!((count("backup_created"), count("backup_removed")), (4, 2));
    }

    #[tokio::test]
    async fn retention_logs_what_it_pruned() {
        let dir = tempfile::tempdir().unwrap();
        let housekeeping = housekeeping(&dir, 0);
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
