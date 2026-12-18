//! Tasks: bulk work, stored and run one at a time in the order queued (#2663). Work on files is
//! one Task per file (#2685): a move of a Title is a Task for each of its files. A change runs
//! through its single-title operation's rules, so it is refused, and behaves in Shadow, as that
//! operation does. Why tasks are not Jobs: docs/architecture/engine.md.

use std::collections::HashMap;

use bowerbird_core::id::{MediaPathId, ProfileId, TaskId, TitleId};
use bowerbird_core::{
    CallContext, ErrorKind, LibraryPath, Limit, Nudge, Offset, Operation, OperationError, Page,
    date, text_enum,
};
use bowerbird_library::guard::Identity;
use bowerbird_store::{StoreError, record};
use bowerbird_wants::want::{self, Commit};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::engine::Engine;
use crate::moving::MoveMethod;

/// How long an ended run's Tasks are kept.
const KEPT_SECONDS: i64 = 30 * 24 * 60 * 60;

text_enum! {
    pub enum TaskState ("task state") {
        Queued = "queued",
        Running = "running",
        Done = "done",
        /// Ended refused or in error; `reason` says why.
        Failed = "failed",
        /// Taken out before it started.
        Canceled = "canceled",
    }
}

// Undocumented in the schema: `task_add`'s description says it, within the MCP budget.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TaskChange {
    Profile {
        title_id: TitleId,
        profile_id: ProfileId,
    },
    Move {
        title_id: TitleId,
        media_path_id: MediaPathId,
    },
    Remove {
        title_id: TitleId,
    },
}

impl TaskChange {
    fn title_id(&self) -> &TitleId {
        match self {
            Self::Profile { title_id, .. }
            | Self::Move { title_id, .. }
            | Self::Remove { title_id } => title_id,
        }
    }
}

/// A file a Task works on, as its plan read it when queued.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct TaskFile {
    pub path: LibraryPath,
    pub media_path_id: MediaPathId,
    pub bytes: u64,
    pub identity: Identity,
    pub method: MoveMethod,
    /// What a move renames into place, stored before the rename: found at the destination
    /// after a restart, it is this Task's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placed: Option<Identity>,
}

/// A Task as stored, its run in its row's `run` column: the first Task of those queued while
/// any was waiting. The progress shown counts one run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct TaskRecord {
    pub id: TaskId,
    pub change: TaskChange,
    pub state: TaskState,
    pub by: String,
    pub queued_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<String>,
    /// Why it failed, or what a done one kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// A move's file. None on a move queued before #2685, which then fails.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<TaskFile>,
    /// A removal's plan's `deletes_files`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deletes_files: Option<bool>,
}

impl TaskRecord {
    pub(crate) fn new(change: TaskChange, by: &str) -> Self {
        Self {
            id: TaskId::generate(),
            change,
            state: TaskState::Queued,
            by: by.to_owned(),
            queued_at: date::timestamp(date::now_seconds()),
            ended_at: None,
            reason: None,
            file: None,
            deletes_files: None,
        }
    }
}

/// A Task as `task_list` serves it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Task {
    pub id: TaskId,
    pub change: TaskChange,
    /// Its Title's name.
    pub name: String,
    /// A move's file.
    pub file: Option<LibraryPath>,
    pub state: TaskState,
    pub queued_at: String,
    pub ended_at: Option<String>,
    /// Why it failed, or what a done one kept.
    pub reason: Option<String>,
}

/// One change of a `task_add`, in the order given.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct TaskAdded {
    /// Its Tasks, one per file for a move; empty when refused.
    pub task_ids: Vec<TaskId>,
    /// Why it was refused, as its single-title operation says it.
    pub refused: Option<String>,
}

/// A Title's Tasks in the newest run; canceled ones left out.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct TitleTasks {
    pub title_id: TitleId,
    pub tasks: u32,
    pub done: u32,
    pub failed: u32,
    /// The last failed one's reason.
    pub reason: Option<String>,
}

