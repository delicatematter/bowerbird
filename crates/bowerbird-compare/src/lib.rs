//! Compare: everything about the Sonarr and Radarr that Shadow runs beside. The engine never
//! calls this crate.

mod compare_settings;
mod operations;

pub use compare_settings::{CompareSettings, Connection};
pub use operations::{CompareTestOutput, register};
