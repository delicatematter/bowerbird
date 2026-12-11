//! The shared language of Bowerbird: ids, the model (Want, Title, Part), Events, the
//! operation registry and its error type. Tables and engine stages live in their own
//! crates.

pub mod config;
pub mod event;
mod event_bus;
pub mod id;
pub mod library;
pub mod operation;
pub mod part;
mod text_enum;
pub mod title;
pub mod want;

pub use config::{ConfigAction, ConfigChange, ConfigKind, ValidationError};
pub use event::Event;
pub use event_bus::{EventBus, LoggedEvent};
pub use library::Library;
pub use operation::{
    CallContext, Caller, ErrorKind, NoInput, Operation, OperationError, OperationSpec, Registry,
    RegistryError,
};
pub use part::{Part, PartState};
pub use text_enum::UnknownVariant;
pub use title::{Kind, Title};
pub use want::{Scope, StoredWantState, Want, WantState};
