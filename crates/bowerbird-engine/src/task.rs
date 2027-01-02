//! Tasks: bulk work, stored and run in the order queued, a bulk kind's after every
//! other kind's, up to [`PLACES`] at once, with up to [`SCANS`] scans beside them. Work on files
//! is one Task per file: a move of a Title is a Task for each of its files. A change runs through
//! its single-title operation's rules, so it is refused, and behaves in Shadow, as that operation
//! does. Why tasks are not Jobs: docs/architecture/tasks.md.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::future::Future;
use std::sync::PoisonError;
use std::time::Duration;

use bowerbird_core::id::{JobId, MediaPathId, PartId, TaskId, TitleId, TrackerId};
use bowerbird_core::store::{StoreError, record};
use bowerbird_core::want::{AttemptOutcome, NotSearched, SearchWait};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, LibraryPath, Limit, Nudge, Offset, Operation, OperationError,
    Page, PartState, Span, TokenScope, ToolClass, date, text_enum,
};
use bowerbird_http::redact_names;
use bowerbird_library::{Identity, Version, in_flight};
use bowerbird_titles::want;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tokio::task::{JoinError, JoinSet};

use crate::engine::{Engine, deletes_as_planned};
use crate::feed;
use crate::job;
use crate::last_search;
use crate::moving::MoveMethod;
use crate::task_handlers::{
    HANDLERS, MEDIA_PATH_SCAN, OnFiles, TITLE_LOOKUP, TITLE_PREVIEW, TITLE_REFRESH, TITLE_SEARCH,
    TITLE_SEARCH_MISSING, TaskHandler, missing_change, search_change,
};
use crate::webhook_task::{self, WEBHOOK_SEND};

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

/// A Task still queued this long after it could start is deleted.
const QUEUED_AT_MOST: i64 = 7 * 24 * 60 * 60;

/// How often the old Tasks are deleted.
const PRUNE_EVERY: Duration = Duration::from_secs(60 * 60);

/// The longest the worker sleeps before it reads again what the queued searches wait for.
const WAKE_EVERY: Duration = Duration::from_secs(60);

/// How many Tasks run at once.
const PLACES: usize = 4;
/// Tasks that search take at most these places, so one is always free for a move, a removal,
/// a lock or a first look-up. First look-ups take at most these too.
const SEARCHING_PLACES: usize = PLACES - 1;
/// How many scans run at once. They take none of the [`PLACES`].
const SCANS: usize = 8;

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
    /// None for work on a Media path, and for a webhook.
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

/// A change `task_add` takes ([`TaskHandler::added`]).
#[derive(Debug, Clone, Deserialize)]
#[serde(transparent)]
pub struct AddedChange(pub TaskChange);

impl JsonSchema for AddedChange {
    fn schema_name() -> Cow<'static, str> {
        "AddedChange".into()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        let kinds: Vec<Value> = (HANDLERS.iter())
            .filter(|handler| handler.added())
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
    /// See [`Version::modified`].
    pub modified: i64,
    pub method: MoveMethod,
}

impl TaskFile {
    /// Whether the file is as it was when queued. A restart can give its disk another device
    /// number, so that is not compared.
    pub(crate) fn is(&self, now: &Version) -> bool {
        let identity = self.identity.on_disk_of(&now.identity);
        let was = Version {
            identity,
            ..self.version()
        };
        was.matches(now)
    }

    /// The file as it was when queued.
    pub(crate) fn version(&self) -> Version {
        Version {
            identity: self.identity,
            bytes: self.bytes,
            modified: self.modified,
        }
    }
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
    /// When it last started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<String>,
    /// Why it failed, or what a done one kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The file it works on; at most one queued or running Task has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<TaskFile>,
    /// A removal's or a keep's plan's `deletes_files`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deletes_files: Option<bool>,
    /// The searches its plan counted: `task_add` answers it, and a Task of a kind that
    /// searches with none planned is no searching Task ([`Busy`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub searches: Option<u32>,
    /// What its plan says before it stops a Download: only `task_add` answers it.
    #[serde(skip)]
    pub hit_and_run: Vec<String>,
    /// A keep's plan's `stops_download`: only `task_add` answers it.
    #[serde(skip)]
    pub stops_download: bool,
    /// Its change starts no search: the person who queued it switched that off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unsearched: bool,
    /// A `title.search` whose Trackers take no search now: it is queued, and starts no
    /// sooner. Read again as their limits end ([`Engine::wake_searches`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waits: Option<TaskWait>,
    /// RFC 3339, UTC: the worker takes it no sooner. None: at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_before: Option<String>,
    /// Asked to run now: it is taken before the rest ([`first_asked`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub run_now: bool,
    /// The searches it makes: a `title.search_missing`'s one, or what a `title.search`'s
    /// Trackers' limits held back; empty, its whole Title once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owed: Vec<OwedSearch>,
    /// Bowerbird's own upkeep, which no page shows. Only for a Task queued in bulk that nobody
    /// asked for by itself, that changes nothing a person owns, and whose failure needs nobody
    /// (docs/architecture/tasks.md). Such Tasks are runs of their own, so a run a page counts
    /// never holds one ([`newest_run`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub background: bool,
    /// Of a `title.refresh` in the background and a `title.lookup`: such a Task is queued again.
    #[serde(default, skip_serializing_if = "Failures::none")]
    pub failures: Failures,
}

/// The runs of a Task that failed, by what its next wait grows with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Failures {
    /// In a row, by a fault that ends without the Title changing.
    pub faults: u32,
    /// Answers that the source does not know the Title.
    pub not_known: u32,
    /// Of a `webhook.send` alone: its first try, Unix seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<i64>,
}

impl Failures {
    fn none(&self) -> bool {
        *self == Self::default()
    }
}

/// Why a queued task waits, and until when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TaskWait {
    pub why: NotSearched,
    /// RFC 3339, UTC.
    pub until: String,
}

impl From<SearchWait> for TaskWait {
    fn from(wait: SearchWait) -> Self {
        Self {
            why: wait.why,
            until: date::timestamp(wait.until),
        }
    }
}

/// A search its Trackers' limits held back, or that a Tracker gave no answer to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct OwedSearch {
    pub part_ids: Vec<PartId>,
    /// Those still to ask; empty, every one used for the Title.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trackers: Vec<TrackerId>,
    /// The Job that judged what the other Trackers answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_id: Option<JobId>,
    /// As `JobRecord::followed_only`, of the Job held back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub followed_only: bool,
    /// As `JobRecord::fills_only`, of the Job held back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fills_only: bool,
    /// A staggered search: a Part no longer missing is left out.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub missing_only: bool,
    /// When it was queued or held back, Unix seconds: a later search answers for it.
    pub since: i64,
}

impl OwedSearch {
    pub(crate) fn whole(part_ids: Vec<PartId>) -> Self {
        Self {
            part_ids,
            trackers: Vec::new(),
            job_id: None,
            followed_only: false,
            fills_only: false,
            missing_only: false,
            since: date::now_seconds(),
        }
    }

    /// What of it no other search answered since, such as a Schedule's at the same reset.
    pub(crate) fn left(&self, connection: &Connection) -> Result<Option<Self>, StoreError> {
        let mut left = self.clone();
        if self.missing_only {
            left.part_ids.clear();
            for id in &self.part_ids {
                if want::part(connection, id)?.state == PartState::Missing {
                    left.part_ids.push(id.clone());
                }
            }
            if left.part_ids.is_empty() {
                return Ok(None);
            }
        }
        let mut answered = Vec::new();
        for part_id in &left.part_ids {
            answered.push(job::answered_since(connection, part_id, self.since)?);
        }
        if self.trackers.is_empty() {
            let mut answered = answered.iter();
            (left.part_ids).retain(|_| answered.next().is_some_and(HashSet::is_empty));
            return Ok((!left.part_ids.is_empty()).then_some(left));
        }
        (left.trackers).retain(|tracker| !answered.iter().all(|by| by.contains(tracker)));
        Ok((!left.trackers.is_empty()).then_some(left))
    }
}

/// An [`OwedSearch`] and the first of its Trackers' waits to end.
#[derive(Debug)]
pub(crate) struct Owed {
    pub search: OwedSearch,
    pub wait: SearchWait,
}

impl TaskRecord {
    pub(crate) fn new(change: TaskChange, by: &str) -> Self {
        Self {
            id: TaskId::generate(),
            change,
            state: TaskState::Queued,
            by: by.to_owned(),
            queued_at: date::timestamp(date::now_seconds()),
            started_at: None,
            ended_at: None,
            reason: None,
            file: None,
            deletes_files: None,
            searches: None,
            hit_and_run: Vec::new(),
            stops_download: false,
            unsearched: false,
            waits: None,
            not_before: None,
            run_now: false,
            owed: Vec::new(),
            background: false,
            failures: Failures::default(),
        }
    }
}

/// A task as `task_list` serves it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Task {
    pub id: TaskId,
    pub change: TaskChange,
    /// Its title's name, or the id of its media path or automation.
    pub name: String,
    /// A move's file.
    pub file: Option<LibraryPath>,
    pub state: TaskState,
    pub queued_at: String,
    /// When it last started.
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
    /// Why it failed, or what a done one kept.
    pub reason: Option<String>,
    /// Running, and waiting until no search of its title runs.
    pub searching: bool,
    /// Queued until its trackers take a search again.
    pub waits: Option<TaskWait>,
    /// RFC 3339, UTC: it starts no sooner.
    pub not_before: Option<String>,
    /// Of a queued `title.lookup`: what its last run came to, which it waits out.
    pub look_up: Option<AttemptOutcome>,
    /// `task_run` asked: it starts before the rest.
    pub run_now: bool,
    /// Bowerbird's own upkeep: no page shows it.
    pub background: bool,
}

/// One change of a `task_add`, in the order given.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct TaskAdded {
    /// Its tasks, one per file for a move; empty when refused.
    pub task_ids: Vec<TaskId>,
    /// Why it was refused, as its single-title operation says it.
    pub refused: Option<String>,
    /// A profile change's searches, as its plan counts them now.
    pub searches: Option<u32>,
    /// A removal's or a keep's: whether it deletes files. Queuing it takes this back.
    pub deletes_files: Option<bool>,
    /// To tell the person first: a tracker likely counts a download this stops a hit and run.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hit_and_run: Vec<String>,
    /// A keep's: it stops a running download that would replace the kept file.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub stops_download: bool,
}

/// A title's tasks in the newest run; canceled ones left out, and a failed one queued again.
/// While `next` is set, `tasks` and `done` count its kind alone, and none that ended before
/// those still open were queued: a row says `Move 1 / 3` beside a search put off for days.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct TitleTasks {
    pub title_id: TitleId,
    pub tasks: u32,
    pub done: u32,
    pub failed: u32,
    /// The last failed one's reason.
    pub reason: Option<String>,
    /// The change of its running task, else of the first queued one, those put off last, so a
    /// row names what waits: `Unlock`.
    pub next: Option<TaskChange>,
}

/// `tasks` as they are queued. Refused when one may delete and `change` carries no plan's
/// `deletes_files`, or another than now. The Task holds the value, so its change drops it.
fn deleting_as_planned(
    change: &TaskChange,
    mut tasks: Vec<TaskRecord>,
) -> Result<Vec<TaskRecord>, OperationError> {
    const SHOWN: &str = "deletes_files";
    let shown = change.fields.get(SHOWN).and_then(Value::as_bool);
    for task in &mut tasks {
        if let Some(deletes) = task.deletes_files {
            deletes_as_planned(shown, deletes, "plan again")?;
            task.change.fields.remove(SHOWN);
        }
    }
    Ok(tasks)
}

/// What a Task of a Title works on: a later one on the same is the first one queued again.
fn works_on(task: &TaskRecord) -> (String, String) {
    let on = match &task.file {
        Some(file) => file.path.as_str().to_owned(),
        // `file.replace` and the like name their file among their fields.
        None if task.change.kind.starts_with("file.") => {
            Value::Object(task.change.fields.clone()).to_string()
        }
        None => String::new(),
    };
    (task.change.kind.clone(), on)
}

/// Fills in what a Title's stored counts lack while one of its Tasks waits, runs or failed.
fn count_open(
    connection: &Connection,
    kinds: &Kinds,
    run: &TaskId,
    title: &mut TitleTasks,
    now: i64,
) -> Result<(), StoreError> {
    let mut statement = connection.prepare(&format!(
        "SELECT id, body FROM task WHERE run = ?1 AND json_extract(body, '$.change.title_id') = ?2
             AND json_extract(body, '$.state') <> 'canceled' AND {} ORDER BY id",
        handled(3)
    ))?;
    let asked = params![run.as_str(), title.title_id.as_str(), kinds.handled];
    let mut tasks: Vec<TaskRecord> = decoded(statement.query_map(asked, pair)?)?;
    let queued_again: HashSet<TaskId> = {
        let mut later = HashSet::new();
        (tasks.iter().rev())
            .filter(|task| !later.insert(works_on(task)) && task.state == TaskState::Failed)
            .map(|task| task.id.clone())
            .collect()
    };
    tasks.retain(|task| !queued_again.contains(&task.id));
    let number = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let failed = |task: &&TaskRecord| task.state == TaskState::Failed;
    title.failed = number(tasks.iter().filter(failed).count());
    title.reason = (tasks.iter().rfind(failed)).and_then(|task| task.reason.clone());
    let put_off = |task: &TaskRecord| {
        (task.not_before.as_deref().and_then(date::seconds)).is_some_and(|at| at > now)
    };
    title.next = (tasks.iter())
        .filter(|task| matches!(task.state, TaskState::Queued | TaskState::Running))
        .min_by_key(|task| (task.state != TaskState::Running, put_off(task)))
        .map(|task| task.change.clone());
    if let Some(next) = &title.next {
        tasks.retain(|task| task.change.kind == next.kind);
        // RFC 3339 in UTC sorts as text. A run lasts as long as its last search is put off.
        let since = (tasks.iter())
            .filter(|task| matches!(task.state, TaskState::Queued | TaskState::Running))
            .map(|task| task.queued_at.clone())
            .min();
        tasks.retain(|task| task.state != TaskState::Done || task.ended_at >= since);
    }
    title.tasks = number(tasks.len());
    title.done = number((tasks.iter().filter(|task| task.state == TaskState::Done)).count());
    Ok(())
}

/// The kinds that have a handler, as a JSON array for SQL's `json_each`. Every read of Tasks
/// takes only these: a row of any other kind is never read, so never fails a decode. `ahead`
/// are those not bulk, which run first ([`next_queued`]).
#[derive(Debug, Clone)]
pub(crate) struct Kinds {
    handled: String,
    ahead: Vec<&'static str>,
    bulk: Vec<&'static str>,
    /// Those whose run waits on a search of its Title; they run after the other `ahead`.
    searching: Vec<&'static str>,
    /// Those that move or delete the Library's files.
    changing: Vec<&'static str>,
    /// Those that scan them.
    scanning: Vec<&'static str>,
}

impl Kinds {
    fn of(handlers: &[&'static dyn TaskHandler]) -> Self {
        let handlers = handlers.iter();
        let kinds: Vec<&str> = handlers.clone().map(|handler| handler.kind()).collect();
        Self {
            handled: Value::from(kinds).to_string(),
            ahead: (handlers.clone().filter(|handler| !handler.bulk()))
                .map(|handler| handler.kind())
                .collect(),
            bulk: (handlers.clone().filter(|handler| handler.bulk()))
                .map(|handler| handler.kind())
                .collect(),
            searching: (handlers.clone().filter(|handler| handler.searches()))
                .map(|handler| handler.kind())
                .collect(),
            changing: (handlers.clone())
                .filter(|handler| handler.files() == OnFiles::Changes)
                .map(|handler| handler.kind())
                .collect(),
            scanning: (handlers.filter(|handler| handler.files() == OnFiles::Scans))
                .map(|handler| handler.kind())
                .collect(),
        }
    }

    /// The order kinds are taken in: 0 not bulk and waiting on no search, 1 not bulk and
    /// waiting on one, 2 first look-ups, 3 the other bulk kinds.
    fn group(&self, kind: &str) -> u8 {
        match (self.ahead.contains(&kind), self.searching.contains(&kind)) {
            (true, false) => 0,
            (true, true) => 1,
            (false, _) if kind == TITLE_LOOKUP => 2,
            (false, _) => 3,
        }
    }

    /// Whether `task` is a searching Task: of a kind that searches, unless its plan counted
    /// no search.
    fn is_searching(&self, task: &TaskRecord) -> bool {
        self.searching.contains(&task.change.kind.as_str()) && task.searches != Some(0)
    }

    fn is_changing(&self, task: &TaskRecord) -> bool {
        self.changing.contains(&task.change.kind.as_str())
    }

    fn is_scan(&self, task: &TaskRecord) -> bool {
        self.scanning.contains(&task.change.kind.as_str())
    }
}

/// What the running Tasks hold: their Titles, the file lane and whether every searching
/// place is taken.
struct Busy {
    titles: BTreeSet<TitleId>,
    /// Every one of [`PLACES`] is taken.
    full: bool,
    /// A Task moves or deletes files.
    changing: bool,
    /// How many scans run, each of another Media path (`kind_has_task`).
    scans: usize,
    /// First look-ups and searches take every searching place, so no search starts.
    searching: bool,
    /// First look-ups alone do, so none starts: searches never hold one back.
    looking: bool,
}

impl Busy {
    fn of(kinds: &Kinds, running: &[TaskRecord]) -> Self {
        let looking = (running.iter())
            .filter(|task| task.change.kind == TITLE_LOOKUP)
            .count();
        let searching = (running.iter())
            .filter(|task| kinds.is_searching(task))
            .count();
        Self {
            titles: (running.iter())
                .filter_map(|task| task.change.title_id.clone())
                .collect(),
            full: (running.iter())
                .filter(|task| !kinds.is_scan(task) && task.change.kind != WEBHOOK_SEND)
                .count()
                >= PLACES,
            changing: running.iter().any(|task| kinds.is_changing(task)),
            scans: running.iter().filter(|task| kinds.is_scan(task)).count(),
            searching: looking + searching >= SEARCHING_PLACES,
            looking: looking >= SEARCHING_PLACES,
        }
    }

