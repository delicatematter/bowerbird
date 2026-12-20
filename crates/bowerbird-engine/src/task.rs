//! Tasks: bulk work, stored and run one at a time in the order queued (#2663), a bulk kind's
//! after every other kind's (#2690). Work on files is one Task per file (#2685): a move of a
//! Title is a Task for each of its files. A change runs through its single-title operation's
//! rules, so it is refused, and behaves in Shadow, as that operation does. Why tasks are not
//! Jobs: docs/architecture/engine.md.

use std::borrow::Cow;
use std::future::Future;
use std::sync::PoisonError;
use std::time::Duration;

use bowerbird_core::id::{MediaPathId, TaskId, TitleId};
use bowerbird_core::{
    CallContext, ErrorKind, LibraryPath, Limit, Nudge, Offset, Operation, OperationError, Page,
    date, text_enum,
};
use bowerbird_library::guard::Identity;
use bowerbird_store::{StoreError, record};
use bowerbird_wants::want;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::engine::Engine;
use crate::moving::MoveMethod;
use crate::task_handlers::{HANDLERS, TaskHandler};

/// Titles marked by [`Engine::queuing`], until dropped.
pub(crate) struct Queuing {
    engine: Engine,
    title_ids: Vec<TitleId>,
}

impl Drop for Queuing {
    fn drop(&mut self) {
        let mut queuing =
            (self.engine.inner.queuing.lock()).unwrap_or_else(PoisonError::into_inner);
        for title_id in &self.title_ids {
            if let Some(at) = queuing.iter().position(|id| id == title_id) {
                queuing.swap_remove(at);
            }
        }
    }
}

/// How long an ended run's Tasks are kept.
const KEPT_SECONDS: i64 = 30 * 24 * 60 * 60;

/// How often a working Task's alive mark is stored.
const ALIVE_EVERY: Duration = Duration::from_secs(60);

/// Why a change made no Task: each file it would work on has one queued or running.
pub(crate) const QUEUED_ALREADY: &str = "queued already";

/// What a Task Bowerbird queued on its own keeps as `by`: no Caller asked for it.
pub const OWN: &str = "bowerbird";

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

/// A Task's change. Its `kind`, `entity.action`, names the handler that reads the rest; a
/// stored one whose kind has no handler is ignored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskChange {
    pub kind: String,
    /// None only for a kind of work on a Media path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_id: Option<TitleId>,
    #[serde(flatten)]
    pub fields: Map<String, Value>,
}

impl TaskChange {
    /// The Media path a change without a Title works on.
    pub(crate) fn media_path_id(&self) -> Option<&str> {
        self.fields.get("media_path_id").and_then(Value::as_str)
    }
}

/// One of the handlers' changes. Undocumented in the schema: `task_add`'s description says
/// it, within the MCP budget.
impl JsonSchema for TaskChange {
    fn schema_name() -> Cow<'static, str> {
        "TaskChange".into()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        let kinds: Vec<Value> = HANDLERS
            .iter()
            .map(|handler| handler.schema(generator).to_value())
            .collect();
        json_schema!({"oneOf": kinds})
    }
}

/// A change `task_add` takes: of a kind that is not bulk.
#[derive(Debug, Clone, Deserialize)]
#[serde(transparent)]
pub struct AddedChange(pub TaskChange);

impl JsonSchema for AddedChange {
    fn schema_name() -> Cow<'static, str> {
        "AddedChange".into()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        let kinds: Vec<Value> = (HANDLERS.iter())
            .filter(|handler| !handler.bulk())
            .map(|handler| handler.schema(generator).to_value())
            .collect();
        json_schema!({"oneOf": kinds})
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
    /// Set when it starts, and once a minute while its handler works.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_alive_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<String>,
    /// Why it failed, or what a done one kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The file it works on; at most one queued or running Task has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<TaskFile>,
    /// A removal's plan's `deletes_files`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deletes_files: Option<bool>,
    /// The searches its plan counted, for `task_add` to answer; never stored.
    #[serde(skip)]
    pub searches: Option<u32>,
}

impl TaskRecord {
    pub(crate) fn new(change: TaskChange, by: &str) -> Self {
        Self {
            id: TaskId::generate(),
            change,
            state: TaskState::Queued,
            by: by.to_owned(),
            queued_at: date::timestamp(date::now_seconds()),
            last_alive_at: None,
            ended_at: None,
            reason: None,
            file: None,
            deletes_files: None,
            searches: None,
        }
    }
}

