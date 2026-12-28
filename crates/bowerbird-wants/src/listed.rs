//! What a List does to Titles: asks for a new one, and notes on each that it is on the List.
//! A Title is found by its ids alone, never by name.

use std::collections::{BTreeSet, HashMap};

use bowerbird_core::id::{ListId, TitleId};
use bowerbird_core::store::{StoreError, event_log};
use bowerbird_core::tag_rule::evaluate;
use bowerbird_core::{Event, EventBus, ExternalIds, Kind, LoggedEvent};
use rusqlite::{Connection, OptionalExtension as _};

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

/// Which list a List is, whatever its id: an id is used again, and a List can be made to read
/// another place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub place: String,
    /// Whose list it is, where the place alone does not say; `None` while not known.
    pub account: Option<String>,
}

impl Identity {
    /// An account not known differs from none.
    fn is(&self, other: &Self) -> bool {
        let accounts = self.account.as_ref().zip(other.account.as_ref());
        self.place == other.place && accounts.is_none_or(|(one, two)| one == two)
    }
}

fn identity_of(connection: &Connection, list: &ListId) -> Result<Option<Identity>, StoreError> {
    let read = connection.query_row(
        "SELECT place, account FROM list_identity WHERE list_id = ?1",
        [list.as_str()],
        |row| {
            Ok(Identity {
                place: row.get(0)?,
                account: row.get(1)?,
            })
        },
    );
    Ok(read.optional()?)
}

