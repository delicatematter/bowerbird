use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_core::{CallContext, NoInput, Operation, OperationError, Registry, RegistryError};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::{Effective, Origin};

/// Register last: `effective` comes from [`crate::Settings::finish`], after every crate
/// claimed its section.
pub fn register(registry: &mut Registry, effective: Effective) -> Result<(), RegistryError> {
    let effective = Arc::new(effective);
    registry
        .register(SettingsSchema(Arc::clone(&effective)))?
        .register(SettingsEffective(effective))?;
    Ok(())
}

pub struct SettingsSchema(Arc<Effective>);

impl Operation for SettingsSchema {
    const NAME: &'static str = "settings_schema";
    const DESCRIPTION: &'static str = "JSON Schema (draft 2020-12) of settings.yaml. Every key can also be set as BOWERBIRD_<SECTION>__<KEY> or --set section.key=value.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = Map<String, Value>;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<Self::Output, OperationError> {
        Ok(self.0.schema.clone())
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SettingsEffectiveOutput {
    /// Every section with defaults filled in. Secrets show as their reference.
    pub settings: Map<String, Value>,
    /// Where each non-default value came from, by dotted key.
    #[schemars(with = "BTreeMap<String, String>")]
    pub origins: BTreeMap<String, Origin>,
}

pub struct SettingsEffective(Arc<Effective>);

impl Operation for SettingsEffective {
    const NAME: &'static str = "settings_effective";
    const DESCRIPTION: &'static str = "The settings this process runs with, after file, environment and flags, and where each value came from.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = SettingsEffectiveOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<Self::Output, OperationError> {
        Ok(SettingsEffectiveOutput {
            settings: self.0.settings.clone(),
            origins: self.0.origins.clone(),
        })
    }
}