/// A Task as `task_list` serves it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Task {
    pub id: TaskId,
    pub change: TaskChange,
    /// Its Title's name, or its Media path's.
    pub name: String,
    /// A move's file.
    pub file: Option<LibraryPath>,
    pub state: TaskState,
    pub queued_at: String,
    /// When its handler last worked on it.
    pub last_alive_at: Option<String>,
    pub ended_at: Option<String>,
    /// Why it failed, or what a done one kept.
    pub reason: Option<String>,
    /// Running, and waiting until no search of its Title runs.
    pub searching: bool,
}

/// One change of a `task_add`, in the order given.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct TaskAdded {
    /// Its Tasks, one per file for a move; empty when refused.
    pub task_ids: Vec<TaskId>,
    /// Why it was refused, as its single-title operation says it.
    pub refused: Option<String>,
    /// A Profile change's searches, as its plan counts them now.
    pub searches: Option<u32>,
    /// A removal's: whether it deletes the Title's files, as its plan decided.
    pub deletes_files: Option<bool>,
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

/// The kinds that have a handler, as a JSON array for SQL's `json_each`. Every read of Tasks
/// takes only these: a row of any other kind is never read, so never fails a decode. `ahead`
/// are those not bulk, which run first ([`next_queued`]).
#[derive(Debug, Clone)]
pub(crate) struct Kinds {
    handled: String,
    ahead: Vec<&'static str>,
    /// Those whose run waits on a search of its Title; they run after the other `ahead`.
    searching: Vec<&'static str>,
}

/// Takes only rows of a handled kind; `?{n}` is a [`Kinds`].
pub(crate) fn handled(n: u8) -> String {
    format!("json_extract(body, '$.change.kind') IN (SELECT value FROM json_each(?{n}))")
}

/// Task times, and a Tuner search's age: the wall clock at the engine's start moved on by the
/// runtime's clock, so a test's paused clock drives them.
pub(crate) struct TaskClock {
    wall: i64,
    at: tokio::time::Instant,
}

impl TaskClock {
    pub(crate) fn new() -> Self {
        Self {
            wall: date::now_seconds(),
            at: tokio::time::Instant::now(),
        }
    }

