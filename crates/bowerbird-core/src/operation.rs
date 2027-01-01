//! Each capability is defined once as an [`Operation`] and every surface (REST, MCP)
//! dispatches through [`Registry::call`].

use std::any::TypeId;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::future::Future;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use futures::future::BoxFuture;
use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use tracing::Instrument as _;

use crate::id::{MediaPathId, TokenId, UserId};
use crate::plugin::{ClientState, FailingCause};
use crate::shown_text;
use crate::title::clean_text;
use crate::token_scope::{TokenScope, scope_words};

pub type JsonObject = Map<String, Value>;

/// Who is calling. A surface's auth layer resolves it; operations only read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Caller {
    /// Signed in through a Session made with a password, or one that does not say how.
    User(UserId),
    /// Signed in through a Session made by OIDC.
    OidcUser(UserId),
    /// Signed in at the proxy `auth.provider` names.
    ProxyUser(UserId),
    /// Signed in through one of the User's Tokens: an agent, named by the Token.
    Token {
        user: UserId,
        token: TokenId,
        scopes: BTreeSet<TokenScope>,
    },
}

/// How an Event names who caused it: a user or Token id.
/// `event_list`'s `callers` gives each id a name.
impl fmt::Display for Caller {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::User(id) | Self::OidcUser(id) | Self::ProxyUser(id) => write!(f, "{id}"),
            Self::Token { token, .. } => write!(f, "{token}"),
        }
    }
}

impl Caller {
    /// The User signed in, by a Session or a Token.
    pub fn user_id(&self) -> &UserId {
        match self {
            Self::User(user)
            | Self::OidcUser(user)
            | Self::ProxyUser(user)
            | Self::Token { user, .. } => user,
        }
    }

    /// Signed in themselves. A Token's call is an agent's.
    pub fn is_person(&self) -> bool {
        match self {
            Self::User(_) | Self::OidcUser(_) | Self::ProxyUser(_) => true,
            Self::Token { .. } => false,
        }
    }

    /// What the caller may do. A person's sign-in carries every scope, always.
    pub fn scopes(&self) -> BTreeSet<TokenScope> {
        match self {
            Self::User(_) | Self::OidcUser(_) | Self::ProxyUser(_) => {
                TokenScope::ALL.iter().copied().collect()
            }
            Self::Token { scopes, .. } => scopes.clone(),
        }
    }

    pub fn has(&self, scope: TokenScope) -> bool {
        self.scopes().contains(&scope)
    }
}

/// Per-call input that is not the operation's arguments. Long-lived handles (store,
/// clients) live in the operation value itself, set when it is registered.
#[derive(Debug, Clone)]
pub struct CallContext {
    pub caller: Caller,
}

crate::text_enum! {
    pub enum ErrorKind ("error kind") {
        InvalidInput = "invalid_input",
        NotFound = "not_found",
        Unauthenticated = "unauthenticated",
        Forbidden = "forbidden",
        Conflict = "conflict",
        Unavailable = "unavailable",
        Internal = "internal",
    }
}

crate::text_enum! {
    /// Why a media file was not changed.
    pub enum FileFault ("file fault") {
        Full = "disk_full",
        ReadOnly = "read_only",
        /// A file or folder refused it; the rest of the disk may still be written.
        NoPermission = "no_permission",
        Other = "disk_error",
        NotLoaded = "not_loaded",
        /// The Media path and another folder are one, or one is in the other.
        Overlap = "overlap",
        /// The file to place, not the Library's disk.
        SourceUnreadable = "source_unreadable",
        Taken = "taken",
        /// Another file is at the path now, or the same one with other bytes.
        Changed = "changed",
        /// The new file may not be on the disk whole, or is not there as confirmed.
        NotConfirmed = "not_confirmed",
        /// The records do not let the file go, or it is the last copy.
        StillNeeded = "still_needed",
        /// A rename there has to be a copy.
        OtherDisk = "other_disk",
        /// [`no_safe_rename`].
        NoSafeMove = "no_safe_move",
    }
}

