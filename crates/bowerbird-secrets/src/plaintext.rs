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

    /// A value as it is entered: line breaks and trailing spaces are dropped, since a copy
    /// brings them and no key or password holds one. Any other control character is refused.
    pub fn entered(value: String) -> Result<Self, NotOneLine> {
        let mut value = Zeroizing::new(value);
        value.retain(|c| !matches!(c, '\n' | '\r'));
        let kept = value.trim_end().len();
        value.truncate(kept);
        if value.contains(char::is_control) {
            return Err(NotOneLine);
        }
        Ok(Self(value))
    }

    /// A password a person chose, kept to the last character: what one types is what was hashed.
    pub fn exact(value: String) -> Self {
        Self(Zeroizing::new(value))
    }

    /// The only way to the value. `secrets_are_exposed_only_where_listed` counts the calls.
    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// An entered value holds a control character.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a secret holds no control characters")]
pub struct NotOneLine;

impl fmt::Debug for Plaintext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Plaintext(..)")
    }
}

/// Only as an operation's input.
impl<'de> Deserialize<'de> for Plaintext {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // serde's own error would quote a value sent as a number.
        let value = String::deserialize(deserializer)
            .map_err(|_| D::Error::custom("a secret's value is a string"))?;
        Self::entered(value).map_err(D::Error::custom)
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
    use serde::de::IntoDeserializer as _;
    use serde::de::value::{self, StrDeserializer};

    use super::*;

    #[test]
    fn never_shows_the_value() {
        let value = Plaintext::new("hunter2\r\n".to_owned());
        assert_eq!(value.expose(), "hunter2");
        assert_eq!(format!("{value:?}"), "Plaintext(..)");
    }

    #[test]
    fn an_entered_value_loses_line_breaks_and_trailing_spaces_only() {
        for (entered, kept) in [
            ("key", Some("key")),
            ("key \r\n", Some("key")),
            ("key\n  \n", Some("key")),
            ("first half\r\nsecond", Some("first halfsecond")),
            (" pass word", Some(" pass word")),
            ("\n", Some("")),
            ("key\0", None),
            ("a\tb", None),
            ("\u{1b}key", None),
        ] {
            let text: StrDeserializer<'_, value::Error> = entered.into_deserializer();
            let value = Plaintext::deserialize(text);
            assert_eq!(
                value.as_ref().ok().map(Plaintext::expose),
                kept,
                "{entered:?}"
            );
            if let Err(error) = value {
                assert!(!error.to_string().contains("key"), "{error}");
            }
        }
    }
}
