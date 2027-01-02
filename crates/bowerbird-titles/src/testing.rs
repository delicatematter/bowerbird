//! A store with every area's tables, as the binary creates them, from their own SQL so
//! tests anywhere follow any change to it: this crate reads other areas' tables.

#[cfg(any(test, feature = "testing"))]
use std::collections::BTreeMap;
use std::path::Path;

#[cfg(any(test, feature = "testing"))]
use bowerbird_automations::Automation;
#[cfg(test)]
use bowerbird_core::date;
#[cfg(any(test, feature = "testing"))]
use bowerbird_core::id::AutomationId;
#[cfg(any(test, feature = "testing"))]
use bowerbird_core::id::EventId;
#[cfg(any(test, feature = "testing"))]
use bowerbird_core::store::StoreError;
#[cfg(any(test, feature = "testing"))]
use bowerbird_core::{Event, store::event_log};
#[cfg(any(test, feature = "testing"))]
use rusqlite::Connection;

use std::sync::{Arc, OnceLock};

use crate::warning::KeepReadOnly;
use bowerbird_core::store::{Store, Tables};

/// The Events logged since `last`, oldest first: [`event_log::last_id`] before the work names it.
#[cfg(any(test, feature = "testing"))]
pub fn logged_since(
    connection: &Connection,
    last: Option<&EventId>,
) -> Result<Vec<Event>, StoreError> {
    let logged = event_log::after(connection, last, u32::MAX)?;
    Ok(logged.into_iter().map(|one| one.event).collect())
}

/// Stores no `keep`: for a test that answers no `read_only` Warning.
pub fn keep_nowhere() -> KeepReadOnly {
    Arc::new(|_, _| Ok(()))
}

/// Refuses what only the engine does: for a test whose title_create never names a new Profile
/// for a Want nor reopens a done one. The engine's [`crate::want::AskAgainOf`] needs a
/// running engine.
pub fn no_ask_again() -> crate::want::AskAgainOf {
    Arc::new(|_, _, _| {
        Box::pin(async {
            Err(bowerbird_core::OperationError::new(
                bowerbird_core::ErrorKind::Internal,
                "this test has no engine to change a profile or search",
            ))
        })
    })
}

/// Refuses removing nothing: for a test with no Config area, whose save it is.
pub fn no_remove_refused<Id: Send + 'static>() -> bowerbird_core::RemoveRefusedOf<Id> {
    Arc::new(|_| Box::pin(async { Ok(std::collections::BTreeMap::new()) }))
}

/// Queues nothing: for a test with no engine, whose Task queue it is.
pub fn no_refresh_queue() -> crate::want::RefreshQueueOf {
    Arc::new(|_, _| Box::pin(async { Ok(0) }))
}

/// `engine.languages` at its default: for a test with no engine, whose setting it is.
pub fn default_languages() -> bowerbird_profiles::LanguagesOf {
    Arc::new(|| vec![bowerbird_core::Language::Original.into()])
}

/// Serves no `match_at`: for a test with no engine, whose Tasks say it.
pub fn no_match_at() -> crate::want::MatchAtOf {
    Arc::new(|| Box::pin(async { Ok(std::collections::HashMap::new()) }))
}

/// Serves no `search_at`: for a test with no engine, whose search pacing it is.
pub fn no_search_at() -> crate::want::SearchAtOf {
    Arc::new(|| Box::pin(async { Ok(crate::want::SearchStarts::default()) }))
}

/// Refuses every pick: for a test with no engine, which keeps the Trackers' answers.
pub fn no_picks() -> crate::want::PickOf {
    fn refused<T: Send + 'static>()
    -> futures::future::BoxFuture<'static, Result<T, bowerbird_core::OperationError>> {
        Box::pin(async {
            Err(bowerbird_core::OperationError::new(
                bowerbird_core::ErrorKind::Internal,
                "this test has no engine to pick a release",
            ))
        })
    }
    crate::want::PickOf {
        listed: Arc::new(|_| refused()),
        take: Arc::new(|_, _, _| refused()),
        described: Arc::new(|_, _| Box::pin(async { None })),
    }
}