impl FileFault {
    /// The constant and its one line, for a file in the Media path `id`.
    pub fn line(self, id: &MediaPathId) -> String {
        let line = match self {
            Self::Full => format!("no space left on media path {id}"),
            Self::ReadOnly => format!("Bowerbird cannot write to media path {id}"),
            Self::NoPermission => format!("no permission to change files on media path {id}"),
            Self::Other => format!("the file on media path {id} could not be changed"),
            Self::NotLoaded => format!("media path {id} is not loaded"),
            Self::Overlap => format!("media path {id} overlaps another folder"),
            Self::SourceUnreadable => "the file to place could not be read".to_owned(),
            Self::Taken => "another file is already there".to_owned(),
            Self::Changed => "the file changed since it was checked".to_owned(),
            Self::NotConfirmed => "the disk did not confirm the new file".to_owned(),
            Self::StillNeeded => "the library still needs the file".to_owned(),
            Self::OtherDisk => "its folder at the destination is on another disk".to_owned(),
            Self::NoSafeMove => {
                format!("the file system of media path {id} cannot move files safely")
            }
        };
        format!("{self} · {line}")
    }

    fn kind(self) -> ErrorKind {
        match self {
            Self::Overlap
            | Self::Taken
            | Self::Changed
            | Self::NotConfirmed
            | Self::StillNeeded
            | Self::OtherDisk
            | Self::NoSafeMove => ErrorKind::Conflict,
            Self::NotLoaded => ErrorKind::Unavailable,
            Self::Full
            | Self::ReadOnly
            | Self::NoPermission
            | Self::SourceUnreadable
            | Self::Other => ErrorKind::Internal,
        }
    }
}

impl From<&std::io::Error> for FileFault {
    fn from(error: &std::io::Error) -> Self {
        use std::io::ErrorKind;
        match error.kind() {
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded => Self::Full,
            ErrorKind::ReadOnlyFilesystem => Self::ReadOnly,
            ErrorKind::PermissionDenied => Self::NoPermission,
            _ => Self::Other,
        }
    }
}

/// [`FileFault::NoSafeMove`] in a Media path's check, beside its folder.
pub const NO_SAFE_MOVE: &str = "no_safe_move · This disk's file system cannot move files safely";

/// The filesystem, or kernel, has no rename that refuses to replace: EINVAL on Linux for a
/// filesystem without `RENAME_NOREPLACE`, ENOSYS before 3.15, ENOTSUP on macOS.
pub fn no_safe_rename(error: &std::io::Error) -> bool {
    use rustix::io::Errno;
    use std::io::ErrorKind;
    matches!(
        error.kind(),
        ErrorKind::Unsupported | ErrorKind::InvalidInput
    ) || Errno::from_io_error(error)
        .is_some_and(|errno| [Errno::OPNOTSUPP, Errno::NOSYS, Errno::NOTSUP].contains(&errno))
}

/// Runs filesystem or CPU `work` off the async runtime; a panic in it is `internal`.
pub async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, OperationError> {
    (tokio::task::spawn_blocking(work).await)
        .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))
}

/// The one error every surface renders. `hint` is the suggested fix, for agents.
#[derive(Debug, Clone, thiserror::Error, Serialize, JsonSchema)]
#[error("{kind}: {message}")]
pub struct OperationError {
    pub kind: ErrorKind,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// Set by an indexer for a fault that marks it failing besides `forbidden`, which
    /// always does. Never shown: the message says it.
    #[serde(skip)]
    pub indexer_failing: Option<FailingCause>,
    /// Set when a pause or the rate limit kept the call from an answer: asking again
    /// sooner is refused too. Never shown: the message says it.
    #[serde(skip)]
    pub retry_after: Option<Duration>,
    /// Set when a metadata source was not asked, or what came back says nothing of the title
    /// asked for: a wait, or an answer from something in front of the relay. Never shown: the
    /// message says it.
    #[serde(skip)]
    pub held_back: bool,
    /// Set by the download client on an `unavailable` that is not a missed answer. Never
    /// shown: the message says it.
    #[serde(skip)]
    pub client_state: Option<ClientState>,
    /// Set when a media file was not changed. By the placer, the message is the system's own text.
    #[serde(skip)]
    pub file_fault: Option<FileFault>,
    /// The scopes the caller's token lacks, when that refused the call. It tells the
    /// refusal from a `forbidden` another service gave.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lacks: Vec<TokenScope>,
}