    fn lets(&self, task: &TaskRecord) -> bool {
        !(task.change.title_id.as_ref()).is_some_and(|id| self.titles.contains(id))
    }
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

/// Queues `tasks`, all in the background or none, in this order, in the waiting run or a new
/// one, leaving out each whose file has a queued or running Task, and each of a bulk kind whose
/// Title or Media path has one of that kind. The ids queued.
pub(crate) fn queue(
    connection: &mut Connection,
    kinds: &Kinds,
    tasks: &[TaskRecord],
) -> Result<Vec<TaskId>, StoreError> {
    let transaction = connection.transaction()?;
    let queued = queue_in(&transaction, kinds, tasks)?;
    transaction.commit()?;
    Ok(queued)
}

/// [`queue`] in the caller's transaction.
pub(crate) fn queue_in(
    transaction: &Connection,
    kinds: &Kinds,
    tasks: &[TaskRecord],
) -> Result<Vec<TaskId>, StoreError> {
    let mut queued = Vec::new();
    let background = tasks.first().is_some_and(|task| task.background);
    let mut run = waiting_run_of(transaction, kinds, background)?;
    for task in tasks {
        let change = &task.change;
        let waiting = match (&task.file, &change.title_id) {
            (Some(file), Some(title_id)) => file_has_task(transaction, kinds, title_id, file)?,
            _ if kinds.ahead.contains(&change.kind.as_str()) => false,
            _ => kind_has_task(transaction, change, background)?,
        };
        if waiting {
            continue;
        }
        let run = run.get_or_insert_with(|| task.id.clone());
        insert(transaction, run, task)?;
        queued.push(task.id.clone());
    }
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

/// A `task` row whose `not_before` is still to come: RFC 3339 in UTC sorts as text.
const PUT_OFF: &str =
    "coalesce(json_extract(body, '$.not_before') > strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), 0)";

/// Whether a queued or running Task of `change`'s kind works on its Title or Media path. One
/// put off to a later time does not count: the change asks for now. Tasks in the background and
/// the others do not count for each other.
pub(crate) fn kind_has_task(
    connection: &Connection,
    change: &TaskChange,
    background: bool,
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
                     AND NOT (json_extract(body, '$.state') = 'queued' AND {PUT_OFF})
                     AND coalesce(json_extract(body, '$.background'), 0) = ?3
                 LIMIT 1"
            ),
            params![key, change.kind, background],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// Writes `task` in its new state, counting the change. Once a move's Task ended, a scan reads
/// what is at its destination again.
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
    if task.ended_at.is_some() && task.file.is_some() {
        in_flight::forget(connection, task.id.as_str())?;
    }
    Ok(())
}

fn cancel(
    connection: &Connection,
    run: &TaskId,
    mut task: TaskRecord,
    now: &str,
) -> Result<(), StoreError> {
    let from = task.state;
    task.state = TaskState::Canceled;
    // It said why the Task waited.
    task.reason = None;
    task.ended_at = Some(now.to_owned());
    set_state(connection, run, &task, from)
}

/// Cancels the Task, queued or running.
pub(crate) fn cancel_open(connection: &Connection, id: &TaskId) -> Result<(), StoreError> {
    let (run, task) = read(connection, id)?;
    if !matches!(task.state, TaskState::Queued | TaskState::Running) {
        return Ok(());
    }
    let now = date::timestamp(date::now_seconds());
    cancel(connection, &run, task, &now)
}

pub(crate) fn write(connection: &Connection, task: &TaskRecord) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE task SET body = ?2 WHERE id = ?1",
        params![task.id.as_str(), record::encode(task)?],
    )?;
    Ok(())
}

/// Of the `background` runs or of the others: the run with a Task that waits, else the newest,
/// and whether one waits. A new run starts only once none waits, but a run's id is its first Task's, made while it was planned: one queued and
/// ended meanwhile has a larger id than the run that waits. Ids sort by creation, so the newest
/// run's id is the largest. A run whose first Task has no handler another build made, and is
/// ignored whole.
fn newest_run(
    connection: &Connection,
    kinds: &Kinds,
    background: bool,
) -> Result<Option<(TaskId, bool)>, StoreError> {
    for waits in ["queued + running > 0", "true"] {
        let run = connection
            .query_row(
                &format!(
                    "SELECT task_counts.id, queued + running > 0 FROM task_counts
                     JOIN task ON task.id = task_counts.id WHERE {waits} AND {}
                         AND coalesce(json_extract(body, '$.background'), 0) = ?2
                     ORDER BY task_counts.id DESC LIMIT 1",
                    handled(1)
                ),
                params![kinds.handled, background],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if run.is_some() {
            return Ok(run);
        }
    }
    Ok(None)
}

fn waiting_run(connection: &Connection, kinds: &Kinds) -> Result<Option<TaskId>, StoreError> {
    waiting_run_of(connection, kinds, false)
}

fn waiting_run_of(
    connection: &Connection,
    kinds: &Kinds,
    background: bool,
) -> Result<Option<TaskId>, StoreError> {
    let newest = newest_run(connection, kinds, background)?;
    Ok(newest.and_then(|(run, waiting)| waiting.then_some(run)))
}

/// The Titles of the background `title.refresh` Tasks queued or running, each with when its last
/// was queued, Unix seconds.
pub(crate) fn refreshing_titles(
    connection: &Connection,
    kinds: &Kinds,
) -> Result<HashMap<TitleId, i64>, StoreError> {
    let Some(run) = waiting_run_of(connection, kinds, true)? else {
        return Ok(HashMap::new());
    };
    let mut statement = connection.prepare(
        "SELECT json_extract(body, '$.change.title_id'), json_extract(body, '$.queued_at')
         FROM task WHERE run = ?1 AND json_extract(body, '$.state') IN ('queued', 'running')
             AND json_extract(body, '$.change.kind') = ?2 ORDER BY id",
    )?;
    let titles = statement.query_map([run.as_str(), TITLE_REFRESH], |row| {
        Ok((row.get(0)?, row.get::<_, String>(1)?))
    })?;
    let mut queued = HashMap::new();
    for title in titles {
        let (title_id, at) = title?;
        queued.insert(title_id, date::seconds(&at).unwrap_or_default());
    }
    Ok(queued)
}

/// Cancels the background `title.refresh` Tasks put off to a later time.
pub(crate) fn cancel_put_off(connection: &Connection, kinds: &Kinds) -> Result<(), StoreError> {
    let Some(run) = waiting_run_of(connection, kinds, true)? else {
        return Ok(());
    };
    let now = date::timestamp(date::now_seconds());
    for task in in_state(connection, kinds, &run, TaskState::Queued, i64::MAX)? {
        if task.not_before.is_some() && task.change.kind == TITLE_REFRESH {
            cancel(connection, &run, task, &now)?;
        }
    }
    Ok(())
}

/// The next Tasks of `takes`, `background` or not, that may start at `now`, at most `limit` with
/// those `at_work`, now running, for a worker other than the Task worker: one asked to run now,
/// then first look-ups, each in the order queued, then those put off. They hold no place and no
/// Title. One worker runs a kind and names the ones it still runs `at_work`, so any other running
/// one is left over from an end that could not be stored, and runs again.
pub(crate) fn take_apart(
    connection: &mut Connection,
    kinds: &Kinds,
    background: bool,
    takes: &[&str],
    at_work: &[TaskId],
    limit: usize,
    now: i64,
) -> Result<Vec<TaskRecord>, StoreError> {
    let transaction = connection.transaction()?;
    let Some(run) = waiting_run_of(&transaction, kinds, background)? else {
        return Ok(Vec::new());
    };
    let at = date::timestamp(now);
    let mut tasks = {
        let mut statement = transaction.prepare(
            "SELECT id, body FROM task WHERE run = ?1
                 AND json_extract(body, '$.state') IN ('queued', 'running')
                 AND json_extract(body, '$.change.kind') IN (SELECT value FROM json_each(?2))
                 AND coalesce(json_extract(body, '$.not_before'), '') <= ?3
                 AND id NOT IN (SELECT value FROM json_each(?6))
             ORDER BY coalesce(json_extract(body, '$.run_now'), 0) DESC,
                 json_extract(body, '$.change.kind') = ?4 DESC,
                 coalesce(json_extract(body, '$.not_before'), ''), id LIMIT ?5",
        )?;
        let takes = serde_json::json!(takes).to_string();
        let free = u32::try_from(limit.saturating_sub(at_work.len())).unwrap_or(u32::MAX);
        let at_work = serde_json::json!(at_work).to_string();
        let asked = params![run, takes, at, TITLE_LOOKUP, free, at_work];
        decoded(statement.query_map(asked, pair)?)?
    };
    for task in &mut tasks {
        let from = task.state;
        task.state = TaskState::Running;
        task.started_at = Some(at.clone());
        set_state(&transaction, &run, task, from)?;
    }
    transaction.commit()?;
    Ok(tasks)
}

/// The running Task is queued again and starts no sooner than `until`, Unix seconds:
/// it `failed` with these `failures` so far, or was held back.
pub(crate) fn put_off(
    connection: &mut Connection,
    id: &TaskId,
    until: i64,
    failed: Option<String>,
    failures: Failures,
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    let (run, mut task) = read(&transaction, id)?;
    // Queued already when a start put it back meanwhile.
    let from = task.state;
    task.failures = failures;
    if failed.is_some() {
        task.reason = failed;
    }
    task.state = TaskState::Queued;
    task.run_now = false;
    task.not_before = Some(date::timestamp(until));
    set_state(&transaction, &run, &task, from)?;
    transaction.commit()?;
    Ok(())
}

/// The put-off Tasks of `id`'s run, kind and Automation may start at once, in the order queued.
pub(crate) fn wake_put_off(connection: &Connection, id: &TaskId) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE task SET body = json_remove(task.body, '$.not_before')
         FROM (SELECT run, body FROM task WHERE id = ?1) AS ended
         WHERE task.run = ended.run AND json_extract(task.body, '$.state') = 'queued'
             AND json_extract(task.body, '$.change.kind') = json_extract(ended.body, '$.change.kind')
             AND json_extract(task.body, '$.change.automation_id')
                 = json_extract(ended.body, '$.change.automation_id')
             AND json_extract(task.body, '$.not_before') IS NOT NULL",
        [id],
    )?;
    Ok(())
}

/// The queued Tasks of `kind` whose next try is `retried_for` or more after their first
/// ([`Failures::since`]). An overdue one is tried at `now`.
pub(crate) fn past_retrying(
    connection: &Connection,
    kinds: &Kinds,
    kind: &str,
    now: i64,
    retried_for: Span,
) -> Result<Vec<TaskRecord>, StoreError> {
    let Some(run) = waiting_run_of(connection, kinds, false)? else {
        return Ok(Vec::new());
    };
    let mut statement = connection.prepare(
        "SELECT id, body FROM task WHERE run = ?1
             AND json_extract(body, '$.state') = 'queued'
             AND json_extract(body, '$.change.kind') = ?2
             AND max(?3, coalesce(unixepoch(json_extract(body, '$.not_before')), 0))
                 - json_extract(body, '$.failures.since') >= ?4",
    )?;
    decoded(statement.query_map(params![run, kind, now, retried_for.as_i64()], pair)?)
}

/// Ends the open Task as failed, for the reason its last try gave.
pub(crate) fn give_up(connection: &Connection, id: &TaskId) -> Result<(), StoreError> {
    let (run, mut task) = read(connection, id)?;
    let from = task.state;
    task.state = TaskState::Failed;
    task.not_before = None;
    task.ended_at = Some(date::timestamp(date::now_seconds()));
    set_state(connection, &run, &task, from)
}

/// The queued and running Tasks of `kind`, in the background or not.
pub(crate) fn open_tasks(
    connection: &Connection,
    kinds: &Kinds,
    kind: &str,
) -> Result<Vec<TaskRecord>, StoreError> {
    let mut open = Vec::new();
    for background in [false, true] {
        if let Some(run) = waiting_run_of(connection, kinds, background)? {
            open.extend(open_in(connection, &run, kind)?);
        }
    }
    Ok(open)
}

/// The run's queued and running Tasks of `kind`.
fn open_in(
    connection: &Connection,
    run: &TaskId,
    kind: &str,
) -> Result<Vec<TaskRecord>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT id, body FROM task WHERE run = ?1
             AND json_extract(body, '$.state') IN ('queued', 'running')
             AND json_extract(body, '$.change.kind') = ?2",
    )?;
    decoded(statement.query_map(params![run.as_str(), kind], pair)?)
}

/// Whether a Task of one of `kinds` is queued or running.
pub(crate) fn has_open(connection: &Connection, kinds: &[&str]) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM task
             WHERE json_extract(body, '$.state') IN ('queued', 'running')
                 AND json_extract(body, '$.change.kind') IN (SELECT value FROM json_each(?1)))",
        [serde_json::to_string(kinds)?],
        |row| row.get(0),
    )?)
}

/// When the Title's last Task of `kind` was canceled, Unix seconds; None when it was not.
pub(crate) fn canceled_at(
    connection: &Connection,
    kind: &str,
    title_id: &TitleId,
) -> Result<Option<i64>, StoreError> {
    let last: Option<(String, Option<String>)> = connection
        .query_row(
            "SELECT json_extract(body, '$.state'), json_extract(body, '$.ended_at') FROM task
             WHERE json_extract(body, '$.change.title_id') = ?1
                 AND json_extract(body, '$.change.kind') = ?2
             ORDER BY id DESC LIMIT 1",
            [title_id.as_str(), kind],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(last
        .filter(|(state, _)| state == TaskState::Canceled.as_str())
        .and_then(|(_, at)| at.as_deref().and_then(date::seconds)))
}

/// Queues `task` in its waiting run or a new one.
pub(crate) fn queue_one(
    transaction: &Connection,
    kinds: &Kinds,
    task: &TaskRecord,
) -> Result<(), StoreError> {
    let run = waiting_run_of(transaction, kinds, task.background)?;
    insert(transaction, &run.unwrap_or_else(|| task.id.clone()), task)
}

/// Ends a queued Task with nothing left to do.
pub(crate) fn settle(
    transaction: &Connection,
    mut task: TaskRecord,
    now: i64,
) -> Result<(), StoreError> {
    let (run, _) = read(transaction, &task.id)?;
    task.state = TaskState::Done;
    task.ended_at = Some(date::timestamp(now));
    set_state(transaction, &run, &task, TaskState::Queued)
}

/// The Task, now running.
#[cfg(feature = "testing")]
pub(crate) fn start(
    connection: &mut Connection,
    id: &TaskId,
    now: i64,
) -> Result<TaskRecord, StoreError> {
    let transaction = connection.transaction()?;
    let (run, mut task) = read(&transaction, id)?;
    let from = task.state;
    task.state = TaskState::Running;
    task.started_at = Some(date::timestamp(now));
    set_state(&transaction, &run, &task, from)?;
    transaction.commit()?;
    Ok(task)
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

/// The run's oldest queued Task that may start, taking kinds that are not bulk and wait on
/// no search first, then those that wait on one, then first look-ups, then the other bulk kinds
/// ([`Kinds::group`]); each group in the order queued, an index walk per kind. A kind that changes files is not walked
/// while a Task on files runs, a scan while one changes them or [`SCANS`] run. While a scan runs
/// or every place is taken, a change that waits holds back every new scan, so scans never keep it
/// waiting in turn. While every place
/// is taken only scans are walked. A `webhook.send` never is: its own worker takes it. While every searching place is taken, a searching kind's walk
/// reads only Tasks planned with no search (index `task_searches`). A Task whose `not_before` is
/// after `now` is not read, and holds nothing. A Task passed over holds its Title, and so does an
/// earlier Task of the Title left unread, so a Title's Tasks start in the order taken. One
/// asked to run now goes before all of these ([`first_asked`]).
fn next_queued(
    connection: &Connection,
    kinds: &Kinds,
    run: &TaskId,
    busy: &mut Busy,
    now: i64,
) -> Result<Option<TaskRecord>, StoreError> {
    let now = date::timestamp(now);
    let scans_run = busy.scans > 0;
    let no_scan = busy.changing
        || busy.scans >= SCANS
        || ((scans_run || busy.full) && change_waits(connection, kinds, run, busy, &now)?);
    let (held, walking): (Vec<&str>, Vec<&str>) = (kinds.ahead.iter().chain(&kinds.bulk))
        .partition(|kind| {
            if **kind == WEBHOOK_SEND {
                true
            } else if kinds.scanning.contains(kind) {
                no_scan
            } else {
                busy.full
                    || (busy.looking && **kind == TITLE_LOOKUP)
                    || (kinds.changing.contains(kind) && (busy.changing || scans_run))
            }
        });
    if let Some(asked) = first_asked(connection, kinds, run, busy, &held, &now)? {
        return Ok(Some(asked));
    }
    let unsearched = |kind: &str| busy.searching && kinds.searching.contains(&kind);
    let unread: Vec<&str> = (held.iter().copied())
        .chain(walking.iter().copied().filter(|kind| unsearched(kind)))
        .collect();
    for group in 0..4 {
        let walked: Vec<&str> = (walking.iter().copied())
            .filter(|kind| kinds.group(kind) == group)
            .collect();
        let mut statements = Vec::new();
        for kind in &walked {
            statements.push(connection.prepare(if unsearched(kind) {
                "SELECT id, body FROM task WHERE run = ?1
                     AND json_extract(body, '$.state') = 'queued'
                     AND json_extract(body, '$.change.kind') = ?2
                     AND json_extract(body, '$.searches') = 0
                     AND json_extract(body, '$.waits') IS NULL
                     AND coalesce(json_extract(body, '$.not_before'), '') <= ?3 ORDER BY id"
            } else {
                "SELECT id, body FROM task WHERE run = ?1
                     AND json_extract(body, '$.state') = 'queued'
                     AND json_extract(body, '$.change.kind') = ?2
                     AND json_extract(body, '$.waits') IS NULL
                     AND coalesce(json_extract(body, '$.not_before'), '') <= ?3 ORDER BY id"
            })?);
        }
        let mut queues = Vec::new();
        for (statement, kind) in statements.iter_mut().zip(&walked) {
            queues.push(statement.query_map(params![run.as_str(), kind, now], pair)?);
        }
        let mut heads = Vec::new();
        for queue in &mut queues {
            heads.push(next_of(queue)?);
        }
        loop {
            let oldest = (heads.iter().enumerate())
                .filter_map(|(at, head)| head.as_ref().map(|task| (at, task.id.as_str())))
                .min_by(|a, b| a.1.cmp(b.1))
                .map(|(at, _)| at);
            let Some(at) = oldest else {
                break;
            };
            let next = next_of(&mut queues[at])?;
            let Some(task) = std::mem::replace(&mut heads[at], next) else {
                break;
            };
            if busy.lets(&task) && !waits_behind(connection, kinds, &unread, &task, &now)? {
                return Ok(Some(task));
            }
            busy.titles.extend(task.change.title_id);
        }
    }
    Ok(None)
}

/// The oldest Task asked to run now that the limits let start: they are those of every Task,
/// `held` the kinds they leave out. An earlier Task of its Title still goes first.
fn first_asked(
    connection: &Connection,
    kinds: &Kinds,
    run: &TaskId,
    busy: &Busy,
    held: &[&str],
    now: &str,
) -> Result<Option<TaskRecord>, StoreError> {
    let mut statement = connection.prepare(&format!(
        "SELECT id, body FROM task WHERE run = ?1 AND json_extract(body, '$.state') = 'queued'
             AND json_extract(body, '$.run_now') = 1 AND json_extract(body, '$.waits') IS NULL
             AND {} ORDER BY id",
        handled(2)
    ))?;
    let every: Vec<&str> = kinds.ahead.iter().chain(&kinds.bulk).copied().collect();
    let mut asked = statement.query_map(params![run.as_str(), kinds.handled], pair)?;
    while let Some(task) = next_of(&mut asked)? {
        if !held.contains(&task.change.kind.as_str())
            && !(busy.searching && kinds.is_searching(&task))
            && busy.lets(&task)
            && !waits_behind(connection, kinds, &every, &task, now)?
        {
            return Ok(Some(task));
        }
    }
    Ok(None)
}

/// Whether a Task that changes files waits only for the scans that run or for a place: queued, and
/// no Task of its Title runs.
fn change_waits(
    connection: &Connection,
    kinds: &Kinds,
    run: &TaskId,
    busy: &Busy,
    now: &str,
) -> Result<bool, StoreError> {
    let changing = serde_json::to_string(&kinds.changing)?;
    let titles = serde_json::to_string(&busy.titles)?;
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM task WHERE run = ?1
             AND json_extract(body, '$.state') = 'queued'
             AND json_extract(body, '$.change.kind') IN (SELECT value FROM json_each(?2))
             AND json_extract(body, '$.change.title_id') NOT IN (SELECT value FROM json_each(?3))
             AND coalesce(json_extract(body, '$.not_before'), '') <= ?4)",
        params![run.as_str(), changing, titles, now],
        |row| row.get(0),
    )?)
}

