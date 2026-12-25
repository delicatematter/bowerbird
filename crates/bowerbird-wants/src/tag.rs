//! A Title's Tags: the Tag rules' and what people added or removed. They live in its
//! `TitleRecord`.

use std::collections::{BTreeMap, btree_map};

use bowerbird_core::id::{TagRuleSetId, TitleId};
use bowerbird_core::store::{event_log, record};
use bowerbird_core::tag_rule::{Given, Known, Ruled, evaluate, in_order, shown};
use bowerbird_core::{Event, Kind, LoggedEvent, Tag, TagOrigin, TagRuleSet, Title};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::Serialize;

use crate::want::{self, TitleRecord};
use bowerbird_core::store::StoreError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct TitleTag {
    pub tag: Tag,
    pub origin: TagOrigin,
    /// Whether the Title has it: not one a person or a rule took away.
    pub shown: bool,
    /// What the rules made of it. A person's word outlasts them.
    #[serde(flatten)]
    pub ruled: Ruled,
}

/// The Tag rule sets, disabled ones too, by id. The built-in one is there before Config wrote it.
pub fn rule_sets(
    connection: &Connection,
) -> Result<BTreeMap<TagRuleSetId, TagRuleSet>, StoreError> {
    let mut statement = connection.prepare("SELECT id, body FROM tag_rule_set")?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut sets = BTreeMap::new();
    for row in rows {
        let (id, body) = row?;
        let set = record::decode("tag_rule_set", &id, &body)?;
        sets.insert(TagRuleSetId::new(id), set);
    }
    if let btree_map::Entry::Vacant(missing) = sets.entry(built_in_id()) {
        missing.insert(TagRuleSet::built_in());
    }
    Ok(sets)
}

fn built_in_id() -> TagRuleSetId {
    TagRuleSetId::new(TagRuleSet::BUILT_IN)
}

/// Makes `sets`, as Config loaded them, the stored ones. The first start of a build that has any
/// holds the Titles an older build tagged ([`hold`]).
pub fn replace_rule_sets(
    connection: &mut Connection,
    sets: &BTreeMap<TagRuleSetId, TagRuleSet>,
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    if transaction.execute("DELETE FROM tag_rule_set", [])? == 0 {
        hold(&transaction)?;
    }
    for (id, set) in sets {
        write_rule_set(&transaction, id, set)?;
    }
    Ok(transaction.commit()?)
}

pub fn write_rule_set(
    connection: &Connection,
    id: &TagRuleSetId,
    set: &TagRuleSet,
) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO tag_rule_set (id, body) VALUES (?1, ?2)
         ON CONFLICT (id) DO UPDATE SET body = excluded.body",
        (id.as_str(), record::encode(set)?),
    )?;
    Ok(())
}

pub fn delete_rule_set(connection: &Connection, id: &TagRuleSetId) -> Result<(), StoreError> {
    connection.execute("DELETE FROM tag_rule_set WHERE id = ?1", [id.as_str()])?;
    Ok(())
}

/// Keeps the Tags of every matched Title as they are, whatever a refresh reads, until
/// [`retag`]: its rules were saved for new Titles only.
pub fn hold(connection: &Connection) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE title SET body = json_set(body, '$.tags_held', json('true'))
         WHERE json_extract(body, '$.metadata_at') IS NOT NULL",
        [],
    )?;
    Ok(())
}

/// Whether both give the same Tags for every Title.
pub fn same_rules(
    a: &BTreeMap<TagRuleSetId, TagRuleSet>,
    b: &BTreeMap<TagRuleSetId, TagRuleSet>,
) -> bool {
    let rules = |sets| -> Vec<_> {
        (in_order(sets).into_iter())
            .map(|(_, set)| &set.rules)
            .collect()
    };
    rules(a) == rules(b)
}

/// Replaces the Tags the rules gave; one a person added or removed stays as it is.
fn replace_given(title: &mut TitleRecord, given: Given) {
    title.tags.retain(|_, origin| origin.is_by_hand());
    for tag in shown(&given) {
        title.tags.entry(tag.clone()).or_insert(TagOrigin::Rule);
    }
    title.tag_rules = given;
}

/// Gives the Title what the stored rule sets make of `known`.
pub(crate) fn run_rules(
    connection: &Connection,
    title: &mut TitleRecord,
    known: &Known<'_>,
) -> Result<(), StoreError> {
    replace_given(title, evaluate(known, &rule_sets(connection)?));
    title.tags_held = false;
    Ok(())
}

/// What running rule sets over every Title's stored facts changes.
#[derive(Debug, Default)]
pub struct Retag {
    /// Each Title in the Library whose Tags change, before and after.
    pub changed: Vec<(Title, Title)>,
    /// How many Titles in the Library have no stored facts yet: the rules reach each at its
    /// next refresh.
    pub without_facts: usize,
}

