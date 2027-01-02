//! What a string in an answer is, where its name does not say: a field names one of these in
//! `#[schemars(with = "...")]` and keeps its Rust type. What an answer may hold is checked in
//! `crates/bowerbird/src/answers.rs`.

use std::borrow::Cow;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};

/// An error, or what another program said. A page shows it whole: in `ui/src/types.ts` it is
/// a type that TypeScript refuses to read, match or compare.
pub enum FreeText {}

/// A time as [`crate::date::timestamp`] writes it.
pub enum Timestamp {}

impl FreeText {
    /// The schema's `format`.
    pub const FORMAT: &str = "free-text";
}

impl Timestamp {
    /// The schema's `format`.
    pub const FORMAT: &str = "date-time";
}

impl JsonSchema for FreeText {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "FreeText".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({"type": "string", "format": Self::FORMAT})
    }
}

impl JsonSchema for Timestamp {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "Timestamp".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({"type": "string", "format": Self::FORMAT})
    }
}
