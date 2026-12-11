//! The one outbound HTTP client.

mod host_rate_limit;
mod http_client;

pub use http_client::{HttpClient, HttpError, HttpSettings, USER_AGENT, client_builder};