/// Keeps what List `list` reads from here on. When its id was another list's until now, no Title
/// is on it any more, and each takes the Tags the Tag rules make of that.
pub fn settle(
    connection: &mut Connection,
    bus: &EventBus,
    list: &ListId,
    identity: &Identity,
    by: &str,
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    let before = identity_of(&transaction, list)?;
    let same = before.as_ref().is_some_and(|before| before.is(identity));
    if same && (identity.account.is_none() || before.as_ref() == Some(identity)) {
        return Ok(());
    }
    let mut logged = Vec::new();
    if !same {
        let titles: Vec<TitleId> = transaction
            .prepare(
                "SELECT id FROM title WHERE EXISTS
                     (SELECT 1 FROM json_each(title.body, '$.lists') WHERE value = ?1)",
            )?
            .query_map([list.as_str()], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        logged = change_lists(&transaction, &titles, |lists| lists.remove(list), by)?;
    }
    transaction.execute(
        "INSERT OR REPLACE INTO list_identity (list_id, place, account) VALUES (?1, ?2, ?3)",
        (list.as_str(), &identity.place, &identity.account),
    )?;
    transaction.commit()?;
    publish(bus, logged);
    Ok(())
}

/// Whether List `list` still is the list that was read: a save may have come since.
fn still_is(
    connection: &Connection,
    list: &ListId,
    identity: &Identity,
) -> Result<bool, StoreError> {
    Ok(identity_of(connection, list)?.is_some_and(|now| now.is(identity)))
}

/// Asks for a Title List `list` has, as title_create does for a person. False when Bowerbird has
/// one of its ids by now: that one is left as it is. False too when `list` is another list by now. A Title of its name with no id stays apart
/// until a match gives it one.
#[expect(
    clippy::too_many_arguments,
    reason = "placing and adoption are the library area's, passed in as handles"
)]
pub fn ask(
    connection: &mut Connection,
    bus: &EventBus,
    input: NewWant,
    (list, identity): (&ListId, &Identity),
    picked: &Picked,
    unplaceable_of: &UnplaceableOf,
    adopt_kept_of: &AdoptKeptOf,
    by: &str,
) -> Result<bool, StoreError> {
    let transaction = connection.transaction()?;
    if !still_is(&transaction, list, identity)? {
        return Ok(false);
    }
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

/// Notes on each of `titles` that List `list` has it, unless `list` is another list by now.
pub fn note(
    connection: &mut Connection,
    bus: &EventBus,
    (list, identity): (&ListId, &Identity),
    titles: &[TitleId],
    by: &str,
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    if !still_is(&transaction, list, identity)? {
        return Ok(());
    }
    let logged = change_lists(&transaction, titles, |lists| lists.insert(list.clone()), by)?;
    transaction.commit()?;
    publish(bus, logged);
    Ok(())
}

/// Gives each of `titles` that `change` changes the Tags the Tag rules make of its Lists. Nothing
/// else of it changes.
fn change_lists(
    transaction: &Connection,
    titles: &[TitleId],
    change: impl Fn(&mut BTreeSet<ListId>) -> bool,
    by: &str,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let sets = tag::rule_sets(transaction)?;
    let mut logged = Vec::new();
    for title_id in titles {
        let mut title = want::read_title(transaction, title_id)?;
        if !change(&mut title.lists) {
            continue;
        }
        let before = title.title();
        // Held Tags take the rules at the next retag, and one never matched at its match.
        if !title.tags_held
            && let Some(given) = title.known().map(|known| evaluate(&known, &sets))
        {
            tag::replace_given(&mut title, given);
        }
        want::write_title(transaction, &title)?;
        let after = title.title();
        let changed = want::tags_changed(&before, &after);
        if title.removed_at.is_some() || changed.is_empty() {
            continue;
        }
        let event = Event::TitleTagsUpdated {
            by: Some(by.to_owned()),
            title: after,
            change: changed.join(" · "),
        };
        logged.push(event_log::append(transaction, &event)?);
    }
    Ok(logged)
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

    fn at(place: &str, account: Option<&str>) -> Identity {
        Identity {
            place: place.to_owned(),
            account: account.map(str::to_owned),
        }
    }

    fn settled(connection: &mut Connection, list: &ListId, identity: &Identity) {
        settle(connection, &EventBus::default(), list, identity, "test").unwrap();
    }

    /// Asks for it from `list`, which reads `/a`.
    fn on_a_list(connection: &mut Connection, input: NewWant, list: &ListId) -> bool {
        settled(connection, list, &at("/a", None));
        ask(
            connection,
            &EventBus::default(),
            input,
            (list, &at("/a", None)),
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
                let read = at("/a", None);
                note(
                    connection,
                    &EventBus::default(),
                    (&friends, &read),
                    &ids,
                    "test",
                )?;

                let tags = [&new, &before, &on_both, &elsewhere].map(|one| tagged(connection, one));
                assert_eq!(tags, [true, true, true, false]);
                Ok(())
            })
            .unwrap();
    }

    /// Each row is what the List reads next: a rule on it holds for the same list alone.
    #[test]
    fn a_list_id_that_is_another_list_by_now_is_on_no_title() {
        for (was, now, same) in [
            (at("/a", None), at("/a", None), true),
            (at("/a", None), at("/b", None), false),
            (at("plex", Some("1")), at("plex", None), true),
            (at("plex", None), at("plex", Some("1")), true),
            (at("plex", Some("1")), at("plex", Some("2")), false),
        ] {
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
                    let (list, film) = (ListId::new("friends"), film("Harbor", 1));
                    want::add(connection, &EventBus::default(), film.clone(), "test")?;
                    matched(connection, &film);
                    let had = HadByIds::read(connection)?;
                    let id = [had.get(film.kind, &film.ids).unwrap().title_id.clone()];
                    settled(connection, &list, &was);
                    note(connection, &EventBus::default(), (&list, &was), &id, "test")?;
                    assert!(tagged(connection, &film));

                    settled(connection, &list, &now);

                    assert_eq!(tagged(connection, &film), same, "{was:?} {now:?}");
                    // A reading of the old list that ends only now says nothing of the new one.
                    note(connection, &EventBus::default(), (&list, &was), &id, "test")?;
                    assert_eq!(tagged(connection, &film), same, "{was:?} {now:?}");
                    Ok(())
                })
                .unwrap();
        }
    }
}
