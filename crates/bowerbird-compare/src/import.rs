//! Import: what a Radarr or Sonarr holds, read once over their APIs and never written back,
//! becomes Titles, adopted files, Tags and Wants in the Library.

mod arr;
mod import_item;
mod import_source;
mod library_compared;
mod monitored;
mod offered;
mod operations;
mod root_folder;
mod source_profile;
mod unseen;
mod waiting;

pub use arr::{ApiKey, Arr, ArrAccess};
pub use import_item::{
    Brought, FoundFile, ImportCounts, MediaPaths, SkipReason, SkippedItem, import_item,
};
pub use import_source::ImportSource;
pub use library_compared::{BroughtIn, LibraryCompared, MediaPathCompared};
pub use monitored::{
    EpisodeMonitoring, FileCutoff, SeasonMonitoring, ShowMonitoring, SourceFile, SourceItem,
};
pub use offered::{ClientOffer, ImportOffers, ProwlarrOffer, TrackerOffer};
pub use operations::{ImportFound, ImportInput, ImportState, Importer, SourceFound, register};
pub use source_profile::{ProfileMapped, rename_profile};
pub use unseen::{FolderLooked, UnseenFolder};
