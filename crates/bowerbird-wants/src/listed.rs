//! What a List does to Titles: asks for a new one, and notes on each that it is on the List.
//! A Title is found by its ids alone, never by name.

use std::collections::{BTreeSet, HashMap};

use bowerbird_core::id::{ListId, TitleId};
use bowerbird_core::store::{StoreError, event_log};
use bowerbird_core::tag_rule::evaluate;
use bowerbird_core::{Event, EventBus, ExternalIds, Kind};
use rusqlite::Connection;

use crate::tag;
use crate::want::{
    self, AdoptKeptOf, Named, NewWant, Picked, UnplaceableOf, add_in, canceled_want, in_library,
    publish, refuse_unplaceable, snapshot,
};

/// A Title Bowerbird has, as a List's reading sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Had {
    pub title_id: TitleId,
    /// A person removed it, or canceled its Want while it held no file: no List asks for it again.
    pub away: bool,
    pub lists: BTreeSet<ListId>,
}

/// Every Title with an id, by its ids; a show's and a film's apart.
#[derive(Debug, Default)]
pub struct HadByIds {
    titles: Vec<Had>,
    by_tmdb: HashMap<(bool, u64), usize>,
    by_imdb: HashMap<(bool, String), usize>,
    by_tvdb: HashMap<(bool, u64), usize>,
}

impl HadByIds {
    pub fn read(connection: &Connection) -> Result<Self, StoreError> {
        let mut statement = connection.prepare(concat!(
            "SELECT title.id, json_extract(title.body, '$.kind') != 'film',
                 json_extract(title.body, '$.ids'), json_extract(title.body, '$.lists'),
                 json_extract(title.body, '$.removed_at') IS NOT NULL
                 OR (EXISTS (SELECT 1 FROM want WHERE want.title_id = title.id AND ",
            canceled_want!(),
            ") AND NOT (",
            in_library!(),
            // One in the Library wins over a removed one of the same id.
            ")) AS away FROM title ORDER BY away DESC, title.id DESC"
        ))?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, TitleId>(0)?,
                row.get::<_, bool>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, bool>(4)?,
            ))
        })?;
        let mut all = Self::default();
        for row in rows {
            let (title_id, show, ids, lists, away) = row?;
            let ids: ExternalIds = match ids {
                Some(ids) => serde_json::from_str(&ids)?,
                None => continue,
            };
            let lists = lists.map_or_else(|| Ok(BTreeSet::new()), |l| serde_json::from_str(&l))?;
            let at = all.titles.len();
            all.by_tmdb.extend(ids.tmdb_id.map(|id| ((show, id), at)));
            all.by_imdb.extend(ids.imdb_id.map(|id| ((show, id), at)));
            all.by_tvdb.extend(ids.tvdb_id.map(|id| ((show, id), at)));
            all.titles.push(Had {
                title_id,
                away,
                lists,
            });
        }
        Ok(all)
    }

    pub fn get(&self, kind: Kind, ids: &ExternalIds) -> Option<&Had> {
        let show = kind.is_show();
        let tmdb = || self.by_tmdb.get(&(show, ids.tmdb_id?));
        let imdb = || self.by_imdb.get(&(show, ids.imdb_id.clone()?));
        let tvdb = || self.by_tvdb.get(&(show, ids.tvdb_id?));
        let at = tmdb().or_else(imdb).or_else(tvdb)?;
        self.titles.get(*at)
    }
}

/// Asks for a Title List `list` has, as title_create does for a person. False when Bowerbird has
/// one of its ids by now: that one is left as it is. A Title of its name with no id stays apart
/// until a match gives it one.
#[expect(
    clippy::too_many_arguments,
    reason = "placing and adoption are the library area's, passed in as handles"
)]
pub fn ask(
    connection: &mut Connection,
    bus: &EventBus,
    input: NewWant,
    list: &ListId,
    picked: &Picked,
    unplaceable_of: &UnplaceableOf,
    adopt_kept_of: &AdoptKeptOf,
    by: &str,
) -> Result<bool, StoreError> {
    let transaction = connection.transaction()?;
    if input.ids.is_empty() || want::by_ids(&transaction, input.kind, &input.ids)?.is_some() {
        return Ok(false);
    }
    let named = Named {
        kind: input.kind,
        name: &input.name,
        year: input.year,
        ids: &input.ids,
    };
    let title_id = want::insert_title(&transaction, &named, BTreeSet::from([list.clone()]))?;
    let (id, logged) = add_in(
        &transaction,
        input,
        Some(title_id),
        picked,
        adopt_kept_of,
        Some(by),
    )?;
    let want = snapshot(&transaction, &id, &logged)?;
    refuse_unplaceable(&transaction, unplaceable_of, &want.title)?;
    transaction.commit()?;
    publish(bus, logged);
    Ok(true)
}

/// Notes on each of `titles` that List `list` has it, and gives it the Tags the Tag rules make of
/// that. Nothing else of it changes.
pub fn note(
    connection: &mut Connection,
    bus: &EventBus,
    list: &ListId,
    titles: &[TitleId],
    by: &str,
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    let sets = tag::rule_sets(&transaction)?;
    let mut logged = Vec::new();
    for title_id in titles {
        let mut title = want::read_title(&transaction, title_id)?;
        if !title.lists.insert(list.clone()) {
            continue;
        }
        let before = title.title();
        // Held Tags take the rules at the next retag, and one never matched at its match.
        if !title.tags_held
            && let Some(given) = title.known().map(|known| evaluate(&known, &sets))
        {
            tag::replace_given(&mut title, given);
        }
        want::write_title(&transaction, &title)?;
        let after = title.title();
        let change = want::tags_changed(&before, &after);
        if title.removed_at.is_some() || change.is_empty() {
            continue;
        }
        let event = Event::TitleChanged {
            by: Some(by.to_owned()),
            title: after,
            change: change.join(" · "),
        };
        logged.push(event_log::append(&transaction, &event)?);
    }
    transaction.commit()?;
    publish(bus, logged);
    Ok(())
}

