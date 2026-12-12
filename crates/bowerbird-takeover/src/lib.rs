//! Takeover: what Radarr and Sonarr monitor, read over their APIs and never written back,
//! becomes Profiles on what the Library holds and Wants for what is missing.

mod arr;
mod monitored;
mod operations;
mod takeover;
mod takeover_settings;
mod takeover_source;

pub use monitored::{EpisodeMonitoring, Monitored, SeasonMonitoring, ShowMonitoring};
pub use operations::{RegisterError, TakeoverInput, TakeoverOutput, register};
pub use takeover::{ProfileMap, TakeoverAction, TakeoverCounts, TakeoverItem, takeover};
pub use takeover_settings::{TakeoverSettings, TakeoverSourceSettings};
pub use takeover_source::TakeoverSource;
