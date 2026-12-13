//! The one paging input and output every list operation shares. Inputs carry `offset` and
//! `limit` as two fields, not a flattened struct: serde cannot flatten into an input that
//! denies unknown fields.

use std::borrow::Cow;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};

const DEFAULT_LIMIT: u32 = 100;
const MAX_LIMIT: u32 = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub struct Limit(u32);

impl Limit {
    /// The schema's description: how a test tells the shared `limit` from a copy.
    pub const DESCRIPTION: &'static str = "At most this many, 1 to 500. Default 100.";

    pub fn get(self) -> u32 {
        self.0
    }
}

impl Default for Limit {
    fn default() -> Self {
        Self(DEFAULT_LIMIT)
    }
}

impl TryFrom<u32> for Limit {
    type Error = String;

    fn try_from(limit: u32) -> Result<Self, String> {
        if (1..=MAX_LIMIT).contains(&limit) {
            Ok(Self(limit))
        } else {
            Err(format!("limit must be 1 to {MAX_LIMIT}"))
        }
    }
}

impl From<Limit> for u32 {
    fn from(limit: Limit) -> Self {
        limit.0
    }
}

impl JsonSchema for Limit {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "Limit".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "integer",
            "minimum": 1,
            "maximum": MAX_LIMIT,
            "description": Self::DESCRIPTION,
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Offset(u32);

impl Offset {
    pub fn new(offset: u32) -> Self {
        Self(offset)
    }

    pub fn get(self) -> u32 {
        self.0
    }
}

impl JsonSchema for Offset {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "Offset".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "integer",
            "minimum": 0,
            "description": "Skip this many. A page's `next_offset` reads the next.",
        })
    }
}

/// One page of a list. Flatten it into an operation's output.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Page<T> {
    pub items: Vec<T>,
    /// Across every page.
    pub total: u32,
    /// The `offset` of the next page; null on the last.
    pub next_offset: Option<u32>,
}

impl<T> Page<T> {
    pub fn new(items: Vec<T>, total: u32, offset: Offset) -> Self {
        let read = u32::try_from(items.len()).map_or(u32::MAX, |n| offset.0.saturating_add(n));
        // An empty page short of `total` (a row deleted between count and read) ends the
        // list rather than answering the same offset forever.
        let next_offset = (!items.is_empty() && read < total).then_some(read);
        Self {
            items,
            total,
            next_offset,
        }
    }

    /// The page `offset` and `limit` pick out of a whole list held in memory.
    pub fn of(all: Vec<T>, offset: Offset, limit: Limit) -> Self {
        let total = u32::try_from(all.len()).unwrap_or(u32::MAX);
        let items: Vec<T> = all
            .into_iter()
            .skip(offset.0 as usize)
            .take(limit.0 as usize)
            .collect();
        Self::new(items, total, offset)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn limit_is_one_to_five_hundred() {
        assert!(serde_json::from_value::<Limit>(json!(0)).is_err());
        assert!(serde_json::from_value::<Limit>(json!(501)).is_err());
        assert_eq!(
            serde_json::from_value::<Limit>(json!(500)).unwrap().get(),
            500
        );
        assert_eq!(Limit::default().get(), 100);
    }

    #[test]
    fn next_offset_is_null_on_the_last_page() {
        let limit = Limit::try_from(2).unwrap();
        let first = Page::of(vec![1, 2, 3], Offset::default(), limit);
        assert_eq!(
            (first.items, first.total, first.next_offset),
            (vec![1, 2], 3, Some(2))
        );
        let last = Page::of(vec![1, 2, 3], Offset(2), limit);
        assert_eq!((last.items, last.next_offset), (vec![3], None));
        assert_eq!(Page::of(vec![1], Offset(5), limit).next_offset, None);
        assert_eq!(Page::<u8>::new(vec![], 3, Offset(1)).next_offset, None);
    }
}