/// Whether a queued Task of `task`'s Title in an `unread` kind comes before it in the order
/// taken: in an earlier group, or in its group and queued earlier. One in the background holds
/// nothing. A walk of the Title's
/// Tasks, only while a kind is left unread.
fn waits_behind(
    connection: &Connection,
    kinds: &Kinds,
    unread: &[&str],
    task: &TaskRecord,
    now: &str,
) -> Result<bool, StoreError> {
    let group = kinds.group(&task.change.kind);
    let before: Vec<&str> = (unread.iter().copied())
        .filter(|kind| kinds.group(kind) <= group)
        .collect();
    let Some(title_id) = task.change.title_id.as_ref().filter(|_| !before.is_empty()) else {
        return Ok(false);
    };
    let mut statement = connection.prepare(
        "SELECT id, json_extract(body, '$.change.kind') FROM task
         WHERE json_extract(body, '$.change.title_id') = ?1
             AND json_extract(body, '$.state') = 'queued'
             AND json_extract(body, '$.background') IS NULL
             AND json_extract(body, '$.change.kind') IN (SELECT value FROM json_each(?2))
             AND coalesce(json_extract(body, '$.not_before'), '') <= ?3",
    )?;
    let before = Value::from(before).to_string();
    let place = (group, task.id.as_str());
    for row in statement.query_map(params![title_id.as_str(), before, now], pair)? {
        let (id, kind) = row?;
        if (kinds.group(&kind), id.as_str()) < place {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The run's queued searches that may start by `now`, or wait for their Trackers' limits.
fn queued_searches(
    connection: &Connection,
    run: &TaskId,
    now: i64,
) -> Result<Vec<TaskRecord>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT id, body FROM task WHERE run = ?1 AND json_extract(body, '$.state') = 'queued'
             AND json_extract(body, '$.change.kind') IN (?2, ?3, ?4)
             AND coalesce(json_extract(body, '$.not_before'), '') <= ?5",
    )?;
    let kinds = (TITLE_SEARCH, TITLE_PREVIEW, TITLE_SEARCH_MISSING);
    let now = date::timestamp(now);
    decoded(statement.query_map(params![run.as_str(), kinds.0, kinds.1, kinds.2, now], pair)?)
}

/// The first `not_before` after `now` of the waiting run's queued Tasks, Unix seconds.
fn next_start(connection: &Connection, kinds: &Kinds, now: i64) -> Result<Option<i64>, StoreError> {
    let Some(run) = waiting_run(connection, kinds)? else {
        return Ok(None);
    };
    let first: Option<String> = connection.query_row(
        &format!(
            "SELECT min(json_extract(body, '$.not_before')) FROM task
             WHERE run = ?1 AND json_extract(body, '$.state') = 'queued'
                 AND json_extract(body, '$.not_before') > ?2 AND {}",
            handled(3)
        ),
        params![run.as_str(), date::timestamp(now), kinds.handled],
        |row| row.get(0),
    )?;
    Ok(first.as_deref().and_then(date::seconds))
}

/// Queues a `title.search_missing` of `tracker` for each group of a Title's missing Parts, one
/// `spacing` seconds after the last queued. A group one queued searches already adds the
/// Tracker to it. Answers how many it queued.
pub(crate) fn queue_missing(
    transaction: &Connection,
    kinds: &Kinds,
    tracker: &TrackerId,
    groups: Vec<(TitleId, Vec<PartId>)>,
    now: i64,
    spacing: i64,
) -> Result<usize, StoreError> {
    let mut queued = waiting_tasks(transaction, kinds, TITLE_SEARCH_MISSING)?;
    queued.retain(|task| task.state == TaskState::Queued);
    let mut at = after_last(queued.iter(), now, spacing);
    let mut run = waiting_run(transaction, kinds)?;
    let mut added = 0;
    for (title_id, part_ids) in groups {
        let same = queued.iter_mut().find(|task| {
            task.change.title_id.as_ref() == Some(&title_id)
                && (task.owed.iter())
                    .any(|owed| part_ids.iter().all(|id| owed.part_ids.contains(id)))
        });
        if let Some(task) = same {
            for owed in &mut task.owed {
                if !owed.trackers.contains(tracker) {
                    owed.trackers.push(tracker.clone());
                    // What the Tracker answered before now is what this search is for.
                    owed.since = now;
                }
            }
            write(transaction, task)?;
            continue;
        }
        let mut task = TaskRecord::new(missing_change(title_id), OWN);
        task.not_before = Some(date::timestamp(at));
        task.owed = vec![OwedSearch {
            trackers: vec![tracker.clone()],
            followed_only: true,
            missing_only: true,
            since: now,
            ..OwedSearch::whole(part_ids)
        }];
        let run = run.get_or_insert_with(|| task.id.clone());
        insert(transaction, run, &task)?;
        at = at.saturating_add(spacing);
        added += 1;
    }
    Ok(added)
}

/// Queues a `title.search` for each of `title_ids`, one `spacing` seconds after the last put off.
/// A Title with one queued or running already is left out, but not one that only owes a held
/// Tracker's search. How many it queued.
pub(crate) fn queue_spaced(
    transaction: &Connection,
    kinds: &Kinds,
    title_ids: Vec<TitleId>,
    by: &str,
    (now, spacing): (i64, i64),
) -> Result<usize, StoreError> {
    let waiting = waiting_tasks(transaction, kinds, TITLE_SEARCH)?;
    let mut at = after_last(waiting.iter(), now, spacing);
    let mut run = waiting_run(transaction, kinds)?;
    let mut added = 0;
    for title_id in title_ids {
        let whole = |task: &&TaskRecord| task.owed.is_empty();
        if (waiting.iter().filter(whole))
            .any(|task| task.change.title_id.as_ref() == Some(&title_id))
        {
            continue;
        }
        let mut task = TaskRecord::new(search_change(title_id), by);
        task.not_before = Some(date::timestamp(at));
        let run = run.get_or_insert_with(|| task.id.clone());
        insert(transaction, run, &task)?;
        at = at.saturating_add(spacing);
        added += 1;
    }
    Ok(added)
}

/// `spacing` seconds after the last of `queued` starts, no sooner than `now`.
pub(crate) fn after_last<'a>(
    queued: impl Iterator<Item = &'a TaskRecord>,
    now: i64,
    spacing: i64,
) -> i64 {
    let last = queued
        .filter_map(|task| date::seconds(task.not_before.as_deref()?))
        .max();
    last.map_or(now, |last| last.saturating_add(spacing).max(now))
}

/// When each Title's next `title.search_missing` starts, or the `title.search` that waits for
/// its Trackers, Unix seconds.
pub(crate) fn search_starts(
    connection: &Connection,
    kinds: &Kinds,
) -> Result<HashMap<TitleId, i64>, StoreError> {
    let mut starts: HashMap<TitleId, i64> = HashMap::new();
    let staggered = (waiting_tasks(connection, kinds, TITLE_SEARCH_MISSING)?.into_iter())
        .map(|task| (task.not_before.clone(), task));
    let held_back = (waiting_tasks(connection, kinds, TITLE_SEARCH)?.into_iter())
        .filter_map(|task| Some((Some(task.waits.as_ref()?.until.clone()), task)));
    for (at, task) in staggered.chain(held_back) {
        let at = at.as_deref().and_then(date::seconds);
        if let (Some(title_id), Some(at)) = (task.change.title_id, at) {
            let start = starts.entry(title_id).or_insert(at);
            *start = (*start).min(at);
        }
    }
    Ok(starts)
}

/// Whether a stored wait still says what `now` does: a pause read again moves by a second.
fn same_wait(stored: Option<&TaskWait>, now: Option<&SearchWait>) -> bool {
    match (stored, now) {
        (None, None) => true,
        (Some(stored), Some(now)) => {
            stored.why == now.why
                && (date::seconds(&stored.until))
                    .is_some_and(|until| (until - now.until).abs() <= 2)
        }
        _ => false,
    }
}

fn next_of(
    rows: &mut impl Iterator<Item = rusqlite::Result<(String, String)>>,
) -> Result<Option<TaskRecord>, StoreError> {
    rows.next()
        .map(|row| {
            let (id, body) = row?;
            record::decode("task", &id, &body)
        })
        .transpose()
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

/// A queued Task and its run, else why it cannot be `done`: canceled, or run now.
fn read_queued(
    connection: &Connection,
    kinds: &Kinds,
    id: &TaskId,
    done: &str,
) -> Result<(TaskId, TaskRecord), StoreError> {
    let (run, task) = read(connection, id)?;
    let kind = task.change.kind.as_str();
    if !kinds.ahead.contains(&kind) && !kinds.bulk.contains(&kind) {
        return Err(StoreError::NotFound(format!("task {id}")));
    }
    if task.state != TaskState::Queued {
        return Err(StoreError::Conflict(format!(
            "this task is {}: only a queued one can be {done}",
            task.state
        )));
    }
    Ok((run, task))
}

/// The next queued Task that may start, now running; none while every place is taken, scans
/// aside.
fn take_next(
    connection: &mut Connection,
    kinds: &Kinds,
    now: i64,
) -> Result<Option<TaskRecord>, StoreError> {
    let transaction = connection.transaction()?;
    let Some(run) = waiting_run(&transaction, kinds)? else {
        return Ok(None);
    };
    let running = in_state(&transaction, kinds, &run, TaskState::Running, i64::MAX)?;
    let mut busy = Busy::of(kinds, &running);
    let Some(mut task) = next_queued(&transaction, kinds, &run, &mut busy, now)? else {
        return Ok(None);
    };
    task.state = TaskState::Running;
    task.started_at = Some(date::timestamp(now));
    task.waits = None;
    set_state(&transaction, &run, &task, TaskState::Queued)?;
    transaction.commit()?;
    Ok(Some(task))
}

/// Ends the Task as its run left it. One whose Trackers held a search back is queued again.
pub(crate) fn end(
    connection: &mut Connection,
    id: &TaskId,
    outcome: Result<Option<String>, String>,
) -> Result<TaskState, StoreError> {
    let transaction = connection.transaction()?;
    let (run, mut task) = read(&transaction, id)?;
    let from = task.state;
    // Its run put it off or canceled it.
    if from != TaskState::Running {
        return Ok(from);
    }
    if task.waits.is_some() {
        task.state = TaskState::Queued;
        set_state(&transaction, &run, &task, from)?;
        transaction.commit()?;
        return Ok(task.state);
    }
    (task.state, task.reason) = match outcome {
        Ok(kept) => (TaskState::Done, kept),
        Err(reason) => (TaskState::Failed, Some(reason)),
    };
    task.ended_at = Some(date::timestamp(date::now_seconds()));
    set_state(&transaction, &run, &task, from)?;
    transaction.commit()?;
    Ok(task.state)
}

/// Queues `owed` on the Title's `title.search`, waiting; not on one put off to a later time: a running one waits again once it
/// ends, and one that has the whole Title to search yet needs nothing more. In the
/// transaction that ends the search held back, so a restart loses none.
pub(crate) fn owe(
    transaction: &Connection,
    kinds: &Kinds,
    title_id: &TitleId,
    owed: Vec<OwedSearch>,
    wait: SearchWait,
) -> Result<(), StoreError> {
    if owed.is_empty() {
        return Ok(());
    }
    let waiting: Option<TaskId> = transaction
        .query_row(
            &format!(
                "SELECT id FROM task WHERE json_extract(body, '$.change.title_id') = ?1
                     AND json_extract(body, '$.change.kind') = ?2
                     AND json_extract(body, '$.state') IN ('queued', 'running')
                     AND NOT (json_extract(body, '$.state') = 'queued' AND {PUT_OFF}) LIMIT 1"
            ),
            params![title_id.as_str(), TITLE_SEARCH],
            |row| row.get(0),
        )
        .optional()?;
    let Some(id) = waiting else {
        let mut task = TaskRecord::new(search_change(title_id.clone()), OWN);
        task.owed = owed;
        task.waits = Some(wait.into());
        let run = waiting_run(transaction, kinds)?.unwrap_or_else(|| task.id.clone());
        return insert(transaction, &run, &task);
    };
    let (_, mut task) = read(transaction, &id)?;
    if task.state == TaskState::Queued && task.owed.is_empty() {
        return Ok(());
    }
    for search in owed {
        let same = |known: &&mut OwedSearch| {
            known.part_ids == search.part_ids
                && known.followed_only == search.followed_only
                && known.fills_only == search.fills_only
        };
        match (task.owed.iter_mut()).find(same) {
            Some(known) if known.trackers.is_empty() || search.trackers.is_empty() => {
                known.trackers.clear();
            }
            Some(known) => {
                for tracker in search.trackers {
                    if !known.trackers.contains(&tracker) {
                        known.trackers.push(tracker);
                    }
                }
            }
            None => task.owed.push(search),
        }
    }
    sooner(&mut task, wait);
    write(transaction, &task)
}

/// Queues `owed`, what a person asked for, on a `title.search` of its own: one that searches the
/// whole Title leaves these out. A search queued already is not queued twice.
pub(crate) fn ask(
    transaction: &Connection,
    kinds: &Kinds,
    title_id: &TitleId,
    owed: &[OwedSearch],
    wait: Option<SearchWait>,
) -> Result<(), StoreError> {
    let mut statement = transaction.prepare(
        "SELECT id, body FROM task WHERE json_extract(body, '$.change.title_id') = ?1
             AND json_extract(body, '$.change.kind') = ?2
             AND json_extract(body, '$.state') = 'queued'",
    )?;
    let queued = decoded(statement.query_map(params![title_id.as_str(), TITLE_SEARCH], pair)?)?;
    let known = |search: &&OwedSearch| {
        (queued.iter().flat_map(|task| &task.owed))
            .any(|known| known.part_ids == search.part_ids && known.trackers == search.trackers)
    };
    let owed: Vec<OwedSearch> = owed.iter().filter(|one| !known(one)).cloned().collect();
    if owed.is_empty() {
        return Ok(());
    }
    let mut task = TaskRecord::new(search_change(title_id.clone()), OWN);
    task.owed = owed;
    task.waits = wait.map(TaskWait::from);
    let run = waiting_run(transaction, kinds)?.unwrap_or_else(|| task.id.clone());
    insert(transaction, &run, &task)
}

/// Queues one `title.search` of `groups` that asks no Tracker whose Feed is off, unless a queued or
/// running one searches them already. Whether it did.
pub(crate) fn queue_followed(
    transaction: &Connection,
    kinds: &Kinds,
    title_id: &TitleId,
    groups: Vec<Vec<PartId>>,
) -> Result<bool, StoreError> {
    let now = date::timestamp(date::now_seconds());
    let searched = (waiting_tasks(transaction, kinds, TITLE_SEARCH)?.into_iter())
        .filter(|task| task.change.title_id.as_ref() == Some(title_id))
        .any(|task| {
            if task.owed.is_empty() {
                return task.not_before.is_none_or(|at| at <= now);
            }
            (task.owed.iter()).any(|owed| groups.contains(&owed.part_ids))
        });
    if groups.is_empty() || searched {
        return Ok(false);
    }
    let mut task = TaskRecord::new(search_change(title_id.clone()), OWN);
    task.owed = (groups.into_iter())
        .map(|part_ids| OwedSearch {
            followed_only: true,
            ..OwedSearch::whole(part_ids)
        })
        .collect();
    queue_one(transaction, kinds, &task)?;
    Ok(true)
}

/// `task` waits for `wait`, or for what it waits for already when that ends first.
fn sooner(task: &mut TaskRecord, wait: SearchWait) {
    let known = (task.waits.as_ref()).and_then(|known| date::seconds(&known.until));
    if known.is_none_or(|known| wait.until < known) {
        task.waits = Some(wait.into());
    }
}

/// The running Task goes back to waiting once it ends.
pub(crate) fn set_waits(
    connection: &Connection,
    id: &TaskId,
    wait: SearchWait,
) -> Result<(), StoreError> {
    let (_, mut task) = read(connection, id)?;
    sooner(&mut task, wait);
    write(connection, &task)
}

/// The running Task owes just `owed`, and with `wait` goes back to waiting once it ends.
pub(crate) fn set_owed(
    connection: &Connection,
    id: &TaskId,
    owed: Vec<OwedSearch>,
    wait: Option<SearchWait>,
) -> Result<(), StoreError> {
    let (_, mut task) = read(connection, id)?;
    task.owed = owed;
    task.waits = wait.map(TaskWait::from);
    write(connection, &task)
}

/// The queued and running Tasks of `kind` in the waiting run, by Title.
pub(crate) fn waiting_of_kind(
    connection: &Connection,
    kinds: &Kinds,
    kind: &str,
) -> Result<HashMap<TitleId, TaskRecord>, StoreError> {
    Ok(waiting_tasks(connection, kinds, kind)?
        .into_iter()
        .filter_map(|task| Some((task.change.title_id.clone()?, task)))
        .collect())
}

/// The queued and running Tasks of `kind` in the waiting run.
pub(crate) fn waiting_tasks(
    connection: &Connection,
    kinds: &Kinds,
    kind: &str,
) -> Result<Vec<TaskRecord>, StoreError> {
    let Some(run) = waiting_run(connection, kinds)? else {
        return Ok(Vec::new());
    };
    open_in(connection, &run, kind)
}

/// Those Parts of `title_ids` whose first search still waits or runs: a `title.search_missing`
/// is to search them, and no search of them was answered before. One queued for a new Tracker or
/// a missed stretch of a Feed is no first search.
pub fn first_searches(
    connection: &Connection,
    title_ids: &BTreeSet<&TitleId>,
) -> Result<HashSet<PartId>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT id, body FROM task
         WHERE json_extract(body, '$.change.title_id') IN (SELECT value FROM json_each(?1))
             AND json_extract(body, '$.state') IN ('queued', 'running')
             AND json_extract(body, '$.change.kind') = ?2",
    )?;
    let title_ids = serde_json::to_string(title_ids)?;
    let tasks = decoded(statement.query_map((title_ids, TITLE_SEARCH_MISSING), pair)?)?;
    let mut waiting = HashSet::new();
    for task in tasks {
        let Some(title_id) = &task.change.title_id else {
            continue;
        };
        let searched: HashSet<PartId> = (last_search::of_title(connection, title_id)?.into_iter())
            .flat_map(|search| search.part_ids)
            .collect();
        let part_ids = task.owed.into_iter().flat_map(|owed| owed.part_ids);
        waiting.extend(part_ids.filter(|id| !searched.contains(id)));
    }
    Ok(waiting)
}

