//! `title.lookup`: the first metadata of a Title not matched yet. Each such Title has one Task
//! until it is matched, needs a pick or is let go. What it found last is its match attempt
//! (match_attempt.rs), which says when it is tried again.

use std::collections::HashMap;

use bowerbird_core::date;
use bowerbird_core::id::{TitleId, WantId};
use bowerbird_core::store::StoreError;
use bowerbird_titles::want::{self, ToLookUp};
use rusqlite::Connection;
use serde_json::Map;

use crate::engine::Engine;
use crate::match_attempt;
use crate::pacing::{self, Backoff};
use crate::task::{self, Failures, Kinds, OWN, TaskChange, TaskRecord, TaskState};
use crate::task_handlers::TITLE_LOOKUP;

/// Seconds between two look-ups Bowerbird starts by itself.
const SPACING: i64 = 1;

/// How long a Title whose look-up was canceled gets no other, unless it is asked for again.
const CANCELED_FOR: i64 = 24 * 60 * 60;

/// A Task that is queued again rather than ended.
pub(crate) struct Again {
    /// Unix seconds.
    pub until: i64,
    /// None when it was held back, which is no failure.
    pub why: Option<String>,
    pub failures: Failures,
}

impl Again {
    /// `task` failed for `why`, which says nothing of its Title.
    pub(crate) fn fault(task: &TaskRecord, now: i64, why: String) -> Self {
        let faults = task.failures.faults.saturating_add(1);
        Self {
            until: now.saturating_add(pacing::fault_wait(faults)),
            why: Some(why),
            failures: Failures {
                faults,
                ..task.failures
            },
        }
    }
}

/// Gives each Title still to look up its Task, and ends the Tasks of the others. Whether it
/// changed any.
fn queue(
    connection: &mut Connection,
    kinds: &Kinds,
    now: i64,
    backoff: Backoff,
) -> Result<bool, StoreError> {
    let transaction = connection.transaction()?;
    match_attempt::sweep(&transaction)?;
    let titles = want::to_look_up(&transaction, None)?;
    let waiting = task::open_tasks(&transaction, kinds, TITLE_LOOKUP)?;
    if titles.is_empty() && waiting.is_empty() {
        transaction.commit()?;
        return Ok(false);
    }
    let tried = match_attempt::tried(&transaction)?;
    // One put off after a try holds no turn.
    let put_off = |task: &TaskRecord| task.started_at.is_some() || task.reason.is_some();
    let turns = (waiting.iter()).filter(|task| !task.background && !put_off(task));
    let mut turn = task::after_last(turns, now, SPACING);
    let mut waiting: HashMap<TitleId, TaskRecord> = (waiting.into_iter())
        .filter_map(|task| Some((task.change.title_id.clone()?, task)))
        .collect();
    let mut changed = false;
    for title in titles {
        let due = match_attempt::due_of(&tried, &title.title_id, backoff);
        if let Some(mut task) = waiting.remove(&title.title_id) {
            if task.state == TaskState::Running {
                continue;
            }
            if task.background == title.in_bulk {
                // What put it off is over, such as a name a person changed. An error of the
                // store is no attempt.
                let sooner = due.max(now);
                if put_off(&task)
                    && (title.asked || task.failures.faults == 0)
                    && (task.not_before.as_deref().and_then(date::seconds))
                        .is_some_and(|at| at > sooner)
                {
                    task.not_before = Some(date::timestamp(sooner));
                    task::write(&transaction, &task)?;
                    changed = true;
                }
                continue;
            }
            // A person asked for what a scan had found, or the other way around.
            task::settle(&transaction, task, now)?;
        } else if !title.asked
            && task::canceled_at(&transaction, TITLE_LOOKUP, &title.title_id)?
                .is_some_and(|at| at > now.saturating_sub(CANCELED_FOR))
        {
            continue;
        }
        let mut task = TaskRecord::new(lookup_change(title.title_id), OWN);
        task.background = title.in_bulk;
        // The background runs one a second itself.
        let at = if title.in_bulk { due } else { due.max(turn) };
        if !title.in_bulk && at == turn {
            turn = turn.saturating_add(SPACING);
        }
        task.not_before = (at > now).then(|| date::timestamp(at));
        task::queue_one(&transaction, kinds, &task)?;
        changed = true;
    }
    for task in waiting.into_values() {
        if task.state == TaskState::Queued {
            task::settle(&transaction, task, now)?;
            changed = true;
        }
    }
    want::look_ups_queued(&transaction)?;
    transaction.commit()?;
    Ok(changed)
}

