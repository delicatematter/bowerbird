//! The script host: runs agent-written Rhai under hard limits, with no I/O beyond the host
//! functions handed in. Adapters and Automations share it.

mod error;
mod host;
mod script_limits;

pub use error::{ScriptError, ScriptErrorKind};
pub use host::{Script, ScriptFunction, ScriptHost, check_deadline, too_long};
pub use script_limits::ScriptLimits;