/// Cancels every queued Task of `kind`; a running one is not queued again.
pub(crate) fn cancel_kind(
    connection: &Connection,
    kinds: &Kinds,
    kind: &str,
) -> Result<(), StoreError> {
    let now = date::timestamp(date::now_seconds());
    for task in waiting_of_kind(connection, kinds, kind)?.into_values() {
        let (run, mut task) = read(connection, &task.id)?;
        if task.state == TaskState::Running {
            task.waits = None;
            write(connection, &task)?;
            continue;
        }
        task.state = TaskState::Canceled;
        task.ended_at = Some(now.clone());
        set_state(connection, &run, &task, TaskState::Queued)?;
    }
    Ok(())
}

/// `search` is made: the Task owes it no more.
pub(crate) fn settle_owed(
    connection: &Connection,
    id: &TaskId,
    search: &OwedSearch,
) -> Result<(), StoreError> {
    let (_, mut task) = read(connection, id)?;
    task.owed.retain(|owed| owed != search);
    write(connection, &task)
}

fn insert(connection: &Connection, run: &TaskId, task: &TaskRecord) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO task (id, run, body) VALUES (?1, ?2, ?3)",
        params![task.id.as_str(), run.as_str(), record::encode(task)?],
    )?;
    counted(connection, run, task, None)
}

/// The move's file Task copies its file from now on.
pub(crate) fn copy_instead(connection: &Connection, id: &TaskId) -> Result<(), StoreError> {
    let (_, mut task) = read(connection, id)?;
    if let Some(file) = &mut task.file {
        file.method = MoveMethod::Copy;
    }
    write(connection, &task)
}

/// Deletes the runs that ended more than [`KEPT_SECONDS`] before `now`, with their Tasks, and the
/// Tasks queued more than [`QUEUED_AT_MOST`] after they could start. A run in the background, or
/// one with a webhook no receiver takes, may never end, so the ended Tasks of a run that waits go
/// one by one. Whether a queued one went.
pub(crate) fn prune(
    connection: &mut Connection,
    kinds: &Kinds,
    now: i64,
) -> Result<bool, StoreError> {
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
    let mut dropped = false;
    for background in [false, true] {
        let Some(run) = waiting_run_of(&transaction, kinds, background)? else {
            continue;
        };
        let overdue = overdue(&transaction, kinds, &run, now)?;
        dropped |= !overdue.is_empty();
        let ids: Vec<TaskId> = overdue.iter().map(|task| task.id.clone()).collect();
        for task in overdue {
            webhook_task::canceled(&transaction, &task.change)?;
            cancel(&transaction, &run, task, &date::timestamp(now))?;
        }
        let gone = transaction.execute(
            "DELETE FROM task WHERE run = ?1 AND (json_extract(body, '$.ended_at') < ?2
                 OR id IN (SELECT value FROM json_each(?3)))",
            params![run, date::timestamp(before), serde_json::to_string(&ids)?],
        )?;
        if gone > 0 {
            count_again(&transaction, &run)?;
        }
    }
    transaction.commit()?;
    Ok(dropped)
}

/// The run's queued Tasks that could start [`QUEUED_AT_MOST`] before `now`: since they were
/// queued, their `not_before` or the end of their Trackers' wait, whichever is last.
fn overdue(
    connection: &Connection,
    kinds: &Kinds,
    run: &TaskId,
    now: i64,
) -> Result<Vec<TaskRecord>, StoreError> {
    // RFC 3339 in UTC sorts as text.
    let mut statement = connection.prepare(&format!(
        "SELECT id, body FROM task WHERE run = ?1 AND json_extract(body, '$.state') = 'queued'
             AND max(json_extract(body, '$.queued_at'),
                 coalesce(json_extract(body, '$.not_before'), ''),
                 coalesce(json_extract(body, '$.waits.until'), '')) < ?2
             AND {}",
        handled(3)
    ))?;
    let since = date::timestamp(now.saturating_sub(QUEUED_AT_MOST));
    decoded(statement.query_map(params![run, since, kinds.handled], pair)?)
}

/// Counts the run's ended Tasks again once some are deleted. A run is named by its first Task:
/// with that one gone, by the oldest left.
fn count_again(connection: &Connection, run: &TaskId) -> Result<(), StoreError> {
    let first: Option<TaskId> =
        connection.query_row("SELECT min(id) FROM task WHERE run = ?1", [run], |row| {
            row.get(0)
        })?;
    let Some(first) = first else {
        connection.execute("DELETE FROM task_title_counts WHERE run = ?1", [run])?;
        connection.execute("DELETE FROM task_counts WHERE id = ?1", [run])?;
        return Ok(());
    };
    if first != *run {
        for table in [
            "UPDATE task SET run = ?2 WHERE run = ?1",
            "UPDATE task_title_counts SET run = ?2 WHERE run = ?1",
            "UPDATE task_counts SET id = ?2 WHERE id = ?1",
        ] {
            connection.execute(table, [run, &first])?;
        }
    }
    connection.execute(
        "UPDATE task_counts SET (done, failed, canceled) = (
             SELECT coalesce(sum(state = 'done'), 0), coalesce(sum(state = 'failed'), 0),
                 coalesce(sum(state = 'canceled'), 0)
             FROM (SELECT json_extract(body, '$.state') AS state FROM task WHERE run = ?1))
         WHERE id = ?1",
        [first],
    )?;
    Ok(())
}

/// What `work` answers, or the text of its crash. Dropped, it stops `work`.
pub(crate) async fn or_crash<T: Send + 'static>(
    work: impl Future<Output = T> + Send + 'static,
) -> Result<T, String> {
    let mut alone = JoinSet::new();
    alone.spawn(work);
    match alone.join_next().await {
        Some(Ok(done)) => Ok(done),
        Some(Err(crash)) => Err(crash_text(crash)),
        None => Err("never ran".into()),
    }
}

/// Redacted, as the log's line of it is: a page shows it.
fn crash_text(crash: JoinError) -> String {
    let said = crash.to_string();
    let Ok(payload) = crash.try_into_panic() else {
        return said;
    };
    let text = (payload.downcast::<String>().map(|text| *text))
        .or_else(|payload| payload.downcast::<&str>().map(|text| (*text).to_owned()))
        .unwrap_or(said);
    redact_names(&text)
}

impl Engine {
    pub(crate) fn handler(&self, kind: &str) -> Option<&'static dyn TaskHandler> {
        (self.inner.task_handlers.iter().copied()).find(|handler| handler.kind() == kind)
    }

    pub(crate) fn kinds(&self) -> Kinds {
        Kinds::of(&self.inner.task_handlers)
    }

    pub(crate) fn now(&self) -> i64 {
        self.inner.task_clock.now()
    }

    /// Whether Bowerbird follows new Releases and knows what it holds: a Feed was read, and no
    /// scan waits or runs. The searches a first read queues are per Part: [`first_searches`].
    pub fn follows_releases(&self, connection: &Connection) -> Result<bool, StoreError> {
        let feeds = feed::all(connection)?;
        if feeds.iter().all(|feed| feed.row.succeeded_at.is_none()) {
            return Ok(false);
        }
        Ok(waiting_tasks(connection, &self.kinds(), MEDIA_PATH_SCAN)?.is_empty())
    }

    /// Queues each change its kind's handler plans, or with `plan` only plans it; a refused
    /// one says why, as one that may delete without its plan's `deletes_files` is. Each Task
    /// keeps what its plan read, so it refuses at its run when that changed. Without `search`
    /// none starts a search; a plan counts them all the same.
    pub async fn add_tasks(
        &self,
        changes: Vec<TaskChange>,
        by: String,
        plan: bool,
        search: bool,
    ) -> Result<Vec<TaskAdded>, OperationError> {
        let mut handlers = Vec::new();
        for change in &changes {
            let handler = (self.handler(&change.kind).filter(|handler| handler.added()))
                .ok_or_else(|| {
                    OperationError::new(
                        ErrorKind::InvalidInput,
                        format!("no task kind {}", change.kind),
                    )
                })?;
            if handler.only_searches() && !search && !plan {
                return Err(OperationError::new(
                    ErrorKind::InvalidInput,
                    format!("{} needs search", change.kind),
                ));
            }
            handlers.push(handler);
        }
        let _queuing = (self.queuing(changes.iter().filter_map(|c| c.title_id.clone()))).await;
        let mut planned = Vec::new();
        for (change, handler) in changes.iter().zip(handlers) {
            let tasks = handler.plan(self, change, &by).await;
            planned.push(if plan {
                tasks
            } else {
                tasks.and_then(|tasks| deleting_as_planned(change, tasks))
            });
        }
        if !search && !plan {
            for task in planned.iter_mut().flatten().flatten() {
                task.searches = None;
                task.unsearched = true;
            }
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
                        hit_and_run: (tasks.iter())
                            .flat_map(|task| task.hit_and_run.clone())
                            .collect(),
                        stops_download: tasks.iter().any(|task| task.stops_download),
                        task_ids,
                    }
                }
                Err(error) => TaskAdded {
                    task_ids: Vec::new(),
                    refused: Some(error.message),
                    searches: None,
                    deletes_files: None,
                    hit_and_run: Vec::new(),
                    stops_download: false,
                },
            })
            .collect())
    }

    /// Marks the Titles while their Tasks are planned and queued: a Job of one starts no file
    /// work until the mark drops, so a move's plan misses no file. A placement that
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
        self.queue_tasks_but(tasks, |_, _| Ok(false)).await
    }

    /// [`Engine::queue_tasks`] without those `left_out` names, asked in the store call that queues.
    pub(crate) async fn queue_tasks_but(
        &self,
        mut tasks: Vec<TaskRecord>,
        left_out: impl Fn(&Connection, &TaskRecord) -> Result<bool, StoreError> + Send + 'static,
    ) -> Result<Vec<TaskId>, OperationError> {
        if tasks.is_empty() {
            return Ok(Vec::new());
        }
        let kinds = self.kinds();
        let queued = (self.inner.store)
            .call(move |c| {
                let mut kept = Vec::new();
                for task in tasks.drain(..) {
                    if !left_out(c, &task)? {
                        kept.push(task);
                    }
                }
                queue(c, &kinds, &kept)
            })
            .await?;
        self.tasks_changed();
        Ok(queued)
    }

    /// Cancels a Task that has not started.
    pub async fn cancel_task(&self, id: TaskId) -> Result<(), OperationError> {
        let (kinds, now) = (self.kinds(), date::timestamp(date::now_seconds()));
        self.inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                let (run, task) = read_queued(&transaction, &kinds, &id, "canceled")?;
                webhook_task::canceled(&transaction, &task.change)?;
                cancel(&transaction, &run, task, &now)?;
                transaction.commit()?;
                Ok(())
            })
            .await?;
        self.tasks_changed();
        Ok(())
    }

    /// Cancels every Task that has not started, but none in the background; how many.
    pub async fn cancel_queued_tasks(&self) -> Result<u32, OperationError> {
        let (kinds, now) = (self.kinds(), date::timestamp(date::now_seconds()));
        let canceled = (self.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                let Some(run) = waiting_run(&transaction, &kinds)? else {
                    return Ok(0);
                };
                let queued = in_state(&transaction, &kinds, &run, TaskState::Queued, i64::MAX)?;
                let canceled = queued.len();
                for task in queued {
                    webhook_task::canceled(&transaction, &task.change)?;
                    cancel(&transaction, &run, task, &now)?;
                }
                transaction.commit()?;
                Ok(canceled)
            })
            .await?;
        if canceled > 0 {
            self.tasks_changed();
        }
        Ok(u32::try_from(canceled).unwrap_or(u32::MAX))
    }

    /// Puts a queued Task before the rest, whatever its `not_before`: it starts as soon as the
    /// limits on what runs together let it. False when it was asked before. One whose Trackers
    /// take no search now is refused.
    pub async fn run_task_now(&self, id: TaskId) -> Result<bool, OperationError> {
        let (kinds, now) = (self.kinds(), date::timestamp(self.now()));
        let changed = (self.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                let (_, mut task) = read_queued(&transaction, &kinds, &id, "run now")?;
                if task.waits.is_some() {
                    return Err(StoreError::Conflict(
                        "this task's trackers take no search now".into(),
                    ));
                }
                if task.run_now {
                    return Ok(false);
                }
                task.run_now = true;
                // Kept, not cleared: a search put off asks nothing for a Title Locked since.
                task.not_before = task.not_before.map(|at| at.min(now));
                write(&transaction, &task)?;
                transaction.commit()?;
                Ok(true)
            })
            .await?;
        if changed {
            // Its Trackers' limits are read before it starts, as when its time comes.
            self.searches_owed();
        }
        Ok(changed)
    }

    /// The newest run's Tasks, a page of them: running, then queued, then ended, last queued first;
    /// with its counts.
    pub async fn list_tasks(&self, input: TaskListInput) -> Result<TaskListOutput, OperationError> {
        let (kinds, now) = (self.kinds(), self.now());
        Ok(self
            .inner
            .store
            .read(move |c| list(c, &kinds, &input, now))
            .await?)
    }

    /// Runs queued Tasks, up to [`PLACES`] and [`SCANS`] at once, until none is left that may
    /// start and none this call started runs.
    pub async fn run_tasks(&self) {
        let mut working = JoinSet::new();
        loop {
            if let Err(error) = self.wake_searches().await {
                tracing::error!(%error, "reading the searches that wait");
                self.wake_at(Some(self.now() + WAKE_EVERY.as_secs().cast_signed()));
            }
            // Registered before the takes, so a Task queued meanwhile is not missed.
            let queued = self.inner.tasks.notified();
            loop {
                let (kinds, now) = (self.kinds(), self.now());
                let next = (self.inner.store)
                    .call(move |c| take_next(c, &kinds, now))
                    .await;
                match next {
                    Ok(Some(task)) => {
                        self.tasks_changed();
                        let engine = self.clone();
                        working.spawn(async move { engine.run_task(task).await });
                    }
                    Ok(None) => break,
                    Err(error) => {
                        tracing::error!(%error, "reading the next task");
                        break;
                    }
                }
            }
            let (kinds, now) = (self.kinds(), self.now());
            match (self.inner.store)
                .call(move |c| next_start(c, &kinds, now))
                .await
            {
                Ok(Some(at)) => self.wake_at(Some(self.wakes_at().map_or(at, |due| due.min(at)))),
                Ok(None) => {}
                Err(error) => tracing::error!(%error, "reading when the next task starts"),
            }
            if working.is_empty() {
                return;
            }
            tokio::select! {
                ended = working.join_next() => {
                    if let Some(Err(error)) = ended {
                        tracing::error!(%error, "a task's run");
                    }
                }
                () = queued => {}
                () = tokio::time::sleep(self.wakes_in()) => {}
            }
        }
    }

    /// Runs `task` through its handler and stores how it ended.
    async fn run_task(&self, task: TaskRecord) {
        let (engine, running) = (self.clone(), task.clone());
        let ran = or_crash(async move {
            match engine.handler(&running.change.kind) {
                Some(handler) => handler.run(&engine, &running).await,
                None => Err(format!("no task kind {}", running.change.kind)),
            }
        });
        let outcome = ran.await.flatten();
        let id = task.id.clone();
        match self.inner.store.call(move |c| end(c, &id, outcome)).await {
            Ok(TaskState::Queued) => return self.searches_owed(),
            Ok(_) => {}
            Err(error) => tracing::error!(%error, task = %task.id, "ending a task"),
        }
        self.tasks_changed();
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
                for background in [false, true] {
                    let Some(run) = waiting_run_of(&transaction, &kinds, background)? else {
                        continue;
                    };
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
            tracing::error!(%error, "queuing again the tasks a restart cut short");
        }
    }

    /// Deletes the Tasks that ended more than 30 days before `now`, and those that could start
    /// more than 7 days before.
    pub async fn prune_tasks(&self, now: i64) {
        let kinds = self.kinds();
        match self.inner.store.call(move |c| prune(c, &kinds, now)).await {
            Ok(true) => self.tasks_changed(),
            Ok(false) => {}
            Err(error) => tracing::error!(%error, "deleting old tasks"),
        }
        if let Err(error) = (self.inner.store)
            .call(|c| last_search::forget_gone(c))
            .await
        {
            tracing::error!(%error, "deleting gone titles' searches");
        }
    }

    /// The Task worker, for the life of the process.
    pub(crate) async fn work_tasks(&self) {
        self.requeue_cut_short_tasks().await;
        // Beside the runs: a long queue keeps one going for days.
        let prunes = async {
            loop {
                self.prune_tasks(self.now()).await;
                tokio::time::sleep(PRUNE_EVERY).await;
            }
        };
        let runs = async {
            loop {
                // Registered before the run, so a Task queued during it is not missed.
                let queued = self.inner.tasks.notified();
                self.run_tasks().await;
                tokio::select! {
                    () = queued => {}
                    () = tokio::time::sleep(self.wakes_in()), if self.wakes_at().is_some() => {}
                }
            }
        };
        tokio::join!(prunes, runs);
    }

    /// Reads what each queued search waits for, once the first wait ends, a Task's `not_before`
    /// comes or a minute passed: a saved limit or a new Tracker may end one early.
    async fn wake_searches(&self) -> Result<(), StoreError> {
        let now = self.now();
        if self.wakes_at().is_none_or(|at| at > now) {
            return Ok(());
        }
        // Cleared before the read, so a search owed meanwhile wakes it again.
        self.wake_at(None);
        let kinds = self.kinds();
        let queued: Vec<TaskRecord> = (self.inner.store)
            .call(move |c| match waiting_run(c, &kinds)? {
                Some(run) => queued_searches(c, &run, now),
                None => Ok(Vec::new()),
            })
            .await?;
        let asked: Vec<(TitleId, Vec<OwedSearch>)> = (queued.iter())
            .filter_map(|task| Some((task.change.title_id.clone()?, task.owed.clone())))
            .collect();
        let waits = self.search_waits(&asked).await?;
        let first = waits.iter().flatten().map(|wait| wait.until).min();
        let moved: Vec<(TaskId, Option<TaskWait>)> = (queued.iter().zip(waits))
            .filter(|(task, wait)| !same_wait(task.waits.as_ref(), wait.as_ref()))
            .map(|(task, wait)| (task.id.clone(), wait.map(TaskWait::from)))
            .collect();
        if let Some(first) = first {
            let at = first.clamp(now + 1, now + WAKE_EVERY.as_secs().cast_signed());
            self.wake_at(Some(self.wakes_at().map_or(at, |owed| owed.min(at))));
        }
        if moved.is_empty() {
            return Ok(());
        }
        (self.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                for (id, wait) in moved {
                    let (_, mut task) = read(&transaction, &id)?;
                    if task.state == TaskState::Queued {
                        task.waits = wait;
                        write(&transaction, &task)?;
                    }
                }
                transaction.commit()?;
                Ok(())
            })
            .await?;
        self.inner.bus.nudge(Nudge::Task);
        Ok(())
    }

    fn wakes_at(&self) -> Option<i64> {
        *(self.inner.searches_wake_at.lock()).unwrap_or_else(PoisonError::into_inner)
    }

    fn wake_at(&self, at: Option<i64>) {
        *(self.inner.searches_wake_at.lock()).unwrap_or_else(PoisonError::into_inner) = at;
    }

    /// How long until [`Engine::wake_searches`] reads again, at most a minute.
    fn wakes_in(&self) -> Duration {
        let left = self
            .wakes_at()
            .map(|at| at.saturating_sub(self.now()).max(1));
        left.map_or(WAKE_EVERY, |left| {
            Duration::from_secs(left.unsigned_abs()).min(WAKE_EVERY)
        })
    }

    /// A `title.search` waits: every queued one is read for the same wait before the next
    /// starts.
    pub(crate) fn searches_owed(&self) {
        let next = self.now();
        self.wake_at(Some(self.wakes_at().map_or(next, |at| at.min(next))));
        self.tasks_changed();
    }

    pub(crate) fn tasks_changed(&self) {
        self.inner.tasks.notify_one();
        self.inner.bus.nudge(Nudge::Task);
    }
}

