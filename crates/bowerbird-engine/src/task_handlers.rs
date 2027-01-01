//! The Task kinds, one handler each. The queue (task.rs) names no kind: it looks a
//! Task's handler up by its kind, and a Task whose kind has none is ignored. Each handler
//! quits by its own rule, a constant with its reason.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::id::{MediaFileId, MediaPathId, ProfileId, TaskId, TitleId};
use bowerbird_core::store::StoreError;
use bowerbird_core::{
    CallContext, ErrorKind, LoggedEvent, Nudge, Operation, OperationError, Part, Title, TokenScope,
    ToolClass,
};
use bowerbird_library::doctor;
use bowerbird_library::gauges;
use bowerbird_library::media_path_storage::unplaceable_of;
use bowerbird_library::{FileAt, LibraryScanInput, LibraryScanStarted, ReadCount};
use bowerbird_profiles::Profiles;
use bowerbird_wants::want::{self, Commit};
use bowerbird_wants::warning;
use futures::future::BoxFuture;
use rusqlite::Connection;
use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Map;
use tokio::time::Instant;

use crate::cleaning_up::{SEASON_CLEAN_UP, TITLE_CLEAN_UP};
use crate::engine::{Engine, search_now};
use crate::job;
use crate::library_search::TitlePreviewTask;
use crate::moving::move_tasks;
use crate::task::{self, OWN, QUEUED_ALREADY, TaskChange, TaskRecord};
use crate::webhook_task::WebhookSend;
use bowerbird_wants::cleanup::Unit;

/// Every kind's handler. A new kind is a handler and a line here.
pub(crate) static HANDLERS: &[&dyn TaskHandler] = &[
    &FileMove,
    &TitleSetProfile,
    &TitleSetLocked,
    &TitleDelete,
    &TitleCleanUp,
    &SeasonCleanUp,
    &FileReplace,
    &FileIgnore,
    &FileKeep,
    &TitleLookupTask,
    &TitleRefreshTask,
    &TitleSearchTask(TITLE_SEARCH),
    &TitleSearchTask(TITLE_SEARCH_MISSING),
    &TitlePreviewTask,
    &MediaPathScanTask,
    &WebhookSend,
];

/// What a kind's Tasks do with the Library's files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OnFiles {
    Nothing,
    /// Only reads them: scans of different Media paths run together, in places of their own.
    Scans,
    /// Moves or deletes them: one such Task runs at a time, and beside no scan.
    Changes,
}

/// Everything about one kind of Task.
pub(crate) trait TaskHandler: Send + Sync {
    /// `entity.action`, lower case, one dot.
    fn kind(&self) -> &'static str;

    /// The scope a Token needs to add or run one, besides that of `task_add` and `task_run`.
    fn scope(&self) -> TokenScope;

    /// Its change, `kind` included.
    fn schema(&self, generator: &mut SchemaGenerator) -> Schema;

    /// Work queued for every Title or Media path: at most one queued or running per Title or
    /// Media path, and run after every kind that is not.
    fn bulk(&self) -> bool {
        false
    }

    /// `task_add` takes it.
    fn added(&self) -> bool {
        !self.bulk()
    }

    /// It does nothing but search, so `task_add` takes it only with `search`.
    fn only_searches(&self) -> bool {
        false
    }

    /// Its run waits until no search of its Title runs: the Task says Searching meanwhile,
    /// and runs after the kinds that wait on none.
    fn searches(&self) -> bool {
        false
    }

    /// What it does with the Library's files.
    fn files(&self) -> OnFiles {
        OnFiles::Nothing
    }

    /// When added by `task_add`: refused, or its Tasks, each keeping what the plan read. A
    /// kind not `added` keeps the default: `add_tasks` refuses it before any plan.
    fn plan<'a>(
        &'a self,
        _: &'a Engine,
        _: &'a TaskChange,
        _: &'a str,
    ) -> BoxFuture<'a, Result<Vec<TaskRecord>, OperationError>> {
        Box::pin(async { Ok(Vec::new()) })
    }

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
pub(crate) fn read<T: DeserializeOwned>(change: &TaskChange) -> Result<T, String> {
    let mut fields = change.fields.clone();
    if let Some(title_id) = &change.title_id {
        fields.insert("title_id".into(), title_id.as_str().into());
    }
    serde_json::from_value(fields.into())
        .map_err(|error| format!("{} change: {error}", change.kind))
}

