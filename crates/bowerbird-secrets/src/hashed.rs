//! Argon2id with the crate's default (OWASP) parameters, the one place they live. Both
//! calls cost tens of milliseconds of CPU: run them on the blocking pool.

use argon2::password_hash::{PasswordHasher as _, PasswordVerifier as _};
use argon2::{Argon2, PasswordHash};

pub use argon2::password_hash::Error;

pub fn hash(value: &str) -> Result<String, Error> {
    Ok(Argon2::default()
        .hash_password(value.as_bytes())?
        .to_string())
}

/// False for a `stored` that is not an Argon2 hash.
pub fn verify(value: &str, stored: &str) -> bool {
    PasswordHash::new(stored).is_ok_and(|parsed| {
        Argon2::default()
            .verify_password(value.as_bytes(), &parsed)
            .is_ok()
    })
}
