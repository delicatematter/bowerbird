use std::sync::Arc;

use bowerbird_core::{
    CallContext, ErrorKind, NoInput, Operation, OperationError, Registry, RegistryError,
};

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
            SaveError::File(_) | SaveError::BothSections { .. } => {
                Self::new(ErrorKind::Unavailable, error.to_string())
                    .with_hint("fix settings.yaml in the state folder")
            }
            SaveError::Io { .. } => Self::new(ErrorKind::Unavailable, error.to_string())
                .with_hint("check that the state folder exists and is writable"),
            SaveError::Serialize(_) | SaveError::Poisoned => {
                Self::new(ErrorKind::Internal, error.to_string())
            }
        }
    }
}

pub struct SettingsGet(pub Arc<SavedSettings>);

impl Operation for SettingsGet {
    const NAME: &'static str = "settings_get";
    const DESCRIPTION: &'static str = "Every setting: `fields` (each key's YAML path, shape, default, choices or range, description, `pinned` with why when no save may change it, as for a key an environment variable sets, and `restarts` with why when a save that changes it restarts `serve`), `values` as the next start reads them, `origins` (where each value that is not a default came from: settings.yaml or an environment variable), and whether `serve` is restarting to apply a save. Change one with settings_save `values`, or return it to its default with `reset`.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = SettingsView;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<SettingsView, OperationError> {
        Ok(self.0.view()?)
    }
}
