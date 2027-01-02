//! The shared language of Bowerbird: ids, the model (Want, Title, Part), Events, the
//! operation registry and its error type, and the plugin points with the types that cross
//! them. Tables and engine stages live in their own crates.

mod access;
pub mod address_filter;
mod answer_text;
pub mod comparison;
pub mod condition;
pub mod config;
pub mod config_patch;
pub mod confined;
pub mod disk;
pub mod event;
mod event_bus;
#[cfg(feature = "fake")]
pub mod fake;
pub mod free_text;
mod frequency;
pub mod id;
mod incomplete;
mod job_step;
pub mod known_site;
pub mod language;
pub mod library;
mod library_config;
pub mod library_config_patches;
mod longer;
pub mod magnet;
pub mod missed;
mod mode;
pub mod operation;
pub mod page;
pub mod parsed_release;
pub mod part;
pub mod path_mapping;
pub mod plugin;
pub mod points;
mod profile_config;
pub mod profile_config_patches;
pub mod prometheus;
mod reached;
pub mod reading;
mod refusal_cause;
pub mod release;
pub mod schedule;
mod seeding_rule;
pub mod shown_text;
pub mod size;
pub mod span;
pub mod start;
#[cfg(feature = "sqlite")]
pub mod store;
pub mod tag;
pub mod title;
mod title_flag;
pub mod token_scope;
mod torrent_hashes;
pub mod url_field;
pub mod want;
pub mod warning;
pub mod watched;
pub mod words;

pub use access::{
    Access, FilledLink, MAGNET_PLAIN, SecretMarker, mark_unlisted, percent_decode,
    percent_encode_marked,
};
pub use answer_text::{FreeText, Timestamp};
pub use bowerbird_metadata_api::metadata_types::{UnknownVariant, build, certificate, date};
pub use bowerbird_metadata_api::text_enum;
pub use comparison::{
    Comparison, ComparisonReason, DecidedBy, Fact, Facts, FileComparison, FileFact, FileFacts,
    HdrSeen, Target,
};
pub use config::{
    ChangedValue, ConfigAction, ConfigChange, ConfigKind, FieldCause, InSave, KindReceiver,
    RemoveRefusedOf, SaveItems, ValidationError,
};
pub use event::{
    ChosenWhy, CleanupReason, Event, MatchedFile, ReplacedFile, WebhookSave, WebhookSaveChange,
};
pub use event_bus::{EventBus, LiveStreamOpen, LoggedEvent, Nudge};
pub use frequency::{Frequency, NotAFrequency};
pub use incomplete::Incomplete;
pub use job_step::{JobState, JobStep, Stage, StepName, TRACKER_STEP};
pub use language::{Language, LanguagePoints, Languages, Spoken, language_words, languages_words};
pub use library::{LibraryPath, UsedForRule};
pub use library_config::{Library, MediaPath};
pub use longer::Longer;
pub use missed::{BestMissed, JobOutcome, MissCause, Missed, RuledOut, SearchFailure, SearchTerms};
pub use mode::Mode;
pub use operation::{
    CallContext, Caller, ErrorKind, FileFault, NoInput, Operation, OperationError, OperationSpec,
    Registry, RegistryError, Reply, ToolClass, blocking,
};
pub use page::{Limit, Offset, Page};
pub use parsed_release::{
    Audio, Codec, HardcodedSubs, Hdr, HdrFrom, LanguageFrom, Modifier, ParsedRelease, Quality,
    ReleaseLanguage, Resolution, Revision, Source,
};
pub use part::{AbsoluteNumbers, Part, PartState};
pub use points::{Point, Score, ScorePart, Scoring};
pub use profile_config::{Level, LevelResolution, Profile};
pub use reached::Reached;
pub use refusal_cause::RefusalCause;
pub use release::{DownloadLink, InfoHash, Release};
pub use seeding_rule::{RemoveWhen, SeedingRule};
pub use size::{Per, Percent, Rate, Size, SizePer};
pub use span::{Span, duration_words};
pub use tag::{Tag, TagOrigin};
pub use title::invisible;
pub use title::{ExternalIds, Kind, Namesakes, Numbering, Title};
pub use title_flag::TitleFlag;
pub use token_scope::TokenScope;
pub use torrent_hashes::{
    PieceFile, TorrentHashes, TorrentPieces, torrent_files, unambiguous_torrent_files,
};
pub use want::{
    Announced, Attempt, AttemptOutcome, BestSeen, Choosing, CollectedRelease, FileNumbering,
    Judged, NotSearched, PartActivity, PartChange, PartNumber, RunningJob, Scope, SeasonChange,
    Selection, Want, WantDetail, WantFacts, WantProgress, WantState, WantsBetterReason,
    counts_toward_done,
};
pub use warning::{
    Dismissal, KeptApart, Warning, WarningAnswer, WarningCause, WarningDetail, WarningItem,
    WarningKind,
};
pub use watched::{WatchHistory, WatchedEpisode, WatchedFilm, WatchedShow};