impl OperationError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            hint: None,
            indexer_failing: None,
            retry_after: None,
            held_back: false,
            client_state: None,
            file_fault: None,
            lacks: Vec::new(),
        }
    }

    /// `path`, in the Media path `id`, was not changed; `system` is the disk's own text.
    pub fn file(
        fault: FileFault,
        path: &Path,
        id: &MediaPathId,
        system: Option<&std::io::Error>,
    ) -> Self {
        let mut message = format!("{}: {}", path.display(), fault.line(id));
        if let Some(system) = system {
            message.push_str(&format!(" ({system})"));
        }
        Self {
            file_fault: Some(fault),
            ..Self::new(fault.kind(), message)
        }
    }

    /// A Token's call without the scopes it needs. `lacks` is every one missing.
    pub fn lacks(lacks: Vec<TokenScope>) -> Self {
        let mut error = Self::new(
            ErrorKind::Forbidden,
            format!("this token lacks the {}", scope_words(&lacks)),
        )
        .with_hint("a person can add it on Settings > Sign-in and tokens");
        error.lacks = lacks;
        error
    }

    pub fn held_back(mut self) -> Self {
        self.held_back = true;
        self
    }

    pub fn client_state(mut self, state: ClientState) -> Self {
        self.client_state = Some(state);
        self
    }

    pub fn indexer_failing(mut self, cause: FailingCause) -> Self {
        self.indexer_failing = Some(cause);
        self
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// `unavailable` with no Rate limit wait: a timeout, a reset connection or a 5xx. A
    /// refusal that says when to ask again is an answer.
    pub fn unanswered(&self) -> bool {
        self.kind == ErrorKind::Unavailable && self.retry_after.is_none()
    }
}

/// The most an operation can do. `docs/agents.md` lists every tool under its class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ToolClass {
    /// Reads what Bowerbird has.
    Read,
    /// Calls another service or tests a folder; changes no setting, Want or Library file.
    LiveRead,
    /// Changes settings or records; starts no Download and touches no media file.
    Settings,
    /// Can start a Download, now or later, whose better file replaces a held one.
    Download,
    /// Can move or delete Library files, or delete a Download's.
    Files,
    /// Refused to an agent.
    Person,
}

impl ToolClass {
    /// As the guide writes it.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Read => "Read",
            Self::LiveRead => "Live read",
            Self::Settings => "Settings",
            Self::Download => "Download",
            Self::Files => "Files",
            Self::Person => "Person",
        }
    }
}

/// One capability. Implement this and register it; never write per-surface code.
pub trait Operation: Send + Sync + 'static {
    /// snake_case. The MCP tool name and REST path segment.
    const NAME: &'static str;
    const DESCRIPTION: &'static str;
    /// Sets the MCP `readOnlyHint`.
    const READ_ONLY: bool = false;
    /// A write that names none counts as the most dangerous.
    const CLASS: ToolClass = if Self::READ_ONLY {
        ToolClass::Read
    } else {
        ToolClass::Files
    };
    /// Sets the MCP `destructiveHint` of a write: what it deletes or replaces is lost.
    const DESTRUCTIVE: bool = matches!(Self::CLASS, ToolClass::Download | ToolClass::Files);
    /// Sets the MCP `openWorldHint`: the call, or what it starts, reaches another service.
    const OPEN_WORLD: bool = matches!(
        Self::CLASS,
        ToolClass::LiveRead | ToolClass::Download | ToolClass::Files
    );
    /// Must be a struct: MCP requires an object at the schema root, so `()` is rejected.
    type Input: DeserializeOwned + JsonSchema + Send + Sync + 'static;
    type Output: Serialize + JsonSchema + Send + 'static;

    fn call(
        &self,
        context: CallContext,
        input: Self::Input,
    ) -> impl Future<Output = Result<Self::Output, OperationError>> + Send;

    /// The scopes a Token needs for this input besides the operation's own in
    /// [`crate::token_scope::OPERATIONS`]: for an input that does what another operation is for.
    fn also_needs(
        &self,
        _input: &Self::Input,
    ) -> impl Future<Output = Result<Vec<TokenScope>, OperationError>> + Send {
        std::future::ready(Ok(Vec::new()))
    }

    /// Answers what the owner wrote, to be edited and sent back: exactly as written, where any
    /// other answer goes through [`shown_text::clean`].
    const AS_WRITTEN: bool = false;

    /// An answer that refused the call though it is not an [`OperationError`], such as a
    /// save listing every refused value: MCP marks it `isError`.
    fn refused(_output: &Self::Output) -> bool {
        false
    }
}

