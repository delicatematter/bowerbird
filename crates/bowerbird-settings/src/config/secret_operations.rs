use std::collections::BTreeMap;
use std::sync::Arc;

use crate::SavedSettings;
use bowerbird_core::{CallContext, ErrorKind, NoInput, Operation, OperationError, ToolClass};
use bowerbird_secrets::{LastUse, SecretName, SecretUse};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::items::{Config, ConfigError};
use crate::config::secret_fields::secret_fields;

/// Who uses which Secret: Config items, settings, and Bowerbird's own.
#[derive(Clone)]
pub(crate) struct Uses {
    pub(crate) config: Config,
    pub(crate) settings: Arc<SavedSettings>,
    pub(crate) own: Vec<(SecretName, &'static str)>,
    pub(crate) joints: Vec<crate::config::operations::JointCheck>,
    pub(crate) source: crate::config::SecretSource,
}

impl Uses {
    /// Every Secret named or set, with what names it. Blocks on file I/O.
    fn all(&self) -> Result<BTreeMap<SecretName, Vec<SecretUse>>, ConfigError> {
        let mut uses: BTreeMap<SecretName, Vec<SecretUse>> = BTreeMap::new();
        for name in self.config.secrets().names() {
            uses.entry(name).or_default();
        }
        // Unset, an own Secret is not missing: Bowerbird makes it when needed.
        let secrets = self.config.secrets();
        for (name, by) in self.own.iter().filter(|(name, _)| secrets.is_set(name)) {
            uses.entry(name.clone())
                .or_default()
                .push(SecretUse::part(by));
        }
        for found in self.config.item_secrets()? {
            uses.entry(found.name).or_default().push(SecretUse {
                field: Some(found.field),
                ..SecretUse::item(found.kind, found.id)
            });
        }
        let view = self.settings.view()?;
        let schema = Value::Object(self.settings.running().schema.clone());
        for (field, name) in secret_fields(&Value::Object(view.values), &schema) {
            uses.entry(name).or_default().push(SecretUse {
                by: "settings".to_owned(),
                id: None,
                field: Some(field),
            });
        }
        Ok(uses)
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SecretEntry {
    pub name: SecretName,
    /// Unset: a setting names it and it has no value.
    pub set: bool,
    pub used_by: Vec<SecretUse>,
    /// Its last read for use since start, and what read it. Absent: none since start.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_use: Option<LastUse>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SecretListOutput {
    pub secrets: Vec<SecretEntry>,
}

pub struct SecretList(pub(crate) Uses);

impl Operation for SecretList {
    const NAME: &'static str = "secret_list";
    const DESCRIPTION: &'static str = "Every secret set, or named by a setting or config item, \
        never its value: whether it is set, what uses it, and its last use since start. \
        settings_save's `secrets` sets one.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = SecretListOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<SecretListOutput, OperationError> {
        let uses = self.0.clone();
        let all = bowerbird_core::blocking(move || uses.all()).await??;
        let secrets = self.0.config.secrets();
        Ok(SecretListOutput {
            secrets: all
                .into_iter()
                .map(|(name, used_by)| SecretEntry {
                    set: secrets.is_set(&name),
                    last_use: secrets.last_use(&name),
                    name,
                    used_by,
                })
                .collect(),
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SecretRemoveInput {
    /// As secret_list names it.
    pub name: SecretName,
}

pub struct SecretRemove(pub(crate) Uses);

impl Operation for SecretRemove {
    const NAME: &'static str = "secret_remove";
    const DESCRIPTION: &'static str = "Delete a secret. Refused while anything uses it; \
        secret_list says what.";
    const CLASS: ToolClass = ToolClass::Settings;
    const DESTRUCTIVE: bool = true;
    type Input = SecretRemoveInput;
    type Output = ();

    async fn call(
        &self,
        context: CallContext,
        input: SecretRemoveInput,
    ) -> Result<(), OperationError> {
        let uses = self.0.clone();
        let all = bowerbird_core::blocking(move || uses.all()).await??;
        if let Some(users) = all.get(&input.name).filter(|users| !users.is_empty()) {
            // Bowerbird's own use has no field to rename, so no hint.
            let named_in_field = users.iter().any(|user| user.field.is_some());
            let users: Vec<String> = users.iter().map(ToString::to_string).collect();
            let mut error = OperationError::new(
                ErrorKind::Conflict,
                format!("Secret {} is used by {}", input.name, users.join(", ")),
            );
            if named_in_field {
                error = error.with_hint("name another secret there, or remove the field, first");
            }
            return Err(error);
        }
        self.0
            .config
            .remove_secret(input.name, &context.caller)
            .await?;
        let config = self.0.config.clone();
        Ok(bowerbird_core::blocking(move || config.refresh()).await??)
    }
}