fn list(
    connection: &Connection,
    kinds: &Kinds,
    input: &TaskListInput,
    now: i64,
) -> Result<TaskListOutput, StoreError> {
    let mut listed = list_shown(connection, kinds, input, now)?;
    if let Some(id) = &input.id {
        let body = connection
            .query_row("SELECT id, body FROM task WHERE id = ?1", [id], pair)
            .optional()?;
        let items = (decoded(body.into_iter().map(Ok))?.into_iter())
            .map(|task| served(connection, kinds, task))
            .collect::<Result<Vec<_>, _>>()?;
        listed.page = Page::new(items, 1, input.offset);
        return Ok(listed);
    }
    if input.without_background || input.in_progress || input.waiting || input.ended {
        return Ok(listed);
    }
    let Some((run, _)) = newest_run(connection, kinds, true)? else {
        return Ok(listed);
    };
    let [queued, running, done, failed, canceled] = counts(connection, &run)?;
    listed.queued += count(queued);
    listed.done += count(done);
    listed.failed += count(failed);
    listed.canceled += count(canceled);
    for task in in_state(connection, kinds, &run, TaskState::Running, i64::MAX)? {
        listed.running.push(served(connection, kinds, task)?);
    }
    let mut items = listed.page.items;
    let left = i64::from(input.limit.get()) - i64::try_from(items.len()).unwrap_or(i64::MAX);
    let from = i64::from(input.offset.get()) - i64::from(listed.page.total);
    let mut statement = connection.prepare(
        "SELECT id, body FROM task WHERE run = ?1
         ORDER BY CASE json_extract(body, '$.state')
                 WHEN 'running' THEN 0 WHEN 'queued' THEN 1 ELSE 2 END, id
         LIMIT ?2 OFFSET ?3",
    )?;
    let page = params![run.as_str(), left.max(0), from.max(0)];
    for task in decoded(statement.query_map(page, pair)?)? {
        items.push(served(connection, kinds, task)?);
    }
    let total = listed.page.total + count(queued + running + done + failed + canceled);
    listed.page = Page::new(items, total, input.offset);
    Ok(listed)
}

/// A run's Tasks queued, running, done, failed and canceled.
fn counts(connection: &Connection, run: &TaskId) -> Result<[i64; 5], StoreError> {
    Ok(connection.query_row(
        "SELECT queued, running, done, failed, canceled FROM task_counts WHERE id = ?1",
        [run],
        |row| {
            Ok([
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ])
        },
    )?)
}

fn served(connection: &Connection, kinds: &Kinds, task: TaskRecord) -> Result<Task, StoreError> {
    let name = match &task.change.title_id {
        Some(title_id) => want::title(connection, title_id)?.name,
        None => (webhook_task::automation_name(&task.change))
            .or(task.change.media_path_id())
            .unwrap_or_default()
            .to_owned(),
    };
    let searching = task.state == TaskState::Running
        && kinds.searching.contains(&task.change.kind.as_str())
        && (task.change.kind == TITLE_PREVIEW
            || (task.change.title_id.as_ref()).map_or(Ok(false), |title_id| {
                crate::job::searching(connection, title_id)
            })?);
    let look_up = match &task.change.title_id {
        Some(title_id) if task.change.kind == TITLE_LOOKUP && task.state == TaskState::Queued => {
            let mut last = want::last_look_ups(connection, [title_id])?;
            last.remove(title_id).map(|last| last.outcome)
        }
        _ => None,
    };
    Ok(Task {
        id: task.id,
        look_up,
        searching,
        name,
        file: task.file.map(|file| file.path),
        change: task.change,
        state: task.state,
        queued_at: task.queued_at,
        started_at: task.started_at,
        ended_at: task.ended_at,
        reason: task.reason,
        waits: task.waits,
        not_before: task.not_before,
        run_now: task.run_now,
        background: task.background,
    })
}

/// The newest run that is not in the background.
fn list_shown(
    connection: &Connection,
    kinds: &Kinds,
    input: &TaskListInput,
    now: i64,
) -> Result<TaskListOutput, StoreError> {
    let (offset, limit) = (input.offset, input.limit);
    let Some((run, _)) = newest_run(connection, kinds, false)? else {
        return Ok(TaskListOutput {
            queued: 0,
            running: Vec::new(),
            done: 0,
            failed: 0,
            canceled: 0,
            progress: None,
            waiting: None,
            titles: Vec::new(),
            page: Page::new(Vec::new(), 0, offset),
        });
    };
    let [queued, running, done, failed, canceled] = counts(connection, &run)?;
    let ended = done + failed + canceled;
    let ended_shown = ended_shown(connection, kinds, &run, now)?;
    let progress = progress(connection, kinds, &run, (running, ended), &ended_shown, now)?;
    // Running, then queued oldest first, then ended last queued first; each part an index walk.
    // `waiting` and `ended` leave out the rest, and sort: by start, null first, and last ended first.
    let whole = !input.waiting && !input.ended;
    let by_start = format!("{STARTS}, coalesce(json_extract(body, '$.run_now'), 0) DESC, id");
    let running_records = in_state(connection, kinds, &run, TaskState::Running, i64::MAX)?;
    let (from, mut left) = (offset.get() as usize, limit.get() as usize);
    let before = if input.in_progress || whole {
        running_records.as_slice()
    } else {
        &[]
    };
    let mut records = before
        .iter()
        .skip(from)
        .take(left)
        .cloned()
        .collect::<Vec<_>>();
    left -= records.len();
    let from = from.saturating_sub(before.len());
    let queued_part = "json_extract(body, '$.state') = 'queued'";
    let parts = if !input.in_progress {
        let mut parts = Vec::new();
        let mut from = from;
        if input.waiting || whole {
            let order = if input.waiting { &by_start } else { "id" };
            parts.push((queued_part, order, from));
            from = from.saturating_sub(usize::try_from(queued).unwrap_or_default());
        }
        if input.ended {
            parts.push((
                ENDED,
                "json_extract(body, '$.ended_at') DESC, id DESC",
                from,
            ));
        } else if whole {
            parts.push((ENDED, "id DESC", from));
        }
        parts
    } else if progress.is_some() {
        vec![(ended_shown.as_str(), "id DESC", from)]
    } else {
        Vec::new()
    };
    for (shown, order, from) in parts {
        if left == 0 {
            break;
        }
        let mut statement = connection.prepare(&format!(
            "SELECT id, body FROM task WHERE run = ?1 AND {shown}
                 AND {} ORDER BY {order} LIMIT ?4 OFFSET ?5",
            handled(3)
        ))?;
        let (left_sql, from_sql) = (i64::try_from(left), i64::try_from(from));
        let page = params![
            run.as_str(),
            date::timestamp(now),
            kinds.handled,
            left_sql.unwrap_or(i64::MAX),
            from_sql.unwrap_or(i64::MAX)
        ];
        let part = decoded(statement.query_map(page, pair)?)?;
        left -= part.len();
        records.extend(part);
    }
    let running_tasks = (running_records.into_iter())
        .map(|task| served(connection, kinds, task))
        .collect::<Result<_, _>>()?;
    let items = (records.into_iter())
        .map(|task| served(connection, kinds, task))
        .collect::<Result<_, _>>()?;
    let titles = if input.titles {
        let mut statement = connection.prepare(
            "SELECT title_id, tasks, done, failed, reason FROM task_title_counts WHERE run = ?1
             AND tasks > 0 ORDER BY title_id",
        )?;
        let mut titles: Vec<TitleTasks> = statement
            .query_map([&run], |row| {
                Ok(TitleTasks {
                    title_id: row.get(0)?,
                    tasks: count(row.get(1)?),
                    done: count(row.get(2)?),
                    failed: count(row.get(3)?),
                    reason: row.get(4)?,
                    next: None,
                })
            })?
            .collect::<Result<_, _>>()?;
        for title in titles.iter_mut().filter(|title| title.done < title.tasks) {
            count_open(connection, kinds, &run, title, now)?;
        }
        titles
    } else {
        Vec::new()
    };
    let waiting = if input.waiting && queued > 0 {
        Some(waiting(connection, kinds, &run, now)?)
    } else {
        None
    };
    let total = if input.in_progress {
        progress.as_ref().map_or(0, |progress| progress.total)
    } else if whole {
        count(queued + running + ended)
    } else {
        count(i64::from(input.waiting) * queued + i64::from(input.ended) * ended)
    };
    Ok(TaskListOutput {
        queued: count(queued),
        running: running_tasks,
        done: count(done),
        failed: count(failed),
        canceled: count(canceled),
        progress,
        waiting,
        titles,
        page: Page::new(items, total, offset),
    })
}

const ENDED: &str = "json_extract(body, '$.state') NOT IN ('queued', 'running')";

/// Which ended Tasks of the run (?1) show beside the running ones: every one, unless some Task is
/// put off past `now` (?2). The run can then stay open for weeks, so only those that ended since
/// the oldest Task now due came due.
fn ended_shown(
    connection: &Connection,
    kinds: &Kinds,
    run: &TaskId,
    now: i64,
) -> Result<String, StoreError> {
    let handled = handled(3);
    let put_off: bool = connection.query_row(
        &format!(
            "SELECT EXISTS (SELECT 1 FROM task WHERE run = ?1
                 AND json_extract(body, '$.state') = 'queued'
                 AND json_extract(body, '$.not_before') > ?2 AND {handled})"
        ),
        params![run.as_str(), date::timestamp(now), kinds.handled],
        |row| row.get(0),
    )?;
    if !put_off {
        return Ok(ENDED.to_owned());
    }
    Ok(format!(
        "{ENDED} AND coalesce(json_extract(body, '$.not_before'), '')
                 <= json_extract(body, '$.ended_at')
             AND json_extract(body, '$.ended_at') >= (
                 SELECT min(max(json_extract(body, '$.queued_at'),
                                coalesce(json_extract(body, '$.not_before'), '')))
                 FROM task WHERE run = ?1
                     AND json_extract(body, '$.state') IN ('queued', 'running')
                     AND coalesce(json_extract(body, '$.not_before'), '') <= ?2
                     AND {handled})"
    ))
}

/// The running Tasks and the ended ones shown beside them; none while nothing runs.
fn progress(
    connection: &Connection,
    kinds: &Kinds,
    run: &TaskId,
    (running, ended): (i64, i64),
    ended_shown: &str,
    now: i64,
) -> Result<Option<TaskProgress>, StoreError> {
    if running == 0 {
        return Ok(None);
    }
    let ended = if ended_shown == ENDED {
        ended
    } else {
        connection.query_row(
            &format!(
                "SELECT count(*) FROM task WHERE run = ?1 AND {ended_shown} AND {}",
                handled(3)
            ),
            params![run.as_str(), date::timestamp(now), kinds.handled],
            |row| row.get(0),
        )?
    };
    Ok(Some(TaskProgress {
        ended: count(ended),
        total: count(ended + running),
    }))
}

/// When a queued Task starts; null once it may start. `?2` is now.
const STARTS: &str = "coalesce(json_extract(body, '$.waits.until'),
    CASE WHEN json_extract(body, '$.not_before') > ?2 THEN json_extract(body, '$.not_before') END)";