/// An operation's output, and whether it refused the call ([`Operation::refused`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub output: Value,
    pub refused: bool,
}

/// An input that does not deserialize, by its field's path, in words rather than Rust
/// type names.
fn input_error(error: serde_path_to_error::Error<serde_json::Error>) -> OperationError {
    let path = error.path().to_string();
    let message = plain_types(&error.into_inner().to_string());
    let message = if path == "." {
        message
    } else {
        format!("{path}: {message}")
    };
    OperationError::new(ErrorKind::InvalidInput, message)
}

/// serde's `expected u32` and the like, as a client reads it. Keep the words in step with
/// bowerbird-settings' `Field::wording`, which core cannot use: serde's message names only
/// the Rust type, never the schema's range.
fn plain_types(message: &str) -> String {
    const WORDS: [(&str, &str); 12] = [
        ("u8", "a whole number from 0 to 255"),
        ("u16", "a whole number, at least 0"),
        ("u32", "a whole number, at least 0"),
        ("u64", "a whole number, at least 0"),
        ("usize", "a whole number, at least 0"),
        ("i8", "a whole number"),
        ("i16", "a whole number"),
        ("i32", "a whole number"),
        ("i64", "a whole number"),
        ("isize", "a whole number"),
        ("f32", "a number"),
        ("f64", "a number"),
    ];
    let Some((before, expected)) = message.rsplit_once("expected ") else {
        return message.to_owned();
    };
    match WORDS.iter().find(|(rust, _)| *rust == expected) {
        Some((_, words)) => format!("{before}expected {words}"),
        None => message.to_owned(),
    }
}

/// Input of an operation that takes no arguments; unknown fields are rejected.
#[derive(Debug, Clone, Copy, Default, serde::Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoInput {}

type Handler = Arc<
    dyn Fn(CallContext, Value) -> BoxFuture<'static, Result<Reply, OperationError>> + Send + Sync,
>;

/// A registered operation with its types erased: what the surfaces see.
#[derive(Clone)]
pub struct OperationSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub read_only: bool,
    pub class: ToolClass,
    pub destructive: bool,
    pub open_world: bool,
    /// The scope a call needs; without one it needs every scope.
    pub scope: Option<TokenScope>,
    pub input_schema: Arc<JsonObject>,
    pub output_schema: Arc<JsonObject>,
    handler: Handler,
}

impl fmt::Debug for OperationSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OperationSpec")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum RegistryError {
    #[error("operation {0} registered twice")]
    Duplicate(&'static str),
    #[error("operation {0}: {1}")]
    Schema(&'static str, String),
}

/// A call refused for the Token's scopes.
#[derive(Debug, Clone)]
pub struct ScopeRefused {
    pub caller: Caller,
    pub operation: &'static str,
    pub lacks: Vec<TokenScope>,
}

type OnScopeRefused = Arc<dyn Fn(ScopeRefused) -> BoxFuture<'static, ()> + Send + Sync>;

#[derive(Default, Clone)]
pub struct Registry {
    operations: BTreeMap<&'static str, OperationSpec>,
    on_scope_refused: Option<OnScopeRefused>,
}

impl fmt::Debug for Registry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Registry")
            .field("operations", &self.operations)
            .finish_non_exhaustive()
    }
}

