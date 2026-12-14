//! Operations about the running binary itself.

use bowerbird_core::{
    CallContext, Mode, NoInput, Operation, OperationError, Registry, RegistryError,
};
use schemars::JsonSchema;
use serde::Serialize;

/// Passed in rather than read from git: a dirty local tree would report a commit it does not
/// match. Cargo rebuilds when the variable changes.
pub const COMMIT: &str = match option_env!("BOWERBIRD_COMMIT") {
    Some(commit) => commit,
    None => "unknown",
};

pub fn register(registry: &mut Registry, mode: Mode, started_at: i64) -> Result<(), RegistryError> {
    registry.register(SystemInfo { mode, started_at })?;
    Ok(())
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SystemInfoOutput {
    pub version: &'static str,
    /// Git commit this binary was built from, or `unknown` when the build was not given
    /// `BOWERBIRD_COMMIT`.
    pub commit: &'static str,
    /// The mode this process started in; a saved change applies at the restart it causes.
    pub mode: Mode,
    /// RFC 3339, UTC: when this process started. `version`, `commit` and `mode` stay the
    /// same over a restart; this does not.
    pub started_at: String,
}

pub struct SystemInfo {
    mode: Mode,
    started_at: i64,
}

impl Operation for SystemInfo {
    const NAME: &'static str = "system_info";
    const DESCRIPTION: &'static str = "Version, build commit and mode of this Bowerbird, and `started_at`, which changes at every start: after a save that restarts `serve`, retry until it differs.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = SystemInfoOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<SystemInfoOutput, OperationError> {
        Ok(SystemInfoOutput {
            version: env!("CARGO_PKG_VERSION"),
            commit: COMMIT,
            mode: self.mode,
            started_at: bowerbird_core::date::timestamp(self.started_at),
        })
    }
}