fn lookup_change(title_id: TitleId) -> TaskChange {
    TaskChange {
        kind: TITLE_LOOKUP.into(),
        title_id: Some(title_id),
        fields: Map::new(),
    }
}

/// When each Want's look-up starts, Unix seconds: when its Task does, else when one would be
/// queued.
fn starts(
    connection: &Connection,
    kinds: &Kinds,
    now: i64,
    backoff: Backoff,
) -> Result<HashMap<WantId, i64>, StoreError> {
    let wanted = want::wants_to_look_up(connection, None)?;
    if wanted.is_empty() {
        return Ok(HashMap::new());
    }
    let mut waiting = task::open_tasks(connection, kinds, TITLE_LOOKUP)?;
    waiting.sort_by(|a, b| (&a.not_before, &a.id).cmp(&(&b.not_before, &b.id)));
    let mut turn = now;
    let mut at: HashMap<TitleId, i64> = HashMap::new();
    for task in waiting {
        let after = (task.not_before.as_deref()).and_then(date::seconds);
        let mut start = after.map_or(now, |after| after.max(now));
        if task.background && start <= turn {
            start = turn;
            turn = turn.saturating_add(SPACING);
        }
        at.extend(task.change.title_id.map(|id| (id, start)));
    }
    let ids: Vec<&TitleId> = wanted.iter().map(|title| &title.title_id).collect();
    let tried = match_attempt::tried_of(connection, &ids)?;
    let mut starts = HashMap::new();
    for ToLookUp {
        title_id,
        want_id,
        asked,
        ..
    } in wanted
    {
        let Some(want_id) = want_id else { continue };
        let start = match at.get(&title_id) {
            _ if asked => now,
            Some(at) => *at,
            None => {
                let canceled = task::canceled_at(connection, TITLE_LOOKUP, &title_id)?;
                let again = canceled.map_or(now, |at| at.saturating_add(CANCELED_FOR));
                let due = match_attempt::due_of(&tried, &title_id, backoff);
                due.max(again).max(now)
            }
        };
        starts.insert(want_id, start);
    }
    Ok(starts)
}

impl Engine {
    /// Queues a `title.lookup` for each Title not matched yet that has none, in the background
    /// when a scan or an Import brought it: the worker calls this once a second.
    pub async fn queue_lookups(&self, now: i64) -> Result<(), StoreError> {
        let (kinds, backoff) = (self.kinds(), self.inner.settings.get().match_backoff());
        // Every minute at least, as a canceled one's day ends by the clock.
        let minute = now.div_euclid(60);
        let asked =
            self.inner
                .store
                .call_kept(&self.inner.lookups_queued, minute, move |connection| {
                    let changed = queue(connection, &kinds, now, backoff)?;
                    Ok(std::sync::atomic::AtomicBool::new(changed))
                });
        if (asked.await?).swap(false, std::sync::atomic::Ordering::Relaxed) {
            self.tasks_changed();
        }
        Ok(())
    }

    /// When each pending Want's look-up starts at `now`, Unix seconds.
    pub(crate) async fn lookup_starts(&self, now: i64) -> Result<HashMap<WantId, i64>, StoreError> {
        let (kinds, backoff) = (self.kinds(), self.inner.settings.get().match_backoff());
        (self.inner.store)
            .read(move |c| starts(c, &kinds, now, backoff))
            .await
    }

    /// [`Engine::look_up_first`]; a crash is a fault.
    pub(crate) async fn look_up(
        &self,
        task: &TaskRecord,
        now: i64,
    ) -> Result<Option<String>, Again> {
        let (engine, running) = (self.clone(), task.clone());
        (task::or_crash(async move { engine.look_up_first(&running, now).await }).await)
            .unwrap_or_else(|crash| Err(Again::fault(task, now, crash)))
    }

