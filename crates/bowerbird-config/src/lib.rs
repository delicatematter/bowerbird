//! Config: the declarative files agents manage, one folder per [`ConfigKind`], one YAML
//! file per item, changed through plan and apply. A crate owns its kind; the binary
//! claims it with [`Config::kind`] and gets a receiver that sees every apply.
//!
//! [`ConfigKind`]: bowerbird_core::ConfigKind

mod config;
mod config_settings;
mod diff;
mod operations;
mod text_diff;

pub use config::{
    Applied, Change, Config, ConfigError, Item, ItemError, KindItems, KindReceiver, Plan,
    PlannedChange, Saved,
};
pub use config_settings::ConfigSettings;
pub use diff::FieldDiff;
pub use operations::{register, register_save};
