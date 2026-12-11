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
}

pub struct SystemInfo;

impl Operation for SystemInfo {
    const NAME: &'static str = "system_info";
    const DESCRIPTION: &'static str = "Name and version of this Bowerbird binary.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = SystemInfoOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<SystemInfoOutput, OperationError> {
        Ok(SystemInfoOutput {
            name: "bowerbird",
            version: env!("CARGO_PKG_VERSION"),
        })
    }
}