#[cfg(test)]
mod tests {
    use bowerbird_core::plugin::TitleMetadata;
    use rusqlite::Connection;

    use super::*;
    use crate::want::{Picked, adopts_nothing, all_placeable};

    fn film(name: &str, tmdb_id: u64) -> NewWant {
        NewWant {
            kind: Kind::Film,
            name: name.to_owned(),
            year: None,
            ids: ExternalIds {
                tmdb_id: Some(tmdb_id),
                ..ExternalIds::default()
            },
            scope: bowerbird_core::Scope::default(),
            profile_id: bowerbird_core::id::ProfileId::new("any"),
        }
    }

    fn on_a_list(connection: &mut Connection, input: NewWant, list: &ListId) -> bool {
        ask(
            connection,
            &EventBus::default(),
            input,
            list,
            &Picked::default(),
            &all_placeable(),
            &adopts_nothing(),
            "test",
        )
        .unwrap()
    }

    /// Matches the open Want of `input`'s Title, which gives it its Tags.
    fn matched(connection: &mut Connection, input: &NewWant) {
        let id = want::want_of_named(connection, input.kind, &input.name, None, &input.ids);
        let metadata = TitleMetadata {
            ids: input.ids.clone(),
            ..TitleMetadata::new(input.kind, &input.name, Some(2000))
        };
        want::match_title(
            connection,
            &EventBus::default(),
            &id.unwrap().unwrap(),
            &metadata,
            None,
            "2026-01-01",
            1_767_225_600,
            &adopts_nothing(),
            None,
        )
        .unwrap();
    }

    fn tagged(connection: &Connection, input: &NewWant) -> bool {
        let had = HadByIds::read(connection).unwrap();
        let id = had.get(input.kind, &input.ids).unwrap().title_id.clone();
        let title = want::read_title(connection, &id).unwrap();
        title.tags.keys().any(|tag| tag.as_str() == "friends")
    }

    /// By any one of its ids, and never as the other Kind.
    #[test]
    fn a_title_is_found_by_any_of_its_ids_within_its_kind() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::testing::store(dir.path());
        store
            .call_at_start(|connection| {
                let ids = |tmdb_id, imdb: Option<&str>, tvdb_id| ExternalIds {
                    tmdb_id,
                    imdb_id: imdb.map(str::to_owned),
                    tvdb_id,
                };
                let input = NewWant {
                    kind: Kind::Show,
                    ids: ids(Some(1), Some("tt9000001"), Some(2)),
                    ..film("Lantern", 1)
                };
                want::add(connection, &EventBus::default(), input, "test")?;
                let had = HadByIds::read(connection)?;
                for (ids, found) in [
                    (ids(Some(1), None, None), true),
                    (ids(None, Some("tt9000001"), None), true),
                    (ids(None, None, Some(2)), true),
                    (ids(Some(2), None, Some(1)), false),
                ] {
                    assert_eq!(had.get(Kind::Show, &ids).is_some(), found, "{ids:?}");
                    assert!(had.get(Kind::Film, &ids).is_none(), "{ids:?}");
                }
                Ok(())
            })
            .unwrap();
    }

    /// A rule on a List tags a Title asked for from it, one had before that is found on it, and
    /// one on several Lists; none on another List alone.
    #[test]
    fn a_tag_rule_tags_every_title_a_list_holds() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::testing::store(dir.path());
        store
            .call_at_start(|connection| {
                let set = r#"{"name": "Mine", "rules": [{"name": "Friends", "add": ["friends"],
                    "conditions": [{"fact": "list", "test": "is", "values": ["friends"]}]}]}"#;
                connection.execute(
                    "INSERT INTO tag_rule_set (id, body) VALUES ('mine', ?1)",
                    [set],
                )?;
                let (friends, critics) = (ListId::new("friends"), ListId::new("critics"));
                let (new, before) = (film("Harbor", 1), film("Quay", 2));
                let (elsewhere, on_both) = (film("Pier", 3), film("Mole", 4));
                want::add(connection, &EventBus::default(), before.clone(), "test")?;
                matched(connection, &before);
                assert!(!tagged(connection, &before));
                assert!(on_a_list(connection, new.clone(), &friends));
                assert!(on_a_list(connection, elsewhere.clone(), &critics));
                assert!(on_a_list(connection, on_both.clone(), &critics));
                assert!(
                    !on_a_list(connection, before.clone(), &friends),
                    "had before"
                );
                for input in [&new, &elsewhere, &on_both] {
                    matched(connection, input);
                }

                let had = HadByIds::read(connection)?;
                let ids = [&before, &on_both]
                    .map(|input| had.get(input.kind, &input.ids).unwrap().title_id.clone());
                note(connection, &EventBus::default(), &friends, &ids, "test")?;

                let tags = [&new, &before, &on_both, &elsewhere].map(|one| tagged(connection, one));
                assert_eq!(tags, [true, true, true, false]);
                Ok(())
            })
            .unwrap();
    }
}
