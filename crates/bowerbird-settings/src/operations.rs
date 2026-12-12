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
