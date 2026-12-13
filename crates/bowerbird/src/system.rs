//! Operations about the running binary itself.

use bowerbird_core::{CallContext, NoInput, Operation, OperationError, Registry, RegistryError};
use schemars::JsonSchema;
use serde::Serialize;

/// Passed in rather than read from git: a dirty local tree would report a commit it does not
/// match. Cargo rebuilds when the variable changes.
pub const COMMIT: &str = match option_env!("BOWERBIRD_COMMIT") {
    Some(commit) => commit,
    None => "unknown",
};

pub fn register(registry: &mut Registry) -> Result<(), RegistryError> {
    registry.register(SystemInfo)?;
    Ok(())
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SystemInfoOutput {
    pub version: &'static str,
    /// Git commit this binary was built from, or `unknown` when the build was not given
    /// `BOWERBIRD_COMMIT`.
    pub commit: &'static str,
}

pub struct SystemInfo;

impl Operation for SystemInfo {
    const NAME: &'static str = "system_info";
    const DESCRIPTION: &'static str = "Version and build commit of this Bowerbird binary.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = SystemInfoOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<SystemInfoOutput, OperationError> {
        Ok(SystemInfoOutput {
            version: env!("CARGO_PKG_VERSION"),
            commit: COMMIT,
        })
    }
}