fn count(n: i64) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// Counts `task` in its run as `to`, out of `from` (none: just queued). In the transaction of
/// the change, so the counts never drift from the rows.
fn counted(
    connection: &Connection,
    run: &TaskId,
    task: &TaskRecord,
    from: Option<TaskState>,
) -> Result<(), StoreError> {
    let to = task.state;
    connection.execute(
        "INSERT OR IGNORE INTO task_counts (id, queued, running, done, failed, canceled)
         VALUES (?1, 0, 0, 0, 0, 0)",
        [run],
    )?;
    // Column names are the states' fixed words.
    let less = from.map_or(String::new(), |from| {
        format!(", {0} = {0} - 1", from.as_str())
    });
    connection.execute(
        &format!(
            "UPDATE task_counts SET {0} = {0} + 1{less} WHERE id = ?1",
            to.as_str()
        ),
        [run],
    )?;
    connection.execute(
        "UPDATE task_counts SET ended_at = CASE WHEN queued + running = 0 THEN ?2 END WHERE id = ?1",
        params![run.as_str(), date::now_seconds()],
    )?;
    let (tasks, done, failed) = match (from, to) {
        (None, _) => (1, 0, 0),
        (_, TaskState::Done) => (0, 1, 0),
        (_, TaskState::Failed) => (0, 0, 1),
        (_, TaskState::Canceled) => (-1, 0, 0),
        _ => return Ok(()),
    };
    connection.execute(
        "INSERT INTO task_title_counts (run, title_id, tasks, done, failed, reason)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (run, title_id) DO UPDATE SET tasks = tasks + ?3, done = done + ?4,
             failed = failed + ?5, reason = coalesce(?6, reason)",
        params![
            run.as_str(),
            task.change.title_id().as_str(),
            tasks,
            done,
            failed,
            (to == TaskState::Failed)
                .then_some(task.reason.as_deref())
                .flatten(),
        ],
    )?;
    Ok(())
}

/// Queues `tasks` in this order, in the waiting run or a new one.
pub(crate) fn queue(connection: &mut Connection, tasks: &[TaskRecord]) -> Result<(), StoreError> {
    let Some(first) = tasks.first() else {
        return Ok(());
    };
    let transaction = connection.transaction()?;
    let run = waiting_run(&transaction)?.unwrap_or_else(|| first.id.clone());
    for task in tasks {
        transaction.execute(
            "INSERT INTO task (id, run, body) VALUES (?1, ?2, ?3)",
            params![task.id.as_str(), run.as_str(), record::encode(task)?],
        )?;
        counted(&transaction, &run, task, None)?;
    }
    transaction.commit()?;
    Ok(())
}

/// Writes `task` in its new state, counting the change.
fn set_state(
    connection: &Connection,
    run: &TaskId,
    task: &TaskRecord,
    from: TaskState,
) -> Result<(), StoreError> {
    write(connection, task)?;
    if task.state != from {
        counted(connection, run, task, Some(from))?;
    }
    Ok(())
}

fn write(connection: &Connection, task: &TaskRecord) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE task SET body = ?2 WHERE id = ?1",
        params![task.id.as_str(), record::encode(task)?],
    )?;
    Ok(())
}

/// The newest run, and whether a Task of it waits. Only the newest can: a new run starts only
/// once none waits. Ids sort by creation, so the newest run's id is the largest.
fn newest_run(connection: &Connection) -> Result<Option<(TaskId, bool)>, StoreError> {
    Ok(connection
        .query_row(
            "SELECT id, queued + running > 0 FROM task_counts ORDER BY id DESC LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

fn waiting_run(connection: &Connection) -> Result<Option<TaskId>, StoreError> {
    Ok(newest_run(connection)?.and_then(|(run, waiting)| waiting.then_some(run)))
}

/// The newest run's Tasks in `state`, oldest first, at most `limit`: an index lookup.
fn in_state(
    connection: &Connection,
    run: &TaskId,
    state: TaskState,
    limit: i64,
) -> Result<Vec<TaskRecord>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT id, body FROM task WHERE run = ?1 AND json_extract(body, '$.state') = ?2
         ORDER BY id LIMIT ?3",
    )?;
    decoded(statement.query_map(params![run.as_str(), state.as_str(), limit], pair)?)
}

fn pair(row: &rusqlite::Row) -> rusqlite::Result<(String, String)> {
    Ok((row.get(0)?, row.get(1)?))
}

fn decoded(
    rows: impl Iterator<Item = rusqlite::Result<(String, String)>>,
) -> Result<Vec<TaskRecord>, StoreError> {
    rows.map(|row| {
        let (id, body) = row?;
        record::decode("task", &id, &body)
    })
    .collect()
}

/// A Task and its run.
fn read(connection: &Connection, id: &TaskId) -> Result<(TaskId, TaskRecord), StoreError> {
    let (run, body): (TaskId, String) = connection
        .query_row("SELECT run, body FROM task WHERE id = ?1", [id], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("task {id}")))?;
    Ok((run, record::decode("task", id.as_str(), &body)?))
}

