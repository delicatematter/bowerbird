use std::borrow::Cow;
use std::fmt;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer};
use zeroize::Zeroizing;

/// A Secret's value, in memory only: wiped on drop, and no `Display`, `Serialize` or
/// `Debug` that shows it.
#[derive(Clone, PartialEq, Eq)]
pub struct Plaintext(Zeroizing<String>);

impl Plaintext {
    /// Trailing line endings are dropped: `echo`, an editor and `jq -R` add one, and no
    /// key or password ends in one.
    pub fn new(mut value: String) -> Self {
        let kept = value.trim_end_matches(['\n', '\r']).len();
        value.truncate(kept);
        Self(Zeroizing::new(value))
    }

    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for Plaintext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Plaintext(..)")
    }
}

/// Only as an operation's input.
impl<'de> Deserialize<'de> for Plaintext {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // serde's own error would quote a value sent as a number.
        String::deserialize(deserializer)
            .map(Self::new)
            .map_err(|_| D::Error::custom("a Secret's value is a string"))
    }
}

impl JsonSchema for Plaintext {
    fn schema_name() -> Cow<'static, str> {
        "Plaintext".into()
    }

    /// Inline, so `writeOnly` sits on the field.
    fn inline_schema() -> bool {
        true
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({"type": "string", "writeOnly": true})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_shows_the_value() {
        let value = Plaintext::new("hunter2\r\n".to_owned());
        assert_eq!(value.expose(), "hunter2");
        assert_eq!(format!("{value:?}"), "Plaintext(..)");
    }
}
