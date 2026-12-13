//! The plugin points: one trait per pluggable Step, and the types that cross them. Every
//! trait is object-safe, so Config and Scripts can hand the engine `Arc<dyn Trait>` at
//! runtime. Failures are `OperationError`s, so a Step's error reaches every surface as is.

mod container_reader;
mod download_client;
mod indexer_protocol;
mod matcher;
mod metadata_source;
mod parser;
mod placer;
mod processor;
mod rule;

pub use container_reader::{
    Container, ContainerReader, Picture, ReadFailure, Unchecked, unchecked,
};
pub use download_client::{
    ClientDownload, ClientDownloadId, DownloadClient, DownloadFigures, DownloadFile,
    DownloadProgress, DownloadState, RemoveFiles,
};
pub use indexer_protocol::{
    DropReason, Dropped, FailingCause, FeedPage, FetchedLink, IndexerProtocol, PageToken,
    SearchQuery, TorrentFile,
};
pub use matcher::{FileMatch, Matcher};
pub use metadata_source::{
    MetadataSource, MetadataSourceName, PartMetadata, ReleaseDates, ShowStatus, ShowType,
    TitleFacts, TitleMetadata, TitleQuery,
};
pub use parser::Parser;
pub use placer::{
    DestinationPath, Fallback, Placed, PlacementMethod, Placer, Retire, SourcePath, StorageProbe,
    is_placing_name,
};
pub use processor::{Processed, Processor, Workspace};
pub use rule::{Candidate, Decision, Verdict};