/// The oldest queued Task, now running.
fn take_next(connection: &mut Connection) -> Result<Option<TaskRecord>, StoreError> {
    let transaction = connection.transaction()?;
    let Some(run) = waiting_run(&transaction)? else {
        return Ok(None);
    };
    let Some(mut task) = in_state(&transaction, &run, TaskState::Queued, 1)?.pop() else {
        return Ok(None);
    };
    task.state = TaskState::Running;
    set_state(&transaction, &run, &task, TaskState::Queued)?;
    transaction.commit()?;
    Ok(Some(task))
}

/// Ends the Task as its run left it.
fn end(
    connection: &mut Connection,
    id: &TaskId,
    outcome: Result<Option<String>, String>,
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    let (run, mut task) = read(&transaction, id)?;
    let from = task.state;
    (task.state, task.reason) = match outcome {
        Ok(kept) => (TaskState::Done, kept),
        Err(reason) => (TaskState::Failed, Some(reason)),
    };
    task.ended_at = Some(date::timestamp(date::now_seconds()));
    set_state(&transaction, &run, &task, from)?;
    transaction.commit()?;
    Ok(())
}

/// Stores what a move's file Task is about to rename into place.
pub(crate) fn set_placed(
    connection: &Connection,
    id: &TaskId,
    placed: Identity,
) -> Result<(), StoreError> {
    let (_, mut task) = read(connection, id)?;
    if let Some(file) = &mut task.file {
        file.placed = Some(placed);
    }
    write(connection, &task)
}

/// Whether a move of the Title is queued or running.
pub(crate) fn moving(connection: &Connection, title_id: &TitleId) -> Result<bool, StoreError> {
    Ok(connection
        .query_row(
            "SELECT 1 FROM task WHERE json_extract(body, '$.change.title_id') = ?1
                 AND json_extract(body, '$.state') IN ('queued', 'running')
                 AND json_extract(body, '$.change.kind') = 'move'
             LIMIT 1",
            [title_id],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// The files the Title's done move Tasks put in `to`, each with what was put there.
pub(crate) fn placed_by_moves(
    connection: &Connection,
    title_id: &TitleId,
    to: &MediaPathId,
) -> Result<HashMap<LibraryPath, Identity>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT id, body FROM task WHERE json_extract(body, '$.change.title_id') = ?1
             AND json_extract(body, '$.change.kind') = 'move'
             AND json_extract(body, '$.change.media_path_id') = ?2
             AND json_extract(body, '$.state') = 'done'
             AND json_extract(body, '$.file.placed') IS NOT NULL",
    )?;
    let done = decoded(statement.query_map(params![title_id.as_str(), to.as_str()], pair)?)?;
    Ok(done
        .into_iter()
        .filter_map(|task| task.file)
        .filter_map(|file| Some((file.path, file.placed?)))
        .collect())
}

/// Counts the runs stored before `task_counts` (#2685), each once, so they list, run and
/// prune as new ones do.
fn count_uncounted_runs(connection: &mut Connection) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    transaction.execute(
        "INSERT INTO task_title_counts (run, title_id, tasks, done, failed, reason)
         SELECT run, json_extract(body, '$.change.title_id'),
             sum(json_extract(body, '$.state') != 'canceled'),
             sum(json_extract(body, '$.state') = 'done'),
             sum(json_extract(body, '$.state') = 'failed'),
             (SELECT json_extract(failed.body, '$.reason') FROM task failed
              WHERE failed.run = task.run
                  AND json_extract(failed.body, '$.change.title_id')
                      = json_extract(task.body, '$.change.title_id')
                  AND json_extract(failed.body, '$.state') = 'failed'
              ORDER BY failed.id DESC LIMIT 1)
         FROM task WHERE run NOT IN (SELECT id FROM task_counts)
         GROUP BY run, json_extract(body, '$.change.title_id')",
        [],
    )?;
    transaction.execute(
        "INSERT INTO task_counts (id, queued, running, done, failed, canceled, ended_at)
         SELECT run, sum(state = 'queued'), sum(state = 'running'), sum(state = 'done'),
             sum(state = 'failed'), sum(state = 'canceled'),
             CASE WHEN sum(state IN ('queued', 'running')) = 0
                 THEN CAST(strftime('%s', max(ended_at)) AS INTEGER) END
         FROM (SELECT run, json_extract(body, '$.state') AS state,
                   json_extract(body, '$.ended_at') AS ended_at FROM task)
         WHERE run NOT IN (SELECT id FROM task_counts)
         GROUP BY run",
        [],
    )?;
    transaction.commit()?;
    Ok(())
}

