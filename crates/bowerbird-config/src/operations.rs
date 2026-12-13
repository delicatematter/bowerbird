use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_core::id::ConfigItemId;
use bowerbird_core::{CallContext, ErrorKind, Operation, OperationError, Registry, RegistryError};
use bowerbird_secrets::{Plaintext, SecretName};
use bowerbird_settings::{Field, SavedSettings, fields_of};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::config::{Applied, Change, Config, ConfigError, Item, KindItems, Plan, PlannedChange};
use crate::secret_operations::{SecretList, SecretRemove, SecretSet, Uses};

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

/// After [`register`] and once the settings are finished: one save covers both, and a
/// Secret's uses span both. `own` are the Secrets Bowerbird keeps for itself, each with
/// what uses it.
pub fn register_save(
    registry: &mut Registry,
    config: &Config,
    settings: &Arc<SavedSettings>,
    own: Vec<(SecretName, &'static str)>,
) -> Result<(), RegistryError> {
    let uses = Uses {
        config: config.clone(),
        settings: Arc::clone(settings),
        own,
    };
    registry
        .register(SettingsSave {
            config: config.clone(),
            settings: Arc::clone(settings),
        })?
        .register(SecretSet(config.clone()))?
        .register(SecretList(uses.clone()))?
        .register(SecretRemove(uses))?;
    Ok(())
}

pub(crate) async fn blocking<T: Send + 'static>(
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
    /// The same as Fields, one per top-level key, by kind.
    pub fields: BTreeMap<String, Vec<Field>>,
}

pub struct ConfigSchema(Config);

