use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_core::id::ConfigItemId;
use bowerbird_core::{CallContext, ErrorKind, Operation, OperationError, Registry, RegistryError};
use bowerbird_secrets::{Plaintext, SecretName};
use bowerbird_settings::{Field, SavedSettings};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::{Change, Config, ConfigError, KindItems, Written, fields_of_kind};
use crate::secret_operations::{SecretList, SecretRemove, Uses};

/// Register after every kind is claimed: each operation holds a copy of `config`.
pub fn register(registry: &mut Registry, config: &Config) -> Result<(), RegistryError> {
    registry
        .register(ConfigSchema(config.clone()))?
        .register(ConfigList(config.clone()))?;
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
        .register(SettingsSave(uses.clone()))?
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
    const DESCRIPTION: &'static str = "JSON Schema and Fields of a Config kind's items, or of every kind. Each item is one YAML file, config/<folder>/<id>.yaml, that Bowerbird writes: change one only by sending it whole in settings_save's `config`, never on disk.";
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
            .map(|(kind, schema)| (kind.clone(), fields_of_kind(schema)))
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
    const DESCRIPTION: &'static str = "Every Config kind, or one, with each item as data and as the text of its file, and the errors that keep any of them from loading. A key in a file that no field names is left out of `item`, and the next save of the item drops it. To change an item, edit `item` and send it whole in settings_save's `config`.";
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
pub struct SettingsSaveInput {
    /// Dotted key to its new value, e.g. `{"engine.max_failures": 5}`. A Secret's field
    /// takes its name; its value goes in `secrets`.
    #[serde(default)]
    pub values: BTreeMap<String, Value>,
    /// Dotted keys removed from settings.yaml, so they take their default.
    #[serde(default)]
    pub reset: Vec<String>,
    /// Config items to create or replace, whole, or delete with a null `item`.
    #[serde(default)]
    pub config: Vec<Change>,
    /// Secrets to set, by name: lower case letters, digits, `.`, `_` and `-`, e.g.
    /// `indexer.one.access.api_key`. Trailing line endings are dropped; never shown again.
    #[serde(default)]
    #[schemars(extend("writeOnly" = true))]
    pub secrets: BTreeMap<SecretName, Plaintext>,
}

/// Why one value was refused: a setting, a Config item's field or a Secret.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SaveFieldError {
    /// Set for a Config item.
    pub kind: Option<String>,
    pub id: Option<ConfigItemId>,
    /// Dotted path, or a Secret's name; empty for the whole item.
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
    pub config: Vec<Written>,
}

pub struct SettingsSave(Uses);

impl Operation for SettingsSave {
    const NAME: &'static str = "settings_save";
    const DESCRIPTION: &'static str = "The one write for settings, Config items and Secrets, all or nothing, every refused value by its key. `values` and `reset` change settings (settings_get describes each key); they are written to settings.yaml in the state folder, under the environment (a key an environment variable sets is locked), and a running `serve` restarts itself to apply them (`restarting`). `config` creates, replaces or deletes whole Config items (config_schema describes each kind, config_list holds the items to edit); they apply at once. `secrets` sets Secrets by name, encrypted into the secrets folder and in force at once; a setting or Config field then names the Secret, never its value. secret_list lists Secrets, secret_remove removes one. A key no field names is refused.";
    type Input = SettingsSaveInput;
    type Output = SettingsSaveOutput;

    async fn call(
        &self,
        context: CallContext,
        input: SettingsSaveInput,
    ) -> Result<SettingsSaveOutput, OperationError> {
        let Uses {
            config,
            settings,
            own,
        } = &self.0;
        let mut errors = Vec::new();
        let prepared = if input.values.is_empty() && input.reset.is_empty() {
            None
        } else {
            let settings = Arc::clone(settings);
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
            let config = config.clone();
            let changes = input.config.clone();
            let (_, refused) = blocking(move || config.check(changes)).await?;
            errors.extend(refused.into_iter().map(|error| SaveFieldError {
                kind: Some(error.kind),
                id: Some(error.id),
                field: error.field,
                message: error.message,
            }));
        }
        for (name, value) in &input.secrets {
            // The wording secret_remove refuses it with.
            let message = match own.iter().find(|(own, _)| own == name) {
                Some((_, by)) => format!("Secret {name} is used by {by}"),
                None if value.is_empty() => "a Secret's value is empty".to_owned(),
                None => continue,
            };
            errors.push(SaveFieldError {
                kind: None,
                id: None,
                field: name.to_string(),
                message,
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
        // First, so the Config naming them loads with them. #817: a save refused below keeps them.
        let has_secrets = !input.secrets.is_empty();
        for (name, value) in input.secrets {
            config.set_secret(name, value, &context.caller).await?;
        }
        let saved = config
            .save(
                input.config,
                prepared.map(|prepared| (Arc::clone(settings), prepared)),
                &context.caller,
            )
            .await?;
        if has_secrets {
            let config = config.clone();
            blocking(move || config.refresh()).await?;
        }
        Ok(SettingsSaveOutput {
            errors,
            settings: saved.settings,
            restarting: settings.restarting(),
            config: saved.config,
        })
    }
}
