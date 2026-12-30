//! Settings: `settings.yaml` in the state folder, which `settings_save` rewrites, under
//! `BOWERBIRD_<SECTION>__<KEY>` environment variables, which win and pin their keys. Each
//! crate owns a [`SettingsSection`] and claims it with [`Settings::section`].

pub mod config;
mod deserialize_error;
mod field;
mod older_names;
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
pub use older_names::OlderNames;
pub use operations::{SettingsGet, register};
pub use saved::{
    NO_SUCH_SETTING, Prepared, SaveError, SavedSettings, SettingsView, keys_before_load,
    remove_keys_before_load, rename_section_before_load, rewrite_before_load,
    rewrite_section_before_load, seconds_until,
};
pub use settings::{
    Effective, Live, Need, Origin, SETTINGS_FILE, Settings, SettingsError, SettingsSection,
};
