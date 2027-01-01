//! The plugin points: one trait per pluggable Step, and the types that cross them. Every
//! trait is object-safe, so Config and Scripts can hand the engine `Arc<dyn Trait>` at
//! runtime. Failures are `OperationError`s, so a Step's error reaches every surface as is.

mod blame;
mod container_reader;
mod download_client;
mod indexer_protocol;
mod metadata_source;
mod parser;
mod placer;
mod processor;
mod rule;

pub use blame::{Blame, cannot_read};
pub use container_reader::{
    AudioTrack, Color, Container, ContainerReader, NAME_KEPT, Picture, ReadFailure, SubtitleFormat,
    SubtitleTrack, TRACKS_KEPT, Tracks, Unchecked, VideoTrack, language_tag, track_name, unchecked,
};
pub use download_client::{
    CHECKING, ClientDownload, ClientDownloadId, ClientLeft, ClientState, DownloadClient,
    DownloadClientKind, DownloadFigures, DownloadFile, DownloadFiles, DownloadProgress,
    DownloadState, RemoveFiles, Slow, Stuck, StuckKind,
};
pub use indexer_protocol::{
    DropReason, Dropped, FailingCause, FeedPace, FeedPaces, FeedPage, FetchedLink, IndexerProtocol,
    PageToken, SearchQuery, TorrentFile,
};
pub use metadata_source::{
    EpisodeOrder, EpisodeOrderName, MetadataSource, MetadataSourceName, OrderedEpisode,
    PartMetadata, Rating, ReleaseDates, ShowStatus, ShowType, TitleFacts, TitleMetadata,
    TitleQuery, is_past_the_cache, past_the_cache,
};
pub use parser::Parser;
pub use placer::{
    DestinationPath, Fallback, Placed, PlacedAs, PlacementMethod, Placer, Retire, SourcePath,
    StorageProbe, TRIAL_MARK, is_placing_name, is_trial_name,
};
pub use processor::{Processed, Processor, UnpackLimits, Unread};
pub use rule::{Candidate, Decision, NameChecks, Verdict};