/// Judges no file: for a test with no engine, which measures files.
pub fn nothing_judged() -> crate::want::JudgedOf {
    Arc::new(|_, _, _| Ok(std::collections::HashMap::new()))
}

/// What a test with no engine serves a Want with: every Title placeable, a Tracker, no
/// file judged.
pub fn served() -> crate::want::Served {
    crate::want::Served {
        unplaceable_of: crate::want::all_placeable(),
        has_tracker: Arc::new(|_| true),
        is_searched: Arc::new(|_| true),
        judged_of: nothing_judged(),
    }
}

/// One area's tables, by crate.
macro_rules! area {
    ($area:literal, $folder:literal) => {
        Tables {
            area: $area,
            sql: include_str!(concat!("../../", $folder, "/tables.sql")),
        }
    };
}

/// `main.rs`'s `AREAS`, which a test there checks.
pub const AREAS: &[Tables] = &[
    crate::TABLES,
    area!("events", "bowerbird/src/events"),
    area!("auth", "bowerbird-auth"),
    area!("engine", "bowerbird-engine"),
    area!("library", "bowerbird-library"),
    area!("schedules", "bowerbird-engine/src/schedules"),
    area!("onboarding", "bowerbird/src/onboarding"),
    area!("feedback", "bowerbird/src/feedback"),
    area!("trackers", "bowerbird-trackers"),
    area!("compare", "bowerbird-compare"),
    area!("lists", "bowerbird-lists"),
];

/// Puts an Automation in force and does what its save does.
#[cfg(any(test, feature = "testing"))]
pub fn save_automation(
    connection: &rusqlite::Connection,
    id: &AutomationId,
    automation: &Automation,
) -> Result<(), StoreError> {
    fake_automations(connection, |all| {
        all.insert(id.clone(), automation.clone());
    })?;
    crate::automation::saved(connection, id, automation)
}

#[cfg(any(test, feature = "testing"))]
pub fn delete_automation(
    connection: &rusqlite::Connection,
    id: &AutomationId,
) -> Result<(), StoreError> {
    fake_automations(connection, |all| {
        all.remove(id);
    })?;
    crate::automation::deleted(connection, id)
}

#[cfg(any(test, feature = "testing"))]
fn fake_automations(
    connection: &rusqlite::Connection,
    change: impl FnOnce(&mut BTreeMap<AutomationId, Automation>),
) -> Result<(), StoreError> {
    let mut all: BTreeMap<_, _> = crate::automation::all(connection)?.into_iter().collect();
    change(&mut all);
    let set = "SELECT fake_config('automation', ?1)";
    Ok(connection.query_row(set, [serde_json::to_string(&all)?], |_| Ok(()))?)
}

/// The Automations a new install starts with.
#[cfg(feature = "testing")]
#[allow(
    clippy::expect_used,
    reason = "for tests: a shipped file that does not read fails one"
)]
pub fn shipped_automations() -> Vec<(
    bowerbird_core::id::AutomationId,
    bowerbird_automations::Automation,
)> {
    (bowerbird_automations::SHIPPED.iter())
        .map(|(id, yaml)| {
            let one = serde_saphyr::from_str(yaml).expect("a shipped automation reads");
            (bowerbird_core::id::AutomationId::new(*id), one)
        })
        .collect()
}

/// [`store`] with [`shipped_automations`] in it.
#[cfg(feature = "testing")]
#[allow(
    clippy::expect_used,
    reason = "for tests: a store that does not take them fails one"
)]
pub fn store_with_automations(dir: impl AsRef<Path>) -> Store {
    let store = store(dir);
    store
        .call_at_start(|connection| {
            (shipped_automations().iter())
                .try_for_each(|(id, one)| save_automation(connection, id, one))
        })
        .expect("the store takes them");
    store
}

