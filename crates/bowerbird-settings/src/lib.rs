//! Settings: `settings.yaml`, then `BOWERBIRD_<SECTION>__<KEY>` environment variables,
//! then `--set section.key=value` flags; later sources win. Each crate owns a
//! [`SettingsSection`] and claims it with [`Settings::section`].

mod operations;
mod paths_settings;
mod secret;
mod settings;

pub use operations::register;
pub use paths_settings::PathsSettings;
pub use secret::{SECRET_VALUE_REFUSED, Secret, SecretRef};
pub use settings::{DEFAULT_FILE, Effective, Origin, Settings, SettingsError, SettingsSection};
