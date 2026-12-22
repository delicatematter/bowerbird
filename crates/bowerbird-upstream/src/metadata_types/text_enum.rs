//! Enums stored and sent as one snake_case word. The macro keeps serde, `as_str` and
//! `FromStr` on the same spelling, so a column can never hold a word JSON would not.

/// A stored word that names no variant: the database or the caller holds something this
/// binary does not know.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown {what} {value:?}; {}", hint(*.instead, .words))]
pub struct UnknownVariant {
    pub what: &'static str,
    pub value: String,
    /// The word meant, when `value` is one callers are known to say instead.
    pub instead: Option<&'static str>,
    /// Every word there is.
    pub words: &'static [&'static str],
}

fn hint(instead: Option<&str>, words: &[&str]) -> String {
    match instead {
        Some(word) => format!("the word here is {word:?}"),
        None => format!("one of {}", words.join(", ")),
    }
}

/// A stored word of `T`: one this build knows, or a retired one an older build wrote, kept
/// as its raw text (#2682). For a word that leaves `T` while rows still hold it; never an
/// input. Its schema is `T`'s: new records never hold a retired word.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Word<T> {
    Known(T),
    Retired(String),
}

impl<T> From<T> for Word<T> {
    fn from(word: T) -> Self {
        Self::Known(word)
    }
}

impl<T: PartialEq> PartialEq<T> for Word<T> {
    fn eq(&self, other: &T) -> bool {
        matches!(self, Self::Known(word) if word == other)
    }
}

impl<T: std::fmt::Display> std::fmt::Display for Word<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Known(word) => word.fmt(f),
            Self::Retired(raw) => f.write_str(raw),
        }
    }
}

impl<T: serde::Serialize> serde::Serialize for Word<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Known(word) => word.serialize(serializer),
            Self::Retired(raw) => serializer.serialize_str(raw),
        }
    }
}

impl<'de, T: std::str::FromStr> serde::Deserialize<'de> for Word<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = <String as serde::Deserialize>::deserialize(deserializer)?;
        Ok(text.parse().map_or(Self::Retired(text), Self::Known))
    }
}

#[cfg(feature = "schemars")]
impl<T: schemars::JsonSchema> schemars::JsonSchema for Word<T> {
    fn inline_schema() -> bool {
        T::inline_schema()
    }

    fn schema_name() -> std::borrow::Cow<'static, str> {
        T::schema_name()
    }

    fn schema_id() -> std::borrow::Cow<'static, str> {
        T::schema_id()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        T::json_schema(generator)
    }
}

/// The one way to write such an enum, in any crate. The calling crate depends on `serde`,
/// and on `schemars` when this crate's `schemars` feature is on; extra derives
/// (`PartialOrd`) go in the attributes. `(not "word")` after a variant names a word callers
/// say for it: refused, with an error naming the right one. `(was "word", …)` names the words
/// a stored record may still hold for it: read as the variant, never written.
#[macro_export]
macro_rules! text_enum {
    (
        $(#[$meta:meta])*
        pub enum $name:ident ($what:literal) {
            $($(#[$variant_meta:meta])* $variant:ident = $text:literal $((not $wrong:literal))? $((was $($old:literal),+))?),+ $(,)?
        }
    ) => {
        $crate::__json_schema! {
            $(#[$meta])*
            #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
            pub enum $name {
                $($(#[$variant_meta])* #[serde(rename = $text)] $variant,)+
            }
        }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text,)+
                }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl std::str::FromStr for $name {
            type Err = $crate::metadata_types::UnknownVariant;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                let unknown = |instead| $crate::metadata_types::UnknownVariant {
                    what: $what,
                    value: text.to_owned(),
                    instead,
                    words: &[$($text),+],
                };
                match text {
                    $($text => Ok(Self::$variant),)+
                    $($($wrong => Err(unknown(Some($text))),)?)+
                    $($($($old => Ok(Self::$variant),)+)?)+
                    _ => Err(unknown(None)),
                }
            }
        }

        // Through `FromStr`, so a refused word's error names the right one.
        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let text = <String as serde::Deserialize>::deserialize(deserializer)?;
                text.parse().map_err(serde::de::Error::custom)
            }
        }
    };
}

// A `cfg` inside `text_enum!` would read the calling crate's features, so the choice is
// made here, where the feature is this crate's.
#[cfg(feature = "schemars")]
#[doc(hidden)]
#[macro_export]
macro_rules! __json_schema {
    ($item:item) => {
        #[derive(schemars::JsonSchema)]
        $item
    };
}

#[cfg(not(feature = "schemars"))]
#[doc(hidden)]
#[macro_export]
macro_rules! __json_schema {
    ($item:item) => {
        $item
    };
}