/// `T`'s schema, with `kind` the one word.
pub(crate) fn tagged<T: JsonSchema>(generator: &mut SchemaGenerator, kind: &str) -> Schema {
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

/// `work`, or `reason` once it has run `limit`.
async fn within(
    limit: Duration,
    reason: &str,
    work: impl Future<Output = Result<Option<String>, String>>,
) -> Result<Option<String>, String> {
    (tokio::time::timeout(limit, work).await).unwrap_or_else(|_| Err(reason.to_owned()))
}

/// How often a search's wait for its Trackers' turns is read.
const PACED_CHECK_EVERY: Duration = Duration::from_secs(60);

/// [`within`] for a change that searches: a minute spent on `paced`, waiting for a Tracker's
/// turn, is not counted, as a Tracker of few calls an hour is slow, not stuck.
pub(crate) async fn within_paced(
    limit: Duration,
    reason: &str,
    paced: impl Fn() -> bool,
    work: impl Future<Output = Result<Option<String>, String>>,
) -> Result<Option<String>, String> {
    let mut check = tokio::time::interval_at(Instant::now() + PACED_CHECK_EVERY, PACED_CHECK_EVERY);
    let mut spent = Duration::ZERO;
    tokio::pin!(work);
    loop {
        tokio::select! {
            ended = &mut work => return ended,
            _ = check.tick() => {
                if !paced() {
                    spent += PACED_CHECK_EVERY;
                }
                if spent >= limit {
                    return Err(reason.to_owned());
                }
            }
        }
    }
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

    fn scope(&self) -> TokenScope {
        TokenScope::Manage
    }

    fn files(&self) -> OnFiles {
        OnFiles::Changes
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
            // `add_tasks` reads the room for its whole list at once.
            let planned =
                (engine.plan_move_alone(&moving.title_id, Some(moving.media_path_id))).await?;
            if planned.output.folder.is_none() {
                let words = format!("{} has no files on disk", planned.output.title.name);
                return Err(OperationError::new(ErrorKind::InvalidInput, words)
                    .with_hint("title_move changes its media path"));
            }
            let (_, tasks) = move_tasks(planned, None, by)?;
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
                return Err("a move task without its file".into());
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

/// How long a Profile change may run, its search included. Its search's calls go one at a
/// time, each waiting its turn at the Tracker's limiter: one still running after an hour is
/// stuck, as in a worker round that never ends. The search itself goes on.
pub(crate) const SET_PROFILE_QUIT_AFTER: Duration = Duration::from_secs(60 * 60);

/// Why a Profile change quit.
pub(crate) const SET_PROFILE_QUIT: &str = "the profile change and its search did not end in 1 hr";

/// How often a Profile change reads whether its search has ended.
const SEARCH_CHECK_EVERY: Duration = Duration::from_secs(1);

/// Gives a Title another Profile, as `title_update` does.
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

    fn scope(&self) -> TokenScope {
        TokenScope::Request
    }

    fn searches(&self) -> bool {
        true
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
            listed_title(engine, &set.title_id).await?;
            let mut task = TaskRecord::new(change.clone(), by);
            task.searches = Some(
                engine
                    .profile_searches(&set.title_id, &set.profile_id)
                    .await?,
            );
            Ok(vec![task])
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
                locked: None,
            };
            let paced = || engine.inner.tracker_lines.paced(&set.title_id);
            let setting = set_and_wait(engine, set.title_id.clone(), change, task);
            within_paced(SET_PROFILE_QUIT_AFTER, SET_PROFILE_QUIT, paced, setting).await
        })
    }
}

/// [`Engine::set_title`]'s `change`, then waits while any search of the Title runs, one already running
/// included: so a run again after a restart starts nothing and waits for the cut-short run's.
async fn set_and_wait(
    engine: &Engine,
    title_id: TitleId,
    change: want::TitleChange,
    task: &TaskRecord,
) -> Result<Option<String>, String> {
    (engine.change_title(title_id.clone(), change, !task.unsearched, task.by.clone()))
        .await
        .map_err(|error| error.message)?;
    if task.unsearched {
        return Ok(None);
    }
    searched(engine, title_id).await
}

/// Waits while any search of the Title runs.
async fn searched(engine: &Engine, title_id: TitleId) -> Result<Option<String>, String> {
    // The bar reads Searching now, not at the next alive mark.
    engine.inner.bus.nudge(Nudge::Task);
    loop {
        let id = title_id.clone();
        let searching = (engine.inner.store.call(move |c| job::searching(c, &id)))
            .await
            .map_err(|error| error.to_string())?;
        if !searching {
            return Ok(None);
        }
        tokio::time::sleep(SEARCH_CHECK_EVERY).await;
    }
}

/// The Title a change names, refused when removed, as `title_update` refuses it.
async fn listed_title(engine: &Engine, title_id: &TitleId) -> Result<Title, OperationError> {
    let id = title_id.clone();
    let title = (engine.inner.store)
        .call(move |c| want::title(c, &id))
        .await?;
    if title.removed {
        return Err(OperationError::new(
            ErrorKind::Conflict,
            format!("{} is removed; title_create brings it back", title.name),
        ));
    }
    Ok(title)
}

/// How long a Locked change may run, the search unlocking starts included: as for a Profile
/// change, one still running after an hour is stuck.
pub(crate) const SET_LOCKED_QUIT_AFTER: Duration = Duration::from_secs(60 * 60);

/// Why a Locked change quit.
pub(crate) const SET_LOCKED_QUIT: &str = "the locked change and its search did not end in 1 hr";

/// Locks or unlocks a Title, as `title_update` does; unlocking searches for better files.
pub(crate) struct TitleSetLocked;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TitleSetLockedChange {
    title_id: TitleId,
    locked: bool,
}

impl TaskHandler for TitleSetLocked {
    fn kind(&self) -> &'static str {
        "title.set_locked"
    }

    fn scope(&self) -> TokenScope {
        TokenScope::Request
    }

    fn searches(&self) -> bool {
        true
    }

    fn schema(&self, generator: &mut SchemaGenerator) -> Schema {
        tagged::<TitleSetLockedChange>(generator, self.kind())
    }

    fn plan<'a>(
        &'a self,
        engine: &'a Engine,
        change: &'a TaskChange,
        by: &'a str,
    ) -> BoxFuture<'a, Result<Vec<TaskRecord>, OperationError>> {
        Box::pin(async move {
            let set: TitleSetLockedChange = read(change).map_err(invalid)?;
            listed_title(engine, &set.title_id).await?;
            let mut task = TaskRecord::new(change.clone(), by);
            task.searches = Some(engine.locked_searches(&set.title_id, set.locked).await?);
            task.hit_and_run = engine
                .locked_hit_and_runs(&set.title_id, set.locked)
                .await?;
            Ok(vec![task])
        })
    }

    fn run<'a>(
        &'a self,
        engine: &'a Engine,
        task: &'a TaskRecord,
    ) -> BoxFuture<'a, Result<Option<String>, String>> {
        Box::pin(async move {
            let set: TitleSetLockedChange = read(&task.change)?;
            let change = want::TitleChange {
                profile_id: None,
                locked: Some(set.locked),
            };
            let paced = || engine.inner.tracker_lines.paced(&set.title_id);
            let setting = set_and_wait(engine, set.title_id.clone(), change, task);
            within_paced(SET_LOCKED_QUIT_AFTER, SET_LOCKED_QUIT, paced, setting).await
        })
    }
}

/// How long a removal may run. Its deletes are a Title's files on one disk: one still running
/// after 10 minutes is stuck, as on a hung mount.
pub(crate) const REMOVE_QUIT_AFTER: Duration = Duration::from_secs(10 * 60);