fn waiting(
    connection: &Connection,
    kinds: &Kinds,
    run: &TaskId,
    now: i64,
) -> Result<TasksWaiting, StoreError> {
    let (titles, last, listed): (u32, Option<String>, String) = connection.query_row(
        &format!(
            "SELECT count(DISTINCT json_extract(body, '$.change.title_id')), max({STARTS}),
                 json_group_array(DISTINCT json_extract(body, '$.change.kind'))
             FROM task WHERE run = ?1 AND json_extract(body, '$.state') = 'queued' AND {}",
            handled(3)
        ),
        params![run.as_str(), date::timestamp(now), kinds.handled,],
        |row| Ok((count(row.get(0)?), row.get(1)?, row.get(2)?)),
    )?;
    let untitled = connection
        .prepare(&format!(
            "SELECT json_extract(body, '$.change.kind') AS kind, count(*)
             FROM task WHERE run = ?1 AND json_extract(body, '$.state') = 'queued'
                 AND json_extract(body, '$.change.title_id') IS NULL AND {}
             GROUP BY kind ORDER BY count(*) DESC, kind",
            handled(2)
        ))?
        .query_map(params![run.as_str(), kinds.handled], |row| {
            Ok(UntitledTasks {
                kind: row.get(0)?,
                tasks: count(row.get(1)?),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut kinds: Vec<String> = serde_json::from_str(&listed)?;
    kinds.sort();
    Ok(TasksWaiting {
        titles,
        untitled,
        last,
        kinds,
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
    /// Start the searches the plan counts: only a person may.
    #[serde(default)]
    pub search: bool,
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
    const DESCRIPTION: &'static str = "Queue changes to titles as tasks, run in order: \
        title.set_profile and title.set_locked (as title_update), file.move (title_move; a task per file), \
        title.remove (title_delete), file.replace, file.ignore, file.keep, or title.search (a person only). Each is refused now as its \
        operation would.";
    type Input = TaskAddInput;
    type Output = TaskAddOutput;

    async fn also_needs(&self, input: &TaskAddInput) -> Result<Vec<TokenScope>, OperationError> {
        Ok(input
            .changes
            .iter()
            .filter_map(|change| self.engine.handler(&change.0.kind))
            .map(TaskHandler::scope)
            .collect())
    }

    async fn call(
        &self,
        context: CallContext,
        input: TaskAddInput,
    ) -> Result<TaskAddOutput, OperationError> {
        if input.search && matches!(context.caller, Caller::Token { .. }) {
            return Err(OperationError::new(
                ErrorKind::Forbidden,
                "a change of many titles by an agent starts no search",
            )
            .with_hint("title_update and title_search each search one title"));
        }
        let items = self
            .engine
            .add_tasks(
                input.changes.into_iter().map(|change| change.0).collect(),
                context.caller.to_string(),
                input.plan,
                input.search,
            )
            .await?;
        Ok(TaskAddOutput { items })
    }
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskListInput {
    /// Only this one, whichever run it is of.
    #[serde(default)]
    pub id: Option<TaskId>,
    #[serde(default)]
    pub offset: Offset,
    #[serde(default)]
    pub limit: Limit,
    /// Also each title's counts.
    #[serde(default)]
    pub titles: bool,
    /// Only those running and just ended, as `progress` counts.
    #[serde(default)]
    pub in_progress: bool,
    /// Only the queued ones, first to start first, and `waiting`.
    #[serde(default)]
    pub waiting: bool,
    /// Only the ended ones, last ended first.
    #[serde(default)]
    pub ended: bool,
    /// Leave out the `background` ones.
    #[serde(default)]
    pub without_background: bool,
}

/// The newest run: the tasks queued since none was waiting. Then the newest run in the
/// background, which `progress`, `waiting` and `titles` never count.
#[derive(Debug, Serialize, JsonSchema)]
pub struct TaskListOutput {
    pub queued: u32,
    /// Every running one, also when not on this page.
    pub running: Vec<Task>,
    pub done: u32,
    pub failed: u32,
    pub canceled: u32,
    /// Null while nothing runs.
    pub progress: Option<TaskProgress>,
    /// With `waiting`, while a task is queued.
    pub waiting: Option<TasksWaiting>,
    /// With `titles`; else empty.
    pub titles: Vec<TitleTasks>,
    /// Running, queued, then ended.
    #[serde(flatten)]
    pub page: Page<Task>,
}

/// The queued tasks.
#[derive(Debug, Serialize, JsonSchema)]
pub struct TasksWaiting {
    /// How many titles they are of.
    pub titles: u32,
    /// Those of no title, such as webhooks and scans, the most first.
    pub untitled: Vec<UntitledTasks>,
    /// When the last one starts; null when each may start now.
    pub last: Option<String>,
    /// They are of these kinds, first by name.
    pub kinds: Vec<String>,
}

/// The queued tasks of one kind that are of no title.
#[derive(Debug, PartialEq, Eq, Serialize, JsonSchema)]
pub struct UntitledTasks {
    pub kind: String,
    pub tasks: u32,
}

/// The tasks that run and those just ended. A queued one is not counted.
#[derive(Debug, Serialize, JsonSchema)]
pub struct TaskProgress {
    pub ended: u32,
    /// With `ended`.
    pub total: u32,
}

pub struct TaskList {
    pub(crate) engine: Engine,
}

impl Operation for TaskList {
    const NAME: &'static str = "task_list";
    const DESCRIPTION: &'static str = "The tasks of the newest run, with counts by state.";
    const READ_ONLY: bool = true;
    type Input = TaskListInput;
    type Output = TaskListOutput;

    async fn call(
        &self,
        _: CallContext,
        input: TaskListInput,
    ) -> Result<TaskListOutput, OperationError> {
        self.engine.list_tasks(input).await
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskCancelInput {
    #[serde(default)]
    pub task_id: Option<TaskId>,
    /// Every queued one but `background` ones.
    #[serde(default)]
    pub all: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TaskCancelOutput {
    /// How many.
    pub canceled: u32,
}

pub struct TaskCancel {
    pub(crate) engine: Engine,
}

impl Operation for TaskCancel {
    const NAME: &'static str = "task_cancel";
    const DESCRIPTION: &'static str =
        "Cancel a queued task, or `all` of them; one started is refused.";
    const CLASS: ToolClass = ToolClass::Settings;
    type Input = TaskCancelInput;
    type Output = TaskCancelOutput;

    async fn call(
        &self,
        _: CallContext,
        input: TaskCancelInput,
    ) -> Result<TaskCancelOutput, OperationError> {
        let canceled = match (input.task_id, input.all) {
            (Some(task_id), false) => {
                self.engine.cancel_task(task_id).await?;
                1
            }
            (None, true) => self.engine.cancel_queued_tasks().await?,
            _ => {
                return Err(OperationError::new(
                    ErrorKind::InvalidInput,
                    "give `task_id` or `all`",
                ));
            }
        };
        Ok(TaskCancelOutput { canceled })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskRunInput {
    pub task_id: TaskId,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TaskRunOutput {
    pub task_id: TaskId,
    /// Null when it was asked to run before.
    pub change: Option<String>,
}

pub struct TaskRun {
    pub(crate) engine: Engine,
}

impl Operation for TaskRun {
    const NAME: &'static str = "task_run";
    const DESCRIPTION: &'static str = "Run a queued task now, before the others, whatever its \
        `not_before`. It starts as soon as a place is free; trackers' limits still hold.";
    type Input = TaskRunInput;
    type Output = TaskRunOutput;

    async fn also_needs(&self, input: &TaskRunInput) -> Result<Vec<TokenScope>, OperationError> {
        let id = input.task_id.clone();
        let (_, task) = (self.engine.inner.store)
            .read(move |c| read(c, &id))
            .await?;
        let handler = self.engine.handler(&task.change.kind);
        Ok(handler.map(TaskHandler::scope).into_iter().collect())
    }

    async fn call(
        &self,
        _: CallContext,
        input: TaskRunInput,
    ) -> Result<TaskRunOutput, OperationError> {
        let changed = self.engine.run_task_now(input.task_id.clone()).await?;
        Ok(TaskRunOutput {
            task_id: input.task_id,
            change: changed.then(|| "runs now".to_owned()),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicI64, Ordering};

    use TaskState::{Done, Failed, Queued, Running};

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

    /// A run of 4,000 Tasks takes each next one, ends it and counts the run in a
    /// number of steps that does not grow with the run.
    #[tokio::test]
    async fn a_long_run_of_tasks_takes_each_next_task_without_reading_the_whole_run() {
        const RUN: usize = 4_000;
        let dir = tempfile::tempdir().unwrap();
        let store = bowerbird_titles::testing::store(dir.path());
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
                    bulk: Vec::new(),
                    searching: Vec::new(),
                    changing: vec!["title.remove"],
                    scanning: Vec::new(),
                };
                queue(c, &kinds, &tasks)?;
                let one = one(false);
                let mut most = 0;
                for _ in 0..RUN {
                    let (next, took) = steps(c, |c| take_next(c, &kinds, 0));
                    let id = next?.map(|task| task.id).unwrap();
                    let (ended, ending) = steps(c, |c| end(c, &id, Ok(None)));
                    ended?;
                    let (listed, counting) = steps(c, |c| list(c, &kinds, &one, 0));
                    listed?;
                    most = most.max(took).max(ending).max(counting);
                    assert!(most < 2_000, "{most} steps for one task of {RUN}");
                }
                assert!(take_next(c, &kinds, 0)?.is_none());
                Ok(())
            })
            .await
            .unwrap();
    }

    fn one(titles: bool) -> TaskListInput {
        TaskListInput {
            limit: Limit::try_from(1).unwrap(),
            titles,
            ..TaskListInput::default()
        }
    }

    /// In progress are the running Tasks and those just ended: every one of the run, or, while a
    /// Task is put off, those ended since the oldest Task now due came due. A queued one is never
    /// there, due, held back by its Trackers or put off. With none running nothing is.
    #[tokio::test]
    async fn only_running_and_just_ended_tasks_are_in_progress() {
        let held = crate::moving::testing::held().await;
        let kinds = held.engine.kinds();
        let now = date::now_seconds();
        let at = move |hours: i64| Some(date::timestamp(now + hours * 3600));
        (held.store)
            .call(move |c| {
                // Hours from now: when each may start, and when it ended.
                let mut task = |not_before: Option<i64>| {
                    let new = want::NewWant {
                        kind: bowerbird_core::Kind::Film,
                        name: format!("Salt Meridian {not_before:?}"),
                        year: Some(2015),
                        ids: bowerbird_core::ExternalIds::default(),
                        scope: bowerbird_core::Scope::default(),
                        profile_id: bowerbird_core::id::ProfileId::new("hd"),
                    };
                    let bus = bowerbird_core::EventBus::default();
                    let added = want::add(c, &bus, new, "local").unwrap();
                    let change = TaskChange {
                        kind: "title.search".into(),
                        title_id: Some(added.title.id),
                        fields: Map::new(),
                    };
                    let mut task = TaskRecord::new(change, "ada");
                    task.queued_at = date::timestamp(now - 72 * 3600);
                    task.not_before = not_before.and_then(at);
                    task
                };
                let tasks = [None, Some(-1), Some(-2), Some(24)].map(&mut task);
                queue(c, &kinds, &tasks)?;
                let ids = tasks.each_ref().map(|task| task.id.clone());
                let start = |c: &mut Connection, task: usize, now: i64| {
                    let taken = take_next(c, &kinds, now)?.unwrap();
                    assert_eq!(taken.id, ids[task]);
                    Ok::<_, StoreError>(())
                };
                let ended = |c: &mut Connection, task: usize, hours: i64| {
                    end(c, &ids[task], Ok(None))?;
                    let set =
                        "UPDATE task SET body = json_set(body, '$.ended_at', ?2) WHERE id = ?1";
                    c.execute(set, params![ids[task].as_str(), at(hours)])?;
                    Ok::<_, StoreError>(())
                };
                // The counts, and which Tasks are listed.
                let read = |c: &mut Connection, now: i64| {
                    let input = TaskListInput {
                        in_progress: true,
                        ..TaskListInput::default()
                    };
                    let listed = list(c, &kinds, &input, now)?;
                    let counts = listed.progress.map(|one| (one.ended, one.total));
                    let total = counts.map_or(0, |(_, total)| total);
                    assert_eq!(listed.page.total, total, "the list is what is counted");
                    let places: Vec<usize> = (listed.page.items.iter())
                        .map(|task| ids.iter().position(|id| *id == task.id).unwrap())
                        .collect();
                    Ok::<_, StoreError>((counts, places))
                };
                assert_eq!(
                    read(c, now)?,
                    (None, vec![]),
                    "three could start, none runs"
                );
                start(c, 0, now)?;
                assert_eq!(read(c, now)?, (Some((0, 1)), vec![0]));
                ended(c, 0, -70)?;
                assert_eq!(read(c, now)?, (None, vec![]), "between two tasks");
                start(c, 1, now)?;
                let first_left_out = (Some((0, 1)), vec![1]);
                assert_eq!(read(c, now)?, first_left_out, "ended before both came due");
                ended(c, 1, 0)?;
                start(c, 2, now)?;
                assert_eq!(read(c, now)?, (Some((1, 2)), vec![2, 1]));

                // Its Trackers hold it back: queued again until they answer.
                let held_back = "UPDATE task SET body = json_set(body, '$.waits',
                    json_object('why', 'rate_limited', 'until', ?2)) WHERE id = ?1";
                c.execute(held_back, params![ids[2].as_str(), at(1)])?;
                assert_eq!(end(c, &ids[2], Ok(None))?, TaskState::Queued);
                assert_eq!(read(c, now)?, (None, vec![]), "one held back, one put off");
                let whole = list(c, &kinds, &TaskListInput::default(), now)?;
                assert_eq!((whole.page.total, whole.queued), (4, 2), "the whole list");

                let tomorrow = now + 24 * 3600;
                start(c, 3, tomorrow)?;
                let every_ended = (Some((2, 3)), vec![3, 1, 0]);
                assert_eq!(read(c, tomorrow)?, every_ended, "nothing put off");
                Ok(())
            })
            .await
            .unwrap();
    }

    /// Beside a search put off to tomorrow, a Title's row counts its moves alone, a failed one
    /// only until it is queued again, and names the search once the moves are done.
    #[tokio::test]
    async fn a_titles_moves_are_counted_apart_from_a_search_put_off() {
        let held = crate::moving::testing::held().await;
        let kinds = held.engine.kinds();
        let now = date::now_seconds();
        (held.store)
            .call(move |c| {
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
                let task = |kind: &str, file: Option<&str>, queued: i64| {
                    let change = TaskChange {
                        kind: kind.into(),
                        title_id: Some(title_id.clone()),
                        fields: Map::new(),
                    };
                    let mut task = TaskRecord::new(change, "ada");
                    task.queued_at = date::timestamp(now + queued);
                    task.file = file.map(|path| TaskFile {
                        path: LibraryPath::new(path),
                        media_path_id: MediaPathId::new("films"),
                        bytes: 1,
                        identity: serde_json::from_value(json!({"dev": 1, "ino": 1})).unwrap(),
                        modified: 0,
                        method: MoveMethod::Rename,
                    });
                    task
                };
                let mut search = task("title.search", None, -60);
                search.not_before = Some(date::timestamp(now + 24 * 3600));
                queue(c, &kinds, &[search])?;
                let moves = ["1.mkv", "2.mkv"].map(|file| task("file.move", Some(file), -60));
                queue(c, &kinds, &moves)?;
                let read = |c: &mut Connection| {
                    let mut listed = list(c, &kinds, &one(true), now)?;
                    let row = listed.titles.remove(0);
                    let next = row.next.map(|next| next.kind).unwrap_or_default();
                    Ok::<_, StoreError>((next, row.done, row.tasks, row.failed))
                };
                let said = |next: &str, done, tasks, failed| (next.to_owned(), done, tasks, failed);
                assert_eq!(read(c)?, said("file.move", 0, 2, 0));
                let ends = |c: &mut Connection, how| {
                    let taken = take_next(c, &kinds, now)?.unwrap();
                    assert_eq!(read(c)?.0, "file.move", "while it runs");
                    end(c, &taken.id, how)
                };
                ends(c, Ok(None))?;
                assert_eq!(read(c)?, said("file.move", 1, 2, 0));
                ends(c, Err("taken".to_owned()))?;
                assert_eq!(read(c)?, said("title.search", 0, 1, 1), "one failed");
                queue(c, &kinds, &[task("file.move", Some("2.mkv"), 60)])?;
                assert_eq!(read(c)?, said("file.move", 0, 1, 0), "queued again");
                ends(c, Ok(None))?;
                assert_eq!(read(c)?, said("title.search", 0, 1, 0));
                Ok(())
            })
            .await
            .unwrap();
    }

    /// With three searches running, 20,000 queued searching Tasks are not read
    /// one by one: the one planned with no search behind them starts in steps that do not
    /// grow with the run.
    #[tokio::test]
    async fn three_searches_running_take_a_task_planned_with_none_past_20000_that_search() {
        const RUN: usize = 20_000;
        const SET: &str = "title.set_profile";
        let dir = tempfile::tempdir().unwrap();
        let store = bowerbird_titles::testing::store(dir.path());
        store
            .call(|c| {
                let bus = bowerbird_core::EventBus::default();
                let mut add = |name: &str| {
                    let new = want::NewWant {
                        kind: bowerbird_core::Kind::Film,
                        name: name.into(),
                        year: Some(2015),
                        ids: bowerbird_core::ExternalIds::default(),
                        scope: bowerbird_core::Scope::default(),
                        profile_id: bowerbird_core::id::ProfileId::new("hd"),
                    };
                    want::add(c, &bus, new, "local").map(|added| added.title.id)
                };
                let searched = add("Salt Meridian")?;
                let quiet = add("Paper Lanterns")?;
                let first = [add("Amber Field")?, add("Birch Lane")?, add("Cedar Point")?];
                let task = |title_id: &TitleId, searches| {
                    let change = TaskChange {
                        kind: SET.into(),
                        title_id: Some(title_id.clone()),
                        fields: Map::new(),
                    };
                    TaskRecord {
                        searches: Some(searches),
                        ..TaskRecord::new(change, "ada")
                    }
                };
                let mut tasks: Vec<TaskRecord> = first.iter().map(|id| task(id, 1)).collect();
                tasks.extend((0..RUN).map(|_| task(&searched, 1)));
                tasks.push(task(&quiet, 0));
                let kinds = Kinds {
                    handled: format!(r#"["{SET}"]"#),
                    ahead: vec![SET],
                    bulk: Vec::new(),
                    searching: vec![SET],
                    changing: Vec::new(),
                    scanning: Vec::new(),
                };
                queue(c, &kinds, &tasks)?;
                for title_id in first {
                    let next = take_next(c, &kinds, 0)?.unwrap();
                    assert_eq!(next.change.title_id, Some(title_id));
                }
                let (next, took) = steps(c, |c| take_next(c, &kinds, 0));
                assert_eq!(next?.unwrap().change.title_id, Some(quiet));
                assert!(took < 2_000, "{took} steps past {RUN} searching tasks");
                let (next, took) = steps(c, |c| take_next(c, &kinds, 0));
                assert!(next?.is_none());
                assert!(took < 2_000, "{took} steps past {RUN} searching tasks");
                Ok(())
            })
            .await
            .unwrap();
    }

    /// A first look-up goes before the searches queued ahead of it, and beside three that run.
    /// Three look-ups leave a place, which no search takes.
    #[tokio::test]
    async fn first_look_ups_wait_behind_no_search_and_leave_a_place() {
        let dir = tempfile::tempdir().unwrap();
        let store = bowerbird_titles::testing::store(dir.path());
        (store)
            .call(|c| {
                let kinds = Kinds::of(HANDLERS);
                let add = |c: &mut Connection, kind: &str, n: usize| {
                    let change = || TaskChange {
                        kind: kind.into(),
                        title_id: Some(TitleId::generate()),
                        fields: Map::new(),
                    };
                    let tasks: Vec<_> = (0..n).map(|_| TaskRecord::new(change(), OWN)).collect();
                    queue(c, &kinds, &tasks).map(drop)
                };
                let taken = |c: &mut Connection| {
                    let mut taken = Vec::new();
                    while let Some(task) = take_next(c, &kinds, 0)? {
                        taken.push(task.change.kind);
                    }
                    Ok::<_, StoreError>(taken)
                };
                add(c, TITLE_SEARCH, 5)?;
                assert_eq!(taken(c)?, [TITLE_SEARCH; 3]);
                add(c, TITLE_LOOKUP, 5)?;
                assert_eq!(taken(c)?, [TITLE_LOOKUP], "beside three searches");

                let run = waiting_run(c, &kinds)?.unwrap();
                for task in in_state(c, &kinds, &run, TaskState::Running, 9)? {
                    end(c, &task.id, Ok(None))?;
                }
                assert_eq!(taken(c)?, [TITLE_LOOKUP; 3], "before two searches");
                add(c, "title.remove", 1)?;
                assert_eq!(taken(c)?, ["title.remove"], "a place is free");
                Ok(())
            })
            .await
            .unwrap();
    }

    /// The Task worker takes no webhook, asked to run now or not, and eight that are sent hold none
    /// of its places. The ninth goes once one of the eight ended.
    #[tokio::test]
    async fn webhooks_are_sent_apart_and_hold_no_place() {
        let dir = tempfile::tempdir().unwrap();
        let store = bowerbird_titles::testing::store(dir.path());
        (store)
            .call(|c| {
                let kinds = Kinds::of(HANDLERS);
                let task = |kind: &str| {
                    let change = TaskChange {
                        kind: kind.into(),
                        title_id: (kind != WEBHOOK_SEND).then(TitleId::generate),
                        fields: Map::new(),
                    };
                    TaskRecord::new(change, OWN)
                };
                let mut webhooks: Vec<_> = (0..9).map(|_| task(WEBHOOK_SEND)).collect();
                webhooks[0].run_now = true;
                queue(c, &kinds, &webhooks)?;
                assert!(take_next(c, &kinds, 0)?.is_none());
                let sent = take_apart(c, &kinds, false, &[WEBHOOK_SEND], &[], 8, 0)?;
                assert_eq!(sent.len(), 8);
                let mut at_work: Vec<_> = sent.iter().map(|task| task.id.clone()).collect();
                let more = |c: &mut Connection, at_work: &[TaskId]| {
                    take_apart(c, &kinds, false, &[WEBHOOK_SEND], at_work, 8, 0)
                };
                assert!(more(c, &at_work)?.is_empty(), "eight at work");
                end(c, &at_work.remove(0), Ok(None))?;
                assert_eq!(more(c, &at_work)?.len(), 1, "the ninth, in the free place");
                queue(c, &kinds, &[task("title.remove")])?;
                let next = take_next(c, &kinds, 0)?.unwrap();
                assert_eq!(next.change.kind, "title.remove");
                Ok(())
            })
            .await
            .unwrap();
    }

    /// A kind made only for these tests: each Task waits for a permit, then ends done.
    struct Probe {
        kind: &'static str,
        files: OnFiles,
        started: tokio::sync::Notify,
        permits: tokio::sync::Semaphore,
        /// Its Tasks running now, and the most that ever ran at once.
        running: std::sync::atomic::AtomicUsize,
        most: std::sync::atomic::AtomicUsize,
        /// Its next run crashes.
        crashes: std::sync::atomic::AtomicBool,
    }

    const PROBE: &str = "probe.wait";

    /// A probe kind that works on files.
    const FILE_PROBE: &str = "probe.files";

    /// A probe kind that scans a Media path.
    const SCAN_PROBE: &str = "probe.scan";

    impl Probe {
        fn leaked(kind: &'static str, files: OnFiles) -> &'static Self {
            Box::leak(Box::new(Self {
                kind,
                files,
                started: tokio::sync::Notify::new(),
                permits: tokio::sync::Semaphore::new(0),
                running: Default::default(),
                most: Default::default(),
                crashes: Default::default(),
            }))
        }
    }

    impl TaskHandler for Probe {
        fn kind(&self) -> &'static str {
            self.kind
        }

        fn scope(&self) -> TokenScope {
            TokenScope::Request
        }

        fn files(&self) -> OnFiles {
            self.files
        }

        fn bulk(&self) -> bool {
            self.files == OnFiles::Scans
        }

        fn added(&self) -> bool {
            true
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
                let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
                self.most.fetch_max(now, Ordering::SeqCst);
                self.started.notify_one();
                self.permits.acquire().await.unwrap().forget();
                self.running.fetch_sub(1, Ordering::SeqCst);
                let crashes = self.crashes.swap(false, Ordering::SeqCst);
                assert!(
                    !crashes,
                    "no answer from https://a.test/?passkey={}",
                    "s3cret"
                );
                Ok(None)
            })
        }
    }

    fn scan_of(media_path_id: &str) -> TaskChange {
        TaskChange {
            kind: SCAN_PROBE.into(),
            title_id: None,
            fields: Map::from_iter([("media_path_id".into(), json!(media_path_id))]),
        }
    }

    struct Probed {
        held: crate::moving::testing::Held,
        probe: &'static Probe,
        file_probe: &'static Probe,
        scan_probe: &'static Probe,
    }

    async fn probed() -> Probed {
        let mut held = crate::moving::testing::held().await;
        let probe = Probe::leaked(PROBE, OnFiles::Nothing);
        let file_probe = Probe::leaked(FILE_PROBE, OnFiles::Changes);
        let scan_probe = Probe::leaked(SCAN_PROBE, OnFiles::Scans);
        let handlers = &mut Arc::get_mut(&mut held.engine.inner).unwrap().task_handlers;
        handlers.push(probe);
        handlers.push(file_probe);
        handlers.push(scan_probe);
        Probed {
            held,
            probe,
            file_probe,
            scan_probe,
        }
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
                .add_tasks(changes, "ada".into(), false, true)
                .await
                .unwrap()
        }

        /// A film asked for, named `name`.
        async fn title(&self, name: &str) -> TitleId {
            let name = name.to_owned();
            (self.held.store)
                .call(move |c| {
                    let new = want::NewWant {
                        kind: bowerbird_core::Kind::Film,
                        name,
                        year: Some(2015),
                        ids: bowerbird_core::ExternalIds::default(),
                        scope: bowerbird_core::Scope::default(),
                        profile_id: bowerbird_core::id::ProfileId::new("hd"),
                    };
                    let bus = bowerbird_core::EventBus::default();
                    Ok(want::add(c, &bus, new, "local")?.title.id)
                })
                .await
                .unwrap()
        }

        /// Queues one Task of `kind` for each Title, in this order.
        async fn add_each(&self, tasks: &[(&str, &TitleId)]) {
            let changes = (tasks.iter())
                .map(|(kind, title_id)| TaskChange {
                    kind: (*kind).into(),
                    title_id: Some((*title_id).clone()),
                    fields: Map::new(),
                })
                .collect();
            let added = (self.engine().add_tasks(changes, "ada".into(), false, true))
                .await
                .unwrap();
            assert!(added.iter().all(|a| a.task_ids.len() == 1), "{added:?}");
        }

        /// Queues a scan of each Media path, in this order.
        async fn add_scans(&self, media_path_ids: &[&str]) {
            let changes = (media_path_ids.iter()).map(|id| scan_of(id)).collect();
            let added = self
                .engine()
                .add_tasks(changes, "ada".into(), false, true)
                .await;
            assert!(added.unwrap().iter().all(|a| a.task_ids.len() == 1));
        }

        /// The listed Tasks' states, in the order queued, once every Task that can start has.
        async fn settled_states(&self) -> Vec<TaskState> {
            let settled = self.settled().await;
            settled.into_iter().map(|(_, state)| state).collect()
        }

        /// The listed Tasks' names and states, in the order queued, once every Task that
        /// can start has.
        async fn settled(&self) -> Vec<(String, TaskState)> {
            // The second tick waits a second of the paused clock, once every Task is idle.
            let mut second = tokio::time::interval(Duration::from_secs(1));
            second.tick().await;
            second.tick().await;
            let items = self.queue_order().await;
            items.into_iter().map(|t| (t.name, t.state)).collect()
        }

        fn release(&self) {
            self.probe.permits.add_permits(100);
            self.file_probe.permits.add_permits(100);
            self.scan_probe.permits.add_permits(100);
        }

        /// The listed Tasks in the order queued; the list puts running ones first.
        async fn queue_order(&self) -> Vec<Task> {
            let mut items = self.listed().await.page.items;
            items.sort_by(|a, b| a.id.as_str().cmp(b.id.as_str()));
            items
        }

        async fn listed(&self) -> TaskListOutput {
            let engine = self.engine();
            (engine.list_tasks(TaskListInput::default())).await.unwrap()
        }

        /// Each listed Task's state and reason, in the order queued.
        async fn states(&self) -> Vec<(TaskState, Option<String>)> {
            let items = self.queue_order().await;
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

    /// A kind with its handler, added for this test only, is planned, run and listed
    /// with no change to the queue.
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

    /// A Profile change queued after two scans is taken before them: every kind that is
    /// not bulk goes first. Asked of the take itself: once taken, a scan and a change run side
    /// by side and either may end first.
    #[tokio::test]
    async fn a_profile_change_queued_behind_scans_runs_before_them() {
        let held = crate::moving::testing::held().await;
        let (kinds, title_id) = (held.engine.kinds(), held.title_id.clone());
        let taken = (held.store)
            .call(move |c| {
                let scan = |id: &str| TaskChange {
                    kind: "media_path.scan".into(),
                    title_id: None,
                    fields: Map::from_iter([("media_path_id".into(), json!(id))]),
                };
                let change = TaskChange {
                    kind: "title.set_profile".into(),
                    title_id: Some(title_id),
                    fields: Map::from_iter([("profile_id".into(), json!("uhd"))]),
                };
                let tasks = [scan("films"), scan("archive"), change]
                    .map(|change| TaskRecord::new(change, "ada"));
                queue(c, &kinds, &tasks)?;
                let mut taken = Vec::new();
                for _ in 0..2 {
                    let task = take_next(c, &kinds, 0)?.unwrap();
                    end(c, &task.id, Ok(None))?;
                    taken.push(task.change.kind);
                }
                Ok(taken)
            })
            .await
            .unwrap();
        assert_eq!(taken, ["title.set_profile", "media_path.scan"]);
    }

    /// A search owed to one held Tracker asks no other: the Title still gets its own.
    #[tokio::test]
    async fn an_owed_search_is_no_search_of_the_whole_title() {
        let held = crate::moving::testing::held().await;
        let (kinds, title_id) = (held.engine.kinds(), held.title_id.clone());
        let added = (held.store)
            .call(move |c| {
                let owed = OwedSearch {
                    trackers: vec![TrackerId::new("held")],
                    ..OwedSearch::whole(Vec::new())
                };
                let mut task = TaskRecord::new(search_change(title_id.clone()), OWN);
                task.owed = vec![owed];
                insert(c, &task.id.clone(), &task)?;
                let spaced = || queue_spaced(c, &kinds, vec![title_id.clone()], "ada", (0, 1));
                Ok([spaced()?, spaced()?])
            })
            .await
            .unwrap();
        assert_eq!(added, [1, 0]);
    }

    /// A long list is planned while a scan is queued and ends: the list's first id is the older
    /// one, and the list still runs.
    #[tokio::test]
    async fn a_run_planned_before_one_that_ended_is_taken() {
        let probed = probed().await;
        let kinds = probed.engine().kinds();
        let taken = (probed.held.store)
            .call(move |c| {
                let [planned, scan] =
                    ["films", "archive"].map(|id| TaskRecord::new(scan_of(id), "ada"));
                queue(c, &kinds, std::slice::from_ref(&scan))?;
                let first = take_next(c, &kinds, 0)?.unwrap();
                end(c, &first.id, Ok(None))?;
                queue(c, &kinds, std::slice::from_ref(&planned))?;
                let listed = list(c, &kinds, &TaskListInput::default(), 0)?;
                let next = take_next(c, &kinds, 0)?;
                Ok((listed.queued, next.map(|task| task.id) == Some(planned.id)))
            })
            .await
            .unwrap();
        assert_eq!(taken, (1, true));
    }

    /// A handler that works for eight days is running all along, and the Title's next Task waits.
    #[tokio::test(start_paused = true)]
    async fn a_task_runs_however_long_its_handler_works() {
        let probed = probed().await;
        probed.add(2).await;
        let engine = probed.engine().clone();
        let worker = tokio::spawn(async move { engine.run_tasks().await });
        probed.probe.started.notified().await;
        tokio::time::advance(Duration::from_secs(8 * 24 * 60 * 60)).await;
        assert_eq!(
            probed.states().await,
            [(TaskState::Running, None), (TaskState::Queued, None)]
        );
        probed.release();
        worker.await.unwrap();
        assert_eq!(probed.states().await, [(Done, None), (Done, None)]);
    }

    /// A crash ends the Task as failed with its text, less any secret, and the Title's next Task
    /// runs.
    #[tokio::test]
    async fn a_crash_fails_its_task_at_once_with_its_text() {
        let probed = probed().await;
        probed.add(2).await;
        probed.probe.crashes.store(true, Ordering::SeqCst);
        probed.release();
        probed.engine().run_tasks().await;
        assert_eq!(
            probed.states().await,
            [
                (
                    Failed,
                    Some("no answer from https://a.test/?passkey=REDACTED".into())
                ),
                (Done, None)
            ]
        );
    }

    /// Queued for 7 days or due 7 days ago, a Task is deleted; one put off is counted from then,
    /// and one that runs is kept.
    #[tokio::test]
    async fn a_task_queued_for_7_days_is_deleted_and_a_running_one_is_not() {
        let probed = probed().await;
        let added = probed.add(4).await;
        let now = probed.engine().now();
        let kinds = probed.engine().kinds();
        let day = 24 * 60 * 60;
        let ids: Vec<TaskId> = added
            .iter()
            .flat_map(|task| task.task_ids.clone())
            .collect();
        let (running, later) = (ids[1].clone(), ids[3].clone());
        let (left, counted) = (probed.held.store)
            .call(move |c| {
                let (run, mut task) = read(c, &running)?;
                task.state = TaskState::Running;
                set_state(c, &run, &task, TaskState::Queued)?;
                let (_, mut task) = read(c, &later)?;
                task.not_before = Some(date::timestamp(now + 2 * day));
                write(c, &task)?;
                let mut left = Vec::new();
                for days in [6, 8, 10] {
                    prune(c, &kinds, now + days * day)?;
                    let kept = c
                        .prepare("SELECT id FROM task ORDER BY id")?
                        .query_map([], |row| row.get(0))?
                        .collect::<Result<Vec<TaskId>, _>>()?;
                    left.push(kept);
                }
                let run = waiting_run(c, &kinds)?.unwrap();
                Ok((left, (run.clone(), counts(c, &run)?)))
            })
            .await
            .unwrap();
        let running = ids[1].clone();
        assert_eq!(
            left,
            [
                ids.clone(),
                vec![running.clone(), ids[3].clone()],
                vec![running.clone()]
            ]
        );
        assert_eq!(counted, (running, [0, 1, 0, 0, 0]));
    }

    /// Tasks whose kind has no handler, an old kind word's in a run of its own and two
    /// another build wrote among this build's (one without a Title), are not run, listed,
    /// counted or changed, and the Tasks after them run.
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

    /// A Task an older build stored running reads, is queued again at start and runs.
    #[tokio::test]
    async fn a_task_an_older_build_stored_reads_and_runs() {
        let probed = probed().await;
        let id = TaskId::generate();
        let body = json!({"id": id, "change": {"kind": "title.remove",
            "title_id": probed.held.title_id}, "state": "running", "by": "ada",
            "queued_at": "2026-12-18T10:00:00Z", "last_alive_at": "2026-12-18T10:01:00Z",
            "deletes_files": true});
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

    /// Six Tasks for six Titles: four run at once, and the other two start as places
    /// free.
    #[tokio::test(start_paused = true)]
    async fn at_most_four_tasks_run_at_once() {
        let probed = probed().await;
        let mut titles = Vec::new();
        for name in ["Amber", "Birch", "Cedar", "Dune", "Elm", "Fern"] {
            titles.push(probed.title(name).await);
        }
        let tasks: Vec<(&str, &TitleId)> = titles.iter().map(|id| (PROBE, id)).collect();
        probed.add_each(&tasks).await;
        let engine = probed.engine().clone();
        let worker = tokio::spawn(async move { engine.run_tasks().await });

        let states: Vec<TaskState> = (probed.settled().await.into_iter())
            .map(|(_, state)| state)
            .collect();
        assert_eq!(states, [Running, Running, Running, Running, Queued, Queued]);
        assert_eq!(probed.listed().await.running.len(), 4);

        probed.release();
        worker.await.unwrap();
        assert_eq!(probed.probe.most.load(Ordering::SeqCst), 4);
        assert!(
            probed
                .states()
                .await
                .iter()
                .all(|(state, _)| *state == Done)
        );
    }

    /// Three Tasks on files for three Titles run one at a time, while a Task of
    /// another kind runs beside the first.
    #[tokio::test(start_paused = true)]
    async fn two_tasks_on_files_never_run_together() {
        let probed = probed().await;
        let mut titles = Vec::new();
        for name in ["Amber", "Birch", "Cedar", "Dune"] {
            titles.push(probed.title(name).await);
        }
        let tasks = [
            (FILE_PROBE, &titles[0]),
            (FILE_PROBE, &titles[1]),
            (FILE_PROBE, &titles[2]),
            (PROBE, &titles[3]),
        ];
        probed.add_each(&tasks).await;
        let engine = probed.engine().clone();
        let worker = tokio::spawn(async move { engine.run_tasks().await });

        let states: Vec<TaskState> = (probed.settled().await.into_iter())
            .map(|(_, state)| state)
            .collect();
        assert_eq!(states, [Running, Queued, Queued, Running]);

        probed.release();
        worker.await.unwrap();
        assert_eq!(probed.file_probe.most.load(Ordering::SeqCst), 1);
        assert!(
            probed
                .states()
                .await
                .iter()
                .all(|(state, _)| *state == Done)
        );
    }

    /// A Task put off to tomorrow and asked to run now takes the next free place, before those
    /// queued ahead of it, but no place beyond the four, none beside another Task on files, and
    /// not before an earlier Task of its Title.
    #[tokio::test(start_paused = true)]
    async fn a_task_run_now_starts_before_the_rest_within_the_limits() {
        let probed = probed().await;
        let mut titles = Vec::new();
        for name in ["Amber", "Birch", "Cedar", "Dune", "Elm", "Fern", "Gull"] {
            titles.push(probed.title(name).await);
        }
        let mut tasks = vec![(FILE_PROBE, &titles[0])];
        tasks.extend(titles[1..].iter().map(|id| (PROBE, id)));
        tasks.extend([(PROBE, &titles[5]), (FILE_PROBE, &titles[4])]);
        probed.add_each(&tasks).await;
        let ids: Vec<TaskId> = (probed.queue_order().await.into_iter())
            .map(|task| task.id)
            .collect();
        let [gull, second_of_fern, file_of_elm] = [6, 7, 8].map(|n: usize| ids[n].clone());
        let (id, tomorrow) = (gull.clone(), probed.engine().now() + 24 * 3600);
        (probed.held.store)
            .call(move |c| {
                let set = "UPDATE task SET body = json_set(body, '$.not_before', ?2) WHERE id = ?1";
                c.execute(set, params![id.as_str(), date::timestamp(tomorrow)])?;
                Ok(())
            })
            .await
            .unwrap();
        let engine = probed.engine().clone();
        let worker = tokio::spawn(async move { engine.run_tasks().await });
        let running = async || {
            let states = probed.settled_states().await;
            let running = states.iter().enumerate();
            let running = running.filter(|(_, state)| **state == Running);
            running.map(|(n, _)| n).collect::<Vec<usize>>()
        };
        assert_eq!(running().await, [0, 1, 2, 3]);

        for id in [&second_of_fern, &file_of_elm, &gull] {
            assert!(probed.engine().run_task_now(id.clone()).await.unwrap());
        }
        assert_eq!(running().await, [0, 1, 2, 3], "every place is taken");
        assert!(!probed.engine().run_task_now(gull).await.unwrap(), "again");
        let refused = (probed.engine().run_task_now(ids[0].clone())).await;
        assert_eq!(refused.unwrap_err().kind, ErrorKind::Conflict, "running");

        probed.probe.permits.add_permits(1);
        let now_running = running().await;
        assert!(now_running.contains(&6), "Gull first: {now_running:?}");
        assert_eq!(now_running.len(), 4);
        probed.probe.permits.add_permits(1);
        let now_running = running().await;
        assert!(now_running.contains(&4), "Elm's first: {now_running:?}");

        probed.release();
        worker.await.unwrap();
        assert_eq!(probed.file_probe.most.load(Ordering::SeqCst), 1);
        assert!(probed.settled_states().await.iter().all(|s| *s == Done));
    }

    /// Running a Task needs the scope of what it does, whoever queued it.
    #[tokio::test]
    async fn running_a_task_needs_its_kinds_scope() {
        use TokenScope::{Delete, Manage, Request};
        let probed = probed().await;
        let run = TaskRun {
            engine: probed.engine().clone(),
        };
        let mut needs = Vec::new();
        for handler in HANDLERS {
            let task = TaskRecord::new(probed.change(handler.kind()), "ada");
            let task_id = task.id.clone();
            (probed.held.store)
                .call(move |c| insert(c, &TaskId::generate(), &task))
                .await
                .unwrap();
            let scopes = run.also_needs(&TaskRunInput { task_id }).await.unwrap();
            needs.push((handler.kind(), scopes));
        }
        needs.sort_unstable();
        assert_eq!(
            needs,
            [
                ("file.ignore", vec![Request]),
                ("file.keep", vec![Delete]),
                ("file.move", vec![Manage]),
                ("file.replace", vec![Request]),
                ("media_path.scan", vec![Manage]),
                ("season.clean_up", vec![Delete]),
                ("title.clean_up", vec![Delete]),
                ("title.lookup", vec![Request]),
                ("title.preview", vec![Request]),
                ("title.refresh", vec![Request]),
                ("title.remove", vec![Delete]),
                ("title.search", vec![Request]),
                ("title.search_missing", vec![Request]),
                ("title.set_locked", vec![Request]),
                ("title.set_profile", vec![Request]),
                ("webhook.send", vec![Request]),
            ]
        );
    }

    /// Four Tasks run and two wait: canceling all takes the two, and leaves those that run.
    #[tokio::test(start_paused = true)]
    async fn canceling_all_takes_every_queued_task_and_no_running_one() {
        let probed = probed().await;
        let mut titles = Vec::new();
        for name in ["Amber", "Birch", "Cedar", "Dune", "Elm", "Fern"] {
            titles.push(probed.title(name).await);
        }
        let tasks: Vec<(&str, &TitleId)> = titles.iter().map(|id| (PROBE, id)).collect();
        probed.add_each(&tasks).await;
        let engine = probed.engine().clone();
        let worker = tokio::spawn(async move { engine.run_tasks().await });
        probed.settled_states().await;

        assert_eq!(probed.engine().cancel_queued_tasks().await.unwrap(), 2);
        assert_eq!(probed.engine().cancel_queued_tasks().await.unwrap(), 0);
        probed.release();
        worker.await.unwrap();

        let canceled = TaskState::Canceled;
        let states = probed.settled_states().await;
        assert_eq!(states, [Done, Done, Done, Done, canceled, canceled]);
        let listed = probed.listed().await;
        assert_eq!((listed.queued, listed.canceled), (0, 2), "the counts");
    }

    /// With `waiting` the queued Tasks come first to start first: those that may start, one
    /// asked to run now ahead, then by the time each waits for. Titles are counted once.
    #[tokio::test]
    async fn the_waiting_tasks_are_listed_first_to_start_first() {
        let probed = probed().await;
        let kinds = probed.engine().kinds();
        let now = date::now_seconds();
        let at = move |hours: i64| Some(date::timestamp(now + hours * 3600));
        let (a, b) = (probed.title("Amber").await, probed.title("Birch").await);
        (probed.held.store)
            .call(move |c| {
                let task = |kind: &str, title_id: &TitleId, not_before| {
                    let change = TaskChange {
                        kind: kind.into(),
                        title_id: Some(title_id.clone()),
                        fields: Map::new(),
                    };
                    TaskRecord {
                        not_before,
                        ..TaskRecord::new(change, "ada")
                    }
                };
                let tomorrow = task(TITLE_SEARCH, &a, at(24));
                let mut held_back = task(TITLE_SEARCH, &b, at(-1));
                held_back.waits = Some(TaskWait {
                    why: NotSearched::RateLimited,
                    until: at(2).unwrap(),
                });
                let came_due = task(TITLE_SEARCH_MISSING, &a, at(-2));
                let mut asked = task(TITLE_SEARCH_MISSING, &b, at(0));
                asked.run_now = true;
                let tasks = [tomorrow, held_back, came_due, asked];
                queue(c, &kinds, &tasks)?;
                let read = |c: &Connection| {
                    let input = TaskListInput {
                        waiting: true,
                        ..TaskListInput::default()
                    };
                    let listed = list(c, &kinds, &input, now)?;
                    let places: Vec<Option<usize>> = (listed.page.items.iter())
                        .map(|one| tasks.iter().position(|task| task.id == one.id))
                        .collect();
                    Ok::<_, StoreError>((places, listed.waiting.unwrap()))
                };
                let (places, waiting) = read(c)?;
                assert_eq!(places, [3, 2, 1, 0].map(Some));
                assert_eq!(
                    (waiting.titles, &waiting.kinds[..]),
                    (2, &[TITLE_SEARCH.into(), TITLE_SEARCH_MISSING.into()][..])
                );
                assert_eq!(waiting.last, at(24));
                assert_eq!(waiting.untitled, []);
                queue(c, &kinds, &[task(PROBE, &a, None)])?;
                assert_eq!(read(c)?.1.kinds.len(), 3);
                let scan = |id| TaskRecord::new(scan_of(id), "ada");
                queue(c, &kinds, &[scan("a"), scan("b")])?;
                let waiting = read(c)?.1;
                assert_eq!(waiting.titles, 2, "a scan is of no title");
                let untitled = waiting.untitled.iter().map(|of| (&of.kind[..], of.tasks));
                assert_eq!(untitled.collect::<Vec<_>>(), [(SCAN_PROBE, 2)]);
                Ok(())
            })
            .await
            .unwrap();
    }

    /// While one Task waits and one runs, `waiting` and `ended` each page their own part, the last
    /// ended first, and an ended one goes 30 days after its end, the run's first too.
    #[tokio::test]
    async fn waiting_and_ended_tasks_page_apart_and_ended_ones_go_after_30_days() {
        const DAY: i64 = 24 * 60 * 60;
        let probed = probed().await;
        let kinds = probed.engine().kinds();
        let now = date::now_seconds();
        let title = probed.title("Amber").await;
        (probed.held.store)
            .call(move |c| {
                let task = |state, ended: Option<i64>| TaskRecord {
                    state,
                    ended_at: ended.map(|days| date::timestamp(now - days * DAY)),
                    not_before: (state == Queued).then(|| date::timestamp(now + DAY)),
                    ..TaskRecord::new(
                        TaskChange {
                            kind: PROBE.into(),
                            title_id: Some(title.clone()),
                            fields: Map::new(),
                        },
                        "ada",
                    )
                };
                let failed = TaskState::Failed;
                let tasks = [
                    task(Done, Some(40)),
                    task(Done, Some(1)),
                    task(failed, Some(31)),
                    task(Done, Some(29)),
                    task(Queued, None),
                    task(Running, None),
                ];
                for one in &tasks {
                    insert(c, &tasks[0].id, one)?;
                }
                let read = |c: &Connection, waiting, ended, offset: u32| {
                    let input = serde_json::from_value(serde_json::json!({
                        "waiting": waiting, "ended": ended, "offset": offset, "limit": 2,
                    }))?;
                    let page = list(c, &kinds, &input, now)?.page;
                    let places: Vec<Option<usize>> = (page.items.iter())
                        .map(|one| tasks.iter().position(|task| task.id == one.id))
                        .collect();
                    Ok::<_, StoreError>((places, page.total))
                };
                assert_eq!(read(c, true, false, 0)?, (vec![Some(4)], 1), "waiting");
                assert_eq!(read(c, false, true, 0)?, ([1, 3].map(Some).to_vec(), 4));
                assert_eq!(read(c, false, true, 2)?, ([2, 0].map(Some).to_vec(), 4));
                assert_eq!(read(c, false, false, 0)?, ([5, 4].map(Some).to_vec(), 6));

                prune(c, &kinds, now)?;
                assert_eq!(read(c, false, true, 0)?, ([1, 3].map(Some).to_vec(), 2));
                assert_eq!(read(c, true, false, 0)?, (vec![Some(4)], 1), "waits on");
                Ok(())
            })
            .await
            .unwrap();
    }

    /// Nine scans and five other Tasks: eight scans run beside four others, so scans take no
    /// place of theirs. A Media path that has a scan gets no second one.
    #[tokio::test(start_paused = true)]
    async fn scans_of_different_media_paths_run_together_in_places_of_their_own() {
        let probed = probed().await;
        let mut titles = Vec::new();
        for name in ["Amber", "Birch", "Cedar", "Dune", "Elm"] {
            titles.push(probed.title(name).await);
        }
        probed
            .add_scans(&["a", "b", "c", "d", "e", "f", "g", "h", "i"])
            .await;
        let engine = probed.engine().clone();
        let worker = tokio::spawn(async move { engine.run_tasks().await });
        let states = probed.settled_states().await;
        assert_eq!(states[..8], [Running; 8]);
        assert_eq!(states[8], Queued, "the ninth media path");
        // Queued once the scans run, so a scan's place would be missed.
        let tasks: Vec<(&str, &TitleId)> = titles.iter().map(|id| (PROBE, id)).collect();
        probed.add_each(&tasks).await;
        let states = probed.settled_states().await;
        assert_eq!(states[9..], [Running, Running, Running, Running, Queued]);
        let kinds = probed.engine().kinds();
        let again = TaskRecord::new(scan_of("a"), "ada");
        let queued = (probed.held.store)
            .call(move |c| queue(c, &kinds, &[again]))
            .await;
        assert!(queued.unwrap().is_empty(), "a is scanned already");

        probed.release();
        worker.await.unwrap();
        assert_eq!(probed.scan_probe.most.load(Ordering::SeqCst), 8);
        assert_eq!(probed.probe.most.load(Ordering::SeqCst), 4);
        assert!(probed.settled_states().await.iter().all(|s| *s == Done));
    }

    /// A change of files waits for the scan that runs and goes before the scan queued ahead of
    /// it, which then waits for the change. It also does while every place is taken.
    #[tokio::test(start_paused = true)]
    async fn a_change_of_files_runs_beside_no_scan_and_before_the_next() {
        let probed = probed().await;
        let amber = probed.title("Amber").await;
        probed.add_scans(&["a"]).await;
        let engine = probed.engine().clone();
        let worker = tokio::spawn(async move { engine.run_tasks().await });
        assert_eq!(probed.settled_states().await, [Running]);

        let kinds = probed.engine().kinds();
        let scan = TaskRecord::new(scan_of("b"), "ada");
        let mut change = TaskRecord::new(probed.change(FILE_PROBE), "ada");
        change.change.title_id = Some(amber);
        let next = [scan, change];
        (probed.held.store)
            .call(move |c| queue(c, &kinds, &next).map(|_| ()))
            .await
            .unwrap();
        probed.engine().inner.tasks.notify_one();
        assert_eq!(probed.settled_states().await, [Running, Queued, Queued]);

        probed.scan_probe.permits.add_permits(1);
        assert_eq!(probed.settled_states().await, [Done, Queued, Running]);
        probed.file_probe.permits.add_permits(1);
        assert_eq!(probed.settled_states().await, [Done, Running, Done]);

        let mut titles = Vec::new();
        for name in ["Birch", "Cedar", "Dogwood", "Elm", "Fir"] {
            titles.push(probed.title(name).await);
        }
        let [others @ .., changed] = &titles[..] else {
            unreachable!()
        };
        let tasks: Vec<(&str, &TitleId)> = others.iter().map(|id| (PROBE, id)).collect();
        probed.add_each(&tasks).await;
        assert_eq!(probed.settled_states().await[3..], [Running; 4]);
        probed.add_each(&[(FILE_PROBE, changed)]).await;
        probed.add_scans(&["c"]).await;
        let states = probed.settled_states().await;
        assert_eq!(
            states[7..],
            [Queued, Queued],
            "beside a scan, no place free"
        );
        probed.scan_probe.permits.add_permits(1);
        let states = probed.settled_states().await;
        assert_eq!(states[7..], [Queued, Queued], "no scan runs, no place free");
        probed.probe.permits.add_permits(1);
        let states = probed.settled_states().await;
        assert_eq!(states[7..], [Running, Queued], "a place is free");
        probed.release();
        worker.await.unwrap();
    }

    /// A Title's second Task waits for its first, and a Title whose Task waits on the
    /// file lane keeps its later Task of another kind waiting behind it.
    #[tokio::test(start_paused = true)]
    async fn two_tasks_for_one_title_run_in_the_order_queued() {
        let probed = probed().await;
        let (amber, birch, cedar) = (
            probed.title("Amber").await,
            probed.title("Birch").await,
            probed.title("Cedar").await,
        );
        let tasks = [
            (FILE_PROBE, &amber),
            (PROBE, &amber),
            (FILE_PROBE, &birch),
            (PROBE, &birch),
            (PROBE, &cedar),
        ];
        probed.add_each(&tasks).await;
        let engine = probed.engine().clone();
        let worker = tokio::spawn(async move { engine.run_tasks().await });

        let names = |of: &[(String, TaskState)]| -> Vec<TaskState> {
            of.iter().map(|(_, state)| *state).collect()
        };
        assert_eq!(
            names(&probed.settled().await),
            [Running, Queued, Queued, Queued, Running]
        );
        probed.file_probe.permits.add_permits(1);
        assert_eq!(
            names(&probed.settled().await),
            [Done, Running, Running, Queued, Running]
        );
        probed.release();
        worker.await.unwrap();
        assert!(
            probed
                .states()
                .await
                .iter()
                .all(|(state, _)| *state == Done)
        );
    }

    /// A restart while three Tasks run queues all three again, and each then ends
    /// done.
    #[tokio::test(start_paused = true)]
    async fn a_restart_resumes_every_running_task() {
        let probed = probed().await;
        let mut titles = Vec::new();
        for name in ["Amber", "Birch", "Cedar"] {
            titles.push(probed.title(name).await);
        }
        let tasks: Vec<(&str, &TitleId)> = titles.iter().map(|id| (PROBE, id)).collect();
        probed.add_each(&tasks).await;
        let engine = probed.engine().clone();
        let worker = tokio::spawn(async move { engine.run_tasks().await });
        let states: Vec<TaskState> = (probed.settled().await.into_iter())
            .map(|(_, state)| state)
            .collect();
        assert_eq!(states, [Running; 3]);
        worker.abort();
        let _ = worker.await;

        probed.engine().requeue_cut_short_tasks().await;
        assert_eq!(probed.listed().await.queued, 3);
        probed.release();
        probed.engine().run_tasks().await;

        assert_eq!(
            probed.states().await,
            [(Done, None), (Done, None), (Done, None)]
        );
    }
}