    pub(crate) fn now(&self) -> i64 {
        let since = i64::try_from(self.at.elapsed().as_secs()).unwrap_or(i64::MAX);
        self.wall.saturating_add(since)
    }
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
    let Some(title_id) = &task.change.title_id else {
        return Ok(());
    };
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
            title_id.as_str(),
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

/// Queues `tasks` in this order, in the waiting run or a new one, leaving out each whose file
/// has a queued or running Task, and each of a bulk kind whose Title or Media path has one of
/// that kind. The ids queued.
pub(crate) fn queue(
    connection: &mut Connection,
    kinds: &Kinds,
    tasks: &[TaskRecord],
) -> Result<Vec<TaskId>, StoreError> {
    let transaction = connection.transaction()?;
    let mut queued = Vec::new();
    let mut run = waiting_run(&transaction, kinds)?;
    for task in tasks {
        let change = &task.change;
        let waiting = match (&task.file, &change.title_id) {
            (Some(file), Some(title_id)) => file_has_task(&transaction, kinds, title_id, file)?,
            _ if kinds.ahead.contains(&change.kind.as_str()) => false,
            _ => kind_has_task(&transaction, change)?,
        };
        if waiting {
            continue;
        }
        let run = run.get_or_insert_with(|| task.id.clone());
        transaction.execute(
            "INSERT INTO task (id, run, body) VALUES (?1, ?2, ?3)",
            params![task.id.as_str(), run.as_str(), record::encode(task)?],
        )?;
        counted(&transaction, run, task, None)?;
        queued.push(task.id.clone());
    }
    transaction.commit()?;
    Ok(queued)
}

/// Whether a queued or running Task works on `file`: a walk of the Title's Tasks.
fn file_has_task(
    connection: &Connection,
    kinds: &Kinds,
    title_id: &TitleId,
    file: &TaskFile,
) -> Result<bool, StoreError> {
    Ok(connection
        .query_row(
            &format!(
                "SELECT 1 FROM task WHERE json_extract(body, '$.change.title_id') = ?1
                     AND json_extract(body, '$.state') IN ('queued', 'running')
                     AND json_extract(body, '$.file.path') = ?2
                     AND json_extract(body, '$.file.media_path_id') = ?3 AND {}
                 LIMIT 1",
                handled(4)
            ),
            params![
                title_id.as_str(),
                file.path.as_str(),
                file.media_path_id.as_str(),
                kinds.handled
            ],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// Whether a queued or running Task of `change`'s kind works on its Title or Media path.
pub(crate) fn kind_has_task(
    connection: &Connection,
    change: &TaskChange,
) -> Result<bool, StoreError> {
    let (on, key) = match (&change.title_id, change.media_path_id()) {
        (Some(title_id), _) => ("$.change.title_id", title_id.as_str()),
        (None, Some(media_path_id)) => ("$.change.media_path_id", media_path_id),
        (None, None) => return Ok(false),
    };
    Ok(connection
        .query_row(
            &format!(
                "SELECT 1 FROM task WHERE json_extract(body, '{on}') = ?1
                     AND json_extract(body, '$.change.kind') = ?2
                     AND json_extract(body, '$.state') IN ('queued', 'running')
                 LIMIT 1"
            ),
            params![key, change.kind],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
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
/// once none waits. Ids sort by creation, so the newest run's id is the largest. A run whose
/// first Task has no handler another build made, and is ignored whole.
fn newest_run(
    connection: &Connection,
    kinds: &Kinds,
) -> Result<Option<(TaskId, bool)>, StoreError> {
    Ok(connection
        .query_row(
            &format!(
                "SELECT task_counts.id, queued + running > 0 FROM task_counts
                 JOIN task ON task.id = task_counts.id WHERE {}
                 ORDER BY task_counts.id DESC LIMIT 1",
                handled(1)
            ),
            [&kinds.handled],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

fn waiting_run(connection: &Connection, kinds: &Kinds) -> Result<Option<TaskId>, StoreError> {
    Ok(newest_run(connection, kinds)?.and_then(|(run, waiting)| waiting.then_some(run)))
}

/// The run's Tasks in `state`, oldest first, at most `limit`: an index lookup.
fn in_state(
    connection: &Connection,
    kinds: &Kinds,
    run: &TaskId,
    state: TaskState,
    limit: i64,
) -> Result<Vec<TaskRecord>, StoreError> {
    let mut statement = connection.prepare(&format!(
        "SELECT id, body FROM task WHERE run = ?1 AND json_extract(body, '$.state') = ?2
             AND {} ORDER BY id LIMIT ?3",
        handled(4)
    ))?;
    decoded(statement.query_map(
        params![run.as_str(), state.as_str(), limit, kinds.handled],
        pair,
    )?)
}

pub(crate) fn pair(row: &rusqlite::Row) -> rusqlite::Result<(String, String)> {
    Ok((row.get(0)?, row.get(1)?))
}

pub(crate) fn decoded(
    rows: impl Iterator<Item = rusqlite::Result<(String, String)>>,
) -> Result<Vec<TaskRecord>, StoreError> {
    rows.map(|row| {
        let (id, body) = row?;
        record::decode("task", &id, &body)
    })
    .collect()
}

/// The run's oldest queued Task of a kind that is not bulk and waits on no search, else of
/// one that waits on a search, else its oldest queued one: an index lookup per kind. So a
/// move asked behind a list of Profile changes waits only for the search running.
fn next_queued(
    connection: &Connection,
    kinds: &Kinds,
    run: &TaskId,
) -> Result<Option<TaskRecord>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT id, body FROM task WHERE run = ?1 AND json_extract(body, '$.state') = 'queued'
             AND json_extract(body, '$.change.kind') = ?2 ORDER BY id LIMIT 1",
    )?;
    for searching in [false, true] {
        let mut ahead = Vec::new();
        for kind in &kinds.ahead {
            if kinds.searching.contains(kind) == searching {
                ahead.extend(decoded(
                    statement.query_map(params![run.as_str(), kind], pair)?,
                )?);
            }
        }
        if let Some(oldest) = (ahead.into_iter()).min_by(|a, b| a.id.as_str().cmp(b.id.as_str())) {
            return Ok(Some(oldest));
        }
    }
    Ok(in_state(connection, kinds, run, TaskState::Queued, 1)?.pop())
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

/// The oldest queued Task, now running and marked alive at `now`; none while one runs.
fn take_next(
    connection: &mut Connection,
    kinds: &Kinds,
    now: i64,
) -> Result<Option<TaskRecord>, StoreError> {
    let transaction = connection.transaction()?;
    let Some(run) = waiting_run(&transaction, kinds)? else {
        return Ok(None);
    };
    if !in_state(&transaction, kinds, &run, TaskState::Running, 1)?.is_empty() {
        return Ok(None);
    }
    let Some(mut task) = next_queued(&transaction, kinds, &run)? else {
        return Ok(None);
    };
    task.state = TaskState::Running;
    task.last_alive_at = Some(date::timestamp(now));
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

/// Stores the running Task's alive mark.
fn mark_alive(connection: &Connection, id: &TaskId, now: i64) -> Result<(), StoreError> {
    let (_, mut task) = read(connection, id)?;
    if task.state == TaskState::Running {
        task.last_alive_at = Some(date::timestamp(now));
        write(connection, &task)?;
    }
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

/// Deletes the runs that ended more than [`KEPT_SECONDS`] before `now`, with their Tasks.
pub(crate) fn prune(
    connection: &mut Connection,
    kinds: &Kinds,
    now: i64,
) -> Result<(), StoreError> {
    let before = now.saturating_sub(KEPT_SECONDS);
    let transaction = connection.transaction()?;
    let ended: Vec<TaskId> = transaction
        .prepare(&format!(
            "SELECT task_counts.id FROM task_counts JOIN task ON task.id = task_counts.id
             WHERE ended_at < ?1 AND {}",
            handled(2)
        ))?
        .query_map(params![before, kinds.handled], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    for run in &ended {
        for table in [
            "DELETE FROM task WHERE run = ?1",
            "DELETE FROM task_title_counts WHERE run = ?1",
            "DELETE FROM task_counts WHERE id = ?1",
        ] {
            transaction.execute(table, [run])?;
        }
    }
    transaction.commit()?;
    Ok(())
}

impl Engine {
    pub(crate) fn handler(&self, kind: &str) -> Option<&'static dyn TaskHandler> {
        (self.inner.task_handlers.iter().copied()).find(|handler| handler.kind() == kind)
    }

    pub(crate) fn kinds(&self) -> Kinds {
        let handlers = self.inner.task_handlers.iter();
        let kinds: Vec<&str> = handlers.clone().map(|handler| handler.kind()).collect();
        Kinds {
            handled: Value::from(kinds).to_string(),
            ahead: (handlers.clone().filter(|handler| !handler.bulk()))
                .map(|handler| handler.kind())
                .collect(),
            searching: (handlers.filter(|handler| handler.searches()))
                .map(|handler| handler.kind())
                .collect(),
        }
    }

    fn now(&self) -> i64 {
        self.inner.task_clock.now()
    }

    /// Queues each change its kind's handler plans, or with `plan` only plans it; a refused
    /// one says why. Each Task keeps what its plan read, so it refuses at its run when that
    /// changed.
    pub async fn add_tasks(
        &self,
        changes: Vec<TaskChange>,
        by: String,
        plan: bool,
    ) -> Result<Vec<TaskAdded>, OperationError> {
        let mut handlers = Vec::new();
        for change in &changes {
            let handler = (self.handler(&change.kind).filter(|handler| !handler.bulk()))
                .ok_or_else(|| {
                    OperationError::new(
                        ErrorKind::InvalidInput,
                        format!("no Task kind {}", change.kind),
                    )
                })?;
            handlers.push(handler);
        }
        let _queuing = (self.queuing(changes.iter().filter_map(|c| c.title_id.clone()))).await;
        let mut planned = Vec::new();
        for (change, handler) in changes.iter().zip(handlers) {
            planned.push(handler.plan(self, change, &by).await);
        }
        let tasks: Vec<TaskRecord> = (planned.iter().flatten().flatten().cloned()).collect();
        let queued = if plan {
            Vec::new()
        } else {
            self.queue_tasks(tasks).await?
        };
        Ok(planned
            .into_iter()
            .map(|planned| match planned {
                Ok(tasks) => {
                    let task_ids: Vec<TaskId> = (tasks.iter().map(|task| task.id.clone()))
                        .filter(|id| queued.contains(id))
                        .collect();
                    TaskAdded {
                        refused: (!plan && task_ids.is_empty()).then(|| QUEUED_ALREADY.into()),
                        searches: (tasks.iter().filter_map(|task| task.searches))
                            .reduce(u32::saturating_add),
                        deletes_files: tasks.iter().find_map(|task| task.deletes_files),
                        task_ids,
                    }
                }
                Err(error) => TaskAdded {
                    task_ids: Vec::new(),
                    refused: Some(error.message),
                    searches: None,
                    deletes_files: None,
                },
            })
            .collect())
    }

    /// Marks the Titles while their Tasks are planned and queued: a Job of one starts no file
    /// work until the mark drops (#2724), so a move's plan misses no file. A placement that
    /// started before is in the file work, which the plan's Busy check reads.
    pub(crate) async fn queuing(&self, title_ids: impl IntoIterator<Item = TitleId>) -> Queuing {
        let title_ids: Vec<TitleId> = title_ids.into_iter().collect();
        let _slot = self.inner.file_work.lock().await;
        (self.inner.queuing.lock())
            .unwrap_or_else(PoisonError::into_inner)
            .extend(title_ids.iter().cloned());
        Queuing {
            engine: self.clone(),
            title_ids,
        }
    }

    /// The ids queued: a Task whose file has one queued or running is left out.
    pub(crate) async fn queue_tasks(
        &self,
        tasks: Vec<TaskRecord>,
    ) -> Result<Vec<TaskId>, OperationError> {
        if tasks.is_empty() {
            return Ok(Vec::new());
        }
        let kinds = self.kinds();
        let queued = (self.inner.store)
            .call(move |c| queue(c, &kinds, &tasks))
            .await?;
        self.tasks_changed();
        Ok(queued)
    }

    /// Cancels a Task that has not started.
    pub async fn cancel_task(&self, id: TaskId) -> Result<(), OperationError> {
        let now = date::timestamp(date::now_seconds());
        let handlers = self.inner.task_handlers.clone();
        self.inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                let (run, mut task) = read(&transaction, &id)?;
                if !handlers.iter().any(|h| h.kind() == task.change.kind) {
                    return Err(StoreError::NotFound(format!("task {id}")));
                }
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
        let kinds = self.kinds();
        Ok(self
            .inner
            .store
            .call(move |c| list(c, &kinds, offset, limit, titles))
            .await?)
    }

    /// Runs queued Tasks one at a time, oldest first, until none is left or one is running
    /// that this call did not start.
    pub async fn run_tasks(&self) {
        loop {
            let (kinds, now) = (self.kinds(), self.now());
            let next = self
                .inner
                .store
                .call(move |c| take_next(c, &kinds, now))
                .await;
            let task = match next {
                Ok(Some(task)) => task,
                Ok(None) => return,
                Err(error) => {
                    tracing::error!(%error, "reading the next Task");
                    return;
                }
            };
            self.tasks_changed();
            let outcome = match self.handler(&task.change.kind) {
                Some(handler) => self.alive_while(&task.id, handler.run(self, &task)).await,
                None => Err(format!("no Task kind {}", task.change.kind)),
            };
            let id = task.id.clone();
            let ended = self.inner.store.call(move |c| end(c, &id, outcome)).await;
            if let Err(error) = ended {
                tracing::error!(%error, task = %task.id, "ending a Task");
                return;
            }
            self.tasks_changed();
        }
    }

    /// `work`, storing the Task's alive mark once a minute until it ends.
    async fn alive_while<T>(&self, id: &TaskId, work: impl Future<Output = T>) -> T {
        let start = tokio::time::Instant::now() + ALIVE_EVERY;
        let mut alive = tokio::time::interval_at(start, ALIVE_EVERY);
        tokio::pin!(work);
        loop {
            tokio::select! {
                outcome = &mut work => return outcome,
                _ = alive.tick() => {
                    let (id, now) = (id.clone(), self.now());
                    let marked = self.inner.store.call(move |c| mark_alive(c, &id, now)).await;
                    if let Err(error) = marked {
                        tracing::warn!(%error, "storing a Task's alive mark");
                    }
                    self.inner.bus.nudge(Nudge::Task);
                }
            }
        }
    }

    /// At start, after the start's sweep: each Task that was running is queued again; every
    /// handler's run is safe to repeat.
    pub async fn requeue_cut_short_tasks(&self) {
        let kinds = self.kinds();
        let requeued = self
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                if let Some(run) = waiting_run(&transaction, &kinds)? {
                    let running =
                        in_state(&transaction, &kinds, &run, TaskState::Running, i64::MAX)?;
                    for mut task in running {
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
        let kinds = self.kinds();
        if let Err(error) = self.inner.store.call(move |c| prune(c, &kinds, now)).await {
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
    kinds: &Kinds,
    offset: Offset,
    limit: Limit,
    titles: bool,
) -> Result<TaskListOutput, StoreError> {
    let Some((run, _)) = newest_run(connection, kinds)? else {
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
        let name = match &task.change.title_id {
            Some(title_id) => want::title(connection, title_id)?.name,
            None => task.change.media_path_id().unwrap_or_default().to_owned(),
        };
        let searching = task.state == TaskState::Running
            && kinds.searching.contains(&task.change.kind.as_str())
            && (task.change.title_id.as_ref()).map_or(Ok(false), |title_id| {
                crate::job::searching(connection, title_id)
            })?;
        Ok(Task {
            id: task.id,
            searching,
            name,
            file: task.file.map(|file| file.path),
            change: task.change,
            state: task.state,
            queued_at: task.queued_at,
            last_alive_at: task.last_alive_at,
            ended_at: task.ended_at,
            reason: task.reason,
        })
    };
    let running_task = (in_state(connection, kinds, &run, TaskState::Running, 1)?.pop())
        .map(served)
        .transpose()?;
    let mut statement = connection.prepare(&format!(
        "SELECT id, body FROM task WHERE run = ?1 AND {} ORDER BY id LIMIT ?2 OFFSET ?3",
        handled(4)
    ))?;
    let page = params![run.as_str(), limit.get(), offset.get(), kinds.handled];
    let items = decoded(statement.query_map(page, pair)?)?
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
    pub changes: Vec<AddedChange>,
    /// Say what each change would do, queue nothing.
    #[serde(default)]
    pub plan: bool,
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
        order: title.set_profile or title.set_locked (as title_set), file.move (title_move; a Task per file), \
        title.remove (title_remove), file.replace or file.ignore. Each is planned now and refused as its operation would \
        refuse it.";
    type Input = TaskAddInput;
    type Output = TaskAddOutput;

    async fn call(
        &self,
        context: CallContext,
        input: TaskAddInput,
    ) -> Result<TaskAddOutput, OperationError> {
        let items = self
            .engine
            .add_tasks(
                input.changes.into_iter().map(|change| change.0).collect(),
                context.caller.to_string(),
                input.plan,
            )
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
    use serde_json::json;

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
                    profile_id: bowerbird_core::id::ProfileId::new("hd"),
                };
                let bus = bowerbird_core::EventBus::default();
                let title_id = want::add(c, &bus, new, "local")?.title.id;
                let tasks: Vec<TaskRecord> = (0..RUN)
                    .map(|_| {
                        let change = TaskChange {
                            kind: "title.remove".into(),
                            title_id: Some(title_id.clone()),
                            fields: Map::new(),
                        };
                        TaskRecord::new(change, "ada")
                    })
                    .collect();
                let kinds = Kinds {
                    handled: r#"["title.remove"]"#.into(),
                    ahead: vec!["title.remove"],
                    searching: Vec::new(),
                };
                queue(c, &kinds, &tasks)?;
                let one = Limit::try_from(1).unwrap();
                let mut most = 0;
                for _ in 0..RUN {
                    let (next, took) = steps(c, |c| take_next(c, &kinds, 0));
                    let id = next?.map(|task| task.id).unwrap();
                    let (ended, ending) = steps(c, |c| end(c, &id, Ok(None)));
                    ended?;
                    let (listed, counting) =
                        steps(c, |c| list(c, &kinds, Offset::default(), one, false));
                    listed?;
                    most = most.max(took).max(ending).max(counting);
                    assert!(most < 2_000, "{most} steps for one Task of {RUN}");
                }
                assert!(take_next(c, &kinds, 0)?.is_none());
                Ok(())
            })
            .await
            .unwrap();
    }

    /// A kind made only for these tests: each Task waits for a permit, then ends done.
    struct Probe {
        started: tokio::sync::Notify,
        permits: tokio::sync::Semaphore,
    }

    const PROBE: &str = "probe.wait";

    impl TaskHandler for Probe {
        fn kind(&self) -> &'static str {
            PROBE
        }

        fn schema(&self, _: &mut SchemaGenerator) -> Schema {
            Schema::from(true)
        }

        fn plan<'a>(
            &'a self,
            _: &'a Engine,
            change: &'a TaskChange,
            by: &'a str,
        ) -> futures::future::BoxFuture<'a, Result<Vec<TaskRecord>, OperationError>> {
            Box::pin(async move { Ok(vec![TaskRecord::new(change.clone(), by)]) })
        }

        fn run<'a>(
            &'a self,
            _: &'a Engine,
            _: &'a TaskRecord,
        ) -> futures::future::BoxFuture<'a, Result<Option<String>, String>> {
            Box::pin(async move {
                self.started.notify_one();
                self.permits.acquire().await.unwrap().forget();
                Ok(None)
            })
        }
    }

    struct Probed {
        held: crate::moving::testing::Held,
        probe: &'static Probe,
    }

    async fn probed() -> Probed {
        let mut held = crate::moving::testing::held().await;
        let probe: &'static Probe = Box::leak(Box::new(Probe {
            started: tokio::sync::Notify::new(),
            permits: tokio::sync::Semaphore::new(0),
        }));
        Arc::get_mut(&mut held.engine.inner)
            .unwrap()
            .task_handlers
            .push(probe);
        Probed { held, probe }
    }

    impl Probed {
        fn engine(&self) -> &Engine {
            &self.held.engine
        }

        fn change(&self, kind: &str) -> TaskChange {
            TaskChange {
                kind: kind.into(),
                title_id: Some(self.held.title_id.clone()),
                fields: Map::new(),
            }
        }

        async fn add(&self, n: usize) -> Vec<TaskAdded> {
            let changes = (0..n).map(|_| self.change(PROBE)).collect();
            self.engine()
                .add_tasks(changes, "ada".into(), false)
                .await
                .unwrap()
        }

        async fn listed(&self) -> TaskListOutput {
            let engine = self.engine();
            (engine.list_tasks(Offset::default(), Limit::default(), false))
                .await
                .unwrap()
        }

        /// Each listed Task's state and reason.
        async fn states(&self) -> Vec<(TaskState, Option<String>)> {
            let items = self.listed().await.page.items;
            items.into_iter().map(|t| (t.state, t.reason)).collect()
        }

        /// Stores a row as another build wrote it, in `run`.
        async fn store_row(&self, id: &TaskId, run: &TaskId, body: Value) {
            let (id, run) = (id.clone(), run.clone());
            (self.held.store)
                .call(move |c| {
                    c.execute(
                        "INSERT INTO task (id, run, body) VALUES (?1, ?2, ?3)",
                        params![id.as_str(), run.as_str(), body.to_string()],
                    )?;
                    Ok(())
                })
                .await
                .unwrap();
        }

        async fn body(&self, id: &TaskId) -> String {
            let id = id.clone();
            (self.held.store)
                .call(move |c| {
                    Ok(
                        c.query_row("SELECT body FROM task WHERE id = ?1", [&id], |row| {
                            row.get(0)
                        })?,
                    )
                })
                .await
                .unwrap()
        }
    }

    /// #2697: a kind with its handler, added for this test only, is planned, run and listed
    /// with no change to the queue. Mutation: `Engine::handler` looking in `HANDLERS` instead
    /// of the engine's list: `task_add` refuses the kind.
    #[tokio::test]
    async fn a_kind_made_for_the_test_is_planned_run_and_listed_through_its_handler() {
        let probed = probed().await;
        probed.probe.permits.add_permits(1);
        let added = probed.add(1).await;
        assert_eq!(added[0].task_ids.len(), 1, "{added:?}");
        let listed = probed.listed().await;
        assert_eq!(listed.page.items[0].change.kind, PROBE);
        assert_eq!(listed.queued, 1);

        probed.engine().run_tasks().await;

        assert_eq!(probed.states().await, [(TaskState::Done, None)]);
    }

    /// #2697: while a handler works, moving no byte, its Task's alive mark is stored once a
    /// minute. Mutation: `alive_while` only awaiting the work: the mark stays at the start.
    #[tokio::test(start_paused = true)]
    async fn the_alive_mark_is_stored_once_a_minute_while_a_handler_works() {
        let probed = probed().await;
        probed.add(1).await;
        let engine = probed.engine().clone();
        let start = tokio::time::Instant::now();
        let at = engine.now();
        let worker = tokio::spawn(async move { engine.run_tasks().await });
        probed.probe.started.notified().await;
        for minute in 0..4_i64 {
            let past = Duration::from_secs(u64::try_from(minute * 60 + 1).unwrap());
            tokio::time::sleep_until(start + past).await;
            let running = probed.listed().await.running.unwrap();
            assert_eq!(
                running.last_alive_at,
                Some(date::timestamp(at + minute * 60)),
                "minute {minute}"
            );
        }
        probed.probe.permits.add_permits(1);
        worker.await.unwrap();
        assert_eq!(probed.states().await, [(TaskState::Done, None)]);
    }

    /// #2697: the worker starts no other Task while a
    /// handler works, for five hours. Mutation: the queue giving a handler 30 minutes
    /// (`tokio::time::timeout` around its run): the first Task fails and the second starts.
    #[tokio::test(start_paused = true)]
    async fn the_queue_starts_no_other_task_while_a_handler_works_however_long() {
        let probed = probed().await;
        probed.add(2).await;
        let engine = probed.engine().clone();
        let worker = tokio::spawn(async move { engine.work_tasks().await });
        probed.probe.started.notified().await;
        for minute in 1..=5 * 60 {
            tokio::time::advance(ALIVE_EVERY).await;
            assert_eq!(
                probed.states().await,
                [(TaskState::Running, None), (TaskState::Queued, None)],
                "minute {minute}"
            );
        }

        probed.probe.permits.add_permits(1);
        probed.probe.started.notified().await;
        probed.probe.permits.add_permits(1);
        let mut states = probed.states().await;
        for _ in 0..100 {
            if states.iter().all(|(state, _)| *state == TaskState::Done) {
                break;
            }
            tokio::time::advance(Duration::from_secs(1)).await;
            states = probed.states().await;
        }
        worker.abort();
        assert_eq!(states, [(TaskState::Done, None), (TaskState::Done, None)]);
    }

    /// #2697: Tasks whose kind has no handler, an old kind word's in a run of its own and two
    /// another build wrote among this build's (one without a Title), are not run, listed,
    /// counted or changed, and the Tasks after them run. Mutation: the list's page without
    /// [`handled`]: listing fails on the row without a Title.
    #[tokio::test]
    async fn tasks_whose_kind_has_no_handler_are_not_run_listed_counted_or_changed() {
        let probed = probed().await;
        let title = probed.held.title_id.as_str().to_owned();
        let old = TaskId::generate();
        let old_body = json!({"id": old, "change": {"kind": "move", "title_id": title,
            "media_path_id": "archive"}, "state": "running", "by": "ada",
            "queued_at": "2026-12-17T10:00:00Z"});
        probed.store_row(&old, &old, old_body).await;
        (probed.held.store)
            .call({
                let old = old.clone();
                move |c| {
                    c.execute(
                        "INSERT INTO task_counts (id, queued, running, done, failed, canceled)
                         VALUES (?1, 0, 1, 0, 0, 0)",
                        [&old],
                    )?;
                    Ok(())
                }
            })
            .await
            .unwrap();
        probed.engine().requeue_cut_short_tasks().await;
        let first = probed.add(1).await[0].task_ids[0].clone();
        let (dance, copy) = (TaskId::generate(), TaskId::generate());
        let dance_body = json!({"id": dance, "change": {"kind": "film.dance", "title_id": title},
            "state": "queued", "by": "ada", "queued_at": "2026-12-18T10:00:00Z"});
        probed.store_row(&dance, &first, dance_body).await;
        let copy_body = json!({"id": copy, "change": {"kind": "file.copy"}, "state": "queued"});
        probed.store_row(&copy, &first, copy_body).await;
        probed.add(1).await;
        let before = [
            probed.body(&old).await,
            probed.body(&dance).await,
            probed.body(&copy).await,
        ];
        probed.probe.permits.add_permits(2);

        probed.engine().run_tasks().await;

        let listed = probed.listed().await;
        let kinds: Vec<&str> = (listed.page.items.iter())
            .map(|task| task.change.kind.as_str())
            .collect();
        assert_eq!(kinds, [PROBE, PROBE]);
        assert_eq!((listed.page.total, listed.done, listed.queued), (2, 2, 0));
        let after = [
            probed.body(&old).await,
            probed.body(&dance).await,
            probed.body(&copy).await,
        ];
        assert_eq!(before, after);
        let canceled = probed.engine().cancel_task(dance).await.unwrap_err();
        assert_eq!(canceled.kind, ErrorKind::NotFound, "{canceled:?}");
    }

    /// #2697: a Task stored running before the alive mark existed reads, is queued again at
    /// start and runs. Mutation: `requeue_cut_short_tasks` taking only Tasks with an alive
    /// mark: it stays running.
    #[tokio::test]
    async fn a_task_stored_before_the_alive_mark_reads_and_runs() {
        let probed = probed().await;
        let id = TaskId::generate();
        let body = json!({"id": id, "change": {"kind": "title.remove",
            "title_id": probed.held.title_id}, "state": "running", "by": "ada",
            "queued_at": "2026-12-18T10:00:00Z", "deletes_files": true});
        probed.store_row(&id, &id, body).await;
        (probed.held.store)
            .call({
                let id = id.clone();
                move |c| {
                    c.execute(
                        "INSERT INTO task_counts (id, queued, running, done, failed, canceled)
                         VALUES (?1, 0, 1, 0, 0, 0)",
                        [&id],
                    )?;
                    Ok(())
                }
            })
            .await
            .unwrap();

        probed.engine().requeue_cut_short_tasks().await;
        probed.engine().run_tasks().await;

        assert_eq!(probed.states().await, [(TaskState::Done, None)]);
    }
}
