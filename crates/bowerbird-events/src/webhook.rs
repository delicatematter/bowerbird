use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use bowerbird_config::KindReceiver;
use bowerbird_core::id::WebhookId;
use bowerbird_core::operation::JsonObject;
use bowerbird_core::{CallContext, Caller, ConfigKind, ErrorKind, OperationError, Registry};
use bowerbird_rest::ApiError;
use bowerbird_secrets::{SecretName, Secrets};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::signature;

pub const WEBHOOKS_PATH: &str = "/api/v1/webhooks";

/// An inbound HTTP trigger at `POST /api/v1/webhooks/<id>` that calls an Operation,
/// defined in `config/webhooks/<id>.yaml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Webhook {
    /// The Operation a request to `/api/v1/webhooks/<id>` calls, e.g. `want_add`.
    pub operation: String,
    /// The Secret a request proves it knows, with `Authorization: Bearer <value>` or an
    /// `X-Bowerbird-Signature` over its body; any other request is refused.
    pub secret: SecretName,
    /// Fixed arguments to the Operation, merged over the JSON object the request sends; these win.
    #[serde(default)]
    pub arguments: JsonObject,
}

impl ConfigKind for Webhook {
    const KEY: &'static str = "webhook";
    const FOLDER: &'static str = "webhooks";
    type Id = WebhookId;
}

struct Inbound {
    registry: Arc<Registry>,
    webhooks: KindReceiver<Webhook>,
    secrets: Secrets,
}

/// Authenticates by the Webhook's own secret, so mount it outside the server's auth layer.
/// Reads `webhooks` on every request, so an apply takes effect at once.
pub(crate) fn router(
    registry: Arc<Registry>,
    webhooks: KindReceiver<Webhook>,
    secrets: Secrets,
) -> Router {
    Router::new()
        .route(&format!("{WEBHOOKS_PATH}/{{id}}"), post(receive))
        .with_state(Arc::new(Inbound {
            registry,
            webhooks,
            secrets,
        }))
}

async fn receive(
    State(state): State<Arc<Inbound>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    let webhooks = Arc::clone(&state.webhooks.borrow());
    // One answer for an unknown id and a wrong secret, so ids cannot be probed.
    let webhook = webhooks
        .get(&WebhookId::new(id.as_str()))
        .filter(|webhook| {
            state
                .secrets
                .get(&webhook.secret)
                .is_some_and(|secret| authenticated(secret.expose(), &headers, &body))
        })
        .ok_or_else(|| {
            OperationError::new(
                ErrorKind::Unauthenticated,
                "unknown webhook or wrong secret",
            )
        })?;
    let mut args = if body.is_empty() {
        serde_json::Map::new()
    } else {
        match serde_json::from_slice(&body) {
            Ok(Value::Object(object)) => object,
            Ok(_) => {
                return Err(OperationError::new(
                    ErrorKind::InvalidInput,
                    "the body must be a JSON object",
                )
                .into());
            }
            Err(error) => {
                return Err(OperationError::new(ErrorKind::InvalidInput, error.to_string()).into());
            }
        }
    };
    args.extend(webhook.arguments.clone());
    let context = CallContext {
        caller: Caller::Webhook { name: id },
    };
    let output = state
        .registry
        .call(context, &webhook.operation, Value::Object(args))
        .await?;
    Ok(Json(output))
}

fn authenticated(secret: &str, headers: &HeaderMap, body: &[u8]) -> bool {
    let header = |name| headers.get(name).and_then(|value| value.to_str().ok());
    if let Some(signature) = header(signature::HEADER) {
        return signature::verify(secret, body, signature);
    }
    bowerbird_rest::bearer_token(headers)
        .is_some_and(|token| constant_time_eq(token.as_bytes(), secret.as_bytes()))
}

/// Leaks only the length, which says little about a random secret.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}