/// Why a removal quit.
pub(crate) const REMOVE_QUIT: &str = "the removal did not end in 10 mins";

/// Removes a Title, as `title_delete` does, deleting files only as its plan said.
pub(crate) struct TitleDelete;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TitleRemoveChange {
    title_id: TitleId,
    /// The plan's, required to queue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[allow(dead_code, reason = "`add_tasks` compares it with the plan's")]
    deletes_files: Option<bool>,
}

impl TaskHandler for TitleDelete {
    fn kind(&self) -> &'static str {
        "title.remove"
    }

    fn scope(&self) -> TokenScope {
        TokenScope::Delete
    }

    fn files(&self) -> OnFiles {
        OnFiles::Changes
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
            task.hit_and_run = plan.hit_and_run;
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
            let removal = async {
                (engine.remove_title(removing.title_id, Commit::Apply, by, task.deletes_files))
                    .await
                    .map(|removal| (!removal.kept.is_empty()).then(|| not_deleted(&removal.kept)))
                    .map_err(|error| error.message)
            };
            within(REMOVE_QUIT_AFTER, REMOVE_QUIT, removal).await
        })
    }
}

/// What a Task says of the files that stay on disk, each with why.
pub(crate) fn not_deleted(stayed: &[String]) -> String {
    format!("not deleted: {}", stayed.join(", "))
}

/// Why a cleanup quit.
const CLEAN_UP_QUIT: &str = "the cleanup did not end in 10 mins";

/// Deletes a film approved for cleanup, or a show's episodes of no season. Only Bowerbird
/// queues it.
struct TitleCleanUp;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TitleCleanUpChange {
    title_id: TitleId,
}

impl TaskHandler for TitleCleanUp {
    fn kind(&self) -> &'static str {
        TITLE_CLEAN_UP
    }

    fn scope(&self) -> TokenScope {
        TokenScope::Delete
    }

    fn files(&self) -> OnFiles {
        OnFiles::Changes
    }

    fn added(&self) -> bool {
        false
    }

    fn schema(&self, generator: &mut SchemaGenerator) -> Schema {
        tagged::<TitleCleanUpChange>(generator, self.kind())
    }

    fn run<'a>(
        &'a self,
        engine: &'a Engine,
        task: &'a TaskRecord,
    ) -> BoxFuture<'a, Result<Option<String>, String>> {
        Box::pin(async move {
            let TitleCleanUpChange { title_id } = read(&task.change)?;
            let unit = Unit {
                title_id,
                season: None,
            };
            within(REMOVE_QUIT_AFTER, CLEAN_UP_QUIT, engine.clean_up_unit(unit)).await
        })
    }
}

/// Deletes a season approved for cleanup. Only Bowerbird queues it.
struct SeasonCleanUp;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SeasonCleanUpChange {
    title_id: TitleId,
    season: u32,
}

impl TaskHandler for SeasonCleanUp {
    fn kind(&self) -> &'static str {
        SEASON_CLEAN_UP
    }

    fn scope(&self) -> TokenScope {
        TokenScope::Delete
    }

    fn files(&self) -> OnFiles {
        OnFiles::Changes
    }

    fn added(&self) -> bool {
        false
    }

    fn schema(&self, generator: &mut SchemaGenerator) -> Schema {
        tagged::<SeasonCleanUpChange>(generator, self.kind())
    }

    fn run<'a>(
        &'a self,
        engine: &'a Engine,
        task: &'a TaskRecord,
    ) -> BoxFuture<'a, Result<Option<String>, String>> {
        Box::pin(async move {
            let SeasonCleanUpChange { title_id, season } = read(&task.change)?;
            let unit = Unit {
                title_id,
                season: Some(season),
            };
            within(REMOVE_QUIT_AFTER, CLEAN_UP_QUIT, engine.clean_up_unit(unit)).await
        })
    }
}

/// How long a Replace may run, its search included: as for a Profile change, one still running
/// after an hour is stuck.
pub(crate) const REPLACE_QUIT_AFTER: Duration = Duration::from_secs(60 * 60);

/// Why a Replace quit.
pub(crate) const REPLACE_QUIT: &str = "the Replace and its search did not end in 1 hr";

/// Library Doctor's Replace: the held file holds nothing until a new one replaces it,
/// its Parts are wanted again and searched for now, by a person's hand, so Locked and the
/// upgrade margin do not stop it. The file stays until a new one passes every check.
pub(crate) struct FileReplace;

// Names the file alone; its plan stores the file's Title. Its id is a plain string in the
// schema, and these are `//` comments, not doc ones: `tools/list` is near its budget.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FileReplaceChange {
    #[serde(default)]
    #[schemars(skip)]
    #[allow(
        dead_code,
        reason = "stored by the plan for the queue's title counts; read hands it back"
    )]
    title_id: Option<TitleId>,
    #[schemars(with = "String")]
    media_file_id: MediaFileId,
}

impl TaskHandler for FileReplace {
    fn kind(&self) -> &'static str {
        "file.replace"
    }

    fn scope(&self) -> TokenScope {
        TokenScope::Request
    }

    fn searches(&self) -> bool {
        true
    }

    fn schema(&self, generator: &mut SchemaGenerator) -> Schema {
        tagged::<FileReplaceChange>(generator, self.kind())
    }

    fn plan<'a>(
        &'a self,
        engine: &'a Engine,
        change: &'a TaskChange,
        by: &'a str,
    ) -> BoxFuture<'a, Result<Vec<TaskRecord>, OperationError>> {
        Box::pin(async move {
            let replacing: FileReplaceChange = read(change).map_err(invalid)?;
            let mut task = held_file(engine, change, &replacing.media_file_id, by).await?;
            task.searches = Some(replace_searches(engine, replacing.media_file_id, by).await?);
            Ok(vec![task])
        })
    }

    fn run<'a>(
        &'a self,
        engine: &'a Engine,
        task: &'a TaskRecord,
    ) -> BoxFuture<'a, Result<Option<String>, String>> {
        Box::pin(async move {
            let replacing: FileReplaceChange = read(&task.change)?;
            let work = async {
                let title_id = replace(engine, replacing.media_file_id, task)
                    .await
                    .map_err(|error| error.message)?;
                if task.unsearched {
                    return Ok(None);
                }
                match engine.not_searched(&title_id).await {
                    Ok(Some(why)) => {
                        (engine.owe_title(&title_id, why).await)
                            .map_err(|error| error.to_string())?;
                        Ok(Some(why.to_string()))
                    }
                    Ok(None) => {
                        (engine.search_title(title_id.clone()).await)
                            .map_err(|error| error.message)?;
                        searched(engine, title_id).await
                    }
                    Err(error) => Err(error.to_string()),
                }
            };
            let title_id = task.change.title_id.as_ref();
            let paced = || title_id.is_some_and(|id| engine.inner.tracker_lines.paced(id));
            within_paced(REPLACE_QUIT_AFTER, REPLACE_QUIT, paced, work).await
        })
    }
}

