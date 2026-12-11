//! Operations about the running binary itself.

use bowerbird_core::{CallContext, NoInput, Operation, OperationError, Registry, RegistryError};
use schemars::JsonSchema;
use serde::Serialize;

pub fn register(registry: &mut Registry) -> Result<(), RegistryError> {
    registry.register(SystemInfo)?;
    Ok(())
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SystemInfoOutput {
    pub name: &'static str,
    pub version: &'static str,
    /// Git commit this binary was built from, or `unknown` when the build was not given
    /// `BOWERBIRD_COMMIT`.
    pub commit: &'static str,
}

pub struct SystemInfo;

impl Operation for SystemInfo {
    const NAME: &'static str = "system_info";
    const DESCRIPTION: &'static str = "Name, version and build commit of this Bowerbird binary.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = SystemInfoOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<SystemInfoOutput, OperationError> {
        Ok(SystemInfoOutput {
            name: "bowerbird",
            version: env!("CARGO_PKG_VERSION"),
            // Passed in rather than read from git: a dirty local tree would report a commit
            // it does not match. Cargo rebuilds when the variable changes.
            commit: option_env!("BOWERBIRD_COMMIT").unwrap_or("unknown"),
        })
    }
}