/// What [`retag`] would do with `sets` stored.
pub fn plan_retag(
    connection: &Connection,
    sets: &BTreeMap<TagRuleSetId, TagRuleSet>,
) -> Result<Retag, StoreError> {
    let mut plan = Retag::default();
    for before in want::matched_records(connection)? {
        if before.removed_at.is_some() {
            continue;
        }
        let Some(after) = retagged(&before, sets) else {
            plan.without_facts += 1;
            continue;
        };
        let (before, after) = (before.title(), after.title());
        if before.tags != after.tags {
            plan.changed.push((before, after));
        }
    }
    Ok(plan)
}

/// Runs the stored rule sets over every Title's stored facts, and ends [`hold`]. Logs one `title_changed` by `by`
/// for each Title in the Library whose Tags changed, to publish after commit. It starts no
/// search.
pub fn retag(transaction: &Connection, by: &str) -> Result<Vec<LoggedEvent>, StoreError> {
    transaction.execute(
        "UPDATE title SET body = json_remove(body, '$.tags_held')
         WHERE json_type(body, '$.tags_held') IS NOT NULL",
        [],
    )?;
    let sets = rule_sets(transaction)?;
    let mut logged = Vec::new();
    for before in want::matched_records(transaction)? {
        let Some(after) = retagged(&before, &sets).filter(|after| *after != before) else {
            continue;
        };
        want::write_title(transaction, &after)?;
        let change = want::tags_changed(&before.title(), &after.title());
        if before.removed_at.is_some() || change.is_empty() {
            continue;
        }
        let event = Event::TitleChanged {
            by: Some(by.to_owned()),
            title: after.title(),
            change: change.join(" · "),
        };
        logged.push(event_log::append(transaction, &event)?);
    }
    Ok(logged)
}

/// `None` without stored facts.
fn retagged(title: &TitleRecord, sets: &BTreeMap<TagRuleSetId, TagRuleSet>) -> Option<TitleRecord> {
    let tags = evaluate(&title.known()?, sets);
    let mut after = title.clone();
    replace_given(&mut after, tags);
    Some(after)
}

/// Gives the Title another Kind and the Tags for it, so it is not numbered and searched as
/// the old Kind until a refresh. The facts of another Kind's entry say nothing of it, so only
/// the Tags the Kind alone gives are swapped.
pub(crate) fn set_kind(
    connection: &Connection,
    title: &mut TitleRecord,
    kind: Kind,
) -> Result<(), StoreError> {
    if title.kind == kind {
        return Ok(());
    }
    let sets = rule_sets(connection)?;
    let by_kind = |kind| {
        let known = Known {
            kind,
            year: None,
            status: None,
            facts: None,
        };
        evaluate(&known, &sets)
    };
    let new = by_kind(kind);
    for old in by_kind(title.kind).keys() {
        if !new.contains_key(old) {
            title.tag_rules.remove(old);
            title
                .tags
                .retain(|tag, origin| tag != old || origin.is_by_hand());
        }
    }
    for tag in shown(&new) {
        title.tags.entry(tag.clone()).or_insert(TagOrigin::Rule);
    }
    title.tag_rules.extend(new);
    // They describe the other Kind's entry.
    title.facts = None;
    title.kind = kind;
    Ok(())
}

/// Every Tag by Tag, those a person or a rule took away too.
pub fn list(connection: &Connection, title_id: &TitleId) -> Result<Vec<TitleTag>, StoreError> {
    let title = want::read_title(connection, title_id)?;
    let mut ruled = title.tag_rules;
    let mut tags: Vec<TitleTag> = (title.tags.into_iter())
        .map(|(tag, origin)| TitleTag {
            shown: origin != TagOrigin::Removed,
            ruled: ruled.remove(&tag).unwrap_or_default(),
            tag,
            origin,
        })
        .collect();
    tags.extend(ruled.into_iter().map(|(tag, ruled)| TitleTag {
        tag,
        origin: TagOrigin::Rule,
        shown: false,
        ruled,
    }));
    tags.sort_by(|a, b| a.tag.cmp(&b.tag));
    Ok(tags)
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
/// every refresh. True when that changed whether the Title shows the Tag, so a rule's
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
        TagOrigin::Added | TagOrigin::Classifier | TagOrigin::Rule => (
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

    /// The rules replace what an older build gave, and keep the `daily` a person added.
    #[test]
    fn the_rules_replace_what_an_older_build_gave() {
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
                (tag("us"), TagOrigin::Classifier),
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
            facts: None,
            tag_rules: BTreeMap::new(),
            tags_held: false,
        };
        let known = Known {
            kind: Kind::Show,
            year: Some(2013),
            status: None,
            facts: None,
        };
        replace_given(&mut title, evaluate(&known, &TagRuleSet::built_in_alone()));
        assert_eq!(
            title.tags,
            BTreeMap::from([
                (tag("2010s"), TagOrigin::Rule),
                (tag("show"), TagOrigin::Rule),
                (tag("daily"), TagOrigin::Added),
            ])
        );
    }
}
