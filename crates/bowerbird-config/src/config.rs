//! Config: the declarative files agents manage, one YAML file per [`ConfigKind`] with its items
//! by id, and one of the settings. A crate owns its kind; the binary claims it with
//! [`Config::kind`] and gets a receiver that sees every save. A release brings its changes to a
//! file as its [`ConfigPatch`]es.
//!
//! [`ConfigPatch`]: bowerbird_core::config_patch::ConfigPatch
//! [`ConfigKind`]: bowerbird_core::ConfigKind

mod file;
mod given_secret;
mod items;
pub(crate) mod merge;
mod operations;
mod schema_walk;
mod secret_address;
mod secret_fields;
mod secret_operations;
mod upgrade;

pub(crate) use file::SETTINGS;
pub use file::{
    ConfigFiles, Content, Differing, FileError, FileProblem, KindFile, REQUIRED, Upgrade,
};
pub use given_secret::{
    GivenSecret, InProwlarr, NO_KEY_THERE, SecretSource, SiteKeys, no_source, read_given,
};
pub use items::{
    Change, Config, ConfigError, FailedItem, Item, ItemError, ItemSecret, KindItems, KindReceiver,
    Saved, Written,
};
pub use operations::{
    ClientTest, ItemNote, Joint, JointCheck, JointSave, LikelyReplacement, ReplacementFile,
    SaveFieldError, SaveNote, register, register_save,
};
pub use secret_operations::{SecretEntry, SecretListOutput};
pub use upgrade::{Conflict, Items};