/// Deletes the runs that ended more than [`KEPT_SECONDS`] before `now`, with their Tasks.
pub(crate) fn prune(connection: &mut Connection, now: i64) -> Result<(), StoreError> {
    let before = now.saturating_sub(KEPT_SECONDS);
    let transaction = connection.transaction()?;
    for table in [
        "DELETE FROM task WHERE run IN (SELECT id FROM task_counts WHERE ended_at < ?1)",
        "DELETE FROM task_title_counts WHERE run IN (SELECT id FROM task_counts WHERE ended_at < ?1)",
        "DELETE FROM task_counts WHERE ended_at < ?1",
    ] {
        transaction.execute(table, [before])?;
    }
    transaction.commit()?;
    Ok(())
}

impl Engine {
    /// Queues each change that its single-title operation's plan accepts: a move as a Task for
    /// each of its plan's files, any other change as one Task. Each Task keeps what its plan
    /// read, so it refuses at its run when that changed.
    pub async fn add_tasks(
        &self,
        changes: Vec<TaskChange>,
        by: String,
    ) -> Result<Vec<TaskAdded>, OperationError> {
        let mut accepted = Vec::new();
        let mut answers = Vec::new();
        for change in changes {
            let planned = match &change {
                TaskChange::Profile {
                    title_id,
                    profile_id,
                } => self
                    .plan_profile(title_id, profile_id)
                    .await
                    .map(|()| vec![TaskRecord::new(change.clone(), &by)]),
                TaskChange::Move {
                    title_id,
                    media_path_id,
                } => self
                    .move_tasks(title_id, media_path_id, None, &by)
                    .await
                    .map(|(_, tasks)| tasks),
                TaskChange::Remove { title_id } => self
                    .remove_title(title_id.clone(), Commit::Plan, by.clone(), None)
                    .await
                    .map(|plan| {
                        let mut task = TaskRecord::new(change.clone(), &by);
                        task.deletes_files = Some(plan.deletes_files);
                        vec![task]
                    }),
            };
            answers.push(match planned {
                Ok(tasks) => {
                    let task_ids = tasks.iter().map(|task| task.id.clone()).collect();
                    accepted.extend(tasks);
                    TaskAdded {
                        task_ids,
                        refused: None,
                    }
                }
                Err(error) => TaskAdded {
                    task_ids: Vec::new(),
                    refused: Some(error.message),
                },
            });
        }
        self.queue_tasks(accepted).await?;
        Ok(answers)
    }

    pub(crate) async fn queue_tasks(&self, tasks: Vec<TaskRecord>) -> Result<(), OperationError> {
        if tasks.is_empty() {
            return Ok(());
        }
        self.inner.store.call(move |c| queue(c, &tasks)).await?;
        self.tasks_changed();
        Ok(())
    }

    async fn plan_profile(
        &self,
        title_id: &TitleId,
        profile_id: &ProfileId,
    ) -> Result<(), OperationError> {
        bowerbird_wants::check_profile(&self.inner.plugins.profiles, profile_id)?;
        let id = title_id.clone();
        let title = self.inner.store.call(move |c| want::title(c, &id)).await?;
        if title.removed {
            return Err(OperationError::new(
                ErrorKind::Conflict,
                format!("{} is removed; want_add brings it back", title.name),
            ));
        }
        Ok(())
    }

