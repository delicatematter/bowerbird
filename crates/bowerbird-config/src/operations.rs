use std::collections::BTreeMap;

use bowerbird_core::{CallContext, ErrorKind, Operation, OperationError, Registry, RegistryError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::{Applied, Change, Config, ConfigError, Item, Plan};

/// Register after every kind is claimed: each operation holds a copy of `config`.
pub fn register(registry: &mut Registry, config: &Config) -> Result<(), RegistryError> {
    registry
        .register(ConfigSchema(config.clone()))?
        .register(ConfigList(config.clone()))?
        .register(ConfigGet(config.clone()))?
        .register(ConfigPlan(config.clone()))?
        .register(ConfigApply(config.clone()))?;
    Ok(())
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, ConfigError> + Send + 'static,
) -> Result<T, OperationError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))?
        .map_err(OperationError::from)
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConfigSchemaInput {
    /// Leave out for every kind.
    #[serde(default)]
    pub kind: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ConfigSchemaOutput {
    /// JSON Schema (draft 2020-12) of one item, by kind.
    pub kinds: BTreeMap<String, Value>,
}

pub struct ConfigSchema(Config);

impl Operation for ConfigSchema {
    const NAME: &'static str = "config_schema";
    const DESCRIPTION: &'static str = "JSON Schema of a Config kind's items, or of every kind. Each item is one YAML file, config/<folder>/<id>.yaml; change them with config_plan and config_apply.";
    const READ_ONLY: bool = true;
    type Input = ConfigSchemaInput;
    type Output = ConfigSchemaOutput;

    async fn call(
        &self,
        _: CallContext,
        input: ConfigSchemaInput,
    ) -> Result<ConfigSchemaOutput, OperationError> {
        let kinds = match input.kind {
            Some(kind) => BTreeMap::from([(kind.clone(), self.0.schema(&kind)?)]),
            None => self
                .0
                .schemas()
                .into_iter()
                .map(|(kind, schema)| (kind.to_owned(), schema))
                .collect(),
        };
        Ok(ConfigSchemaOutput { kinds })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConfigListInput {
    pub kind: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ConfigListOutput {
    pub items: Vec<Item>,
}

pub struct ConfigList(Config);

impl Operation for ConfigList {
    const NAME: &'static str = "config_list";
    const DESCRIPTION: &'static str = "Every item of a Config kind as it is on disk, with the errors that keep any of them from loading.";
    const READ_ONLY: bool = true;
    type Input = ConfigListInput;
    type Output = ConfigListOutput;

    async fn call(
        &self,
        _: CallContext,
        input: ConfigListInput,
    ) -> Result<ConfigListOutput, OperationError> {
        let config = self.0.clone();
        let items = blocking(move || config.list(&input.kind)).await?;
        Ok(ConfigListOutput { items })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConfigGetInput {
    pub kind: String,
    pub id: String,
}

pub struct ConfigGet(Config);

impl Operation for ConfigGet {
    const NAME: &'static str = "config_get";
    const DESCRIPTION: &'static str = "One Config item as it is on disk, with its errors.";
    const READ_ONLY: bool = true;
    type Input = ConfigGetInput;
    type Output = Item;

    async fn call(&self, _: CallContext, input: ConfigGetInput) -> Result<Item, OperationError> {
        let config = self.0.clone();
        blocking(move || config.get(&input.kind, &input.id)).await
    }
}

/// The input of both config_plan and config_apply, so a plan is applied as sent.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangesInput {
    pub changes: Vec<Change>,
}

pub struct ConfigPlan(Config);

impl Operation for ConfigPlan {
    const NAME: &'static str = "config_plan";
    const DESCRIPTION: &'static str = "Dry run of config_apply: the field-level diff of each item and every validation error. Writes nothing.";
    const READ_ONLY: bool = true;
    type Input = ChangesInput;
    type Output = Plan;

    async fn call(&self, _: CallContext, input: ChangesInput) -> Result<Plan, OperationError> {
        let config = self.0.clone();
        blocking(move || config.plan(input.changes)).await
    }
}

pub struct ConfigApply(Config);

impl Operation for ConfigApply {
    const NAME: &'static str = "config_apply";
    const DESCRIPTION: &'static str = "Create, replace or delete Config items. Refused whole if config_plan would show any error; otherwise every file is written and the running process uses the new items at once.";
    type Input = ChangesInput;
    type Output = Applied;

    async fn call(&self, _: CallContext, input: ChangesInput) -> Result<Applied, OperationError> {
        Ok(self.0.apply(input.changes).await?)
    }
}
