//! The one outbound HTTP client.

mod host_rate_limit;
mod http_client;
mod redact;

pub use http_client::{HttpClient, HttpError, HttpSettings, USER_AGENT, client_builder};
use redact::redact;
