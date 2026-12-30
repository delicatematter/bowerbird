//! Secrets: values sealed at rest with one AES-256-GCM-SIV key, plaintext only in memory. See
//! docs/architecture/secrets.md.

mod core_dumps;
pub mod hashed;
mod plaintext;
mod secret_name;
mod secret_use;
mod secrets;
#[cfg(any(test, feature = "testing"))]
pub mod testing;

pub use core_dumps::forbid_core_dumps;
pub use plaintext::{NotOneLine, Plaintext};
pub use secret_name::SecretName;
pub use secret_use::{LastUse, SecretUse};
pub use secrets::{KEY_FILE, NoKey, Secrets, SecretsError};
