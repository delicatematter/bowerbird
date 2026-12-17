use std::fmt;
use std::sync::Arc;

/// A key, PIN or token. `Debug` never shows it.
#[derive(Clone, PartialEq, Eq)]
pub struct Plaintext(Arc<str>);

impl Plaintext {
    pub fn new(value: &str) -> Self {
        Self(Arc::from(value))
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Plaintext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Plaintext(..)")
    }
}