/// How many searches [`FileReplace`] starts: it searches the whole Title once the file's Parts
/// are wanted again. Nothing is written.
async fn replace_searches(
    engine: &Engine,
    media_file_id: MediaFileId,
    by: &str,
) -> Result<u32, OperationError> {
    let inner = &engine.inner;
    let unplaceable_of = unplaceable_of(inner.library_config.clone(), inner.mode);
    let (by, profiles) = (by.to_owned(), inner.plugins.profiles.clone());
    let (title_id, searches) = (inner.store)
        .call(move |c| {
            // Dropping the transaction rolls it back.
            let transaction = c.transaction()?;
            let (title_id, _, _) = want_again(
                &transaction,
                &profiles,
                &unplaceable_of,
                &media_file_id,
                &by,
            )?;
            job::forget_picks(&transaction, &title_id, None)?;
            let title = want::title(&transaction, &title_id)?;
            let searches = search_now(&transaction, &profiles, &title)?.len();
            Ok((title_id, searches))
        })
        .await?;
    if (engine.not_searched(&title_id).await?).is_some_and(|why| !why.waits()) {
        return Ok(0);
    }
    Ok(u32::try_from(searches).unwrap_or(u32::MAX))
}

/// The Title of the file, its Parts wanted again, and what that logged.
fn want_again(
    connection: &Connection,
    profiles: &Profiles,
    unplaceable_of: &want::UnplaceableOf,
    media_file_id: &MediaFileId,
    by: &str,
) -> Result<(TitleId, Vec<Part>, Vec<LoggedEvent>), StoreError> {
    let (title_id, rows) = doctor::held_file(connection, media_file_id)?;
    doctor::ask_replace(connection, &rows)?;
    let title = want::title(connection, &title_id)?;
    let parts = (rows.iter())
        .map(|row| want::part(connection, &row.part_id))
        .collect::<Result<Vec<_>, _>>()?;
    let asked = warning::Asked {
        profile_id: None,
        fallback: profiles.default_profile(),
        by,
    };
    let (_, logged) = warning::want_parts_again(connection, &title, &parts, asked, unplaceable_of)?;
    Ok((title_id, parts, logged))
}

/// The file's Parts wanted again under the Title's Profile, else the default one, the file
/// marked as asked to Replace; safe to run again. A Task that searches nothing leaves them to
/// the Feeds.
async fn replace(
    engine: &Engine,
    media_file_id: MediaFileId,
    task: &TaskRecord,
) -> Result<TitleId, OperationError> {
    let inner = &engine.inner;
    let unplaceable_of = unplaceable_of(inner.library_config.clone(), inner.mode);
    let (by, unsearched) = (task.by.clone(), task.unsearched);
    let profiles = inner.plugins.profiles.clone();
    let (title_id, logged) = (inner.store)
        .call(move |c| {
            let transaction = c.transaction()?;
            let (title_id, parts, logged) = want_again(
                &transaction,
                &profiles,
                &unplaceable_of,
                &media_file_id,
                &by,
            )?;
            if unsearched {
                want::found_missing(&transaction, parts.iter().map(|part| &part.id))?;
            }
            transaction.commit()?;
            Ok((title_id, logged))
        })
        .await?;
    for event in logged {
        inner.bus.publish(event);
    }
    Ok(title_id)
}

/// Library Doctor's Ignore, or Unignore with `ignored` false: the file's findings are
/// set aside, stored, until it changes on disk.
pub(crate) struct FileIgnore;

// As `FileReplaceChange`.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FileIgnoreChange {
    #[serde(default)]
    #[schemars(skip)]
    #[allow(
        dead_code,
        reason = "stored by the plan for the queue's title counts; read hands it back"
    )]
    title_id: Option<TitleId>,
    #[schemars(with = "String")]
    media_file_id: MediaFileId,
    ignored: bool,
}

impl TaskHandler for FileIgnore {
    fn kind(&self) -> &'static str {
        "file.ignore"
    }

    fn scope(&self) -> TokenScope {
        TokenScope::Request
    }

    fn schema(&self, generator: &mut SchemaGenerator) -> Schema {
        tagged::<FileIgnoreChange>(generator, self.kind())
    }

    fn plan<'a>(
        &'a self,
        engine: &'a Engine,
        change: &'a TaskChange,
        by: &'a str,
    ) -> BoxFuture<'a, Result<Vec<TaskRecord>, OperationError>> {
        Box::pin(async move {
            let ignoring: FileIgnoreChange = read(change).map_err(invalid)?;
            Ok(vec![
                held_file(engine, change, &ignoring.media_file_id, by).await?,
            ])
        })
    }

    /// One write: no quit rule.
    fn run<'a>(
        &'a self,
        engine: &'a Engine,
        task: &'a TaskRecord,
    ) -> BoxFuture<'a, Result<Option<String>, String>> {
        Box::pin(async move {
            let ignoring: FileIgnoreChange = read(&task.change)?;
            (engine.inner.store)
                .call(move |c| {
                    let (_, rows) = doctor::held_file(c, &ignoring.media_file_id)?;
                    doctor::set_ignored(c, &rows, ignoring.ignored)
                })
                .await
                .map_err(|error| error.to_string())?;
            Ok(None)
        })
    }
}

