//! Tasks: a list of changes to Titles, stored and run one at a time in the order queued (#2663).
//! Each runs through its single-title operation, so it is refused, and behaves in Shadow, as
//! that operation does. Why tasks are not Jobs: docs/architecture/engine.md.

use bowerbird_core::id::{MediaPathId, ProfileId, TaskId, TitleId};
use bowerbird_core::{
    CallContext, ErrorKind, Limit, Nudge, Offset, Operation, OperationError, Page, date, text_enum,
};
use bowerbird_store::{StoreError, record};
use bowerbird_wants::want::{self, Commit};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::engine::Engine;
use crate::moving::MoveFile;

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

/// A Task as stored, its run in its row's `run` column: the first Task of those queued while
/// any was waiting. The progress shown counts one run.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct TaskRecord {
    id: TaskId,
    change: TaskChange,
    state: TaskState,
    by: String,
    queued_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ended_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    /// A move's files as its plan read them at queue time: the move refuses if they changed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    files: Vec<MoveFile>,
    /// A removal's plan's `deletes_files`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    deletes_files: Option<bool>,
}

/// A Task as `task_list` serves it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Task {
    pub id: TaskId,
    pub change: TaskChange,
    /// The Title's name.
    pub name: String,
    pub state: TaskState,
    pub queued_at: String,
    pub ended_at: Option<String>,
    pub reason: Option<String>,
}

/// One change of a `task_add`, in the order given.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct TaskAdded {
    /// Null when refused.
    pub task_id: Option<TaskId>,
    /// Why it was refused, as its single-title operation says it.
    pub refused: Option<String>,
}

fn insert(connection: &Connection, run: &TaskId, task: &TaskRecord) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO task (id, run, body) VALUES (?1, ?2, ?3)",
        params![task.id.as_str(), run.as_str(), record::encode(task)?],
    )?;
    Ok(())
}

fn write(connection: &Connection, task: &TaskRecord) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE task SET body = ?2 WHERE id = ?1",
        params![task.id.as_str(), record::encode(task)?],
    )?;
    Ok(())
}

/// The newest run's id while a Task of it waits.
fn waiting_run(connection: &Connection) -> Result<Option<TaskId>, StoreError> {
    if !newest_run(connection)?.iter().any(waiting) {
        return Ok(None);
    }
    Ok(connection.query_row("SELECT max(run) FROM task", [], |row| row.get(0))?)
}

/// The newest run's Tasks, oldest first. Every waiting Task is in it: a new run starts only
/// once none waits. Ids sort by creation, so the newest run's id is the largest.
fn newest_run(connection: &Connection) -> Result<Vec<TaskRecord>, StoreError> {
    let mut statement = connection
        .prepare("SELECT id, body FROM task WHERE run = (SELECT max(run) FROM task) ORDER BY id")?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.iter()
        .map(|(id, body)| record::decode("task", id, body))
        .collect()
}

fn read(connection: &Connection, id: &TaskId) -> Result<TaskRecord, StoreError> {
    let body: String = connection
        .query_row("SELECT body FROM task WHERE id = ?1", [id], |row| {
            row.get(0)
        })
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("task {id}")))?;
    record::decode("task", id.as_str(), &body)
}

fn waiting(task: &TaskRecord) -> bool {
    matches!(task.state, TaskState::Queued | TaskState::Running)
}

/// The oldest queued Task, now running.
fn take_next(connection: &mut Connection) -> Result<Option<TaskRecord>, StoreError> {
    let transaction = connection.transaction()?;
    let next = newest_run(&transaction)?
        .into_iter()
        .find(|task| task.state == TaskState::Queued);
    let Some(mut task) = next else {
        return Ok(None);
    };
    task.state = TaskState::Running;
    write(&transaction, &task)?;
    transaction.commit()?;
    Ok(Some(task))
}

