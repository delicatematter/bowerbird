//! Housekeeping: scheduled Backups and Retention. Its own task beside the
//! Engine's, since neither touches a Job's progress.

use std::time::Duration;

use bowerbird_core::{Event, date};

use crate::backup::{Backup, BackupName, Backups};
use crate::backup_settings::BackupSettings;
use crate::retention;
use crate::retention_settings::{EventLogSettings, JobHistorySettings};
use crate::store::{Store, StoreError};

/// How often the task wakes to see whether anything is due.
const WAKE: Duration = Duration::from_secs(600);
/// Retention runs at most this often; a sweep after a long gap catches up in batches.
const PRUNE_EVERY: i64 = 3600;

#[derive(Debug, Clone)]
pub struct Housekeeping {
    store: Store,
    backups: Backups,
    backup: BackupSettings,
    events: EventLogSettings,
    jobs: JobHistorySettings,
}

/// What one pass of [`Housekeeping::run_due`] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Swept {
    pub backup: Option<Backup>,
    pub let_go: Vec<BackupName>,
    pub events: u64,
    pub jobs: u64,
}

/// When each half last ran, kept in memory between passes. Unix seconds.
#[derive(Debug, Default)]
pub struct Ran {
    pruned_at: Option<i64>,
    /// A failed scheduled Backup is retried an interval later, not every wake: a full
    /// disk would otherwise log `backup_failed` every ten minutes.
    failed_at: Option<i64>,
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

    /// For the life of the process; only `serve` starts it.
    pub fn start(&self) {
        let housekeeping = self.clone();
        tokio::spawn(async move {
            let mut ran = Ran::default();
            loop {
                housekeeping.run_due(date::now_seconds(), &mut ran).await;
                tokio::time::sleep(date::real_wait(WAKE)).await;
            }
        });
    }

    /// Makes a Backup when one is due, lets the oldest go past `backups.keep`, and prunes
    /// once `PRUNE_EVERY` has passed since the last prune. `now` is Unix seconds. The two
    /// halves fail apart: a broken backups dir does not stop Retention.
    pub async fn run_due(&self, now: i64, ran: &mut Ran) -> Swept {
        let mut swept = Swept::default();
        if let Err(error) = self.back_up(now, ran, &mut swept).await {
            tracing::error!(%error, "scheduled backup");
        }
        if ran
            .pruned_at
            .is_none_or(|at| now >= at.saturating_add(PRUNE_EVERY))
        {
            ran.pruned_at = Some(now);
            if let Err(error) = self.prune_and_log(now, &mut swept).await {
                tracing::error!(%error, "retention");
            }
        }
        swept
    }

    async fn back_up(&self, now: i64, ran: &mut Ran, swept: &mut Swept) -> Result<(), StoreError> {
        let backups = self.backups.list().await?;
        let newest = backups.first().and_then(|backup| backup.name.created_at());
        let last = newest.max(ran.failed_at);
        if !backup_due(now, last, self.backup.every_hours) {
            return Ok(());
        }
        match self.backups.create(now, None).await {
            Ok(created) => {
                ran.failed_at = None;
                swept.backup = Some(created.backup);
            }
            Err(error) => {
                ran.failed_at = Some(now);
                tracing::error!(%error, "scheduled backup");
                let reason = error.to_string();
                return self.backups.log(Event::BackupFailed { reason }).await;
            }
        }
        let backups = self.backups.list().await?;
        for backup in let_go(&backups, self.backup.keep) {
            self.backups.remove(&backup.name, None).await?;
            swept.let_go.push(backup.name.clone());
        }
        Ok(())
    }

    async fn prune_and_log(&self, now: i64, swept: &mut Swept) -> Result<(), StoreError> {
        (swept.events, swept.jobs) = self.prune(now).await?;
        if swept.events + swept.jobs > 0 {
            let event = Event::HistoryPruned {
                events: swept.events,
                jobs: swept.jobs,
            };
            self.backups.log(event).await?;
        }
        Ok(())
    }