    /// Runs a `title.lookup` at `now`, Unix seconds. Ended, it answers why the Title waits for a
    /// pick, if it does.
    async fn look_up_first(&self, task: &TaskRecord, now: i64) -> Result<Option<String>, Again> {
        let failed = |error: StoreError| {
            tracing::error!(%error, task = %task.id, "looking up a title");
            Again::fault(task, now, error.to_string())
        };
        let Some(id) = &task.change.title_id else {
            return Ok(None);
        };
        let (backoff, title_id) = (self.inner.settings.get().match_backoff(), id.clone());
        let before = (self.inner.store)
            .read(move |c| match_attempt::last(c, &title_id))
            .await
            .map_err(failed)?;
        // Run now only starts the try early: when it changes nothing, the next one keeps its time.
        let due = before.and_then(|(tried, before)| {
            let due = tried.due_at(backoff);
            (task.run_now && due > now).then_some((before, due))
        });
        let asked = self.match_title(id, now).await.map_err(failed)?;
        let title_id = id.clone();
        let (waits, tried) = (self.inner.store)
            .call(move |c| {
                let waits = !want::to_look_up(c, Some(&title_id))?.is_empty();
                if let Some((before, due)) = due.filter(|_| asked && waits) {
                    match_attempt::keep_turn(c, &before, due)?;
                }
                let tried = match_attempt::last(c, &title_id)?;
                if asked && tried.as_ref().is_none_or(|(tried, _)| tried.answered()) {
                    bowerbird_metadata::source_answered(c, now)?;
                }
                Ok((waits, tried))
            })
            .await
            .map_err(failed)?;
        if !waits {
            // Matched, it may miss something to search for now.
            self.inner.wake.notify_one();
            // With nothing to pick from it was matched, or let go, meanwhile.
            return Ok(tried
                .filter(|(_, attempt)| !attempt.candidates.is_empty())
                .map(|(_, attempt)| attempt.reason));
        }
        let (until, why) = match tried {
            Some((tried, attempt)) => (
                tried.due_at(backoff),
                tried.refused_until.is_none().then_some(attempt.reason),
            ),
            None => (now, None),
        };
        Err(Again {
            until: until.max(now.saturating_add(SPACING)),
            why,
            failures: Failures::default(),
        })
    }

    /// Matches the Title when it still waits for that; answers whether it did.
    async fn match_title(&self, id: &TitleId, now: i64) -> Result<bool, StoreError> {
        let id = id.clone();
        let (want, title) = (self.inner.store)
            .read(move |c| match want::to_look_up(c, Some(&id))?.pop() {
                Some(ToLookUp {
                    want_id: Some(want_id),
                    ..
                }) => Ok((Some(want::get(c, &want_id)?), None)),
                Some(_) => Ok((None, Some(want::title(c, &id)?))),
                None => Ok((None, None)),
            })
            .await?;
        match (want, title) {
            (Some(want), _) => self.match_want(want, now).await?,
            (None, Some(title)) => self.match_adopted(title, now).await?,
            (None, None) => return Ok(false),
        }
        Ok(true)
    }

    /// Runs every look-up due at `now` in this call, whatever its turn: for tests, which run no
    /// Task worker.
    #[cfg(feature = "testing")]
    pub async fn look_up_at(&self, now: i64) -> Result<(), StoreError> {
        self.queue_lookups(now).await?;
        let kinds = self.kinds();
        let mut due = (self.inner.store)
            .read(move |c| task::open_tasks(c, &kinds, TITLE_LOOKUP))
            .await?;
        due.retain(|task| {
            let at = task.not_before.as_deref().and_then(date::seconds);
            task.state == TaskState::Queued
                && (task.started_at.is_none() || at.is_none_or(|at| at <= now))
        });
        for mut task in due {
            let id = task.id.clone();
            task = (self.inner.store)
                .call(move |c| task::start(c, &id, now))
                .await?;
            let ran = self.look_up(&task, now).await;
            self.settle_background(task, ran.map(drop)).await?;
        }
        Ok(())
    }
}
