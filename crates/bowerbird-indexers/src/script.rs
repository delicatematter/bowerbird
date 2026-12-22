//! The script host: runs agent-written Rhai under hard limits, with no I/O beyond the host
//! functions handed in.

mod error;
mod host;
mod script_limits;

pub use error::{ScriptError, ScriptErrorKind};
pub(crate) use host::check_deadline;
pub use host::{Script, ScriptFunction, ScriptHost};
pub use script_limits::ScriptLimits;
