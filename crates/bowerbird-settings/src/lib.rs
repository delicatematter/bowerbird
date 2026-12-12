//! Settings: `settings.yaml`, then the saved settings, then `BOWERBIRD_<SECTION>__<KEY>`
//! environment variables, then `--set section.key=value` flags; later sources win. Each
//! crate owns a [`SettingsSection`] and claims it with [`Settings::section`].

mod field;
mod operations;
mod paths_settings;
mod saved;
mod secret;
mod settings;

pub use field::{Field, Shape, fields_of};
pub use operations::{SettingsGet, register};
pub use paths_settings::PathsSettings;
pub use saved::{Prepared, SaveError, SavedSettings, SettingsCheck, SettingsView};
pub use secret::{SECRET_VALUE_REFUSED, Secret, SecretRef};
pub use settings::{
    DEFAULT_FILE, Effective, Origin, SAVED_FILE, Settings, SettingsError, SettingsSection,
};