/// Library Doctor's Keep this: one of two files for one film or episode stays, the
/// others leave the Library, deleted only as its plan said ([`Engine::keep_file`]).
pub(crate) struct FileKeep;

// As `FileReplaceChange`: the plan stores the kept file's Title.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FileKeepChange {
    #[serde(default)]
    #[schemars(skip)]
    #[allow(
        dead_code,
        reason = "stored by the plan for the queue's title counts; read hands it back"
    )]
    title_id: Option<TitleId>,
    keep: FileAt,
    drop: Vec<FileAt>,
    /// The plan's, required to queue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[allow(dead_code, reason = "`add_tasks` compares it with the plan's")]
    deletes_files: Option<bool>,
}

impl TaskHandler for FileKeep {
    fn kind(&self) -> &'static str {
        "file.keep"
    }

    fn scope(&self) -> TokenScope {
        TokenScope::Delete
    }

    fn files(&self) -> OnFiles {
        OnFiles::Changes
    }

    fn schema(&self, generator: &mut SchemaGenerator) -> Schema {
        tagged::<FileKeepChange>(generator, self.kind())
    }

    fn plan<'a>(
        &'a self,
        engine: &'a Engine,
        change: &'a TaskChange,
        by: &'a str,
    ) -> BoxFuture<'a, Result<Vec<TaskRecord>, OperationError>> {
        Box::pin(async move {
            let keeping: FileKeepChange = read(change).map_err(invalid)?;
            let title_id = engine
                .keep_file(
                    keeping.keep,
                    keeping.drop,
                    Commit::Plan,
                    by.to_owned(),
                    None,
                )
                .await?;
            let change = TaskChange {
                title_id: Some(title_id),
                ..change.clone()
            };
            let mut task = TaskRecord::new(change, by);
            task.deletes_files = Some(engine.inner.storage.get().delete_files_of_removed_titles);
            Ok(vec![task])
        })
    }

    /// One transaction: no quit rule.
    fn run<'a>(
        &'a self,
        engine: &'a Engine,
        task: &'a TaskRecord,
    ) -> BoxFuture<'a, Result<Option<String>, String>> {
        Box::pin(async move {
            let keeping: FileKeepChange = read(&task.change)?;
            (engine.keep_file(
                keeping.keep,
                keeping.drop,
                Commit::Apply,
                task.by.clone(),
                task.deletes_files,
            ))
            .await
            .map(|_| None)
            .map_err(|error| error.message)
        })
    }
}

/// The change's Task, naming the file's Title; refused when the file is gone or its Title
/// removed.
async fn held_file(
    engine: &Engine,
    change: &TaskChange,
    media_file_id: &MediaFileId,
    by: &str,
) -> Result<TaskRecord, OperationError> {
    let id = media_file_id.clone();
    let (title_id, _) = (engine.inner.store)
        .call(move |c| doctor::held_file(c, &id))
        .await?;
    listed_title(engine, &title_id).await?;
    let change = TaskChange {
        title_id: Some(title_id),
        ..change.clone()
    };
    Ok(TaskRecord::new(change, by))
}

pub(crate) const TITLE_LOOKUP: &str = "title.lookup";

/// The first look-up of a Title not matched yet ([`crate::first_lookup`]). A miss queues it again
/// for its next try. One in the background runs at its own pace
/// ([`Engine::work_background_at`]). Its quit rule is [`TitleRefreshTask`]'s.
pub(crate) struct TitleLookupTask;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[allow(dead_code, reason = "only its schema is read")]
struct TitleLookupChange {
    title_id: TitleId,
}

impl TaskHandler for TitleLookupTask {
    fn kind(&self) -> &'static str {
        TITLE_LOOKUP
    }

    fn scope(&self) -> TokenScope {
        TokenScope::Request
    }

    fn schema(&self, generator: &mut SchemaGenerator) -> Schema {
        tagged::<TitleLookupChange>(generator, self.kind())
    }

    /// Before the other bulk kinds, and never in every place ([`Kinds::group`], [`Busy`]).
    fn bulk(&self) -> bool {
        true
    }

    fn run<'a>(
        &'a self,
        engine: &'a Engine,
        task: &'a TaskRecord,
    ) -> BoxFuture<'a, Result<Option<String>, String>> {
        Box::pin(async move {
            let again = match engine.look_up_first(task, engine.now()).await {
                Ok(kept) => return Ok(kept),
                Err(again) => again,
            };
            let id = task.id.clone();
            (engine.inner.store)
                .call(move |c| task::put_off(c, &id, again.until, again.why, again.failures))
                .await
                .map(|()| None)
                .map_err(|error| error.to_string())
        })
    }
}

pub(crate) const TITLE_REFRESH: &str = "title.refresh";

/// A `title.refresh` of the `metadata_refresh` run started at `since`.
pub(crate) fn background_refresh(title_id: TitleId, since: i64) -> TaskRecord {
    let change = TaskChange {
        kind: TITLE_REFRESH.into(),
        title_id: Some(title_id),
        fields: Map::new(),
    };
    TaskRecord {
        queued_at: bowerbird_core::date::timestamp(since),
        background: true,
        ..TaskRecord::new(change, OWN)
    }
}

/// Looks one matched Title up again, reading the source's cache, as a refresh of every show
/// queues it. One in the background runs at its own pace instead
/// ([`Engine::work_background_at`]). Its quit rule is the HTTP client's per-call timeout
/// (`http.request_timeout`): a source that stops answering fails the call, so the lookup ends.
pub(crate) struct TitleRefreshTask;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TitleRefreshChange {
    title_id: TitleId,
}

