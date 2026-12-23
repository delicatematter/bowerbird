//! A Title's Tags: the Classifier's, and what people added or removed. They live in its
//! `TitleRecord`.

use std::collections::BTreeSet;

use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::TitleFacts;
use bowerbird_core::store::event_log;
use bowerbird_core::tag::classify;
use bowerbird_core::{Event, Kind, LoggedEvent, Tag, TagOrigin};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::Serialize;

use crate::want::{self, TitleRecord};
use bowerbird_core::store::StoreError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct TitleTag {
    pub tag: Tag,
    pub origin: TagOrigin,
}

/// Replaces the Classifier's Tags; one a person added or removed stays as it is.
pub(crate) fn replace_classified(title: &mut TitleRecord, tags: BTreeSet<Tag>) {
    title
        .tags
        .retain(|_, origin| *origin != TagOrigin::Classifier);
    for tag in tags {
        title.tags.entry(tag).or_insert(TagOrigin::Classifier);
    }
}

/// Gives the Title another Kind and the Classifier's Tags for it, so it is not numbered
/// and searched as the old Kind until a refresh. The metadata's Tags are not stored, so
/// only those the Kind alone gives are swapped.
pub(crate) fn set_kind(title: &mut TitleRecord, kind: Kind) {
    let kind_tags = |kind| classify(kind, None, &TitleFacts::default());
    let new = kind_tags(kind);
    for old in kind_tags(title.kind).difference(&new) {
        if title.tags.get(old) == Some(&TagOrigin::Classifier) {
            title.tags.remove(old);
        }
    }
    for tag in new {
        title.tags.entry(tag).or_insert(TagOrigin::Classifier);
    }
    title.kind = kind;
}

/// Every Tag, removed ones too, by Tag.
pub fn list(connection: &Connection, title_id: &TitleId) -> Result<Vec<TitleTag>, StoreError> {
    let title = want::read_title(connection, title_id)?;
    Ok(title
        .tags
        .into_iter()
        .map(|(tag, origin)| TitleTag { tag, origin })
        .collect())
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
/// every refresh. True when that changed whether the Title shows the Tag, so a Classifier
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

/// [`set`] by a person: what it changed in words, and its `tag_added` or `tag_removed` to publish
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
    let (by, title, tag) = (
        by.to_owned(),
        want::title(connection, title_id)?,
        tag.clone(),
    );
    let (change, event) = match origin {
        TagOrigin::Removed => (
            format!("tag {tag} removed"),
            Event::TagRemoved { by, title, tag },
        ),
        TagOrigin::Added | TagOrigin::Classifier => (
            format!("tag {tag} added"),
            Event::TagAdded { by, title, tag },
        ),
    };
    Ok(Some((change, event_log::append(connection, &event)?)))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use bowerbird_core::ExternalIds;

    use super::*;

    fn tag(raw: &str) -> Tag {
        Tag::new(raw).unwrap()
    }

    /// #1433: a refresh drops the `anime` an older build classified from a genre, and
    /// keeps the `daily` a person added.
    #[test]
    fn a_refresh_drops_a_classified_anime() {
        let mut title = TitleRecord {
            id: "title_0Vdgmkd00000Anime".parse().unwrap(),
            kind: Kind::Show,
            name: "Ember Blade".into(),
            year: Some(2013),
            ids: ExternalIds::default(),
            poster: None,
            aliases: Vec::new(),
            show_type: None,
            status: None,
            profile_id: None,
            locked: false,
            locked_chosen: false,
            picked_media_path_id: None,
            removed_at: None,
            needs_pick: false,
            metadata_at: None,
            tags: BTreeMap::from([
                (tag("show"), TagOrigin::Classifier),
                (tag("anime"), TagOrigin::Classifier),
                (tag("daily"), TagOrigin::Added),
            ]),
            namesakes: None,
            named_by_folder: false,
            orders: Vec::new(),
            genre: None,
            rating: None,
            first_file_id: None,
            flags: std::collections::BTreeMap::new(),
            language_names: Vec::new(),
        };
        let facts = TitleFacts {
            genres: vec!["Anime".into()],
            ..TitleFacts::default()
        };
        replace_classified(&mut title, classify(Kind::Show, Some(2013), &facts));
        assert!(!title.tags.contains_key(&tag("anime")), "{:?}", title.tags);
        assert_eq!(title.tags.get(&tag("daily")), Some(&TagOrigin::Added));
    }
}
