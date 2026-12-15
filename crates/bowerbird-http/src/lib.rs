//! The one outbound HTTP client.

mod http_client;
mod metadata_client;
mod rate_limiter;
mod redact;
#[cfg(any(test, feature = "testing"))]
pub mod testing;

use std::sync::{Mutex, MutexGuard};

pub use http_client::{
    CHALLENGE_HINT, HttpClient, HttpError, MAX_BODY_BYTES, MAX_LIST_BYTES, MITIGATED, Turn,
    USER_AGENT, client_builder, is_challenge, read_body, refused_for_good, refuses_the_key,
};
pub use metadata_client::{MetadataClient, SourceKey};
pub use rate_limiter::{
    Quota, RateLimit, RateLimitError, RateLimitKey, RateLimitState, RateLimitStore,
};
pub use redact::{redact, redact_error, redact_names};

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
