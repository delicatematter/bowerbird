//! A Title's Tags: what Automations and people added or removed. They live in its
//! `TitleRecord`.

use bowerbird_core::id::TitleId;
use bowerbird_core::store::{StoreError, event_log};
use bowerbird_core::{Event, LoggedEvent, Tag, TagOrigin};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::Serialize;

use crate::want;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct TitleTag {
    pub tag: Tag,
    pub origin: TagOrigin,
    /// Whether the title has it: not one a person took away.
    pub shown: bool,
}

/// Every Tag by Tag, those a person took away too.
pub fn list(connection: &Connection, title_id: &TitleId) -> Result<Vec<TitleTag>, StoreError> {
    let title = want::read_title(connection, title_id)?;
    let tags = title.tags.into_iter().map(|(tag, origin)| TitleTag {
        shown: origin != TagOrigin::Removed,
        tag,
        origin,
    });
    Ok(tags.collect())
}

/// Every Tag some Title shows, by Tag.
pub fn in_use(connection: &Connection) -> Result<Vec<Tag>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT DISTINCT tag.key FROM title, json_each(title.body, '$.tags') AS tag
         WHERE json_extract(title.body, '$.removed_at') IS NULL AND tag.value <> 'removed'
         ORDER BY tag.key",
    )?;
    let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
    let keys = rows.collect::<Result<Vec<_>, _>>()?;
    // Every stored key was a Tag; one that no longer parses is not worth failing the list for.
    // Two spellings of one Tag list once.
    let mut tags: Vec<Tag> = keys.iter().filter_map(|raw| Tag::new(raw)).collect();
    tags.sort();
    tags.dedup();
    Ok(tags)
}

/// Sets the Tag's origin to `added` or `removed`, whatever it was: a person's word outlasts
/// every Automation. True when that changed whether the Title shows the Tag, so an Automation's
/// Tag added again, or one it never had removed, is no change.
pub fn set(
    connection: &Connection,
    title_id: &TitleId,
    tag: &Tag,
    origin: TagOrigin,
) -> Result<bool, StoreError> {
    let mut title = want::read_title(connection, title_id)?;
    let visible = |origin: Option<TagOrigin>| origin.is_some_and(|o| o != TagOrigin::Removed);
    let before = title.tags.insert(tag.clone(), origin);
    want::write_title(connection, &title)?;
    Ok(visible(before) != visible(Some(origin)))
}

/// [`set`] by a person: what it changed in words, and its `title.tags_updated` to publish
/// after commit; none when the Title's visible Tags stay.
pub fn change(
    connection: &Connection,
    title_id: &TitleId,
    tag: &Tag,
    origin: TagOrigin,
    by: &str,
) -> Result<Option<(String, LoggedEvent)>, StoreError> {
    if !set(connection, title_id, tag, origin)? {
        return Ok(None);
    }
    let (change, logged) = match origin {
        TagOrigin::Removed => (format!("tag {tag} removed"), format!("untagged {tag}")),
        TagOrigin::Added | TagOrigin::Automation | TagOrigin::Classifier | TagOrigin::Rule => {
            (format!("tag {tag} added"), format!("tagged {tag}"))
        }
    };
    let event = Event::TitleTagsUpdated {
        by: Some(by.to_owned()),
        automation: None,
        title: want::title(connection, title_id)?,
        change: logged,
    };
    Ok(Some((change, event_log::append(connection, &event)?)))
}
