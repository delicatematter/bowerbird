//! Each capability is defined once as an [`Operation`] and every surface (REST, MCP)
//! dispatches through [`Registry::call`].

use std::collections::BTreeMap;
use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::future::BoxFuture;
use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use tracing::Instrument as _;

use crate::id::{TokenId, UserId};
use crate::plugin::{ClientState, FailingCause};

pub type JsonObject = Map<String, Value>;

/// Who is calling. A surface's auth layer resolves it; operations only read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Caller {
    /// Signed in through a Session.
    User(UserId),
    /// Signed in through one of the User's Tokens: an agent, named by the Token.
    Token { user: UserId, token: TokenId },
}

/// How an Event names who caused it: a user or Token id.
/// `event_list`'s `callers` gives each id a name.
impl fmt::Display for Caller {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::User(id) => write!(f, "{id}"),
            Self::Token { token, .. } => write!(f, "{token}"),
        }
    }
}

impl Caller {
    /// The User signed in, by a Session or a Token.
    pub fn user_id(&self) -> &UserId {
        match self {
            Self::User(user) | Self::Token { user, .. } => user,
        }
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

/// The one error every surface renders. `hint` is the suggested fix, for agents.
#[derive(Debug, Clone, thiserror::Error, Serialize, JsonSchema)]
#[error("{kind}: {message}")]
pub struct OperationError {
    pub kind: ErrorKind,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// Set by an Indexer for a fault that marks it failing besides `forbidden`, which
    /// always does. Never shown: the message says it.
    #[serde(skip)]
    pub indexer_failing: Option<FailingCause>,
    /// Set when a pause or the Rate limit kept the call from an answer: asking again
    /// sooner is refused too. Never shown: the message says it.
    #[serde(skip)]
    pub retry_after: Option<Duration>,
    /// Set by the download client on an `unavailable` that is not a missed answer. Never
    /// shown: the message says it.
    #[serde(skip)]
    pub client_state: Option<ClientState>,
}

impl OperationError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            hint: None,
            indexer_failing: None,
            retry_after: None,
            client_state: None,
        }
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
}

/// One capability. Implement this and register it; never write per-surface code.
pub trait Operation: Send + Sync + 'static {
    /// snake_case. The MCP tool name and REST path segment.
    const NAME: &'static str;
    const DESCRIPTION: &'static str;
    /// Sets the MCP `readOnlyHint`.
    const READ_ONLY: bool = false;
    /// Must be a struct: MCP requires an object at the schema root, so `()` is rejected.
    type Input: DeserializeOwned + JsonSchema + Send + 'static;
    type Output: Serialize + JsonSchema + Send + 'static;

    fn call(
        &self,
        context: CallContext,
        input: Self::Input,
    ) -> impl Future<Output = Result<Self::Output, OperationError>> + Send;
}

/// Input of an operation that takes no arguments; unknown fields are rejected.
#[derive(Debug, Clone, Copy, Default, serde::Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoInput {}

type Handler = Arc<
    dyn Fn(CallContext, Value) -> BoxFuture<'static, Result<Value, OperationError>> + Send + Sync,
>;

/// A registered operation with its types erased: what the surfaces see.
#[derive(Clone)]
pub struct OperationSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub read_only: bool,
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

#[derive(Debug, Default, Clone)]
pub struct Registry {
    operations: BTreeMap<&'static str, OperationSpec>,
}

impl Registry {
    pub fn register<O: Operation>(&mut self, operation: O) -> Result<&mut Self, RegistryError> {
        if self.operations.contains_key(O::NAME) {
            return Err(RegistryError::Duplicate(O::NAME));
        }
        let input_schema =
            input_schema::<O::Input>().map_err(|e| RegistryError::Schema(O::NAME, e))?;
        let output_schema = output_schema::<O::Output>();
        let operation = Arc::new(operation);
        let handler: Handler = Arc::new(move |context, args| {
            let operation = Arc::clone(&operation);
            Box::pin(async move {
                let input: O::Input = serde_json::from_value(args)
                    .map_err(|e| OperationError::new(ErrorKind::InvalidInput, e.to_string()))?;
                let output = operation.call(context, input).await?;
                serde_json::to_value(output)
                    .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))
            })
        });
        self.operations.insert(
            O::NAME,
            OperationSpec {
                name: O::NAME,
                description: O::DESCRIPTION,
                read_only: O::READ_ONLY,
                input_schema,
                output_schema,
                handler,
            },
        );
        Ok(self)
    }

    pub fn get(&self, name: &str) -> Option<&OperationSpec> {
        self.operations.get(name)
    }

    pub fn iter(&self) -> impl Iterator<Item = &OperationSpec> {
        self.operations.values()
    }

    /// The single dispatch path for every surface. `null` arguments mean none.
    pub async fn call(
        &self,
        context: CallContext,
        name: &str,
        args: Value,
    ) -> Result<Value, OperationError> {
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
        let result = (spec.handler)(context, args).instrument(span.clone()).await;
        record(spec.name, &result, started.elapsed());
        if let Err(error) = &result {
            let _entered = span.enter();
            // Error level becomes an error report, so only faults of ours use it, not caller
            // mistakes. The message is the report's title: one issue per operation.
            match error.kind {
                ErrorKind::Internal | ErrorKind::Unavailable => {
                    tracing::error!(%error, "{} failed", spec.name);
                }
                _ => tracing::warn!(%error, "{} failed", spec.name),
            }
        }
        result
    }
}

// Measured here, once, so every surface is counted alike. Labels are the registered name
// and the error kind only: both bounded sets. Durations go in one histogram: one per
// operation would be 15 series each, for a number nobody alerts on.
fn record(operation: &'static str, result: &Result<Value, OperationError>, elapsed: Duration) {
    let outcome = match result {
        Ok(_) => "ok",
        Err(error) => error.kind.as_str(),
    };
    metrics::counter!("bowerbird_operation_calls_total", "operation" => operation, "outcome" => outcome)
        .increment(1);
    metrics::histogram!("bowerbird_operation_duration_seconds").record(elapsed);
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

/// Drops what an agent pays for in every `tools/list` and never reads (#859): `$schema`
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

    #[tokio::test]
    async fn dispatches_by_name() {
        let out = registry()
            .call(signed_in(), "echo", json!({"word": "hi"}))
            .await
            .unwrap();
        assert_eq!(out, json!({"word": "hi"}));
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
