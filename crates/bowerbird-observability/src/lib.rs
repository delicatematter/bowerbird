//! Logs, metrics and error reporting for the whole process.

mod observability;
mod settings;

pub use observability::{Observability, ObservabilityError, track_requests};
pub use settings::{LogFormat, ObservabilitySettings};
