//! REST surface over the operation registry: `GET /api/v1/operations` lists them,
//! `GET /api/v1/operations/{name}` describes one with its output schema, and
//! `POST /api/v1/operations/{name}` calls one with a JSON object body.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Extension, Json, Router};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, OperationError, OperationSpec, Registry, TokenScope,
};
use serde_json::{Value, json};

pub const OPERATIONS_PATH: &str = "/api/v1/operations";

/// Expects a [`Caller`] in the request extensions, put there by the server's auth layer.
pub fn router(registry: Arc<Registry>) -> Router {
    Router::new()
        .route(OPERATIONS_PATH, get(list))
        .route(
            &format!("{OPERATIONS_PATH}/{{name}}"),
            post(call).get(describe).fallback(other_method),
        )
        // Otherwise the UI fallback answers 200 with its HTML shell, and a client or probe
        // with a wrong path never notices.
        .route("/api", any(not_found))
        .route("/api/{*path}", any(not_found))
        .with_state(registry)
}

async fn not_found(uri: Uri) -> ApiError {
    OperationError::new(ErrorKind::NotFound, format!("no API route {}", uri.path())).into()
}

// axum's own 405 has an empty body, which tells a client nothing.
async fn other_method() -> Response {
    let error = OperationError::new(ErrorKind::InvalidInput, "operations take POST")
        .with_hint("POST a JSON object of the operation's input; GET describes the operation");
    (
        StatusCode::METHOD_NOT_ALLOWED,
        [(header::ALLOW, "GET, POST")],
        Json(json!({ "error": error })),
    )
        .into_response()
}

/// Without output schemas, as MCP's `tools/list`: they were most of its bytes.
async fn list(
    State(registry): State<Arc<Registry>>,
    caller: Option<Extension<Caller>>,
) -> Result<Json<Value>, ApiError> {
    reads(caller)?;
    Ok(Json(registry.iter().map(listed).collect()))
}

fn reads(caller: Option<Extension<Caller>>) -> Result<(), ApiError> {
    let Extension(caller) = caller.ok_or_else(missing_caller)?;
    needs(&caller, TokenScope::Read)
}

/// Refuses a Token without `scope`, on a route that is no operation.
pub fn needs(caller: &Caller, scope: TokenScope) -> Result<(), ApiError> {
    if caller.has(scope) {
        return Ok(());
    }
    Err(OperationError::lacks(vec![scope]).into())
}

fn listed(spec: &OperationSpec) -> Value {
    json!({
        "name": spec.name,
        "description": spec.description,
        "read_only": spec.read_only,
        "input_schema": *spec.input_schema,
    })
}

async fn describe(
    State(registry): State<Arc<Registry>>,
    Path(name): Path<String>,
    caller: Option<Extension<Caller>>,
) -> Result<Json<Value>, ApiError> {
    reads(caller)?;
    let spec = registry.get(&name).ok_or_else(|| {
        OperationError::new(ErrorKind::NotFound, format!("no operation named {name}"))
    })?;
    let mut described = listed(spec);
    described["output_schema"] = Value::Object((*spec.output_schema).clone());
    Ok(Json(described))
}

// The body is parsed here rather than by axum's `Json` extractor so that a malformed body
// gets the same error envelope as every other failure.
async fn call(
    State(registry): State<Arc<Registry>>,
    Path(name): Path<String>,
    caller: Option<Extension<Caller>>,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    let Some(Extension(caller)) = caller else {
        return Err(missing_caller().into());
    };
    let args = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body)
            .map_err(|e| OperationError::new(ErrorKind::InvalidInput, e.to_string()))?
    };
    let output = registry.call(CallContext { caller }, &name, args).await?;
    Ok(Json(output))
}

/// No auth layer put a [`Caller`] on the request: a wiring bug, so fail closed. MCP does
/// the same.
fn missing_caller() -> OperationError {
    OperationError::new(
        ErrorKind::Unauthenticated,
        "no caller resolved for this request",
    )
}

/// The token of an `Authorization: Bearer <token>` header. RFC 7235: the scheme is
/// case-insensitive.
pub fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let (scheme, token) = headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then_some(token.trim())
}

/// An [`OperationError`] as an HTTP response: `{"error": {"kind", "message", "hint"?, "lacks"?}}`.
#[derive(Debug)]
pub struct ApiError(pub OperationError);

impl From<OperationError> for ApiError {
    fn from(error: OperationError) -> Self {
        Self(error)
    }
}

pub fn status(kind: ErrorKind) -> StatusCode {
    match kind {
        ErrorKind::InvalidInput => StatusCode::UNPROCESSABLE_ENTITY,
        ErrorKind::NotFound => StatusCode::NOT_FOUND,
        ErrorKind::Unauthenticated => StatusCode::UNAUTHORIZED,
        ErrorKind::Forbidden => StatusCode::FORBIDDEN,
        ErrorKind::Conflict => StatusCode::CONFLICT,
        ErrorKind::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
        ErrorKind::Internal => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (status(self.0.kind), Json(json!({ "error": self.0 }))).into_response()
    }
}
