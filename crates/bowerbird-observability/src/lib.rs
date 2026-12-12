//! Logs, metrics and error reporting for the whole process.

mod observability;
mod observability_settings;

pub use observability::{
    Observability, ObservabilityError, ScrapeRecorder, SetGauges, track_requests,
};
pub use observability_settings::{LogFormat, ObservabilitySettings};
