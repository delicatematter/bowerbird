//! The shared language of Bowerbird: ids, the operation registry and its error type.
//! Domain tables and engine stages live in their own crates.

pub mod id;
pub mod operation;

pub use operation::{
    CallContext, Caller, ErrorKind, NoInput, Operation, OperationError, OperationSpec, Registry,
    RegistryError,
};