impl TaskHandler for TitleRefreshTask {
    fn kind(&self) -> &'static str {
        TITLE_REFRESH
    }

    fn scope(&self) -> TokenScope {
        TokenScope::Request
    }

    fn schema(&self, generator: &mut SchemaGenerator) -> Schema {
        tagged::<TitleRefreshChange>(generator, self.kind())
    }

    fn bulk(&self) -> bool {
        true
    }

    fn run<'a>(
        &'a self,
        engine: &'a Engine,
        task: &'a TaskRecord,
    ) -> BoxFuture<'a, Result<Option<String>, String>> {
        Box::pin(async move {
            let refreshing: TitleRefreshChange = read(&task.change)?;
            let inner = &engine.inner;
            bowerbird_metadata::refresh_cached(
                inner.plugins.metadata_source.as_ref(),
                &inner.store,
                &inner.bus,
                refreshing.title_id,
            )
            .await
            .map(|_| None)
            .map_err(|error| error.message)
        })
    }
}

pub(crate) const TITLE_SEARCH: &str = "title.search";

/// One Title of the search of the Library (library_search.rs).
pub(crate) const TITLE_PREVIEW: &str = "title.preview";

/// How long one Title's search may run: as for a Profile change, one still running after an
/// hour is stuck.
pub(crate) const SEARCH_QUIT_AFTER: Duration = Duration::from_secs(60 * 60);

/// Why a Title's search quit.
pub(crate) const SEARCH_QUIT: &str = "the search did not end in 1 hr";

/// Searches one Title once, for what is missing and for better files, and waits for the
/// search: so the queue hands the Trackers one such Title at a time, behind a person's asks.
/// While its Trackers' limits take no search it is queued again and waits. As
/// [`TITLE_SEARCH_MISSING`], one search of the staggered search ([`crate::task::queue_missing`]).
pub(crate) struct TitleSearchTask(&'static str);

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TitleSearchChange {
    title_id: TitleId,
}

impl TaskHandler for TitleSearchTask {
    fn kind(&self) -> &'static str {
        self.0
    }

    fn scope(&self) -> TokenScope {
        TokenScope::Request
    }

    fn schema(&self, generator: &mut SchemaGenerator) -> Schema {
        tagged::<TitleSearchChange>(generator, self.kind())
    }

    fn bulk(&self) -> bool {
        true
    }

    fn added(&self) -> bool {
        true
    }

    fn only_searches(&self) -> bool {
        true
    }

    /// Refused where it would search nothing, so the person sees which Titles are left out.
    fn plan<'a>(
        &'a self,
        engine: &'a Engine,
        change: &'a TaskChange,
        by: &'a str,
    ) -> BoxFuture<'a, Result<Vec<TaskRecord>, OperationError>> {
        Box::pin(async move {
            let TitleSearchChange { title_id } = read(change).map_err(invalid)?;
            let (waiting, id) = (change.clone(), title_id.clone());
            let (queued, locked) = (engine.inner.store)
                .call(move |c| {
                    Ok((
                        task::kind_has_task(c, &waiting, false)?,
                        want::title(c, &id)?.locked,
                    ))
                })
                .await?;
            let refused = |why: &str| Err(OperationError::new(ErrorKind::Conflict, why));
            if queued {
                return refused(QUEUED_ALREADY);
            }
            if (engine.searched_once([title_id].into()).await?).is_empty() {
                return refused(if locked {
                    "Locked"
                } else {
                    "nothing to search"
                });
            }
            let mut task = TaskRecord::new(change.clone(), by);
            task.searches = Some(1);
            Ok(vec![task])
        })
    }

    fn searches(&self) -> bool {
        true
    }

    fn run<'a>(
        &'a self,
        engine: &'a Engine,
        task: &'a TaskRecord,
    ) -> BoxFuture<'a, Result<Option<String>, String>> {
        Box::pin(async move {
            let searching: TitleSearchChange = read(&task.change)?;
            // One put off long ago: a Title Locked or removed since asks for nothing.
            if task.not_before.is_some() && task.owed.is_empty() {
                let id = searching.title_id.clone();
                let title = (engine.inner.store.read(move |c| want::title(c, &id)).await)
                    .map_err(|error| error.to_string())?;
                if title.locked || title.removed {
                    return Ok(None);
                }
            }
            let paced = || engine.inner.tracker_lines.paced(&searching.title_id);
            let search = async {
                (engine.search_queued(&task.id, &searching.title_id, &task.owed))
                    .await
                    .map_err(|error| error.message)?;
                searched(engine, searching.title_id.clone()).await
            };
            within_paced(SEARCH_QUIT_AFTER, SEARCH_QUIT, paced, search).await
        })
    }
}

pub(crate) fn search_change(title_id: TitleId) -> TaskChange {
    TaskChange {
        kind: TITLE_SEARCH.into(),
        title_id: Some(title_id),
        fields: Map::new(),
    }
}

pub(crate) const TITLE_SEARCH_MISSING: &str = "title.search_missing";

pub(crate) fn missing_change(title_id: TitleId) -> TaskChange {
    TaskChange {
        kind: TITLE_SEARCH_MISSING.into(),
        ..search_change(title_id)
    }
}

pub(crate) const MEDIA_PATH_SCAN: &str = "media_path.scan";

/// How long a scan may read no folder entry and no file header before it quits.
pub(crate) const SCAN_QUIET_AFTER: Duration = Duration::from_secs(10 * 60);

/// How often a scan's reads are counted.
const SCAN_CHECK_EVERY: Duration = Duration::from_secs(60);

/// Why a scan quit.
pub(crate) const SCAN_QUIET: &str = "the scan read nothing for 10 mins";

/// Scans one Media path, as `library_scan` does.
pub(crate) struct MediaPathScanTask;

/// Serialize too, only so the served schema reads the flags as left out when unset.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MediaPathScanChange {
    media_path_id: MediaPathId,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    confirm_gone: bool,
}

