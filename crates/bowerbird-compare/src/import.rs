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
mod source_automation;
mod source_list;
mod source_name;
mod source_profile;
mod source_quality;
mod unseen;
mod waiting;

pub use arr::{ApiKey, Arr, ArrAccess};
pub use import_item::{
    Brought, FoundFile, ImportCounts, MediaPaths, SkipReason, SkippedItem, import_item,
};
pub use import_source::ImportSource;
pub use library_compared::{LibraryCompared, MediaPathCompared};
pub use monitored::{
    EpisodeMonitoring, FileCutoff, SeasonMonitoring, ShowMonitoring, SourceFile, SourceItem, Told,
};
pub use offered::{
    ClientOffer, ImportOffers, IndexerLeftOut, IndexerNotOffered, ProwlarrOffer, TrackerOffer,
    category,
};
pub use operations::{ImportFound, ImportInput, ImportState, Importer, SourceFound, register};
pub use source_automation::{RuleLeftOut, SourceAutomation};
pub use source_list::{ListLeftOut, SourceList};
pub use source_name::{NameLeftOut, SourceName, SourceNameKind};
pub use source_profile::{ProfileMapped, rename_profile};
pub use unseen::{FolderLooked, UnseenFolder};