    /// Cancels a Task that has not started.
    pub async fn cancel_task(&self, id: TaskId) -> Result<(), OperationError> {
        let now = date::timestamp(date::now_seconds());
        self.inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                let (run, mut task) = read(&transaction, &id)?;
                if task.state != TaskState::Queued {
                    return Err(StoreError::Conflict(format!(
                        "task {id} is {}: only a queued one can be canceled",
                        task.state
                    )));
                }
                task.state = TaskState::Canceled;
                task.ended_at = Some(now);
                set_state(&transaction, &run, &task, TaskState::Queued)?;
                transaction.commit()?;
                Ok(())
            })
            .await?;
        self.tasks_changed();
        Ok(())
    }

    /// The newest run's Tasks, a page of them, with its counts; with `titles`, each Title's.
    pub async fn list_tasks(
        &self,
        offset: Offset,
        limit: Limit,
        titles: bool,
    ) -> Result<TaskListOutput, OperationError> {
        Ok(self
            .inner
            .store
            .call(move |c| list(c, offset, limit, titles))
            .await?)
    }

    /// Runs queued Tasks one at a time, oldest first, until none is left.
    pub async fn run_tasks(&self) {
        loop {
            let next = self.inner.store.call(take_next).await;
            let task = match next {
                Ok(Some(task)) => task,
                Ok(None) => return,
                Err(error) => {
                    tracing::error!(%error, "reading the next Task");
                    return;
                }
            };
            self.tasks_changed();
            let outcome = self.run_task(&task).await;
            let id = task.id.clone();
            let ended = self.inner.store.call(move |c| end(c, &id, outcome)).await;
            if let Err(error) = ended {
                tracing::error!(%error, task = %task.id, "ending a Task");
                return;
            }
            self.tasks_changed();
        }
    }

    /// Done, with what it kept, or why it failed.
    async fn run_task(&self, task: &TaskRecord) -> Result<Option<String>, String> {
        let by = task.by.clone();
        let ran = match &task.change {
            TaskChange::Profile {
                title_id,
                profile_id,
            } => {
                let change = want::TitleChange {
                    profile_id: Some(profile_id.clone()),
                    never_upgrade: None,
                };
                self.set_title(title_id.clone(), change, by).await.map(drop)
            }
            TaskChange::Move {
                title_id,
                media_path_id,
            } => {
                let Some(file) = &task.file else {
                    return Err("queued before a move was a Task per file: plan it again".into());
                };
                return self
                    .move_file(&task.id, title_id, media_path_id, file, &by)
                    .await;
            }
            TaskChange::Remove { title_id } => self
                .remove_title(title_id.clone(), Commit::Apply, by, task.deletes_files)
                .await
                .map(drop),
        };
        ran.map(|()| None).map_err(|error| error.message)
    }

    /// At start, after the start's sweep and once old runs are counted: a Task that was
    /// running is queued again. Each kind's
    /// run is safe to repeat: a Profile already set changes nothing, a removed Title stays
    /// removed, and a file's move finds how far it got.
    pub async fn requeue_cut_short_tasks(&self) {
        let requeued = self
            .inner
            .store
            .call(|c| {
                count_uncounted_runs(c)?;
                let transaction = c.transaction()?;
                if let Some(run) = waiting_run(&transaction)? {
                    for mut task in in_state(&transaction, &run, TaskState::Running, i64::MAX)? {
                        task.state = TaskState::Queued;
                        set_state(&transaction, &run, &task, TaskState::Running)?;
                    }
                }
                transaction.commit()?;
                Ok(())
            })
            .await;
        if let Err(error) = requeued {
            tracing::error!(%error, "queuing again the Tasks a restart cut short");
        }
    }

    /// Deletes the runs that ended more than 30 days before `now`.
    pub async fn prune_tasks(&self, now: i64) {
        if let Err(error) = self.inner.store.call(move |c| prune(c, now)).await {
            tracing::error!(%error, "deleting old Tasks");
        }
    }

    /// The Task worker, for the life of the process.
    pub(crate) async fn work_tasks(&self) {
        self.requeue_cut_short_tasks().await;
        loop {
            // Registered before the run, so a Task queued during it is not missed.
            let queued = self.inner.tasks.notified();
            self.run_tasks().await;
            self.prune_tasks(date::now_seconds()).await;
            queued.await;
        }
    }

    pub(crate) fn tasks_changed(&self) {
        self.inner.tasks.notify_one();
        self.inner.bus.nudge(Nudge::Task);
    }
}