impl Operation for ConfigSchema {
    const NAME: &'static str = "config_schema";
    const DESCRIPTION: &'static str = "JSON Schema and Fields of a Config kind's items, or of every kind. Each item is one YAML file, config/<folder>/<id>.yaml, that Bowerbird writes: change them with config_plan and config_apply, or settings_save, never on disk.";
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
        let fields = kinds
            .iter()
            .map(|(kind, schema)| {
                let empty = Map::new();
                let definitions = schema
                    .get("$defs")
                    .and_then(Value::as_object)
                    .unwrap_or(&empty);
                (kind.clone(), fields_of(schema, definitions, "", None))
            })
            .collect();
        Ok(ConfigSchemaOutput { kinds, fields })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConfigListInput {
    /// Leave out for every kind.
    #[serde(default)]
    pub kind: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ConfigListOutput {
    pub kinds: Vec<KindItems>,
}

pub struct ConfigList(Config);

impl Operation for ConfigList {
    const NAME: &'static str = "config_list";
    const DESCRIPTION: &'static str = "Every Config kind, or one, with each item as data and as the text of its file, and the errors that keep any of them from loading.";
    const READ_ONLY: bool = true;
    type Input = ConfigListInput;
    type Output = ConfigListOutput;

    async fn call(
        &self,
        _: CallContext,
        input: ConfigListInput,
    ) -> Result<ConfigListOutput, OperationError> {
        let config = self.0.clone();
        let kinds = blocking(move || config.list(input.kind.as_deref())).await?;
        Ok(ConfigListOutput { kinds })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConfigGetInput {
    /// The item's kind, as config_schema names it, e.g. `indexer`.
    pub kind: String,
    /// The item's id: its file name without `.yaml`.
    pub id: String,
}

pub struct ConfigGet(Config);

impl Operation for ConfigGet {
    const NAME: &'static str = "config_get";
    const DESCRIPTION: &'static str =
        "One Config item as data and as the text of its file, with its errors.";
    const READ_ONLY: bool = true;
    type Input = ConfigGetInput;
    type Output = Item;

    async fn call(&self, _: CallContext, input: ConfigGetInput) -> Result<Item, OperationError> {
        let config = self.0.clone();
        blocking(move || config.get(&input.kind, &input.id)).await
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConfigPlanInput {
    /// Items to create, replace or delete; pass the same list to config_apply.
    pub changes: Vec<Change>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConfigApplyInput {
    /// The changes config_plan was given.
    pub changes: Vec<Change>,
    /// The plan's `base`: the apply is refused if any file it read has changed since.
    pub base: String,
}

pub struct ConfigPlan(Config);

impl Operation for ConfigPlan {
    const NAME: &'static str = "config_plan";
    const DESCRIPTION: &'static str = "Preview of config_apply: each item's field diff and file diff, whether a rewrite drops the file's comments, every validation error by field, and the base to apply it with. Writes nothing. A secret field names a Secret, never its value.";
    const READ_ONLY: bool = true;
    type Input = ConfigPlanInput;
    type Output = Plan;

    async fn call(&self, _: CallContext, input: ConfigPlanInput) -> Result<Plan, OperationError> {
        let config = self.0.clone();
        blocking(move || config.plan(input.changes)).await
    }
}

pub struct ConfigApply(Config);

impl Operation for ConfigApply {
    const NAME: &'static str = "config_apply";
    const DESCRIPTION: &'static str = "Create, replace or delete Config items as config_plan showed, given its changes and base. Refused whole if the plan has any error or the files changed since; otherwise every file is written and the running process uses the new items at once.";
    type Input = ConfigApplyInput;
    type Output = Applied;

    async fn call(
        &self,
        context: CallContext,
        input: ConfigApplyInput,
    ) -> Result<Applied, OperationError> {
        Ok(self
            .0
            .apply(input.changes, input.base, &context.caller)
            .await?)
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SettingsSaveInput {
    /// Dotted key to its new value, e.g. `{"http.timeout_seconds": 60}`. A Secret's field
    /// takes its name; its value goes in `secrets`.
    #[serde(default)]
    pub values: BTreeMap<String, Value>,
    /// Dotted keys set back to their default; an `unknown` key of the saved settings
    /// (settings_get) is removed.
    #[serde(default)]
    pub reset: Vec<String>,
    /// Config items to create, replace or delete, as config_plan takes them.
    #[serde(default)]
    pub config: Vec<Change>,
    /// Secrets to set, by name, as secret_set does, once everything else is checked.
    #[serde(default)]
    #[schemars(extend("writeOnly" = true))]
    pub secrets: BTreeMap<SecretName, Plaintext>,
}

/// Why one value was refused: a setting, or a Config item's field.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SaveFieldError {
    /// Set for a Config item.
    pub kind: Option<String>,
    pub id: Option<ConfigItemId>,
    /// Dotted path; empty for the whole item.
    pub field: String,
    pub message: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SettingsSaveOutput {
    /// Nothing was written while any are here.
    pub errors: Vec<SaveFieldError>,
    /// The settings keys saved.
    pub settings: Vec<String>,
    /// `serve` is restarting to apply the save; settings_get says when done.
    pub restarting: bool,
    /// The Config items written: they apply at once.
    pub config: Vec<PlannedChange>,
}

pub struct SettingsSave {
    config: Config,
    settings: Arc<SavedSettings>,
}

impl Operation for SettingsSave {
    const NAME: &'static str = "settings_save";
    const DESCRIPTION: &'static str = "Save settings and Config items in one go: all or nothing, every refused value by its key. Saved settings go to settings.saved.yaml in the state folder, over settings.yaml and under the environment and flags; a running `serve` restarts itself to apply them (`restarting`). Config items and Secrets apply at once, without a restart. settings_get and config_schema describe every key.";
    type Input = SettingsSaveInput;
    type Output = SettingsSaveOutput;

    async fn call(
        &self,
        context: CallContext,
        input: SettingsSaveInput,
    ) -> Result<SettingsSaveOutput, OperationError> {
        let mut errors = Vec::new();
        let prepared = if input.values.is_empty() && input.reset.is_empty() {
            None
        } else {
            let settings = Arc::clone(&self.settings);
            let checked =
                tokio::task::spawn_blocking(move || settings.prepare(input.values, input.reset))
                    .await
                    .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))?;
            match checked {
                Ok(prepared) => Some(prepared),
                Err(refused) => {
                    errors.extend(refused.into_iter().map(|error| SaveFieldError {
                        kind: None,
                        id: None,
                        field: error.field,
                        message: error.message,
                    }));
                    None
                }
            }
        };
        if !input.config.is_empty() {
            let config = self.config.clone();
            let changes = input.config.clone();
            let plan = blocking(move || config.plan(changes)).await?;
            errors.extend(plan.errors.into_iter().map(|error| SaveFieldError {
                kind: Some(error.kind),
                id: Some(error.id),
                field: error.field,
                message: error.message,
            }));
        }
        if let Some((name, _)) = input.secrets.iter().find(|(_, value)| value.is_empty()) {
            errors.push(SaveFieldError {
                kind: None,
                id: None,
                field: name.to_string(),
                message: "a Secret's value is empty".to_owned(),
            });
        }
        if !errors.is_empty() {
            return Ok(SettingsSaveOutput {
                errors,
                settings: Vec::new(),
                restarting: false,
                config: Vec::new(),
            });
        }
        // First, so the Config naming them loads with them.
        let has_secrets = !input.secrets.is_empty();
        for (name, value) in input.secrets {
            self.config.set_secret(name, value, &context.caller).await?;
        }
        let saved = self
            .config
            .save(
                input.config,
                Arc::clone(&self.settings),
                prepared,
                &context.caller,
            )
            .await?;
        if has_secrets {
            let config = self.config.clone();
            blocking(move || config.refresh()).await?;
        }
        Ok(SettingsSaveOutput {
            errors,
            settings: saved.settings,
            restarting: self.settings.restarting(),
            config: saved
                .applied
                .map(|applied| applied.changes)
                .unwrap_or_default(),
        })
    }
}
