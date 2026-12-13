use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use bowerbird_core::id::ConfigItemId;
use bowerbird_core::{CallContext, ErrorKind, NoInput, Operation, OperationError};
use bowerbird_secrets::{Plaintext, SecretName};
use bowerbird_settings::SavedSettings;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::{Config, ConfigError};
use crate::operations::blocking;
use crate::secret_fields::secret_fields;

/// What names a Secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct SecretUse {
    /// A Config kind (`indexer`), `settings`, or what Bowerbird keeps itself (`session`).
    pub by: String,
    /// The Config item.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<ConfigItemId>,
    /// The item's dotted field, or the setting's key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
}

impl fmt::Display for SecretUse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.by)?;
        for part in [
            self.id.as_ref().map(ConfigItemId::as_str),
            self.field.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            write!(f, " {part}")?;
        }
        Ok(())
    }
}

/// Who uses which Secret: Config items, settings, and Bowerbird's own.
#[derive(Clone)]
pub(crate) struct Uses {
    pub(crate) config: Config,
    pub(crate) settings: Arc<SavedSettings>,
    pub(crate) own: Vec<(SecretName, &'static str)>,
}

impl Uses {
    /// Every Secret named or set, with what names it. Blocks on file I/O.
    fn all(&self) -> Result<BTreeMap<SecretName, Vec<SecretUse>>, ConfigError> {
        let mut uses: BTreeMap<SecretName, Vec<SecretUse>> = BTreeMap::new();
        for name in self.config.secrets().names() {
            uses.entry(name).or_default();
        }
        for (name, by) in &self.own {
            uses.entry(name.clone()).or_default().push(SecretUse {
                by: (*by).to_owned(),
                id: None,
                field: None,
            });
        }
        for found in self.config.item_secrets()? {
            uses.entry(found.name).or_default().push(SecretUse {
                by: found.kind.to_owned(),
                id: Some(found.id),
                field: Some(found.field),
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

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SecretSetInput {
    /// Lower case letters, digits, `.`, `_` and `-`, e.g. `indexer.one.access.api_key`.
    pub name: SecretName,
    /// Trailing line endings are dropped. Never shown again.
    pub value: Plaintext,
}

pub struct SecretSet(pub(crate) Uses);

impl Operation for SecretSet {
    const NAME: &'static str = "secret_set";
    const DESCRIPTION: &'static str = "Set a Secret: its value is encrypted to the key into <name>.age in the secrets folder and is in force at once. Nothing reads a value back. Config and settings name a Secret by its name. Refused for a Secret Bowerbird keeps itself.";
    type Input = SecretSetInput;
    type Output = ();

    async fn call(
        &self,
        context: CallContext,
        input: SecretSetInput,
    ) -> Result<(), OperationError> {
        if input.value.is_empty() {
            return Err(
                OperationError::new(ErrorKind::InvalidInput, "a Secret's value is empty")
                    .with_hint("secret_remove removes a Secret"),
            );
        }
        if let Some((_, by)) = self.0.own.iter().find(|(name, _)| *name == input.name) {
            return Err(OperationError::new(
                ErrorKind::Conflict,
                format!("Secret {} is used by {by}", input.name),
            ));
        }
        self.0
            .config
            .set_secret(input.name, input.value, &context.caller)
            .await?;
        let config = self.0.config.clone();
        blocking(move || config.refresh()).await
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SecretEntry {
    pub name: SecretName,
    /// Unset: something names it and it has no value.
    pub set: bool,
    pub used_by: Vec<SecretUse>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SecretListOutput {
    /// The key's public half: `age -r <recipient>` encrypts a Secret offline.
    pub recipient: String,
    pub secrets: Vec<SecretEntry>,
}

pub struct SecretList(pub(crate) Uses);

impl Operation for SecretList {
    const NAME: &'static str = "secret_list";
    const DESCRIPTION: &'static str = "Every Secret set or named, whether it is set, and what uses each: Config items by kind, id and field, settings by key. Never a value. Also the key's recipient, for encrypting a Secret offline with age.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = SecretListOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<SecretListOutput, OperationError> {
        let uses = self.0.clone();
        let all = blocking(move || uses.all()).await?;
        let secrets = self.0.config.secrets();
        Ok(SecretListOutput {
            recipient: secrets.recipient(),
            secrets: all
                .into_iter()
                .map(|(name, used_by)| SecretEntry {
                    set: secrets.is_set(&name),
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
    /// Refused while anything names it.
    pub name: SecretName,
}

pub struct SecretRemove(pub(crate) Uses);

impl Operation for SecretRemove {
    const NAME: &'static str = "secret_remove";
    const DESCRIPTION: &'static str =
        "Delete a Secret's file and value. Refused while anything uses it; secret_list says what.";
    type Input = SecretRemoveInput;
    type Output = ();

    async fn call(
        &self,
        context: CallContext,
        input: SecretRemoveInput,
    ) -> Result<(), OperationError> {
        let uses = self.0.clone();
        let all = blocking(move || uses.all()).await?;
        if let Some(users) = all.get(&input.name).filter(|users| !users.is_empty()) {
            // Bowerbird's own use has no field to rename, so no hint.
            let named_in_field = users.iter().any(|user| user.field.is_some());
            let users: Vec<String> = users.iter().map(ToString::to_string).collect();
            let mut error = OperationError::new(
                ErrorKind::Conflict,
                format!("Secret {} is used by {}", input.name, users.join(", ")),
            );
            if named_in_field {
                error = error.with_hint("name another Secret there, or remove the field, first");
            }
            return Err(error);
        }
        self.0
            .config
            .remove_secret(input.name, &context.caller)
            .await?;
        let config = self.0.config.clone();
        blocking(move || config.refresh()).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_use_reads_as_what_and_where() {
        let item = SecretUse {
            by: "indexer".to_owned(),
            id: Some(ConfigItemId::try_new("one").unwrap()),
            field: Some("access.api_key".to_owned()),
        };
        assert_eq!(item.to_string(), "indexer one access.api_key");
        let own = SecretUse {
            by: "session".to_owned(),
            id: None,
            field: None,
        };
        assert_eq!(own.to_string(), "session");
    }
}