fn list(
    connection: &Connection,
    offset: Offset,
    limit: Limit,
    titles: bool,
) -> Result<TaskListOutput, StoreError> {
    let Some((run, _)) = newest_run(connection)? else {
        return Ok(TaskListOutput {
            queued: 0,
            running: None,
            done: 0,
            failed: 0,
            canceled: 0,
            titles: Vec::new(),
            page: Page::new(Vec::new(), 0, offset),
        });
    };
    let (queued, running, done, failed, canceled): (i64, i64, i64, i64, i64) = connection
        .query_row(
            "SELECT queued, running, done, failed, canceled FROM task_counts WHERE id = ?1",
            [&run],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )?;
    let served = |task: TaskRecord| -> Result<Task, StoreError> {
        Ok(Task {
            id: task.id,
            name: want::title(connection, task.change.title_id())?.name,
            file: task.file.map(|file| file.path),
            change: task.change,
            state: task.state,
            queued_at: task.queued_at,
            ended_at: task.ended_at,
            reason: task.reason,
        })
    };
    let running_task = (in_state(connection, &run, TaskState::Running, 1)?.pop())
        .map(served)
        .transpose()?;
    let mut statement = connection
        .prepare("SELECT id, body FROM task WHERE run = ?1 ORDER BY id LIMIT ?2 OFFSET ?3")?;
    let items =
        decoded(statement.query_map(params![run.as_str(), limit.get(), offset.get()], pair)?)?
            .into_iter()
            .map(served)
            .collect::<Result<_, _>>()?;
    let titles = if titles {
        let mut statement = connection.prepare(
            "SELECT title_id, tasks, done, failed, reason FROM task_title_counts WHERE run = ?1
             AND tasks > 0 ORDER BY title_id",
        )?;
        statement
            .query_map([&run], |row| {
                Ok(TitleTasks {
                    title_id: row.get(0)?,
                    tasks: count(row.get(1)?),
                    done: count(row.get(2)?),
                    failed: count(row.get(3)?),
                    reason: row.get(4)?,
                })
            })?
            .collect::<Result<_, _>>()?
    } else {
        Vec::new()
    };
    let total = queued + running + done + failed + canceled;
    Ok(TaskListOutput {
        queued: count(queued),
        running: running_task,
        done: count(done),
        failed: count(failed),
        canceled: count(canceled),
        titles,
        page: Page::new(items, count(total), offset),
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskAddInput {
    /// Run in this order.
    pub changes: Vec<TaskChange>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TaskAddOutput {
    pub items: Vec<TaskAdded>,
}

pub struct TaskAdd {
    pub(crate) engine: Engine,
}

impl Operation for TaskAdd {
    const NAME: &'static str = "task_add";
    const DESCRIPTION: &'static str = "Queue changes to Titles as Tasks, run one at a time in \
        order: a Profile (as title_set), a move (title_move; a Task per file) or a removal \
        (title_remove). Each is planned now and refused as that operation would refuse it.";
    type Input = TaskAddInput;
    type Output = TaskAddOutput;

    async fn call(
        &self,
        context: CallContext,
        input: TaskAddInput,
    ) -> Result<TaskAddOutput, OperationError> {
        let items = self
            .engine
            .add_tasks(input.changes, context.caller.to_string())
            .await?;
        Ok(TaskAddOutput { items })
    }
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskListInput {
    #[serde(default)]
    pub offset: Offset,
    #[serde(default)]
    pub limit: Limit,
    /// Also each Title's counts.
    #[serde(default)]
    pub titles: bool,
}

/// The newest run: the Tasks queued since none was waiting.
#[derive(Debug, Serialize, JsonSchema)]
pub struct TaskListOutput {
    pub queued: u32,
    /// Also when not on this page.
    pub running: Option<Task>,
    pub done: u32,
    pub failed: u32,
    pub canceled: u32,
    /// With `titles`; else empty.
    pub titles: Vec<TitleTasks>,
    /// In the order queued.
    #[serde(flatten)]
    pub page: Page<Task>,
}

pub struct TaskList {
    pub(crate) engine: Engine,
}

impl Operation for TaskList {
    const NAME: &'static str = "task_list";
    const DESCRIPTION: &'static str = "The Tasks of the newest run, with counts by state.";
    const READ_ONLY: bool = true;
    type Input = TaskListInput;
    type Output = TaskListOutput;

    async fn call(
        &self,
        _: CallContext,
        input: TaskListInput,
    ) -> Result<TaskListOutput, OperationError> {
        self.engine
            .list_tasks(input.offset, input.limit, input.titles)
            .await
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskCancelInput {
    pub task_id: TaskId,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TaskCancelOutput {
    pub task_id: TaskId,
}

pub struct TaskCancel {
    pub(crate) engine: Engine,
}

impl Operation for TaskCancel {
    const NAME: &'static str = "task_cancel";
    const DESCRIPTION: &'static str = "Cancel a queued Task; one started is refused.";
    type Input = TaskCancelInput;
    type Output = TaskCancelOutput;

    async fn call(
        &self,
        _: CallContext,
        input: TaskCancelInput,
    ) -> Result<TaskCancelOutput, OperationError> {
        self.engine.cancel_task(input.task_id.clone()).await?;
        Ok(TaskCancelOutput {
            task_id: input.task_id,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicI64, Ordering};

    use rusqlite::StatementStatus;
    use rusqlite::trace::{TraceEvent, TraceEventCodes};

    use super::*;

    /// The SQLite steps `work` takes, summed over its statements.
    fn steps<T>(connection: &mut Connection, work: impl FnOnce(&mut Connection) -> T) -> (T, i64) {
        let taken = Arc::new(AtomicI64::new(0));
        let counting = taken.clone();
        connection
            .trace_v2(
                TraceEventCodes::SQLITE_TRACE_PROFILE,
                Some(move |event: TraceEvent<'_>| {
                    if let TraceEvent::Profile(statement, _) = event {
                        let vm = statement.get_status(StatementStatus::VmStep);
                        counting.fetch_add(i64::from(vm), Ordering::Relaxed);
                    }
                }),
            )
            .unwrap();
        let answer = work(connection);
        connection
            .trace_v2(TraceEventCodes::empty(), None::<fn(TraceEvent<'_>)>)
            .unwrap();
        (answer, taken.load(Ordering::Relaxed))
    }

    /// #2685: a run of 20,000 Tasks takes each next one, ends it and counts the run in a
    /// number of steps that does not grow with the run. Mutation: index `task_state` dropped:
    /// taking the next Task walks past every one that ended, and the bound fails.
    #[tokio::test]
    async fn a_run_of_20000_tasks_takes_each_next_task_without_reading_the_whole_run() {
        const RUN: usize = 20_000;
        let dir = tempfile::tempdir().unwrap();
        let store = bowerbird_wants::testing::store(dir.path());
        store
            .call(|c| {
                let new = want::NewWant {
                    kind: bowerbird_core::Kind::Film,
                    name: "Salt Meridian".into(),
                    year: Some(2015),
                    ids: bowerbird_core::ExternalIds::default(),
                    scope: bowerbird_core::Scope::default(),
                    profile_id: ProfileId::new("hd"),
                };
                let bus = bowerbird_core::EventBus::default();
                let title_id = want::add(c, &bus, new, "local")?.title.id;
                let tasks: Vec<TaskRecord> = (0..RUN)
                    .map(|_| {
                        let change = TaskChange::Remove {
                            title_id: title_id.clone(),
                        };
                        TaskRecord::new(change, "ada")
                    })
                    .collect();
                queue(c, &tasks)?;
                let one = Limit::try_from(1).unwrap();
                let mut most = 0;
                for _ in 0..RUN {
                    let (next, took) = steps(c, take_next);
                    let id = next?.map(|task| task.id).unwrap();
                    let (ended, ending) = steps(c, |c| end(c, &id, Ok(None)));
                    ended?;
                    let (listed, counting) = steps(c, |c| list(c, Offset::default(), one, false));
                    listed?;
                    most = most.max(took).max(ending).max(counting);
                    assert!(most < 2_000, "{most} steps for one Task of {RUN}");
                }
                assert!(take_next(c)?.is_none());
                Ok(())
            })
            .await
            .unwrap();
    }
}
