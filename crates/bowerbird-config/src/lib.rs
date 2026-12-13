//! Config: the declarative files agents manage, one folder per [`ConfigKind`], one YAML
//! file per item, changed through plan and apply. A crate owns its kind; the binary
//! claims it with [`Config::kind`] and gets a receiver that sees every apply.
//!
//! [`ConfigKind`]: bowerbird_core::ConfigKind

mod config;
mod diff;
mod operations;
mod schema_walk;
mod secret_fields;
mod secret_operations;
mod text_diff;
mod unknown_fields;

pub use config::{
    Applied, Change, Config, ConfigError, Item, ItemError, ItemSecret, KindItems, KindReceiver,
    Plan, PlannedChange, Saved,
};
pub use diff::FieldDiff;
pub use operations::{register, register_save};
pub use secret_operations::{SecretEntry, SecretListOutput, SecretUse};
