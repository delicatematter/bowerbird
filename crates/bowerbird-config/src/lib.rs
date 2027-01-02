//! What a person or an agent configures. `config` holds the YAML files of items; beside it is
//! `settings.yaml`, which `settings_save` rewrites. Each crate
//! owns a [`SettingsSection`] and claims it with [`Settings::section`].

pub mod config;
mod deserialize_error;
mod field;
mod operations;
mod saved;
mod settings;
#[cfg(any(test, feature = "testing"))]
pub mod testing;

pub use deserialize_error::message_without_value;
pub use field::{
    Field, Shape, UnknownKey, drop_secret_values, drop_unknown, fields_of, item_errors,
    take_own_secrets,
};
pub use operations::{SettingsGet, register};
pub use saved::{NO_SUCH_SETTING, Prepared, SaveError, SavedSettings, SettingsView, seconds_until};
pub use settings::{
    Effective, Live, Need, SETTINGS_FILE, Settings, SettingsError, SettingsSection,
};