    /// Batch by batch, each its own store call, so Jobs and requests get the lock between.
    async fn prune(&self, now: i64) -> Result<(u64, u64), StoreError> {
        let mut jobs = 0;
        if let Some(before) = cutoff(now, self.jobs.keep_days) {
            loop {
                let deleted = self
                    .store
                    .call(move |c| retention::prune_jobs(c, before, retention::BATCH))
                    .await?;
                jobs += deleted;
                if deleted < u64::from(retention::BATCH) {
                    break;
                }
            }
        }
        let mut events = 0;
        if let Some(before) = cutoff(now, self.events.keep_days) {
            loop {
                let deleted = self
                    .store
                    .call(move |c| retention::prune_events(c, before, retention::BATCH))
                    .await?;
                events += deleted;
                if deleted < u64::from(retention::BATCH) {
                    break;
                }
            }
        }
        Ok((events, jobs))
    }
}

/// `None` keeps everything.
fn cutoff(now: i64, keep_days: u32) -> Option<i64> {
    (keep_days > 0).then(|| now - i64::from(keep_days) * 86_400)
}

/// Whether a Backup is due at `now`, given when the newest was made.
pub(crate) fn backup_due(now: i64, newest: Option<i64>, every_hours: f64) -> bool {
    if every_hours <= 0.0 || !every_hours.is_finite() {
        return false;
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "hours to seconds; a fraction of a second does not matter"
    )]
    let every = (every_hours * 3600.0) as i64;
    newest.is_none_or(|at| now >= at.saturating_add(every))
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
    use bowerbird_core::EventBus;

    use super::*;
    use crate::testing::{event_at, ids, store};

    const HOUR: i64 = 3600;

    fn housekeeping(dir: &tempfile::TempDir, keep: u32) -> Housekeeping {
        let store = store(dir);
        let backup = BackupSettings {
            dir: dir.path().join("data/backups"),
            every_hours: 24.0,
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
    async fn backups_follow_the_interval_and_the_oldest_go_past_keep() {
        let dir = tempfile::tempdir().unwrap();
        let housekeeping = housekeeping(&dir, 2);
        let start = 1_781_258_115;
        let mut ran = Ran::default();
        let mut made = Vec::new();
        let mut let_go = Vec::new();
        for hours in [0, 1, 23, 24, 30, 48, 72] {
            let swept = housekeeping.run_due(start + hours * HOUR, &mut ran).await;
            if let Some(backup) = swept.backup {
                made.push((hours, backup.name));
            }
            let_go.extend(swept.let_go);
        }
        let hours: Vec<i64> = made.iter().map(|(hours, _)| *hours).collect();
        assert_eq!(hours, [0, 24, 48, 72]);
        assert_eq!(let_go, [made[0].1.clone(), made[1].1.clone()]);
        let left: Vec<BackupName> = housekeeping
            .backups
            .list()
            .await
            .unwrap()
            .into_iter()
            .map(|backup| backup.name)
            .collect();
        assert_eq!(left, [made[3].1.clone(), made[2].1.clone()]);
        let names = housekeeping
            .store
            .call(|c| Ok(ids(c, "SELECT name FROM event ORDER BY seq")))
            .await
            .unwrap();
        let created = names
            .iter()
            .filter(|name| *name == "backup_created")
            .count();
        let removed = names
            .iter()
            .filter(|name| *name == "backup_removed")
            .count();
        assert_eq!((created, removed), (4, 2));
    }

    #[tokio::test]
    async fn retention_runs_hourly_and_logs_what_it_pruned() {
        let dir = tempfile::tempdir().unwrap();
        let housekeeping = Housekeeping {
            backup: BackupSettings {
                every_hours: 0.0,
                ..BackupSettings::default()
            },
            ..housekeeping(&dir, 0)
        };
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
        let mut ran = Ran::default();
        let swept = housekeeping.run_due(now, &mut ran).await;
        assert_eq!((swept.backup, swept.events, swept.jobs), (None, 1, 0));
        let again = housekeeping.run_due(now + 60, &mut ran).await;
        assert_eq!(again, Swept::default(), "not before the hour is up");
        let names = housekeeping
            .store
            .call(|c| Ok(ids(c, "SELECT name FROM event ORDER BY seq")))
            .await
            .unwrap();
        assert_eq!(names, ["feed_gap", "history_pruned"]);
    }

    #[test]
    fn no_backup_is_due_when_the_interval_is_off() {
        assert!(!backup_due(100, None, 0.0));
        assert!(backup_due(100, None, 24.0));
        assert!(!backup_due(100, Some(100 - 3599), 1.0));
        assert!(backup_due(100, Some(100 - 3600), 1.0));
    }
}
