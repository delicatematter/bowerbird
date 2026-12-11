//! The script host: runs agent-written Rhai under hard limits, with no I/O beyond the host
//! functions handed in.

mod check;
mod error;
mod host;
mod script_settings;

pub use check::{ScriptCheck, ScriptCheckCall, ScriptCheckInput, ScriptCheckOutput, register};
pub use error::{ScriptError, ScriptErrorKind};
pub use host::{Script, ScriptFunction, ScriptHost};
pub use script_settings::ScriptSettings;
