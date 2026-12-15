//! Import: what a Radarr or Sonarr holds, read once over their APIs and never written back,
//! becomes Titles, adopted files, Tags and Wants in the Library.

mod arr;
mod import_item;
mod import_source;
mod monitored;
mod operations;
mod root_folder;
mod source_profile;

pub use arr::{ApiKey, Arr, ArrAccess, Reached};
pub use import_item::{
    Brought, FoundFile, ImportCounts, Mapped, MediaPaths, SkipReason, SkippedItem, Upgrades,
    import_item,
};
pub use import_source::ImportSource;
pub use monitored::{
    EpisodeMonitoring, FileCutoff, SeasonMonitoring, ShowMonitoring, SourceFile, SourceItem,
};
pub use operations::{ImportFound, ImportInput, ImportState, Importer, SourceFound, register};
pub use source_profile::ProfileMapped;
