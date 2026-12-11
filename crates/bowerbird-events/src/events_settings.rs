use std::collections::BTreeMap;

use bowerbird_core::operation::JsonObject;
use bowerbird_settings::{Secret, SettingsSection};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct EventsSettings {
    /// Webhook sinks by name. The name keys delivery progress: a new name starts at the
    /// newest Event, and renaming one skips what it had not sent yet.
    pub webhook_sinks: BTreeMap<String, WebhookSinkSettings>,
    /// Inbound Webhooks by name, each at `POST /api/v1/webhooks/<name>`.
    pub webhooks: BTreeMap<String, WebhookSettings>,
}

impl SettingsSection for EventsSettings {
    const KEY: &'static str = "events";
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WebhookSinkSettings {
    pub url: String,
    /// Signs every body: `X-Bowerbird-Signature: sha256=<hex HMAC-SHA256 of the body>`.
    pub secret: Secret,
    /// Event names to send, e.g. `want_added`; empty sends every Event.
    #[serde(default)]
    pub events: Vec<String>,
    /// Tries per Event, with doubling backoff, before it is skipped.
    #[serde(default = "default_attempts")]
    pub attempts: u32,
}

fn default_attempts() -> u32 {
    6
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WebhookSettings {
    /// The Operation a request calls, e.g. `want_add`.
    pub operation: String,
    /// A request proves it knows this with `Authorization: Bearer <secret>` or an
    /// `X-Bowerbird-Signature` over the body.
    pub secret: Secret,
    /// Fixed arguments, merged over the request body's JSON object; these win.
    #[serde(default)]
    pub arguments: JsonObject,
}
