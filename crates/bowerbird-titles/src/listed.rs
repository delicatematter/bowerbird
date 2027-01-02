//! What a List does to Titles: asks for a new one, and notes on each that it is on the List.
//! A Title is found by its ids alone, never by name.

use std::collections::BTreeSet;

use bowerbird_automations::Trigger;
use bowerbird_core::id::{ListId, TitleId};
use bowerbird_core::store::StoreError;
use bowerbird_core::{EventBus, ExternalIds, Kind};
use rusqlite::{Connection, OptionalExtension as _};

use crate::automation;
use crate::by_ids::ByIds;
use crate::want::{
    self, AdoptKeptOf, Named, NewWant, Picked, UnplaceableOf, add_in, canceled_want, in_library,
    publish,
};

/// A Title Bowerbird has, as a List's reading sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Had {
    pub title_id: TitleId,
    /// A person removed it, or canceled its Want while it held no file: no List asks for it again.
    pub away: bool,
    pub lists: BTreeSet<ListId>,
}

/// Every Title with an id, by its ids.
#[derive(Debug, Default)]
pub struct HadByIds {
    films: ByIds<Had>,
    shows: ByIds<Had>,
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
            ")) AS away FROM title ORDER BY away, title.id"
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
            let titles = if show { &mut all.shows } else { &mut all.films };
            titles.add(
                ids,
                Had {
                    title_id,
                    away,
                    lists,
                },
            );
        }
        Ok(all)
    }

    pub fn get(&self, kind: Kind, ids: &ExternalIds) -> Option<&Had> {
        let titles = if kind.is_show() {
            &self.shows
        } else {
            &self.films
        };
        titles.same(ids).next()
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
/// is on it any more.
pub fn settle(
    connection: &mut Connection,
    list: &ListId,
    identity: &Identity,
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    let before = identity_of(&transaction, list)?;
    let same = before.as_ref().is_some_and(|before| before.is(identity));
    if same && (identity.account.is_none() || before.as_ref() == Some(identity)) {
        return Ok(());
    }
    if !same {
        let titles: Vec<TitleId> = transaction
            .prepare(
                "SELECT id FROM title WHERE EXISTS
                     (SELECT 1 FROM json_each(title.body, '$.lists') WHERE value = ?1)",
            )?
            .query_map([list.as_str()], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        change_lists(&transaction, &titles, |lists| lists.remove(list))?;
    }
    transaction.execute(
        "INSERT OR REPLACE INTO list_identity (list_id, place, account) VALUES (?1, ?2, ?3)",
        (list.as_str(), &identity.place, &identity.account),
    )?;
    Ok(transaction.commit()?)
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
    let (id, mut logged) = add_in(
        &transaction,
        input,
        Some(title_id),
        picked,
        adopt_kept_of,
        Some(by),
    )?;
    let title_id = want::read_want(&transaction, &id)?.title_id;
    let ran = automation::fire(&transaction, Trigger::TitleRequested, &title_id, None)?;
    logged.extend(ran);
    want::refuse_unplaceable_add(&transaction, unplaceable_of, &title_id, picked)?;
    transaction.commit()?;
    publish(bus, logged);
    Ok(true)
}

/// Notes on each of `titles` that List `list` has it, unless `list` is another list by now.
pub fn note(
    connection: &mut Connection,
    (list, identity): (&ListId, &Identity),
    titles: &[TitleId],
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    if !still_is(&transaction, list, identity)? {
        return Ok(());
    }
    change_lists(&transaction, titles, |lists| lists.insert(list.clone()))?;
    Ok(transaction.commit()?)
}

/// Changes the Lists of each of `titles`. No Automation runs: one on a List reads them at the
/// Title's next trigger.
fn change_lists(
    transaction: &Connection,
    titles: &[TitleId],
    change: impl Fn(&mut BTreeSet<ListId>) -> bool,
) -> Result<(), StoreError> {
    for title_id in titles {
        let mut title = want::read_title(transaction, title_id)?;
        if change(&mut title.lists) {
            want::write_title(transaction, &title)?;
        }
    }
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

    fn at(place: &str, account: Option<&str>) -> Identity {
        Identity {
            place: place.to_owned(),
            account: account.map(str::to_owned),
        }
    }

    fn settled(connection: &mut Connection, list: &ListId, identity: &Identity) {
        settle(connection, list, identity).unwrap();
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

    /// Looks up the matched Title of `input` again.
    fn refreshed(connection: &mut Connection, input: &NewWant) {
        let had = HadByIds::read(connection).unwrap();
        let id = had.get(input.kind, &input.ids).unwrap().title_id.clone();
        let metadata = TitleMetadata {
            ids: input.ids.clone(),
            ..TitleMetadata::new(input.kind, &input.name, Some(2000))
        };
        let bus = EventBus::default();
        want::refresh_title(connection, &bus, &id, &metadata, "2026-01-01").unwrap();
    }

    fn tagged(connection: &Connection, input: &NewWant) -> bool {
        let had = HadByIds::read(connection).unwrap();
        let id = had.get(input.kind, &input.ids).unwrap().title_id.clone();
        let title = want::read_title(connection, &id).unwrap();
        title.tags.keys().any(|tag| tag.as_str() == "friends")
    }

    /// By the first id both have, and never as the other Kind. A list, a search by id and an add
    /// say the same.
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
                    (ids(Some(9), Some("tt9000001"), None), false),
                    (ids(Some(1), Some("tt9000009"), None), true),
                    (ids(None, Some("tt9000009"), Some(2)), false),
                ] {
                    assert_eq!(had.get(Kind::Show, &ids).is_some(), found, "{ids:?}");
                    let by_ids = want::by_ids(connection, Kind::Show, &ids)?;
                    assert_eq!(by_ids.is_some(), found, "{ids:?}");
                    let added = want::find(connection, Kind::Show, "Lantern", None, &ids)?;
                    assert_eq!(added.is_some(), found, "{ids:?}");
                    assert!(had.get(Kind::Film, &ids).is_none(), "{ids:?}");
                }
                Ok(())
            })
            .unwrap();
    }

    /// Saves an Automation on `title.metadata_refreshed` under `id`.
    fn saved(
        connection: &Connection,
        id: &str,
        conditions: serde_json::Value,
        actions: serde_json::Value,
    ) {
        let item = serde_json::json!({"name": id, "triggers": ["title.metadata_refreshed"],
            "conditions": conditions, "actions": actions});
        let one = serde_json::from_value(item).unwrap();
        crate::testing::save_automation(
            connection,
            &bowerbird_core::id::AutomationId::new(id),
            &one,
        )
        .unwrap();
    }

    fn tags_friends(connection: &Connection) {
        let condition = serde_json::json!({"fact": "list", "test": "is", "values": ["friends"]});
        saved(
            connection,
            "friends",
            serde_json::json!([condition]),
            serde_json::json!({"tag_add": ["friends"]}),
        );
    }

    /// An Automation on a List tags a Title asked for from it, one had before that is found on it, and
    /// one on several Lists; none on another List alone. A Title already here waits for its next
    /// look-up.
    #[test]
    fn an_automation_tags_every_title_a_list_holds() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::testing::store(dir.path());
        store
            .call_at_start(|connection| {
                tags_friends(connection);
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
                note(connection, (&friends, &read), &ids)?;
                let tags = |connection: &Connection| {
                    [&new, &before, &on_both, &elsewhere].map(|one| tagged(connection, one))
                };
                assert_eq!(tags(connection), [true, false, false, false], "no trigger");
                for input in [&before, &on_both] {
                    refreshed(connection, input);
                }
                assert_eq!(tags(connection), [true, true, true, false]);
                Ok(())
            })
            .unwrap();
    }

    /// Each row is what the List reads next: its Titles stay on it for the same list alone.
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
                    let (list, film) = (ListId::new("friends"), film("Harbor", 1));
                    want::add(connection, &EventBus::default(), film.clone(), "test")?;
                    matched(connection, &film);
                    let had = HadByIds::read(connection)?;
                    let id = [had.get(film.kind, &film.ids).unwrap().title_id.clone()];
                    let on = |connection: &Connection| {
                        let title = want::read_title(connection, &id[0]).unwrap();
                        title.lists.contains(&list)
                    };
                    settled(connection, &list, &was);
                    note(connection, (&list, &was), &id)?;
                    assert!(on(connection));

                    settled(connection, &list, &now);

                    assert_eq!(on(connection), same, "{was:?} {now:?}");
                    // A reading of the old list that ends only now says nothing of the new one.
                    note(connection, (&list, &was), &id)?;
                    assert_eq!(on(connection), same, "{was:?} {now:?}");
                    Ok(())
                })
                .unwrap();
        }
    }

    /// `title.requested` fires once for a Want a person or a List adds, and for a removed Title added
    /// back, not when one is asked for twice. A script that fails there changes nothing.
    #[test]
    fn a_new_want_fires_title_requested_once() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::testing::store(dir.path());
        store
            .call_at_start(|connection| {
                adds_fire(connection);
                Ok(())
            })
            .unwrap();
    }

    fn adds_fire(c: &mut Connection) {
        let bus = EventBus::default();
        let (none, places, adopts) = (Picked::default(), all_placeable(), adopts_nothing());
        tell(c, "title.requested", "fn run(event) { [webhook_send()] }");
        let list = ListId::new("mine");
        let identity = at("https://a.test", None);
        settle(c, &list, &identity).unwrap();

        want::add_picked(c, &bus, film("Salt", 1), &none, &places, &adopts, "a").unwrap();
        assert_eq!(told(c), 1, "a person's");
        want::add_picked(c, &bus, film("Salt", 1), &none, &places, &adopts, "a").unwrap();
        assert_eq!(told(c), 1, "asked for twice");
        let whose = (&list, &identity);
        let sand = film("Sand", 2);
        assert!(ask(c, &bus, sand, whose, &none, &places, &adopts, "list").unwrap());
        assert_eq!(told(c), 2, "a list's");

        let remove = |c: &Connection| {
            let sql = "UPDATE title SET body =
                json_set(body, '$.removed_at', '2026-01-01T00:00:00Z')";
            c.execute(sql, []).unwrap();
        };
        remove(c);
        want::add_picked(c, &bus, film("Salt", 1), &none, &places, &adopts, "a").unwrap();
        assert_eq!(told(c), 3, "added back");
        remove(c);
        let held = want::want_of_named(c, Kind::Film, "Salt", None, &film("Salt", 1).ids)
            .unwrap()
            .unwrap();
        let again = want::AskAgain {
            kind: Kind::Film,
            ids: film("Salt", 1).ids,
            profile_id: None,
            media_path_id: None,
            tags: Vec::new(),
        };
        want::ask_again_in(c, &held, &again, &places, &adopts, "a").unwrap();
        assert_eq!(told(c), 4, "asked for again");

        tell(c, "title.requested", "fn run(event) { oops() }");
        want::add_picked(c, &bus, film("Silt", 3), &none, &places, &adopts, "a").unwrap();
        let failed = [bowerbird_core::WarningKind::AutomationFailed];
        assert_eq!(crate::warning::open_of_kinds(c, &failed).unwrap().len(), 1);
        assert_eq!(told(c), 4);
    }

    /// Stores the one Automation, with an address to send to.
    fn tell(c: &Connection, trigger: &str, code: &str) {
        let one = serde_json::from_value(serde_json::json!({
            "name": "Tell", "triggers": [trigger], "code": code,
            "webhook": {"url": "https://one.example/"},
        }));
        let id = bowerbird_core::id::AutomationId::new("one");
        crate::testing::save_automation(c, &id, &one.unwrap()).unwrap();
    }

    /// How many webhooks were asked for.
    fn told(c: &Connection) -> u32 {
        let sql = "SELECT count(*) FROM webhook";
        c.query_row(sql, [], |row| row.get(0)).unwrap()
    }

    /// A webhook waits once its step is written. It is queued once, and goes when it is sent or its Automation does. One that failed waits on.
    #[test]
    fn a_webhook_waits_with_its_step_until_it_is_sent() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::testing::store(dir.path());
        store
            .call_at_start(|connection| {
                webhooks_wait(connection);
                Ok(())
            })
            .unwrap();
    }

    fn webhooks_wait(c: &mut Connection) {
        let bus = EventBus::default();
        let (none, places, adopts) = (Picked::default(), all_placeable(), adopts_nothing());
        let id = bowerbird_core::id::AutomationId::new("one");
        let save = |c: &Connection, name: &str, webhook: serde_json::Value| {
            let item = serde_json::json!({
                "name": name, "triggers": ["title.requested"], "webhook": webhook,
                "code": r#"fn run(event) { [webhook_send(#{"x-title": event.title.name})] }"#,
            });
            crate::testing::save_automation(c, &id, &serde_json::from_value(item).unwrap())
                .unwrap();
        };
        let first = serde_json::json!({"url": "https://one.example/"});
        save(c, "Tell", first);
        want::add_picked(c, &bus, film("Salt", 1), &none, &places, &adopts, "a").unwrap();
        want::add_picked(c, &bus, film("Sand", 2), &none, &places, &adopts, "a").unwrap();
        let unsent = |c: &Connection| -> Vec<_> {
            (automation::unsent_webhooks(c).unwrap().into_iter())
                .map(|new| new.id)
                .collect()
        };
        let ids = unsent(c);
        let read = |c: &Connection, at: usize| automation::webhook(c, &ids[at]).unwrap();
        for (at, name) in ["Salt", "Sand"].into_iter().enumerate() {
            let body = read(c, at).unwrap().content;
            let body: serde_json::Value = serde_json::from_str(&body).unwrap();
            assert_eq!(body["id"], ids[at].as_str());
            assert_eq!(body["title"]["name"], name);
        }
        assert_eq!(read(c, 1).unwrap().headers["x-title"], "Sand");

        // Where it goes is read as it is sent.
        let second = serde_json::json!({"url": "https://two.example/"});
        save(c, "Tell", second);
        let (salt, sand) = (read(c, 0).unwrap(), read(c, 1).unwrap());
        assert_eq!(salt.to.url, "https://two.example/");

        let open = |c: &Connection| {
            let kind = [bowerbird_core::WarningKind::WebhookFailed];
            crate::warning::open_of_kinds(c, &kind).unwrap().len()
        };
        let error = |c: &Connection| automation::last_runs(c).unwrap()[&id].webhook_error.clone();
        automation::webhook_tried(c, &salt, Some("500")).unwrap();
        assert_eq!((error(c).as_deref(), open(c)), (Some("500"), 1));
        assert!(read(c, 0).is_some(), "it is tried again");
        // A run that goes well says nothing of a webhook.
        want::add_picked(c, &bus, film("Silt", 3), &none, &places, &adopts, "a").unwrap();
        assert_eq!((error(c).as_deref(), open(c)), (Some("500"), 1));
        automation::webhook_tried(c, &sand, None).unwrap();
        assert_eq!((error(c), open(c)), (None, 0), "a later one was sent");
        assert!(read(c, 1).is_none());

        want::add_picked(c, &bus, film("Reed", 4), &none, &places, &adopts, "a").unwrap();
        let reed = unsent(c).pop().unwrap();
        let mut off = automation::all(c).unwrap().pop().unwrap().1;
        off.enabled = false;
        crate::testing::save_automation(c, &id, &off).unwrap();
        assert!(automation::webhook(c, &reed).unwrap().is_none(), "off");
        let third = serde_json::json!({"url": "https://two.example/"});
        save(c, "Tell", third);
        want::add_picked(c, &bus, film("Rush", 5), &none, &places, &adopts, "a").unwrap();
        let rush = unsent(c).pop().unwrap();
        let rush = automation::webhook(c, &rush).unwrap().unwrap();
        automation::webhook_tried(c, &rush, Some("500")).unwrap();
        crate::testing::delete_automation(c, &id).unwrap();
        assert!(automation::webhook(c, &rush.id).unwrap().is_none() && unsent(c).is_empty());
        let logged = automation::webhook_tried(c, &rush, Some("500")).unwrap();
        assert!(logged.is_empty(), "nobody has it any more");
        assert_eq!(open(c), 0);
        assert!(automation::last_runs(c).unwrap().is_empty());
    }

    /// Each Automation of one event reads the Title's Tags, not the first alone.
    #[test]
    fn every_automation_of_an_event_reads_the_tags() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::testing::store(dir.path());
        store
            .call_at_start(|c| {
                for name in ["one", "two"] {
                    let one = serde_json::from_value(serde_json::json!({
                        "name": name, "triggers": ["title.requested"],
                        "conditions": [{"fact": "tag", "test": "is", "values": ["movie-night"]}],
                        "actions": {"webhook_send": true},
                        "webhook": {"url": "https://one.example/"},
                    }));
                    let id = bowerbird_core::id::AutomationId::new(name);
                    crate::testing::save_automation(c, &id, &one.unwrap()).unwrap();
                }
                let tag = bowerbird_core::Tag::new("movie-night").unwrap();
                let picked = Picked {
                    tags: vec![(tag, bowerbird_core::TagOrigin::Added)],
                    ..Picked::default()
                };
                let (bus, places, adopts) =
                    (EventBus::default(), all_placeable(), adopts_nothing());
                want::add_picked(c, &bus, film("Salt", 1), &picked, &places, &adopts, "a").unwrap();
                let sent = tags_sent(c);
                let tags = vec!["movie-night".to_owned()];
                assert_eq!(
                    sent,
                    [("one".to_owned(), tags.clone()), ("two".to_owned(), tags)]
                );
                Ok(())
            })
            .unwrap();
    }

    /// The Tags each webhook asked for says, by its Automation's name.
    fn tags_sent(c: &Connection) -> Vec<(String, Vec<String>)> {
        let mut sent: Vec<_> = (automation::unsent_webhooks(c).unwrap().iter())
            .map(|new| {
                let content = automation::webhook(c, &new.id).unwrap().unwrap().content;
                let body: serde_json::Value = serde_json::from_str(&content).unwrap();
                let tags = serde_json::from_value(body["title"]["tags"].clone()).unwrap();
                (body["automation"].as_str().unwrap().to_owned(), tags)
            })
            .collect();
        sent.sort();
        sent
    }

    /// A script that fails on some Titles alone reads as failing for as long as its Warning is open:
    /// until a save.
    #[test]
    fn a_failure_stands_with_its_warning_until_a_save() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::testing::store(dir.path());
        store
            .call_at_start(|c| {
                let id = bowerbird_core::id::AutomationId::new("one");
                let item = serde_json::json!({"name": "One", "triggers": ["title.requested"],
                    "code": r#"fn run(event) { if event.title.name == "Salt" { throw "no" } [] }"#});
                let one = serde_json::from_value(item).unwrap();
                crate::testing::save_automation(c, &id, &one).unwrap();
                let bus = EventBus::default();
                for (name, tmdb_id) in [("Salt", 1), ("Sand", 2)] {
                    want::add(c, &bus, film(name, tmdb_id), "a").unwrap();
                }
                let failed = |c: &Connection| automation::last_runs(c).unwrap()[&id].error.is_some();
                let open = |c: &Connection| {
                    let kind = [bowerbird_core::WarningKind::AutomationFailed];
                    crate::warning::open_of_kinds(c, &kind).unwrap().len()
                };
                assert_eq!((failed(c), open(c)), (true, 1), "the last one went well");
                crate::testing::save_automation(c, &id, &one).unwrap();
                assert_eq!((failed(c), open(c)), (false, 0), "saved");
                Ok(())
            })
            .unwrap();
    }

    /// One add fires `title.metadata_refreshed` once: at its match, with its details and the Tags
    /// picked.
    #[test]
    fn an_add_fires_metadata_refreshed_once_with_its_details_and_picked_tags() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::testing::store(dir.path());
        store
            .call_at_start(|c| {
                tell(c, "title.metadata_refreshed", r#"fn run(event) {
                    let title = event.title;
                    if title.genre.contains("Horror") && title.tags.contains("kids") { [webhook_send()] }
                    else { throw "too early" }
                }"#);
                let input = film("Salt", 1);
                let mut metadata = TitleMetadata {
                    ids: input.ids.clone(),
                    ..TitleMetadata::new(Kind::Film, "Salt", None)
                };
                metadata.facts.genres = vec!["Horror".to_owned()];
                let picked = Picked {
                    tags: vec![(bowerbird_core::Tag::new("kids").unwrap(), bowerbird_core::TagOrigin::Added)],
                    described: Some(Box::new(metadata.clone())),
                    ..Picked::default()
                };
                let (bus, places, adopts) = (EventBus::default(), all_placeable(), adopts_nothing());
                let want = want::add_picked(c, &bus, input, &picked, &places, &adopts, "a").unwrap();
                assert!(automation::last_runs(c).unwrap().is_empty(), "no details yet");
                want::match_title(c, &bus, &want.id, &metadata, None, "2026-01-01", 1_767_225_600, &adopts, None)
                    .unwrap();
                assert_eq!(told(c), 1);
                let runs = automation::last_runs(c).unwrap();
                assert!(runs.values().all(|run| run.error.is_none()), "{runs:?}");
                Ok(())
            })
            .unwrap();
    }

    /// Only a save or a delete is known to mend a script.
    #[test]
    fn a_webhook_sent_closes_no_script_warning() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::testing::store(dir.path());
        store
            .call_at_start(|c| {
                use bowerbird_core::WarningKind::{AutomationFailed, WebhookFailed};
                let id = bowerbird_core::id::AutomationId::new("one");
                for kind in [AutomationFailed, WebhookFailed] {
                    crate::warning::automation_failed(c, kind, &id, "Tell", "why").unwrap();
                }
                crate::warning::automation_fixed(c, WebhookFailed, &id, None).unwrap();
                let open = |kind| crate::warning::open_of_kinds(c, &[kind]).unwrap();
                let failed = open(AutomationFailed);
                assert_eq!([failed.len(), open(WebhookFailed).len()], [1, 0]);
                let item = failed[0].item.as_ref().unwrap();
                assert_eq!((item.id.as_str(), item.name.as_str()), ("one", "Tell"));
                Ok(())
            })
            .unwrap();
    }

    /// `title.requested`: a test on a Title of the Library, which has its facts and the rules'
    /// Tags, says what the add of that Title does, which has neither yet.
    #[test]
    fn a_test_at_title_requested_says_what_the_add_does() {
        for (condition, holds) in [
            (r#"matches(title.genre, ["Horror"])"#, false),
            (r#"no_match(title.genre, ["Drama"])"#, false),
            (r#"matches(title.status, ["ended"])"#, false),
            (r#"title.rating == ()"#, true),
            (r#"has_tag(title.tags, ["horror"])"#, false),
            (r#"has_tag(title.tags, ["picked"])"#, true),
            (r#"title.kind == "film""#, true),
            (r#"title.year <= 1999"#, true),
        ] {
            let source = format!(
                "fn run(event) {{ let title = event.title; if {condition} {{ [webhook_send()] }} else {{ [] }} }}"
            );
            let dir = tempfile::tempdir().unwrap();
            let store = crate::testing::store(dir.path());
            store
                .call_at_start(|connection| {
                    let (tested, added) = tested_and_added(connection, &source);
                    assert_eq!((tested, added), (holds, holds), "{condition}");
                    Ok(())
                })
                .unwrap();
        }
    }

    /// Whether `source` sends in the test on a Title of the Library, and at its add.
    fn tested_and_added(c: &mut Connection, source: &str) -> (bool, bool) {
        use bowerbird_automations::Trigger;
        use bowerbird_core::{Tag, TagOrigin};
        let trigger = Trigger::TitleRequested;
        let bus = EventBus::default();
        let actions = serde_json::json!({"tag_add_facts": ["genre"]});
        saved(c, "genre", serde_json::json!([]), actions);
        let add = |c: &mut Connection, name: &str, tmdb_id| {
            let input = NewWant {
                year: Some(1999),
                ..film(name, tmdb_id)
            };
            let mut metadata = TitleMetadata {
                ids: input.ids.clone(),
                ..TitleMetadata::new(Kind::Film, name, Some(1999))
            };
            metadata.facts.genres = vec!["Horror".to_owned()];
            let picked = Picked {
                tags: vec![(Tag::new("picked").unwrap(), TagOrigin::Added)],
                described: Some(Box::new(metadata.clone())),
                ..Picked::default()
            };
            let (places, adopts) = (all_placeable(), adopts_nothing());
            let asked = want::add_picked(c, &bus, input, &picked, &places, &adopts, "a");
            (asked, metadata)
        };

        let (asked, metadata) = add(c, "Salt", 1);
        let want = asked.unwrap();
        let day = "2026-01-01";
        let adopts = adopts_nothing();
        want::match_title(
            c,
            &bus,
            &want.id,
            &metadata,
            None,
            day,
            1_767_225_600,
            &adopts,
            None,
        )
        .unwrap();
        let sample = |trigger| {
            automation::samples_of(c, trigger, &want.title.id)
                .unwrap()
                .remove(0)
        };
        let known = sample(Trigger::TitleIdentified).event.title;
        assert_eq!(known.genre, Some(vec!["Horror".to_owned()]));
        assert!(known.tags.contains(&"horror".to_owned()), "{known:?}");
        let sample = sample(trigger);
        let item = serde_json::json!({"name": "One", "triggers": [trigger], "code": source,
            "webhook": {"url": "https://one.example/"}});
        let one = serde_json::from_value(item).unwrap();
        let outcomes = bowerbird_automations::test(&one, vec![sample]).unwrap();
        assert_eq!(outcomes[0].error, None);

        crate::testing::save_automation(c, &bowerbird_core::id::AutomationId::new("one"), &one)
            .unwrap();
        add(c, "Silt", 2).0.unwrap();
        (outcomes[0].actions.len() == 1, told(c) == 1)
    }

    /// A Title's first details and each later look-up fire `title.metadata_refreshed`, by whatever
    /// way they came, and a match a person or agent picked fires `title.identified`. A Want for a
    /// Title that has its details fires neither.
    #[test]
    fn a_picked_match_fires_identified_and_a_look_up_metadata_refreshed() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::testing::store(dir.path());
        store
            .call_at_start(|connection| {
                fires_by_the_way_it_was_matched(connection);
                Ok(())
            })
            .unwrap();
    }

    fn fires_by_the_way_it_was_matched(c: &mut Connection) {
        const DAY: &str = "2026-01-01";
        let (none, places, adopts) = (Picked::default(), all_placeable(), adopts_nothing());
        let bus = EventBus::default();
        let one = serde_json::from_value(serde_json::json!({
            "name": "Tell", "triggers": ["title.identified", "title.metadata_refreshed"],
            "actions": {"webhook_send": true}, "webhook": {"url": "https://one.example/"},
        }));
        let id = bowerbird_core::id::AutomationId::new("one");
        crate::testing::save_automation(c, &id, &one.unwrap()).unwrap();
        let fired = |c: &Connection| -> Vec<String> {
            (automation::unsent_webhooks(c).unwrap().iter())
                .map(|new| {
                    let content = automation::webhook(c, &new.id).unwrap().unwrap().content;
                    let body: serde_json::Value = serde_json::from_str(&content).unwrap();
                    automation::drop_webhook(c, &new.id).unwrap();
                    body["trigger"].as_str().unwrap().to_owned()
                })
                .collect()
        };
        let (identified, refreshed) = ("title.identified", "title.metadata_refreshed");
        let entry = |tmdb_id| TitleMetadata {
            ids: film("Salt", tmdb_id).ids,
            parts: vec![bowerbird_core::plugin::PartMetadata::default()],
            ..TitleMetadata::new(Kind::Film, "Salt", None)
        };

        let first = [refreshed, identified];
        for (tmdb_id, by_ids, by, expected) in [
            (1, false, None, &[refreshed][..]),
            (2, false, Some("a"), &first),
            (5, true, None, &first),
            (6, true, Some("a"), &first),
        ] {
            let mut input = film(&format!("Salt {tmdb_id}"), tmdb_id);
            if !by_ids {
                input.ids = ExternalIds::default();
            }
            let want = want::add_picked(c, &bus, input, &none, &places, &adopts, "a").unwrap();
            let entry = entry(tmdb_id);
            want::match_title(
                c,
                &bus,
                &want.id,
                &entry,
                None,
                DAY,
                1_767_225_600,
                &adopts,
                by,
            )
            .unwrap();
            assert_eq!(
                fired(c),
                expected,
                "a want's match by {by:?}, added by ids: {by_ids}"
            );
        }
        for (tmdb_id, by, expected) in [(3, None, &[refreshed][..]), (4, Some("a"), &first)] {
            let input = film(&format!("Salt {tmdb_id}"), tmdb_id);
            let (id, _) = want::title_for(c, Kind::Film, &input.name, None, &input.ids)
                .unwrap()
                .unwrap();
            want::match_adopted(c, &bus, &id, &entry(tmdb_id), None, DAY, by).unwrap();
            assert_eq!(fired(c), expected, "a scanned film's match by {by:?}");
            want::add_picked(c, &bus, input, &none, &places, &adopts, "a").unwrap();
            assert!(fired(c).is_empty(), "wanted with its details");
            want::refresh_title(c, &bus, &id, &entry(tmdb_id), DAY).unwrap();
            assert_eq!(fired(c), [refreshed], "looked up again");
            want::rematch(c, &id, &entry(tmdb_id + 10), DAY, Some("a")).unwrap();
            assert_eq!(fired(c), [identified], "another entry picked");
        }
    }

    /// Every trigger can change Tags. One changed as a film is added counts at that add, and makes
    /// one line in Activity.
    #[test]
    fn a_tag_given_at_the_add_places_it() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::testing::store(dir.path());
        store
            .call_at_start(|c| {
                let one = serde_json::from_value(serde_json::json!({
                    "name": "Kids", "triggers": ["title.requested"],
                    "conditions": [{"fact": "year", "test": "is", "values": ["1999"]}],
                    "actions": {"tag_add": ["kids"]},
                }));
                let id = bowerbird_core::id::AutomationId::new("one");
                crate::testing::save_automation(c, &id, &one.unwrap()).unwrap();
                let kids = bowerbird_core::Tag::new("kids").unwrap();
                let nowhere = {
                    let kids = kids.clone();
                    let refused = move |_: &Connection, titles: &[&bowerbird_core::Title], _: Option<&std::collections::HashMap<_, _>>| {
                        Ok((titles.iter())
                            .filter(|title| title.tags.contains(&kids))
                            .map(|title| {
                                let none = want::NoMediaPath { kind: title.kind, none_at_all: false };
                                (title.id.clone(), want::Unplaceable::NoMediaPath(none))
                            })
                            .collect())
                    };
                    std::sync::Arc::new(refused) as UnplaceableOf
                };
                let (bus, none, adopts) = (EventBus::default(), Picked::default(), adopts_nothing());
                for (tmdb_id, year, tagged) in [(1, 1998, false), (2, 1999, true)] {
                    let input = || NewWant {
                        year: Some(year),
                        ..film("Salt", tmdb_id)
                    };
                    let refused = want::add_picked(c, &bus, input(), &none, &nowhere, &adopts, "a");
                    assert_eq!(refused.is_err(), tagged, "{year}: judged with it");
                    if !tagged {
                        continue;
                    }
                    let want = want::add_picked(c, &bus, input(), &none, &all_placeable(), &adopts, "a")
                        .unwrap();
                    assert!(want.title.tags.contains(&kids));
                    let logged: Vec<String> = c
                        .prepare("SELECT json_extract(payload, '$.change') FROM event WHERE name = 'title.tags_updated'")
                        .unwrap()
                        .query_map([], |row| row.get(0))
                        .unwrap()
                        .collect::<Result<_, _>>()
                        .unwrap();
                    assert_eq!(logged, ["tagged kids"]);
                }
                Ok(())
            })
            .unwrap();
    }
}
