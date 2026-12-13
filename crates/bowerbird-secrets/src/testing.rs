//! For other crates' tests: real Secrets, in a folder that goes with the returned guard.

use crate::{Plaintext, SecretName, Secrets};

#[allow(clippy::expect_used, reason = "test setup")]
pub fn secrets() -> (tempfile::TempDir, Secrets) {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let key = dir.path().join("key");
    let folder = dir.path().join("secrets");
    std::fs::create_dir(&key).expect("the key folder");
    std::fs::create_dir(&folder).expect("the secrets folder");
    let secrets = Secrets::open(&key, &folder).expect("a fresh key");
    (dir, secrets)
}

/// [`secrets`] holding each `(name, value)`.
#[allow(clippy::expect_used, reason = "test setup")]
pub fn secrets_with(values: &[(&str, &str)]) -> (tempfile::TempDir, Secrets) {
    let (dir, secrets) = secrets();
    for (name, value) in values {
        let name = SecretName::try_new(*name).expect("a valid name");
        secrets
            .get_or_create(&name, || Plaintext::new((*value).to_owned()))
            .expect("written");
    }
    (dir, secrets)
}
