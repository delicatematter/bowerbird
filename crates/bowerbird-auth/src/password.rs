//! A User's password, hashed by `bowerbird_secrets::hashed`. Both calls cost tens of
//! milliseconds of CPU: run them on the blocking pool.

use std::sync::OnceLock;

pub use bowerbird_secrets::hashed::hash;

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
    let matches = bowerbird_secrets::hashed::verify(password, stored);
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
