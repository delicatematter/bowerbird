use std::collections::{BTreeMap, BTreeSet};

use bowerbird_core::address_filter::AddressFilter;
use bowerbird_core::condition::{SeasonValues, TitleValues};
use bowerbird_core::config::ValidationError;
use bowerbird_core::id::WebhookId;
use bowerbird_core::{date, url_field};
use bowerbird_secrets::SecretName;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::automation_config::Trigger;
use crate::event::{AutomationEvent, ReleaseValues};
use crate::webhook_key::SIGNATURE_HEADER;

/// Where an automation's `webhook_send()` goes. A field of the item and not an argument of the
/// function: a secret stays with the address it was given for, and code can be anything.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["url", "headers"]))]
pub struct Webhook {
    /// Where it is sent.
    #[schemars(example = "https://home.example/hook")]
    pub url: String,
    /// More headers to send, each value a secret.
    ///
    /// Names compare without case.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, SecretName>,
}

/// Bowerbird sets these itself. `HEADERS_TAKEN` in `ui/src/automations.ts` is the same.
const TAKEN: [&str; 9] = [
    SIGNATURE_HEADER,
    "connection",
    "content-length",
    "content-type",
    "expect",
    "host",
    "te",
    "transfer-encoding",
    "upgrade",
];

/// These hold a credential by definition, and code is stored in plain text.
const CREDENTIALS: [&str; 3] = ["authorization", "cookie", "proxy-authorization"];

impl Webhook {
    /// Why a save refuses it.
    pub fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        // Named as the page names it.
        let refused = url_field::check_webhook("webhook.url", &self.url, "Headers").or_else(|| {
            let url = Url::parse(&self.url).ok()?;
            (AddressFilter::WEBHOOK.refused_host(&url))
                .map(|why| ValidationError::new("webhook.url", why))
        });
        errors.extend(refused);
        let mut names = BTreeSet::new();
        for name in self.headers.keys() {
            let twice = !names.insert(name.to_ascii_lowercase());
            let refused = refused_name(name).or(twice.then_some("each header once"));
            errors.extend(refused.map(|why| ValidationError::new("webhook.headers", why)));
        }
        errors
    }
}

/// Why no header may have this name. It repeats none: what was typed may be the value.
fn refused_name(name: &str) -> Option<&'static str> {
    let plain = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_');
    if name.is_empty() || name.len() > 64 || !name.bytes().all(plain) {
        return Some("a header name of letters, digits, - and _");
    }
    (TAKEN.iter())
        .any(|taken| taken.eq_ignore_ascii_case(name))
        .then_some("a header Bowerbird does not set itself")
}

/// Why code may not send this header.
pub(crate) fn refused_in_code(name: &str, value: &str) -> Option<&'static str> {
    if CREDENTIALS.contains(&name) {
        return Some("is a secret: fill it in under headers");
    }
    if value.contains(char::is_control) {
        return Some("holds a line break or another control character");
    }
    refused_name(name).map(|_| "is no header a script may set")
}

/// The JSON a receiver gets, of the same shape at every trigger.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct WebhookBody {
    /// The same if the request is ever sent twice.
    pub id: WebhookId,
    /// When the step was reached.
    #[schemars(with = "bowerbird_core::Timestamp")]
    pub at: String,
    pub trigger: Trigger,
    /// Its name.
    pub automation: String,
    /// As the script read it.
    pub title: TitleValues,
    /// `null` but at `season.enumerated`.
    pub season: Option<SeasonValues>,
    /// `null` before a release is chosen.
    pub release: Option<ReleaseValues>,
}

/// One request an automation asked for.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct WebhookRequest {
    /// Those the script set.
    pub headers: BTreeMap<String, String>,
    pub body: WebhookBody,
}

impl WebhookRequest {
    pub(crate) fn new(
        automation: &str,
        event: &AutomationEvent,
        headers: BTreeMap<String, String>,
    ) -> Self {
        Self {
            headers,
            body: WebhookBody {
                id: WebhookId::generate(),
                at: date::timestamp(date::now_seconds()),
                trigger: event.trigger,
                automation: automation.to_owned(),
                title: event.title.clone(),
                season: event.season.clone(),
                release: event.release.clone(),
            },
        }
    }
}