/// `bowerbird.db` in `dir`.
#[allow(
    clippy::expect_used,
    reason = "for tests: a store that does not open fails one"
)]
pub fn store(dir: impl AsRef<Path>) -> Store {
    /// A new store's file, the first one made. Making and checking every table was a quarter
    /// of a test's time.
    static NEW: OnceLock<Vec<u8>> = OnceLock::new();
    let path = dir.as_ref().join("bowerbird.db");
    if path.exists() {
        return Store::open(path, AREAS).expect("the test store opens");
    }
    let new = NEW.get_or_init(|| {
        let store = Store::open(path.clone(), AREAS).expect("the new store opens");
        store
            .call_at_start(|connection| {
                // Out of the WAL and into the file.
                Ok(connection.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")?)
            })
            .expect("the new store is written");
        drop(store);
        std::fs::read(&path).expect("the new store is read")
    });
    if !path.exists() {
        std::fs::create_dir_all(dir).expect("the test folder is made");
        std::fs::write(&path, new).expect("the test store is written");
    }
    Store::open_copy(&path).expect("the test store opens")
}

#[cfg(test)]
/// An Event logged at `at` (Unix seconds), `extra` added to its payload.
pub(crate) fn event_at(connection: &Connection, at: i64, extra: &[(&str, &str)]) -> EventId {
    let mut payload = serde_json::to_value(Event::HistoryPruned { events: 1, jobs: 0 }).unwrap();
    for (key, value) in extra {
        payload[*key] = serde_json::json!(value);
    }
    let id = EventId::generate();
    connection
        .execute(
            "INSERT INTO event (id, seq, happened_at, name, payload)
             VALUES (?1, (SELECT coalesce(max(seq), 0) + 1 FROM event), ?2, 'history.pruned', ?3)",
            (&id, date::timestamp(at), payload.to_string()),
        )
        .unwrap();
    id
}

#[cfg(test)]
/// For Retention's tests, which name rows by short ids no Record would read and look only
/// at the columns: the body is not a whole `TitleRecord`.
pub(crate) fn title(connection: &Connection, id: &str) {
    connection
        .execute(
            "INSERT INTO title (id, body) VALUES (?1, json_object('id', ?1))",
            [id],
        )
        .unwrap();
}

#[cfg(test)]
/// A Job for `parts` (created as needed) ended at `at`. Its bodies copy the engine's
/// `JobRecord` and `StepRecord`, which this crate cannot see: keep them in step.
pub(crate) fn job(
    connection: &Connection,
    id: &str,
    title_id: &str,
    parts: &[&str],
    state: &str,
    at: i64,
) {
    connection
        .execute(
            "INSERT INTO job (id, title_id, body) VALUES (?1, ?2, json_object('id', ?1,
                 'title_id', ?2, 'want_id', NULL, 'stage', 'decide', 'state', ?3,
                 'release', NULL, 'offered', json_array(),
                 'client_download_id', NULL, 'seeding_since', NULL, 'searches', 1,
                 'started_at', ?4, 'updated_at', ?4, 'choose_at', NULL,
                 'replaced', json_array()))",
            (id, title_id, state, date::timestamp(at)),
        )
        .unwrap();
    for part in parts {
        connection
            .execute(
                "INSERT OR IGNORE INTO part (id, title_id, body)
                 VALUES (?1, ?2, json_object('id', ?1, 'state', 'missing'))",
                (part, title_id),
            )
            .unwrap();
        connection
            .execute(
                "INSERT INTO job_part (job_id, part_id) VALUES (?1, ?2)",
                (id, part),
            )
            .unwrap();
    }
    connection
        .execute(
            "INSERT INTO step_result (id, job_id, body) VALUES (?1 || '_step', ?1,
                 json_object('id', ?1 || '_step', 'job_id', ?1, 'stage', 'decide', 'step', 'judge',
                     'outcome', 'accepted', 'reason', '', 'happened_at', ?2))",
            (id, date::timestamp(at)),
        )
        .unwrap();
}

#[cfg(test)]
pub(crate) fn ids(connection: &Connection, sql: &str) -> Vec<String> {
    let mut statement = connection.prepare(sql).unwrap();
    statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}
