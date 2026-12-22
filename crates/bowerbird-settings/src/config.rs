//! Config: the declarative files agents manage, one folder per [`ConfigKind`], one YAML
//! file per item, written only by `settings_save`. A crate owns its kind; the binary
//! claims it with [`Config::kind`] and gets a receiver that sees every save.
//!
//! [`ConfigKind`]: bowerbird_core::ConfigKind

mod items;
mod merge;
mod operations;
mod schema_walk;
mod secret_address;
mod secret_fields;
mod secret_operations;

pub use items::{
    Change, Config, ConfigError, Item, ItemError, ItemSecret, KindItems, KindReceiver, Saved,
    Written, move_before_load, rewrite_before_load, rewrite_each_before_load,
};
pub use operations::{
    ItemNote, Joint, JointCheck, JointSave, LikelyReplacement, ReplacementFile, SaveFieldError,
    SaveNote, register, register_save,
};
pub use secret_operations::{SecretEntry, SecretListOutput};
