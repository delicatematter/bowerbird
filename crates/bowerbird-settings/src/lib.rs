//! Settings: `settings.yaml` in the state folder, then the saved settings, then `BOWERBIRD_<SECTION>__<KEY>`
//! environment variables, then `--set section.key=value` flags; later sources win. Each
//! crate owns a [`SettingsSection`] and claims it with [`Settings::section`].

mod field;
mod operations;
mod saved;
mod settings;

pub use field::{Field, Shape, drop_unknown, fields_of, item_errors};
pub use operations::{SettingsGet, register};
pub use saved::{Prepared, SaveError, SavedSettings, SettingsView};
pub use settings::{
    DEFAULT_FILE, Effective, Origin, SAVED_FILE, Settings, SettingsError, SettingsSection,
};