impl TaskHandler for MediaPathScanTask {
    fn kind(&self) -> &'static str {
        MEDIA_PATH_SCAN
    }

    fn scope(&self) -> TokenScope {
        TokenScope::Manage
    }

    fn files(&self) -> OnFiles {
        OnFiles::Scans
    }

    fn schema(&self, generator: &mut SchemaGenerator) -> Schema {
        tagged::<MediaPathScanChange>(generator, self.kind())
    }

    fn bulk(&self) -> bool {
        true
    }

    /// The scan's own refusal, such as a Media path not mounted, fails the Task.
    fn run<'a>(
        &'a self,
        engine: &'a Engine,
        task: &'a TaskRecord,
    ) -> BoxFuture<'a, Result<Option<String>, String>> {
        Box::pin(async move {
            let scanning: MediaPathScanChange = read(&task.change)?;
            let media_path_id = scanning.media_path_id.clone();
            let input = LibraryScanInput {
                media_path_id: Some(scanning.media_path_id),
                confirm_gone: scanning.confirm_gone,
                unscanned: false,
            };
            let by = (task.by != OWN).then(|| task.by.clone());
            // It searches for nothing: a file or Title it takes in waits for a Feed, and what it
            // finds missing too (BEHAVIORS 8.8).
            let reads = ReadCount::default();
            engine.remove_placing_leftovers(Some(&media_path_id)).await;
            let scan = engine.library_scan().counting(&reads);
            match unless_quiet(&reads, scan.scan_by(input, by)).await {
                Some(Ok(_)) => {
                    // Downloads may wait for this Media path to be loaded.
                    engine.inner.wake.notify_one();
                    Ok(None)
                }
                // Removed while it waited or ran: nothing is left to scan.
                Some(Err(_)) if engine.media_path_removed(&media_path_id) => Ok(None),
                Some(Err(error)) => Err(error.message),
                None => Err(SCAN_QUIET.to_owned()),
            }
        })
    }
}

/// `scan`, unless it reads nothing for [`SCAN_QUIET_AFTER`] by its `reads`: then None, and `scan` is
/// dropped. What it adopted stays: a scan commits as it goes. Its walk runs on a blocking
/// thread and goes on after the drop; it only reads, so a later scan beside it is harmless.
async fn unless_quiet<T>(reads: &ReadCount, scan: impl Future<Output = T>) -> Option<T> {
    let mut check = tokio::time::interval_at(Instant::now() + SCAN_CHECK_EVERY, SCAN_CHECK_EVERY);
    let (mut read, mut read_at) = (reads.get(), Instant::now());
    tokio::pin!(scan);
    loop {
        tokio::select! {
            scanned = &mut scan => return Some(scanned),
            _ = check.tick() => {
                let now = reads.get();
                if now != read {
                    (read, read_at) = (now, Instant::now());
                } else if read_at.elapsed() >= SCAN_QUIET_AFTER {
                    return None;
                }
            }
        }
    }
}

impl Engine {
    /// Queues a `media_path.scan` Task for the Media path `input` names, or for each in order:
    /// `library_scan` and its Schedule. One whose scan waits already is left out. The Media
    /// paths queued.
    pub async fn queue_scans(
        &self,
        input: LibraryScanInput,
        by: &str,
    ) -> Result<Vec<MediaPathId>, OperationError> {
        let since = input.unscanned.then_some(i64::MIN);
        self.queue_scans_unless(input, by, since).await
    }

    /// [`Engine::queue_scans`], leaving out a Media path where a scan ended at `since` (Unix
    /// seconds) or later.
    async fn queue_scans_unless(
        &self,
        input: LibraryScanInput,
        by: &str,
        since: Option<i64>,
    ) -> Result<Vec<MediaPathId>, OperationError> {
        let scan = self.library_scan();
        let media_paths = scan.media_paths(input.media_path_id.as_ref())?;
        if input.media_path_id.is_none() {
            scan.close_gone_media_paths().await;
        }
        let tasks: Vec<TaskRecord> = (media_paths.iter())
            .map(|media_path_id| {
                let mut fields =
                    Map::from_iter([("media_path_id".into(), media_path_id.as_str().into())]);
                if input.confirm_gone {
                    fields.insert("confirm_gone".into(), true.into());
                }
                let change = TaskChange {
                    kind: MEDIA_PATH_SCAN.into(),
                    title_id: None,
                    fields,
                };
                TaskRecord::new(change, by)
            })
            .collect();
        let library = self.inner.library_config.library();
        // Asked as they are queued: a scan ending in between is either still a Task or ended here.
        let ended = move |c: &Connection, task: &TaskRecord| match (&library, since) {
            (Some(library), Some(since)) => {
                let ended = gauges::scanned_since(c, library, since)?;
                Ok((task.change.media_path_id())
                    .is_some_and(|id| ended.contains(&MediaPathId::new(id))))
            }
            _ => Ok(false),
        };
        let queued = self.queue_tasks_but(tasks.clone(), ended).await?;
        Ok(media_paths
            .into_iter()
            .zip(tasks)
            .filter(|(_, task)| queued.contains(&task.id))
            .map(|(media_path_id, _)| media_path_id)
            .collect())
    }

    pub(crate) fn media_path_removed(&self, media_path_id: &MediaPathId) -> bool {
        (self.inner.library_config.library())
            .is_some_and(|library| library.media_path(media_path_id).is_none())
    }

    /// Takes what the scans of Media paths since removed listed off the Import tab, closes their
    /// Warnings and cancels their waiting scans.
    pub(crate) async fn forget_removed_media_paths(&self) {
        self.library_scan().close_gone_media_paths().await;
        let kinds = self.kinds();
        let waiting = (self.inner.store)
            .call(move |c| task::waiting_tasks(c, &kinds, MEDIA_PATH_SCAN))
            .await;
        for scan in waiting.unwrap_or_default() {
            let gone = (scan.change.media_path_id())
                .is_some_and(|id| self.media_path_removed(&MediaPathId::new(id)));
            // One that started meanwhile ends by itself.
            if gone && let Err(error) = self.cancel_task(scan.id).await {
                tracing::debug!(%error, "a removed media path's scan was not canceled");
            }
        }
    }

    /// [`Engine::queue_scans`] for a Media path added or moved at `noticed`, unless setup's Scan
    /// step asked for its scan while it was probed and that one ended already.
    pub(crate) async fn queue_added_path_scan(
        &self,
        media_path_id: MediaPathId,
        noticed: i64,
    ) -> Result<(), OperationError> {
        let input = LibraryScanInput {
            media_path_id: Some(media_path_id),
            ..LibraryScanInput::default()
        };
        (self.queue_scans_unless(input, OWN, Some(noticed)).await).map(|_| ())
    }