impl Engine {
    /// Queues each change that its single-title operation's plan accepts. A move keeps its
    /// plan's files and a removal its plan's `deletes_files`, so each refuses at its run when
    /// that changed.
    pub async fn add_tasks(
        &self,
        changes: Vec<TaskChange>,
        by: String,
    ) -> Result<Vec<TaskAdded>, OperationError> {
        let now = date::timestamp(date::now_seconds());
        let mut accepted = Vec::new();
        let mut answers = Vec::new();
        for change in changes {
            let mut task = TaskRecord {
                id: TaskId::generate(),
                change: change.clone(),
                state: TaskState::Queued,
                by: by.clone(),
                queued_at: now.clone(),
                ended_at: None,
                reason: None,
                files: Vec::new(),
                deletes_files: None,
            };
            let planned = match &change {
                TaskChange::Profile {
                    title_id,
                    profile_id,
                } => self.plan_profile(title_id, profile_id).await,
                TaskChange::Move {
                    title_id,
                    media_path_id,
                } => self
                    .move_title(
                        title_id.clone(),
                        Some(media_path_id.clone()),
                        Commit::Plan,
                        None,
                        by.clone(),
                    )
                    .await
                    .and_then(|plan| match crate::moving::refusal_words(&plan.refused) {
                        Some(refused) => Err(OperationError::new(ErrorKind::Conflict, refused)),
                        None => {
                            task.files = plan.files;
                            Ok(())
                        }
                    }),
                TaskChange::Remove { title_id } => self
                    .remove_title(title_id.clone(), Commit::Plan, by.clone(), None)
                    .await
                    .map(|plan| task.deletes_files = Some(plan.deletes_files)),
            };
            answers.push(match planned {
                Ok(()) => {
                    let id = task.id.clone();
                    accepted.push(task);
                    TaskAdded {
                        task_id: Some(id),
                        refused: None,
                    }
                }
                Err(error) => TaskAdded {
                    task_id: None,
                    refused: Some(error.message),
                },
            });
        }
        if accepted.is_empty() {
            return Ok(answers);
        }
        self.inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                let run = waiting_run(&transaction)?.unwrap_or_else(|| accepted[0].id.clone());
                for task in &accepted {
                    insert(&transaction, &run, task)?;
                }
                transaction.commit()?;
                Ok(())
            })
            .await?;
        self.tasks_changed();
        Ok(answers)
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
                let mut task = read(&transaction, &id)?;
                if task.state != TaskState::Queued {
                    return Err(StoreError::Conflict(format!(
                        "task {id} is {}: only a queued one can be canceled",
                        task.state
                    )));
                }
                task.state = TaskState::Canceled;
                task.ended_at = Some(now);
                write(&transaction, &task)?;
                transaction.commit()?;
                Ok(())
            })
            .await?;
        self.tasks_changed();
        Ok(())
    }

    /// The newest run's Tasks, a page of them, with its counts.
    pub async fn list_tasks(
        &self,
        offset: Offset,
        limit: Limit,
    ) -> Result<TaskListOutput, OperationError> {
        Ok(self
            .inner
            .store
            .call(move |c| {
                let run = newest_run(c)?;
                let count = |state| {
                    let n = run.iter().filter(|task| task.state == state).count();
                    u32::try_from(n).unwrap_or(u32::MAX)
                };
                let served = |task: &TaskRecord| -> Result<Task, StoreError> {
                    Ok(Task {
                        id: task.id.clone(),
                        change: task.change.clone(),
                        name: want::title(c, task.change.title_id())?.name,
                        state: task.state,
                        queued_at: task.queued_at.clone(),
                        ended_at: task.ended_at.clone(),
                        reason: task.reason.clone(),
                    })
                };
                let running = run
                    .iter()
                    .find(|task| task.state == TaskState::Running)
                    .map(served)
                    .transpose()?;
                let items = run
                    .iter()
                    .skip(usize::try_from(offset.get()).unwrap_or(usize::MAX))
                    .take(usize::try_from(limit.get()).unwrap_or(0))
                    .map(served)
                    .collect::<Result<_, _>>()?;
                Ok(TaskListOutput {
                    queued: count(TaskState::Queued),
                    running,
                    done: count(TaskState::Done),
                    failed: count(TaskState::Failed),
                    canceled: count(TaskState::Canceled),
                    page: Page::new(items, u32::try_from(run.len()).unwrap_or(u32::MAX), offset),
                })
            })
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
            let now = date::timestamp(date::now_seconds());
            let id = task.id.clone();
            let ended = self
                .inner
                .store
                .call(move |c| {
                    let mut task = read(c, &id)?;
                    match outcome {
                        Ok(()) => task.state = TaskState::Done,
                        Err(reason) => {
                            task.state = TaskState::Failed;
                            task.reason = Some(reason);
                        }
                    }
                    task.ended_at = Some(now);
                    write(c, &task)
                })
                .await;
            if let Err(error) = ended {
                tracing::error!(%error, task = %task.id, "ending a Task");
                return;
            }
            self.tasks_changed();
        }
    }

    async fn run_task(&self, task: &TaskRecord) -> Result<(), String> {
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
                // A restart may have cut it short after the folder reached its new place.
                if self.title_in(title_id, media_path_id).await? {
                    return Ok(());
                }
                self.move_title(
                    title_id.clone(),
                    Some(media_path_id.clone()),
                    Commit::Apply,
                    Some(task.files.clone()),
                    by,
                )
                .await
                .map(drop)
            }
            TaskChange::Remove { title_id } => self
                .remove_title(title_id.clone(), Commit::Apply, by, task.deletes_files)
                .await
                .map(drop),
        };
        ran.map_err(|error| error.message)
    }

    async fn title_in(
        &self,
        title_id: &TitleId,
        media_path_id: &MediaPathId,
    ) -> Result<bool, String> {
        let id = title_id.clone();
        let placed = self
            .inner
            .store
            .call(move |c| want::media_paths_of_title(c, &id))
            .await
            .map_err(|error| error.to_string())?;
        Ok(placed.current.as_ref() == Some(media_path_id))
    }

    /// At start, after the moves a restart cut short are ended: a Task that was running is
    /// queued again. Each kind's run is safe to repeat: a Profile already set changes nothing,
    /// a removed Title stays removed, and a move whose folder reached its new place is done.
    pub async fn requeue_cut_short_tasks(&self) {
        let requeued = self
            .inner
            .store
            .call(|c| {
                let transaction = c.transaction()?;
                for mut task in newest_run(&transaction)? {
                    if task.state == TaskState::Running {
                        task.state = TaskState::Queued;
                        write(&transaction, &task)?;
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

    /// The Task worker, for the life of the process.
    pub(crate) async fn work_tasks(&self) {
        self.requeue_cut_short_tasks().await;
        loop {
            // Registered before the run, so a Task queued during it is not missed.
            let queued = self.inner.tasks.notified();
            self.run_tasks().await;
            queued.await;
        }
    }

    fn tasks_changed(&self) {
        self.inner.tasks.notify_one();
        self.inner.bus.nudge(Nudge::Task);
    }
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
        order: a Profile (as title_set), a move (title_move) or a removal (title_remove). Each \
        is planned now and refused as that operation would refuse it.";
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
        self.engine.list_tasks(input.offset, input.limit).await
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