impl Registry {
    pub fn register<O: Operation>(&mut self, operation: O) -> Result<&mut Self, RegistryError> {
        if self.operations.contains_key(O::NAME) {
            return Err(RegistryError::Duplicate(O::NAME));
        }
        let input_schema = made_once::<O::Input>(true, input_schema::<O::Input>)
            .map_err(|e| RegistryError::Schema(O::NAME, e))?;
        let output_schema = made_once::<O::Output>(false, || Ok(output_schema::<O::Output>()))
            .map_err(|e| RegistryError::Schema(O::NAME, e))?;
        let scope = TokenScope::of(O::NAME);
        let operation = Arc::new(operation);
        let handler: Handler = Arc::new(move |context, args| {
            let operation = Arc::clone(&operation);
            Box::pin(async move {
                let input = serde_path_to_error::deserialize(args).map_err(input_error);
                check_scopes(&*operation, scope, &context.caller, input.as_ref().ok()).await?;
                let output = operation.call(context, input?).await?;
                let refused = O::refused(&output);
                let mut output = serde_json::to_value(output)
                    .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))?;
                if !O::AS_WRITTEN {
                    shown_text::clean(&mut output);
                }
                Ok(Reply { output, refused })
            })
        });
        self.operations.insert(
            O::NAME,
            OperationSpec {
                name: O::NAME,
                description: O::DESCRIPTION,
                read_only: O::READ_ONLY,
                class: O::CLASS,
                destructive: O::DESTRUCTIVE,
                open_world: O::OPEN_WORLD,
                scope,
                input_schema,
                output_schema,
                handler,
            },
        );
        Ok(self)
    }

    /// Runs `then` at each call refused for a Token's scopes, before the refusal is answered.
    pub fn on_scope_refused(
        &mut self,
        then: impl Fn(ScopeRefused) -> BoxFuture<'static, ()> + Send + Sync + 'static,
    ) {
        self.on_scope_refused = Some(Arc::new(then));
    }

    pub fn get(&self, name: &str) -> Option<&OperationSpec> {
        self.operations.get(name)
    }

    pub fn iter(&self) -> impl Iterator<Item = &OperationSpec> {
        self.operations.values()
    }

    /// [`Registry::reply`]'s output alone, for a surface that renders a refusal like any
    /// answer.
    pub async fn call(
        &self,
        context: CallContext,
        name: &str,
        args: Value,
    ) -> Result<Value, OperationError> {
        Ok(self.reply(context, name, args).await?.output)
    }

    /// The single dispatch path for every surface. `null` arguments mean none.
    pub async fn reply(
        &self,
        context: CallContext,
        name: &str,
        args: Value,
    ) -> Result<Reply, OperationError> {
        let Some(spec) = self.get(name) else {
            return Err(OperationError::new(
                ErrorKind::NotFound,
                format!("no operation named {name}"),
            ));
        };
        let args = if args.is_null() {
            Value::Object(Map::new())
        } else {
            args
        };
        let span =
            tracing::info_span!("operation", operation = spec.name, caller = ?context.caller);
        let started = Instant::now();
        let caller = context.caller.clone();
        let mut result = (spec.handler)(context, args).instrument(span.clone()).await;
        if let Err(error) = &mut result {
            error.message = clean_text(&error.message);
            error.hint = error.hint.as_deref().map(clean_text);
        }
        if let (Err(error), Some(then)) = (&result, &self.on_scope_refused)
            && !error.lacks.is_empty()
        {
            let refused = ScopeRefused {
                caller,
                operation: spec.name,
                lacks: error.lacks.clone(),
            };
            then(refused).instrument(span.clone()).await;
        }
        record(spec.name, &result, started.elapsed());
        if let Err(error) = &result {
            let _entered = span.enter();
            // A log reader forwards error lines, so only faults of ours use that level, not
            // caller mistakes. The message groups them: one per operation.
            let kind = error.kind.as_str();
            match error.kind {
                ErrorKind::Internal | ErrorKind::Unavailable => {
                    tracing::error!(%error, "exception.type" = kind, "{} failed", spec.name);
                }
                _ => tracing::warn!(%error, "exception.type" = kind, "{} failed", spec.name),
            }
        }
        result
    }
}

/// Refuses a caller whose scopes do not cover the call, naming every one missing. An `input`
/// that does not deserialize (`None`) needs the operation's own scope alone. An operation of
/// [`ToolClass::Person`] refuses every Token itself: no scope would help.
async fn check_scopes<O: Operation>(
    operation: &O,
    scope: Option<TokenScope>,
    caller: &Caller,
    input: Option<&O::Input>,
) -> Result<(), OperationError> {
    let has = caller.scopes();
    let has_all = TokenScope::ALL.iter().all(|scope| has.contains(scope));
    if has_all || O::CLASS == ToolClass::Person {
        return Ok(());
    }
    let also = match input {
        Some(input) => operation.also_needs(input).await,
        None => Ok(Vec::new()),
    };
    let mut needs: BTreeSet<TokenScope> = match scope {
        Some(scope) => [scope].into(),
        None => TokenScope::ALL.iter().copied().collect(),
    };
    needs.extend(also.as_ref().into_iter().flatten());
    let lacks: Vec<_> = (needs.into_iter())
        .filter(|scope| !has.contains(scope))
        .collect();
    if !lacks.is_empty() {
        return Err(OperationError::lacks(lacks));
    }
    also.map(drop)
}