    /// Queues a `title.refresh` Task for each of `title_ids`; one waiting already is left out.
    /// How many it queued.
    pub async fn queue_refreshes(
        &self,
        title_ids: Vec<TitleId>,
        by: &str,
    ) -> Result<u32, OperationError> {
        let tasks = (title_ids.into_iter())
            .map(|title_id| {
                let change = TaskChange {
                    kind: TITLE_REFRESH.into(),
                    title_id: Some(title_id),
                    fields: Map::new(),
                };
                TaskRecord::new(change, by)
            })
            .collect();
        let queued: Vec<TaskId> = self.queue_tasks(tasks).await?;
        Ok(u32::try_from(queued.len()).unwrap_or(u32::MAX))
    }

    /// Those of `title_ids` a `title.search` would search now, with none waiting.
    pub async fn searching_titles(
        &self,
        title_ids: Vec<TitleId>,
    ) -> Result<Vec<TitleId>, OperationError> {
        let searched = self.searched_once(title_ids.into_iter().collect()).await?;
        Ok((self.inner.store)
            .call(move |c| {
                let mut searching = Vec::new();
                for title_id in searched {
                    if !task::kind_has_task(c, &search_change(title_id.clone()), false)? {
                        searching.push(title_id);
                    }
                }
                Ok(searching)
            })
            .await?)
    }

    /// Queues a `title.search` Task for each of `title_ids`; one waiting already is left out.
    /// How many it queued.
    pub async fn queue_searches(
        &self,
        title_ids: Vec<TitleId>,
        by: &str,
    ) -> Result<u32, OperationError> {
        let tasks = (title_ids.into_iter())
            .map(|title_id| TaskRecord::new(search_change(title_id), by))
            .collect();
        let queued = self.queue_tasks(tasks).await?;
        Ok(u32::try_from(queued.len()).unwrap_or(u32::MAX))
    }

    /// What `title_refresh` without a `title_id` queues through.
    pub fn refresh_queue_of(&self) -> want::RefreshQueueOf {
        let engine = self.clone();
        Arc::new(move |title_ids, by| {
            let engine = engine.clone();
            Box::pin(async move { engine.queue_refreshes(title_ids, &by).await })
        })
    }
}

/// `library_scan`: a `media_path.scan` Task per Media path.
pub struct LibraryScanOp {
    pub(crate) engine: Engine,
}

impl Operation for LibraryScanOp {
    const NAME: &'static str = "library_scan";
    const DESCRIPTION: &'static str = "Adopt the films and episodes in the library's media \
        paths: match each file to a title (creating one if none matches) and mark its parts \
        available. Never changes or renames files on disk. Safe to rerun; a removed title's \
        files are never taken in again. A file missing everywhere is marked gone and raises a \
        file_gone warning. A Media path not loaded (its folder missing or unreadable, or none of \
        its files there) is refused, the last unless confirm_gone is set; one that overlaps \
        another or Bowerbird's own folders always is. A scan_refused warning stays open until a \
        scan succeeds. Queues a task per media path not waiting; refused when all wait. \
        media_path_list has each result, library_unmatched and warning_list what it found.";
    const CLASS: ToolClass = ToolClass::Download;
    type Input = LibraryScanInput;
    type Output = LibraryScanStarted;

    async fn call(
        &self,
        context: CallContext,
        input: LibraryScanInput,
    ) -> Result<LibraryScanStarted, OperationError> {
        let started_at = bowerbird_core::date::timestamp(bowerbird_core::date::now_seconds());
        let by = context.caller.to_string();
        let configured = (self.engine.library_scan()).media_paths(input.media_path_id.as_ref())?;
        let unscanned = input.unscanned;
        let media_paths = self.engine.queue_scans(input, &by).await?;
        if media_paths.is_empty() && !configured.is_empty() && !unscanned {
            return Err(
                OperationError::new(ErrorKind::Conflict, QUEUED_ALREADY).with_hint(
                    "a waiting scan keeps its own confirm_gone; call again once \
                     media_path_list shows its last_scan",
                ),
            );
        }
        Ok(LibraryScanStarted {
            started_at,
            media_paths,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Work that never ends, under `limit` and `reason`: how long until it quits, and why.
    async fn quits(limit: Duration, reason: &str) -> (Result<Option<String>, String>, Duration) {
        let start = Instant::now();
        let stuck = within_paced(limit, reason, || false, std::future::pending());
        let ran = (tokio::time::timeout(Duration::from_secs(60 * 60 + 1), stuck))
            .await
            .expect("it quit on its own");
        (ran, start.elapsed())
    }

    /// Each says so when it quits. A stuck store call cannot stand in for the
    /// work here: a paused clock does not move while a blocking thread runs.
    #[tokio::test(start_paused = true)]
    async fn a_profile_change_quits_after_an_hour_and_a_removal_after_10_minutes() {
        let quit = quits(SET_PROFILE_QUIT_AFTER, SET_PROFILE_QUIT).await;
        let reason = "the profile change and its search did not end in 1 hr";
        assert_eq!(quit, (Err(reason.into()), Duration::from_secs(3600)));
        let quit = quits(REMOVE_QUIT_AFTER, REMOVE_QUIT).await;
        let reason = "the removal did not end in 10 mins";
        assert_eq!(quit, (Err(reason.into()), Duration::from_secs(600)));
    }

    /// Two hours in a Tracker's line are not counted, so the search quits an hour after
    /// them.
    #[tokio::test(start_paused = true)]
    async fn an_hour_waiting_for_a_trackers_turn_is_not_stuck() {
        let start = Instant::now();
        let paced = || start.elapsed() <= Duration::from_secs(2 * 60 * 60);
        let stuck = std::future::pending();
        let quit = within_paced(SEARCH_QUIT_AFTER, SEARCH_QUIT, paced, stuck).await;
        assert_eq!(quit, Err(SEARCH_QUIT.into()));
        assert_eq!(start.elapsed(), Duration::from_secs(3 * 60 * 60));
    }
}
