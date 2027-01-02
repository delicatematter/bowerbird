//! The one outbound HTTP client.

pub mod cache;
mod filtered_dns;
mod http_client;
mod key_scan;
mod metadata_client;
mod off_hosts;
mod rate_limiter;
mod redact;
mod relay;
pub mod rest;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
mod webhook_client;

use std::sync::{Mutex, MutexGuard};

pub use filtered_dns::FilteredDns;
pub use http_client::{
    CHALLENGE_HINT, DEFAULT_REQUEST_TIMEOUT, HttpClient, HttpError, MAX_BODY_BYTES, MAX_LIST_BYTES,
    MITIGATED, NoAnswer, RequestTimeout, Turn, client_builder, is_challenge, read_body,
    refused_for_good, refuses_the_key,
};
pub use key_scan::{KeyRun, key_runs};
pub use metadata_client::{FeedbackError, MetadataClient, SourceKey};
pub use off_hosts::link_may_leave;
pub use rate_limiter::{
    CallPurpose, Clock, Quota, RateLimit, RateLimitError, RateLimitKey, RateLimitState,
    RateLimitStore,
};
pub use redact::{REDACTED, redact, redact_error, redact_header, redact_names};
pub use relay::{
    INSTALL_HEADER, InstallId, RELAY_RATE_LIMIT, RelayAddress, RelayCredits, ServedUpstream,
    TOO_OLD_HINT, VERSION_HEADER,
};
pub use webhook_client::{WebhookClient, WebhookError};

/// Locks `mutex`, emptying it if a panic poisoned it. Only for state whose loss costs
/// little: a limiter's timestamps let one burst through, a stopped relay address is
/// asked once more.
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