// Measured here, once, so every surface is counted alike. Labels are the registered name
// and the error kind only: both bounded sets. Durations go in one histogram: one per
// operation would be 15 series each, for a number nobody alerts on.
fn record(operation: &'static str, result: &Result<Reply, OperationError>, elapsed: Duration) {
    let outcome = match result {
        Ok(_) => "ok",
        Err(error) => error.kind.as_str(),
    };
    metrics::counter!("bowerbird_operation_calls_total", "operation" => operation, "outcome" => outcome)
        .increment(1);
    metrics::histogram!("bowerbird_operation_duration_seconds").record(elapsed);
}

/// `T`'s schema, `make` run once per process: tests build hundreds of Registries, and their
/// schemas were a fifth of the time.
fn made_once<T: 'static>(
    input: bool,
    make: impl FnOnce() -> Result<Arc<JsonObject>, String>,
) -> Result<Arc<JsonObject>, String> {
    static MADE: Mutex<BTreeMap<(TypeId, bool), Arc<JsonObject>>> = Mutex::new(BTreeMap::new());
    let mut made = MADE.lock().unwrap_or_else(PoisonError::into_inner);
    let key = (TypeId::of::<T>(), input);
    if let Some(schema) = made.get(&key) {
        return Ok(Arc::clone(schema));
    }
    let schema = make()?;
    made.insert(key, Arc::clone(&schema));
    Ok(schema)
}

// Draft 2020-12, as MCP requires. The top-level title and description are the Rust type's
// name and doc comment: noise to a client, so they go.
fn input_schema<T: JsonSchema>() -> Result<Arc<JsonObject>, String> {
    let mut schema = root_schema::<T>(SchemaSettings::draft2020_12());
    match schema.get("type") {
        Some(Value::String(t)) if t == "object" => {}
        other => {
            return Err(format!(
                "input schema root must be an object, found {other:?}"
            ));
        }
    }
    schema.remove("title");
    schema.remove("description");
    compact_schema(&mut schema);
    Ok(Arc::new(schema))
}

// Serialize contract: describes what the server writes, so an `Option` without
// `skip_serializing_if` is required.
fn output_schema<T: JsonSchema>() -> Arc<JsonObject> {
    let mut schema = root_schema::<T>(SchemaSettings::draft2020_12().for_serialize());
    schema.remove("title");
    schema.remove("description");
    compact_schema(&mut schema);
    Arc::new(schema)
}

/// Drops what an agent pays for in every `tools/list` and never reads: `$schema`
/// (2020-12 is MCP's default), a number's Rust width, and `"default": null`, which leaving a field out of `required` already says. Every
/// schema of a type gets it, or two schemas of one type stop comparing equal.
pub fn compact_schema(schema: &mut JsonObject) {
    schema.remove("$schema");
    trim(schema);
}

