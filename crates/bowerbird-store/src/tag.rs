//! A Title's Tags: the Classifier's, and what people added or removed.

use std::collections::BTreeSet;

use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::{TitleFacts, TitleMetadata};
use bowerbird_core::tag::classify;
use bowerbird_core::{Kind, Tag, TagOrigin, UnknownVariant};
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::Serialize;

use crate::store::StoreError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct TitleTag {
    pub tag: Tag,
    pub origin: TagOrigin,
}

/// Replaces the Classifier's Tags from the metadata, at match and refresh.
pub fn classify_title(
    connection: &Connection,
    title_id: &TitleId,
    metadata: &TitleMetadata,
) -> Result<(), StoreError> {
    let tags = classify(metadata.kind, metadata.year, &metadata.facts);
    replace_classified(connection, title_id, &tags)
}

/// What the Classifier can say from Kind and year alone: a Title first known from a Want
/// or a scan, before any metadata.
pub fn classify_bare(
    connection: &Connection,
    title_id: &TitleId,
    kind: Kind,
    year: Option<u16>,
) -> Result<(), StoreError> {
    let tags = classify(kind, year, &TitleFacts::default());
    replace_classified(connection, title_id, &tags)
}

/// `INSERT OR IGNORE` leaves an added or removed row as it is.
fn replace_classified(
    connection: &Connection,
    title_id: &TitleId,
    tags: &BTreeSet<Tag>,
) -> Result<(), StoreError> {
    connection.execute(
        "DELETE FROM title_tag WHERE title_id = ?1 AND origin = ?2",
        (title_id, TagOrigin::Classifier.as_str()),
    )?;
    let mut insert = connection
        .prepare("INSERT OR IGNORE INTO title_tag (title_id, tag, origin) VALUES (?1, ?2, ?3)")?;
    for tag in tags {
        insert.execute((title_id, tag.as_str(), TagOrigin::Classifier.as_str()))?;
    }
    Ok(())
}

/// Every row, removed ones too, by Tag.
pub fn list(connection: &Connection, title_id: &TitleId) -> Result<Vec<TitleTag>, StoreError> {
    exists(connection, title_id)?;
    let mut statement =
        connection.prepare("SELECT tag, origin FROM title_tag WHERE title_id = ?1 ORDER BY tag")?;
    let rows = statement.query_map([title_id], |row| {
        let tag: String = row.get(0)?;
        let origin: String = row.get(1)?;
        let bad = |index, error: String| {
            rusqlite::Error::FromSqlConversionFailure(index, Type::Text, error.into())
        };
        Ok(TitleTag {
            tag: Tag::new(&tag).ok_or_else(|| bad(0, format!("{tag:?} is no Tag")))?,
            origin: origin
                .parse()
                .map_err(|e: UnknownVariant| bad(1, e.to_string()))?,
        })
    })?;
    let tags = rows.collect::<Result<Vec<_>, _>>()?;
    Ok(tags)
}

/// Sets the Tag's origin to `added` or `removed`, whatever it was: a person's word outlasts
/// every refresh. True when that changed whether the Title shows the Tag, so a Classifier
/// Tag added again, or one it never had removed, is no change.
pub fn set(
    connection: &Connection,
    title_id: &TitleId,
    tag: &Tag,
    origin: TagOrigin,
) -> Result<bool, StoreError> {
    exists(connection, title_id)?;
    let visible = |origin: Option<&str>| origin.is_some_and(|o| o != TagOrigin::Removed.as_str());
    let before: Option<String> = connection
        .query_row(
            "SELECT origin FROM title_tag WHERE title_id = ?1 AND tag = ?2",
            (title_id, tag.as_str()),
            |row| row.get(0),
        )
        .optional()?;
    connection.execute(
        "INSERT INTO title_tag (title_id, tag, origin) VALUES (?1, ?2, ?3)
         ON CONFLICT (title_id, tag) DO UPDATE SET origin = excluded.origin",
        (title_id, tag.as_str(), origin.as_str()),
    )?;
    Ok(visible(before.as_deref()) != visible(Some(origin.as_str())))
}

fn exists(connection: &Connection, title_id: &TitleId) -> Result<(), StoreError> {
    connection
        .query_row("SELECT 1 FROM title WHERE id = ?1", [title_id], |_| Ok(()))
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("title {title_id}")))
}
