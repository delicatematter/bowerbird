//! The Task kinds, one handler each (#2697). The queue (task.rs) names no kind: it looks a
//! Task's handler up by its kind, and a Task whose kind has none is ignored.

use bowerbird_core::id::{MediaPathId, ProfileId, TitleId};
use bowerbird_core::{ErrorKind, OperationError};
use bowerbird_wants::want::{self, Commit};
use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::engine::Engine;
use crate::task::{TaskChange, TaskRecord};

pub(crate) type BoxFuture<'a, T> = std::pin::Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Every kind's handler. A new kind is a handler and a line here.
pub(crate) static HANDLERS: &[&dyn TaskHandler] = &[&FileMove, &TitleSetProfile, &TitleRemove];

/// Everything about one kind of Task.
pub(crate) trait TaskHandler: Send + Sync {
    /// `entity.action`, lower case, one dot.
    fn kind(&self) -> &'static str;

    /// The change `task_add` takes, `kind` included.
    fn schema(&self, generator: &mut SchemaGenerator) -> Schema;

    /// When added: refused, or its Tasks, each keeping what the plan read.
    fn plan<'a>(
        &'a self,
        engine: &'a Engine,
        change: &'a TaskChange,
        by: &'a str,
    ) -> BoxFuture<'a, Result<Vec<TaskRecord>, OperationError>>;

    /// Done with what it kept, or failed with why. Only this ends the Task: the queue waits
    /// however long it takes, so the handler decides when to quit. A restart runs a Task it
    /// cut short again, so a run must be safe to repeat.
    fn run<'a>(
        &'a self,
        engine: &'a Engine,
        task: &'a TaskRecord,
    ) -> BoxFuture<'a, Result<Option<String>, String>>;
}

/// The change as its kind's own type, which holds no `kind`.
fn read<T: DeserializeOwned>(change: &TaskChange) -> Result<T, String> {
    let mut fields = change.fields.clone();
    fields.insert("title_id".into(), change.title_id.as_str().into());
    serde_json::from_value(fields.into())
        .map_err(|error| format!("{} change: {error}", change.kind))
}

/// `T`'s schema, with `kind` the one word.
fn tagged<T: JsonSchema>(generator: &mut SchemaGenerator, kind: &str) -> Schema {
    let mut schema = T::json_schema(generator);
    if let Some(properties) = (schema.ensure_object().entry("properties"))
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()
    {
        properties.insert("kind".into(), serde_json::json!({"const": kind}));
    }
    if let Some(required) = (schema.ensure_object().entry("required"))
        .or_insert_with(|| serde_json::json!([]))
        .as_array_mut()
    {
        required.insert(0, "kind".into());
    }
    schema
}

fn invalid(reason: String) -> OperationError {
    OperationError::new(ErrorKind::InvalidInput, reason)
}

pub(crate) const FILE_MOVE: &str = "file.move";

/// One file of a Title to another Media path (moving.rs).
pub(crate) struct FileMove;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FileMoveChange {
    title_id: TitleId,
    media_path_id: MediaPathId,
}

impl TaskHandler for FileMove {
    fn kind(&self) -> &'static str {
        FILE_MOVE
    }

    fn schema(&self, generator: &mut SchemaGenerator) -> Schema {
        tagged::<FileMoveChange>(generator, self.kind())
    }

    /// A Task per file of the move's plan.
    fn plan<'a>(
        &'a self,
        engine: &'a Engine,
        change: &'a TaskChange,
        by: &'a str,
    ) -> BoxFuture<'a, Result<Vec<TaskRecord>, OperationError>> {
        Box::pin(async move {
            let moving: FileMoveChange = read(change).map_err(invalid)?;
            let (_, tasks) =
                (engine.move_tasks(&moving.title_id, &moving.media_path_id, None, by)).await?;
            Ok(tasks)
        })
    }

    fn run<'a>(
        &'a self,
        engine: &'a Engine,
        task: &'a TaskRecord,
    ) -> BoxFuture<'a, Result<Option<String>, String>> {
        Box::pin(async move {
            let moving: FileMoveChange = read(&task.change)?;
            let Some(file) = &task.file else {
                return Err("a move Task without its file".into());
            };
            (engine.move_file(
                &task.id,
                &moving.title_id,
                &moving.media_path_id,
                file,
                &task.by,
            ))
            .await
        })
    }
}

/// Gives a Title another Profile, as `title_set` does.
pub(crate) struct TitleSetProfile;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TitleSetProfileChange {
    title_id: TitleId,
    profile_id: ProfileId,
}

impl TaskHandler for TitleSetProfile {
    fn kind(&self) -> &'static str {
        "title.set_profile"
    }

    fn schema(&self, generator: &mut SchemaGenerator) -> Schema {
        tagged::<TitleSetProfileChange>(generator, self.kind())
    }

    fn plan<'a>(
        &'a self,
        engine: &'a Engine,
        change: &'a TaskChange,
        by: &'a str,
    ) -> BoxFuture<'a, Result<Vec<TaskRecord>, OperationError>> {
        Box::pin(async move {
            let set: TitleSetProfileChange = read(change).map_err(invalid)?;
            bowerbird_wants::check_profile(&engine.inner.plugins.profiles, &set.profile_id)?;
            let id = set.title_id.clone();
            let title = engine
                .inner
                .store
                .call(move |c| want::title(c, &id))
                .await?;
            if title.removed {
                return Err(OperationError::new(
                    ErrorKind::Conflict,
                    format!("{} is removed; want_add brings it back", title.name),
                ));
            }
            Ok(vec![TaskRecord::new(change.clone(), by)])
        })
    }

    fn run<'a>(
        &'a self,
        engine: &'a Engine,
        task: &'a TaskRecord,
    ) -> BoxFuture<'a, Result<Option<String>, String>> {
        Box::pin(async move {
            let set: TitleSetProfileChange = read(&task.change)?;
            let change = want::TitleChange {
                profile_id: Some(set.profile_id),
                never_upgrade: None,
            };
            (engine.set_title(set.title_id, change, task.by.clone()))
                .await
                .map(|_| None)
                .map_err(|error| error.message)
        })
    }
}

/// Removes a Title, as `title_remove` does, deleting files only as its plan said.
pub(crate) struct TitleRemove;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TitleRemoveChange {
    title_id: TitleId,
}

impl TaskHandler for TitleRemove {
    fn kind(&self) -> &'static str {
        "title.remove"
    }

    fn schema(&self, generator: &mut SchemaGenerator) -> Schema {
        tagged::<TitleRemoveChange>(generator, self.kind())
    }

    fn plan<'a>(
        &'a self,
        engine: &'a Engine,
        change: &'a TaskChange,
        by: &'a str,
    ) -> BoxFuture<'a, Result<Vec<TaskRecord>, OperationError>> {
        Box::pin(async move {
            let removing: TitleRemoveChange = read(change).map_err(invalid)?;
            let plan =
                (engine.remove_title(removing.title_id, Commit::Plan, by.to_owned(), None)).await?;
            let mut task = TaskRecord::new(change.clone(), by);
            task.deletes_files = Some(plan.deletes_files);
            Ok(vec![task])
        })
    }

    fn run<'a>(
        &'a self,
        engine: &'a Engine,
        task: &'a TaskRecord,
    ) -> BoxFuture<'a, Result<Option<String>, String>> {
        Box::pin(async move {
            let removing: TitleRemoveChange = read(&task.change)?;
            let by = task.by.clone();
            (engine.remove_title(removing.title_id, Commit::Apply, by, task.deletes_files))
                .await
                .map(|_| None)
                .map_err(|error| error.message)
        })
    }
}
