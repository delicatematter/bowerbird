use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_core::{
    CallContext, ErrorKind, NoInput, Operation, OperationError, Registry, RegistryError,
};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::saved::{SaveError, SavedSettings, SettingsView};
use crate::{Effective, Origin};

/// Register last: `saved` holds what [`crate::Settings::finish`] gave, after every crate
/// claimed its section. `settings_save` is `bowerbird-config`'s: one save covers both.
pub fn register(registry: &mut Registry, saved: &Arc<SavedSettings>) -> Result<(), RegistryError> {
    let effective = Arc::new(saved.running().clone());
    registry
        .register(SettingsSchema(Arc::clone(&effective)))?
        .register(SettingsEffective(effective))?
        .register(SettingsGet(Arc::clone(saved)))?;
    Ok(())
}

impl From<SaveError> for OperationError {
    fn from(error: SaveError) -> Self {
        match error {
            SaveError::Conflict => Self::new(ErrorKind::Conflict, error.to_string())
                .with_hint("read settings_get again and save once more"),
            SaveError::NoFile | SaveError::Io { .. } => {
                Self::new(ErrorKind::Unavailable, error.to_string())
                    .with_hint("check that paths.data_dir exists and is writable")
            }
            SaveError::Serialize(_) | SaveError::Poisoned => {
                Self::new(ErrorKind::Internal, error.to_string())
            }
        }
    }
}

pub struct SettingsGet(pub Arc<SavedSettings>);

impl Operation for SettingsGet {
    const NAME: &'static str = "settings_get";
    const DESCRIPTION: &'static str = "Every setting as a Field (its YAML key, shape, default, choices or range, and whether it is locked or waits for a restart), with the values the next start reads, where each came from, and the keys saved since this process started. Change them with settings_save.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = SettingsView;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<SettingsView, OperationError> {
        Ok(self.0.view()?)
    }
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
    const DESCRIPTION: &'static str = "The settings this process runs with, after file, saved settings, environment and flags, and where each value came from. settings_get shows what the next start reads.";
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

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use bowerbird_core::Caller;
    use serde::Deserialize;

    use super::*;
    use crate::{Secret, Settings, SettingsSection};

    #[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
    #[serde(default, deny_unknown_fields)]
    struct Radarr {
        url: String,
        api_key: Option<Secret>,
        token: Option<Secret>,
    }

    impl SettingsSection for Radarr {
        const KEY: &'static str = "radarr";
    }

    #[tokio::test]
    async fn a_secret_s_origin_is_where_its_reference_was_set() {
        // PATH is set wherever tests run, so the references resolve.
        let file = "radarr:\n  url: http://radarr\n  api_key:\n    env: PATH\n";
        let environment = [("BOWERBIRD_RADARR__TOKEN__ENV".to_owned(), "PATH".to_owned())];
        let mut settings =
            Settings::from_sources(Some((Path::new("s.yaml"), file)), environment, &[]).unwrap();
        settings.section::<Radarr>().unwrap();
        let operation = SettingsEffective(Arc::new(settings.finish().unwrap()));
        let context = CallContext {
            caller: Caller::Local,
        };
        let output = operation.call(context, NoInput {}).await.unwrap();
        let origins = output.origins;
        let file = Origin::File(PathBuf::from("s.yaml"));
        assert_eq!(origins.get("radarr.api_key"), Some(&file), "{origins:?}");
        let environment = Origin::Environment("BOWERBIRD_RADARR__TOKEN__ENV".to_owned());
        assert_eq!(
            origins.get("radarr.token"),
            Some(&environment),
            "{origins:?}"
        );
        assert!(!origins.contains_key("radarr.api_key.env"), "{origins:?}");
        assert_eq!(output.settings["radarr"]["api_key"]["env"], "PATH");
    }
}
