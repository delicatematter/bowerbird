//! The one outbound HTTP client.

mod host_interval;
mod http_client;
mod metadata_client;
mod rate_limiter;
mod redact;

use std::sync::{Mutex, MutexGuard};

pub use http_client::{
    HttpClient, HttpError, HttpSettings, Turn, USER_AGENT, client_builder, link_refused,
    read_torrent,
};
pub use metadata_client::{MetadataClient, SourceKey};
pub use rate_limiter::{
    Quota, RateLimit, RateLimitError, RateLimitKey, RateLimitState, RateLimitStore,
};
pub use redact::{redact, redact_error};

/// Locks `mutex`, emptying it if a panic poisoned it. For the limiters' timestamps
/// alone: forgetting them at worst lets one burst through, and nothing is read from
/// the poisoned state.
fn lock_or_reset<T: Default>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => {
            let mut guard = poisoned.into_inner();
            *guard = T::default();
            mutex.clear_poison();
            guard
        }
    }
}
