//! Argon2id with the crate's default (OWASP) parameters. Both calls cost tens of
//! milliseconds of CPU: run them on the blocking pool.

use std::sync::OnceLock;

use argon2::password_hash::{PasswordHasher as _, PasswordVerifier as _};
use argon2::{Argon2, PasswordHash};

pub const MIN_LENGTH: usize = 8;

pub fn hash(password: &str) -> Result<String, argon2::password_hash::Error> {
    Ok(Argon2::default()
        .hash_password(password.as_bytes())?
        .to_string())
}

/// `None` is an unknown user or one without a password. It still costs one hash, so a
/// wrong name takes as long as a wrong password and names cannot be probed by timing.
pub fn verify(password: &str, stored: Option<&str>) -> bool {
    static DECOY: OnceLock<String> = OnceLock::new();
    let (stored, known) = match stored {
        Some(stored) => (stored, true),
        None => (
            DECOY
                .get_or_init(|| hash("decoy").unwrap_or_default())
                .as_str(),
            false,
        ),
    };
    let matches = PasswordHash::new(stored).is_ok_and(|parsed| {
        Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok()
    });
    known && matches
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifies_only_the_right_password() {
        let stored = hash("correct horse").unwrap();
        assert!(verify("correct horse", Some(&stored)), "right password");
        assert!(!verify("wrong horse", Some(&stored)), "wrong password");
        assert!(!verify("decoy", None), "no stored hash never verifies");
    }
}
