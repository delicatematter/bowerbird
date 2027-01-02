use std::sync::Arc;

use bowerbird_core::{CallContext, ErrorKind, Operation, OperationError, Registry, RegistryError};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::saved::{SaveError, SavedSettings, SettingsView};

/// Register last: `saved` holds what [`crate::Settings::finish`] gave, after every crate
/// claimed its section. `settings_save` is `bowerbird_settings::config`'s: one save covers both.
pub fn register(registry: &mut Registry, saved: &Arc<SavedSettings>) -> Result<(), RegistryError> {
    registry.register(SettingsGet(Arc::clone(saved)))?;
    Ok(())
}

impl From<SaveError> for OperationError {
    fn from(error: SaveError) -> Self {
        match error {
            SaveError::Conflict => Self::new(ErrorKind::Conflict, error.to_string())
                .with_hint("read settings_get again and save once more"),
            SaveError::Settings(_) => Self::new(ErrorKind::Unavailable, error.to_string())
                .with_hint("check settings.yaml, and that the config folder can be written"),
            SaveError::Poisoned => Self::new(ErrorKind::Internal, error.to_string()),
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SettingsGetInput {
    /// The first word of its keys, such as `downloads`. Omit for every section.
    #[serde(default)]
    pub section: Option<String>,
}

pub struct SettingsGet(pub Arc<SavedSettings>);

impl Operation for SettingsGet {
    const NAME: &'static str = "settings_get";
    const AS_WRITTEN: bool = true;
    const DESCRIPTION: &'static str = "The settings of one `section`, or every one, which is \
        long: `fields` (each key's YAML path, shape, \
        default, choices or range, description, and `restarts` with why a save that changes \
        it restarts `serve`), `values` as the next start reads them, and whether `serve` is \
        restarting to apply a save. Change one with settings_save.";
    const READ_ONLY: bool = true;
    type Input = SettingsGetInput;
    type Output = SettingsView;

    async fn call(
        &self,
        _: CallContext,
        input: SettingsGetInput,
    ) -> Result<SettingsView, OperationError> {
        let view = self.0.view()?;
        match input.section {
            Some(section) => of_section(view, &section),
            None => Ok(view),
        }
    }
}

fn of_section(mut view: SettingsView, section: &str) -> Result<SettingsView, OperationError> {
    if !view.fields.iter().any(|field| field.key == section) {
        let known: Vec<&str> = view.fields.iter().map(|field| field.key.as_str()).collect();
        return Err(OperationError::new(
            ErrorKind::NotFound,
            format!(
                "no section `{section}`; the sections are {}",
                known.join(", ")
            ),
        ));
    }
    view.fields.retain(|field| field.key == section);
    view.values.retain(|key, _| key == section);
    Ok(view)
}