fn trim(schema: &mut JsonObject) {
    if schema
        .get("format")
        .and_then(Value::as_str)
        .is_some_and(numeric_width)
    {
        schema.remove("format");
    }
    if schema.get("default") == Some(&Value::Null) {
        schema.remove("default");
    }
    for (key, value) in schema.iter_mut() {
        match (key.as_str(), value) {
            ("properties" | "$defs", Value::Object(map)) => {
                for child in map.values_mut() {
                    if let Value::Object(child) = child {
                        trim(child);
                    }
                }
            }
            ("items" | "additionalProperties" | "not", Value::Object(child)) => trim(child),
            ("anyOf" | "oneOf" | "allOf" | "prefixItems", Value::Array(all)) => {
                for child in all {
                    if let Value::Object(child) = child {
                        trim(child);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Whether `format` is a Rust number width. A u8/u16 `maximum` stays: serde enforces it
/// and, with `format` gone, nothing else says so.
fn numeric_width(format: &str) -> bool {
    matches!(
        format,
        "double"
            | "float"
            | "int"
            | "uint"
            | "int32"
            | "int64"
            | "uint8"
            | "uint16"
            | "uint32"
            | "uint64"
    )
}

fn root_schema<T: JsonSchema>(settings: SchemaSettings) -> JsonObject {
    match settings
        .into_generator()
        .into_root_schema_for::<T>()
        .to_value()
    {
        Value::Object(object) => object,
        // `true`/`false` schemas: only for types that accept anything or nothing.
        _ => JsonObject::new(),
    }
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;
    use serde_json::json;

    use super::*;

    #[derive(Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct EchoInput {
        word: String,
    }

    #[derive(Serialize, JsonSchema)]
    struct EchoOutput {
        word: String,
    }

    struct Echo;

    impl Operation for Echo {
        const NAME: &'static str = "echo";
        const DESCRIPTION: &'static str = "Echo a word.";
        type Input = EchoInput;
        type Output = EchoOutput;

        async fn call(
            &self,
            _: CallContext,
            input: EchoInput,
        ) -> Result<EchoOutput, OperationError> {
            Ok(EchoOutput { word: input.word })
        }
    }

    fn registry() -> Registry {
        let mut registry = Registry::default();
        registry.register(Echo).unwrap();
        registry
    }

    fn signed_in() -> CallContext {
        CallContext {
            caller: Caller::User(UserId::generate()),
        }
    }

    /// One type read and written: its optional field may be left out of the input only.
    #[test]
    fn a_type_that_is_input_and_output_has_a_schema_for_each() {
        #[derive(Serialize, Deserialize, JsonSchema)]
        struct Both {
            word: Option<String>,
        }

        struct Same;

        impl Operation for Same {
            const NAME: &'static str = "same";
            const DESCRIPTION: &'static str = "Answers its input.";
            type Input = Both;
            type Output = Both;

            async fn call(&self, _: CallContext, input: Both) -> Result<Both, OperationError> {
                Ok(input)
            }
        }

        let mut registry = Registry::default();
        registry.register(Same).unwrap();
        let same = registry.get("same").unwrap();
        assert_eq!(same.input_schema.get("required"), None);
        assert_eq!(same.output_schema.get("required"), Some(&json!(["word"])));
    }

    #[tokio::test]
    async fn maps_failures_to_kinds() {
        let registry = registry();
        let kind = |r: Result<Value, OperationError>| r.unwrap_err().kind;
        assert_eq!(
            kind(registry.call(signed_in(), "nope", Value::Null).await),
            ErrorKind::NotFound
        );
        assert_eq!(
            kind(registry.call(signed_in(), "echo", Value::Null).await),
            ErrorKind::InvalidInput
        );
        assert_eq!(
            kind(
                registry
                    .call(signed_in(), "echo", json!({"word": "a", "x": 1}))
                    .await
            ),
            ErrorKind::InvalidInput
        );
    }

    #[tokio::test]
    async fn neither_an_answer_nor_an_error_holds_a_hidden_character() {
        let call = async |args: Value| registry().call(signed_in(), "echo", args).await;
        let answer = call(json!({ "word": "a\u{202e}b" })).await.unwrap();
        assert_eq!(answer, json!({ "word": "ab" }));
        let refused = call(json!({ "word": "a", "x\u{200b}y": 1 })).await;
        let message = refused.unwrap_err().message;
        assert!(message.contains("`xy`"), "{message}");
    }

    /// An agent reads the field and what it takes, never a Rust type.
    #[tokio::test]
    async fn an_input_error_names_its_field_in_words() {
        #[derive(Deserialize, JsonSchema)]
        struct PageInput {
            #[allow(dead_code, reason = "only deserialized")]
            page: Inner,
        }
        #[derive(Deserialize, JsonSchema)]
        struct Inner {
            #[allow(dead_code, reason = "only deserialized")]
            limit: u32,
        }
        struct Paged;
        impl Operation for Paged {
            const NAME: &'static str = "paged";
            const DESCRIPTION: &'static str = "";
            type Input = PageInput;
            type Output = NoOutput;
            async fn call(&self, _: CallContext, _: PageInput) -> Result<NoOutput, OperationError> {
                Ok(NoOutput {})
            }
        }
        #[derive(Serialize, JsonSchema)]
        struct NoOutput {}
        let mut registry = registry();
        registry.register(Paged).unwrap();
        let message = |args| {
            let registry = registry.clone();
            async move {
                registry
                    .call(signed_in(), "paged", args)
                    .await
                    .unwrap_err()
                    .message
            }
        };
        assert_eq!(
            message(json!({"page": {"limit": "ten"}})).await,
            r#"page.limit: invalid type: string "ten", expected a whole number, at least 0"#
        );
        assert_eq!(
            message(json!({"page": {"limit": -1}})).await,
            "page.limit: invalid value: integer `-1`, expected a whole number, at least 0"
        );
        assert_eq!(message(json!({})).await, "missing field `page`");
    }

    /// A refusal in an answer reaches the surface as one.
    #[tokio::test]
    async fn an_answer_the_operation_calls_refused_says_so() {
        struct Save;
        impl Operation for Save {
            const NAME: &'static str = "save";
            const DESCRIPTION: &'static str = "";
            type Input = EchoInput;
            type Output = EchoOutput;
            async fn call(
                &self,
                _: CallContext,
                i: EchoInput,
            ) -> Result<EchoOutput, OperationError> {
                Ok(EchoOutput { word: i.word })
            }
            fn refused(output: &EchoOutput) -> bool {
                output.word == "no"
            }
        }
        let mut registry = registry();
        registry.register(Save).unwrap();
        let refused = |word: &'static str| {
            let registry = registry.clone();
            async move {
                registry
                    .reply(signed_in(), "save", json!({ "word": word }))
                    .await
                    .unwrap()
                    .refused
            }
        };
        assert!(refused("no").await);
        assert!(!refused("yes").await);
    }

    #[test]
    fn rejects_duplicates_and_non_object_input() {
        struct Scalar;
        impl Operation for Scalar {
            const NAME: &'static str = "scalar";
            const DESCRIPTION: &'static str = "";
            type Input = String;
            type Output = String;
            async fn call(&self, _: CallContext, s: String) -> Result<String, OperationError> {
                Ok(s)
            }
        }
        let mut registry = registry();
        assert!(matches!(
            registry.register(Echo),
            Err(RegistryError::Duplicate("echo"))
        ));
        assert!(matches!(
            registry.register(Scalar),
            Err(RegistryError::Schema("scalar", _))
        ));
    }

    #[test]
    fn input_schema_is_a_bare_object() {
        let schema = input_schema::<EchoInput>().unwrap();
        assert_eq!(schema.get("type"), Some(&json!("object")));
        assert!(!schema.contains_key("title"));
    }

    #[test]
    fn schemas_leave_out_what_an_agent_never_reads() {
        #[derive(Deserialize, JsonSchema)]
        #[allow(dead_code, reason = "only its schema is read")]
        struct Nested {
            /// A year.
            year: Option<u16>,
            #[schemars(extend("format" = "date-time"))]
            at: String,
        }
        #[derive(Deserialize, JsonSchema)]
        #[allow(dead_code, reason = "only its schema is read")]
        struct Input {
            #[serde(default)]
            nested: Option<Nested>,
            ratio: f64,
            items: Vec<u64>,
        }
        let schema = Value::Object((*input_schema::<Input>().unwrap()).clone());
        assert_eq!(
            schema,
            json!({
                "$defs": {"Nested": {
                    "properties": {
                        "at": {"format": "date-time", "type": "string"},
                        "year": {
                            "description": "A year.",
                            "maximum": 65535,
                            "minimum": 0,
                            "type": ["integer", "null"],
                        },
                    },
                    "required": ["at"],
                    "type": "object",
                }},
                "properties": {
                    "items": {"items": {"minimum": 0, "type": "integer"}, "type": "array"},
                    "nested": {"anyOf": [{"$ref": "#/$defs/Nested"}, {"type": "null"}]},
                    "ratio": {"type": "number"},
                },
                "required": ["ratio", "items"],
                "type": "object",
            })
        );
    }
}
