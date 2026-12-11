//! The shared language of Bowerbird: ids, the model (Want, Title, Part), Events, the
//! operation registry and its error type, and the plugin points with the types that cross
//! them. Tables and engine stages live in their own crates.

pub mod config;
pub mod date;
pub mod event;
mod event_bus;
#[cfg(feature = "fake")]
pub mod fake;
pub mod id;
pub mod language;
pub mod library;
pub mod operation;
pub mod parsed_release;
pub mod part;
pub mod plugin;
pub mod profile;
pub mod quality_ladder;
pub mod release;
pub mod storage;
pub mod tag;
mod text_enum;
pub mod title;
pub mod want;
pub mod warning;

pub use config::{ConfigAction, ConfigChange, ConfigKind, KindReceiver, ValidationError};
pub use event::Event;
pub use event_bus::{EventBus, LoggedEvent};
pub use language::Language;
pub use library::{Library, NamingScheme, NamingToken, Root};
pub use operation::{
    CallContext, Caller, ErrorKind, NoInput, Operation, OperationError, OperationSpec, Registry,
    RegistryError,
};
pub use parsed_release::{
    Codec, HardcodedSubs, Modifier, ParsedRelease, Quality, Resolution, Revision, Source,
};
pub use part::{AbsoluteNumbers, Part, PartState};
pub use profile::{Profile, RuleEntry, UpgradePolicy};
pub use quality_ladder::{BUILTIN_LADDER, QualityLadder};
pub use release::{DownloadLink, Release};
pub use storage::{FilesystemPreset, Storage};
pub use tag::{Tag, TagOrigin};
pub use text_enum::UnknownVariant;
pub use title::{ExternalIds, Kind, Title};
pub use want::{
    Announced, FileNumbering, PartChange, PartNumber, Scope, Selection, Want, WantProgress,
};
pub use warning::{Warning, WarningAnswer, WarningKind};
