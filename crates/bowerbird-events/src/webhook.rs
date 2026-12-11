use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::http::header::AUTHORIZATION;
use axum::routing::post;
use bowerbird_core::{CallContext, Caller, ErrorKind, OperationError, Registry};
use bowerbird_rest::ApiError;
use serde_json::Value;

use crate::events_settings::WebhookSettings;
use crate::signature;

pub const WEBHOOKS_PATH: &str = "/api/v1/webhooks";

#[derive(Debug, thiserror::Error)]
#[error("webhook {webhook} calls {operation}, which is not an Operation")]
pub struct UnknownOperation {
    pub webhook: String,
    pub operation: String,
}

struct Webhooks {
    registry: Arc<Registry>,
    webhooks: BTreeMap<String, WebhookSettings>,
}

/// Authenticates by the Webhook's own secret, so mount it outside the server's auth layer.
pub(crate) fn router(
    registry: Arc<Registry>,
    webhooks: BTreeMap<String, WebhookSettings>,
) -> Result<Router, UnknownOperation> {
    for (name, webhook) in &webhooks {
        if registry.get(&webhook.operation).is_none() {
            return Err(UnknownOperation {
                webhook: name.clone(),
                operation: webhook.operation.clone(),
            });
        }
    }
    Ok(Router::new()
        .route(&format!("{WEBHOOKS_PATH}/{{name}}"), post(receive))
        .with_state(Arc::new(Webhooks { registry, webhooks })))
}

async fn receive(
    State(state): State<Arc<Webhooks>>,
    Path(name): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    // One answer for an unknown name and a wrong secret, so names cannot be probed.
    let webhook = state
        .webhooks
        .get(&name)
        .filter(|webhook| authenticated(webhook.secret.expose(), &headers, &body))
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
        caller: Caller::Webhook { name },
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
    header(AUTHORIZATION.as_str())
        .and_then(|value| value.strip_prefix("Bearer "))
        .is_some_and(|token| constant_time_eq(token.as_bytes(), secret.as_bytes()))
}

/// Leaks only the length, which says little about a random secret.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}
