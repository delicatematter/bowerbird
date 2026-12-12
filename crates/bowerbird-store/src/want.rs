//! Want, Title and Part rows.
//!
//! An `_in` function runs in the caller's transaction. `add_in` returns its Events to
//! publish; `ask_in` and `set_title_in` log none, for a caller that logs one Event for many.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::str::FromStr;

use bowerbird_core::id::{IndexerId, JobId, PartId, ProfileId, RootId, TitleId, WantId};
use bowerbird_core::plugin::{
    DownloadProgress, PartMetadata, ReleaseDates, ShowType, TitleMetadata,
};
use bowerbird_core::title::comparable;
use bowerbird_core::{
    AbsoluteNumbers, Announced, CollectedRelease, Collecting, Event, EventBus, ExternalIds,
    FileNumbering, Kind, LoggedEvent, Part, PartActivity, PartChange, PartNumber, PartState,
    Quality, Resolution, Scope, Selection, Tag, Title, Want, WantProgress, WantState, WarningKind,
    WouldTake,
};
use rusqlite::ToSql;
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row};
use schemars::JsonSchema;
use serde::Serialize;

use crate::event_log;
use crate::store::StoreError;
use crate::tag;
use crate::warning;

/// A Want to add, with the Title as the user named it.
#[derive(Debug, Clone)]
pub struct NewWant {
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
    pub ids: ExternalIds,
    pub scope: Scope,
    pub profile_id: ProfileId,
}

/// Adds a Want, unmatched until a metadata source matches it, and publishes `want_added`.
/// It reuses a Title that is the same as the one named, such as one `library_scan` adopted
/// or a Want before it held, so files on disk are not fetched again; a removed Title comes
/// back. When the Title already has a Want, that Want takes this Scope and Profile
/// instead (`want_changed`): one Want per Title.
pub fn add(
    connection: &mut Connection,
    bus: &EventBus,
    input: NewWant,
) -> Result<Want, StoreError> {
    let transaction = connection.transaction()?;
    let (id, logged) = add_in(&transaction, input, None)?;
    let want = snapshot(&transaction, &id, &logged)?;
    transaction.commit()?;
    publish(bus, logged);
    Ok(want)
}

/// `caller` (as Events name it) just added a Want with this Profile.
pub fn set_last_profile(
    connection: &Connection,
    caller: &str,
    profile_id: &ProfileId,
) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO last_profile (caller, profile_id) VALUES (?1, ?2)
         ON CONFLICT (caller) DO UPDATE SET profile_id = excluded.profile_id",
        (caller, profile_id.as_str()),
    )?;
    Ok(())
}

/// The Profile of the Want `caller` added last.
pub fn last_profile(
    connection: &Connection,
    caller: &str,
) -> Result<Option<ProfileId>, StoreError> {
    Ok(connection
        .query_row(
            "SELECT profile_id FROM last_profile WHERE caller = ?1",
            [caller],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .map(ProfileId::new))
}

/// [`add`] in the caller's transaction, for `title_id` when given rather than the Title
/// `input` names; publish the Events after commit.
pub(crate) fn add_in(
    transaction: &Connection,
    input: NewWant,
    title_id: Option<TitleId>,
) -> Result<(WantId, Vec<LoggedEvent>), StoreError> {
    let asked = ask_in(transaction, input, title_id)?;
    let want = get(transaction, &asked.want_id)?;
    let title_id = want.title.id.clone();
    let event = if asked.created {
        Event::WantAdded { want }
    } else {
        Event::WantChanged {
            want,
            change: "asked again".into(),
        }
    };
    let mut logged = vec![event_log::append(transaction, &event)?];
    if !asked.created {
        logged.extend(fulfil(transaction, &title_id)?);
    }
    Ok((asked.want_id, logged))
}

/// What [`ask_in`] did.
#[derive(Debug)]
pub struct Asked {
    pub want_id: WantId,
    /// False when the Title's open Want was changed instead; [`fulfil`] it then.
    pub created: bool,
}

/// [`add`] in the caller's transaction, logging nothing: for a caller that logs one Event
/// for many. Asks for `title_id` when given rather than the Title `input` names.
pub fn ask_in(
    transaction: &Connection,
    input: NewWant,
    title_id: Option<TitleId>,
) -> Result<Asked, StoreError> {
    check_scope(input.kind, &input.scope)?;
    let named = Named {
        kind: input.kind,
        name: &input.name,
        year: input.year,
        ids: &input.ids,
    };
    let found = match title_id {
        Some(id) => Some(id),
        None => find_title(transaction, &named, None)?,
    };
    let title_id = match found {
        Some(id) => {
            take_pick(transaction, &id, &named)?;
            id
        }
        None => insert_title(transaction, &named)?,
    };
    transaction.execute(
        "UPDATE title SET profile_id = ?2, never_upgrade = 0, follow = ?3, removed_at = NULL
         WHERE id = ?1",
        (
            &title_id,
            input.profile_id.as_str(),
            follows(input.kind, &input.scope),
        ),
    )?;
    // Asked (again), perhaps with ids now: the worker tries once more, even on a Title an
    // earlier match left waiting for a pick.
    transaction.execute("UPDATE title SET needs_pick = 0 WHERE id = ?1", [&title_id])?;
    match held_by(transaction, &title_id, None)? {
        Some(id) => {
            let today = bowerbird_core::date::today();
            set_scope(transaction, &id, &input.scope, &today)?;
            Ok(Asked {
                want_id: id,
                created: false,
            })
        }
        None => {
            forget_would_take_of(transaction, &title_id)?;
            let id = WantId::generate();
            transaction.execute(
                "INSERT INTO want (id, title_id, scope) VALUES (?1, ?2, ?3)",
                (&id, &title_id, serde_json::to_string(&input.scope)?),
            )?;
            Ok(Asked {
                want_id: id,
                created: true,
            })
        }
    }
}

/// A show with `future` on follows: its newly announced episodes are wanted by themselves.
fn follows(kind: Kind, scope: &Scope) -> bool {
    kind.is_show() && scope.future
}

/// The Want as it is, or as its `want_fulfilled` left it when that is among `logged`.
fn snapshot(
    connection: &Connection,
    id: &WantId,
    logged: &[LoggedEvent],
) -> Result<Want, StoreError> {
    for logged in logged {
        if let Event::WantFulfilled { want, .. } = &logged.event
            && want.id == *id
        {
            return Ok(want.clone());
        }
    }
    get(connection, id)
}

fn publish(bus: &EventBus, logged: Vec<LoggedEvent>) {
    for event in logged {
        bus.publish(event);
    }
}

/// Fills an unmatched Want's Title from a metadata source and adds the Parts it lacks,
/// each `missing` or `unreleased` by its release dates on `today`. When the metadata names
/// another Title that is the same, the Want moves to that one and its own empty Title is
/// dropped. Publishes `want_matched`, and `want_fulfilled` when everything is already on
/// disk; the Want returned is then the one that went.
pub fn match_title(
    connection: &mut Connection,
    bus: &EventBus,
    id: &WantId,
    metadata: &TitleMetadata,
    today: &str,
) -> Result<Want, StoreError> {
    let transaction = connection.transaction()?;
    let mut want = get(&transaction, id)?;
    if want.matched {
        return Err(StoreError::Conflict(format!(
            "want {id} is already matched"
        )));
    }
    if metadata.kind != want.title.kind {
        return Err(StoreError::Conflict(format!(
            "want {id} is a {}, the match a {}",
            want.title.kind, metadata.kind
        )));
    }
    let named = Named {
        kind: metadata.kind,
        name: &metadata.name,
        year: metadata.year,
        ids: &metadata.ids,
    };
    if let Some(same) = find_title(&transaction, &named, Some(&want.title.id))? {
        refuse_held(&transaction, &same, Some(id))?;
        let own = want.title.id;
        transaction.execute(
            "UPDATE title SET (profile_id, follow, removed_at, never_upgrade) =
                 (SELECT profile_id, follow, NULL, 0 FROM title WHERE id = ?2)
             WHERE id = ?1",
            (&same, &own),
        )?;
        transaction.execute("UPDATE want SET title_id = ?2 WHERE id = ?1", (&id, &same))?;
        transaction.execute(
            "DELETE FROM title WHERE id = ?1
             AND NOT EXISTS (SELECT 1 FROM part WHERE title_id = ?1)",
            [&own],
        )?;
        set_kind(&transaction, &same, metadata.kind)?;
        want = get(&transaction, id)?;
    }
    transaction.execute(
        "UPDATE title SET name = ?2, year = COALESCE(?3, year), tmdb_id = COALESCE(?4, tmdb_id),
         imdb_id = COALESCE(?5, imdb_id), tvdb_id = COALESCE(?6, tvdb_id),
         poster = COALESCE(?7, poster), aliases = ?8, show_type = ?9, needs_pick = 0,
         metadata_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now') WHERE id = ?1",
        (
            &want.title.id,
            &metadata.name,
            metadata.year,
            sql_id(metadata.ids.tmdb_id)?,
            &metadata.ids.imdb_id,
            sql_id(metadata.ids.tvdb_id)?,
            &metadata.poster,
            aliases_json(&metadata.aliases)?,
            show_type(metadata),
        ),
    )?;
    tag::classify_title(&transaction, &want.title.id, metadata)?;
    // A reused Title may hold Parts already: what a scan adopted, or an earlier Want's
    // Parts, skipped under its Scope rather than this one's.
    let merged = merge_parts(
        &transaction,
        &want.title.id,
        &want.scope,
        metadata,
        Announced::Before,
        today,
    )?;
    let unlisted = warn_unlisted(&transaction, &want.title.id, Some(id), &merged.unlisted)?;
    apply_scope(&transaction, &want.title.id, &want.scope, today)?;
    transaction.execute(
        "UPDATE want SET matched_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now') WHERE id = ?1",
        [&id],
    )?;
    let matched = get(&transaction, id)?;
    let mut logged = vec![event_log::append(
        &transaction,
        &Event::WantMatched { want: matched },
    )?];
    logged.extend(unlisted);
    logged.extend(fulfil(&transaction, &want.title.id)?);
    let want = snapshot(&transaction, id, &logged)?;
    transaction.commit()?;
    publish(bus, logged);
    Ok(want)
}

/// Marks an unmatched Want as needing a pick and publishes `want_changed`, unless it
/// already was, or is gone or matched by now.
pub fn mark_needs_pick(
    connection: &mut Connection,
    bus: &EventBus,
    id: &WantId,
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    let changed = transaction.execute(
        "UPDATE title SET needs_pick = 1 WHERE needs_pick = 0
         AND id = (SELECT title_id FROM want WHERE id = ?1 AND matched_at IS NULL)",
        [id],
    )?;
    if changed == 0 {
        return Ok(());
    }
    let want = get(&transaction, id)?;
    let logged = event_log::append(
        &transaction,
        &Event::WantChanged {
            want,
            change: "needs a pick".into(),
        },
    )?;
    transaction.commit()?;
    bus.publish(logged);
    Ok(())
}

/// Marks the Want live or shadowed and publishes `want_changed` when that changed.
pub fn set_live(
    connection: &mut Connection,
    bus: &EventBus,
    id: &WantId,
    live: bool,
) -> Result<Want, StoreError> {
    let transaction = connection.transaction()?;
    let changed = transaction.execute(
        "UPDATE want SET live = ?2 WHERE id = ?1 AND live != ?2",
        (id, live),
    )?;
    if changed == 0 {
        return get(&transaction, id);
    }
    if live {
        forget_would_take_of(&transaction, &want_title(&transaction, id)?)?;
    }
    let want = get(&transaction, id)?;
    let change = if live { "live" } else { "shadowed" };
    let logged = event_log::append(
        &transaction,
        &Event::WantChanged {
            want: want.clone(),
            change: change.into(),
        },
    )?;
    transaction.commit()?;
    bus.publish(logged);
    Ok(want)
}

/// Keeps a shadowed Job's choice on each Part it holds, `decided_at` now.
pub fn set_would_take(connection: &Connection, would_take: &WouldTake) -> Result<(), StoreError> {
    let ids: Vec<&str> = would_take.part_ids.iter().map(|id| id.as_str()).collect();
    connection.execute(
        "UPDATE part
         SET would_take = json_set(?2, '$.decided_at', strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
         WHERE id IN (SELECT value FROM json_each(?1))",
        (
            serde_json::to_string(&ids)?,
            serde_json::to_string(would_take)?,
        ),
    )?;
    Ok(())
}

/// A Job searched for these Parts, or judged what a Feed offered for them, just now.
pub fn set_searched(connection: &Connection, ids: &[PartId]) -> Result<(), StoreError> {
    let ids: Vec<&str> = ids.iter().map(PartId::as_str).collect();
    connection.execute(
        "UPDATE part SET searched_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE id IN (SELECT value FROM json_each(?1))",
        [serde_json::to_string(&ids)?],
    )?;
    Ok(())
}

/// Fills `searched_at` from the Parts in its Scope.
pub fn with_searched_at(connection: &Connection, want: &mut Want) -> Result<(), StoreError> {
    want.searched_at = connection.query_row(
        "SELECT max(searched_at) FROM part WHERE title_id = ?1 AND state != ?2",
        (&want.title.id, PartState::Skipped.as_str()),
        |row| row.get(0),
    )?;
    Ok(())
}

/// Fills `missed` from the engine's step results: for each missing Part whose latest Job
/// failed at Decide, that Job's last `choose` detail. Read, not stored again: a folded Job
/// keeps only its latest search's steps, so this is always the last look.
pub fn with_missed(connection: &Connection, wants: &mut [Want]) -> Result<(), StoreError> {
    // The engine's tables; a store run without the engine (some tests) has none.
    let engine: bool = connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'step_result')",
        [],
        |row| row.get(0),
    )?;
    if !engine {
        return Ok(());
    }
    let mut statement = connection.prepare(
        "SELECT (SELECT detail FROM step_result
                 WHERE job_id = job.id AND step = 'choose' ORDER BY id DESC LIMIT 1)
         FROM job
         WHERE job.state = 'failed' AND job.id IN (
             SELECT (SELECT max(job_id) FROM job_part WHERE part_id = part.id)
             FROM part WHERE part.title_id = ?1 AND part.state = ?2)
         ORDER BY job.id DESC",
    )?;
    for want in wants {
        let rows = statement.query_map((&want.title.id, PartState::Missing.as_str()), |row| {
            row.get::<_, Option<String>>(0)
        })?;
        want.missed.clear();
        for detail in rows {
            let Some(detail) = detail? else { continue };
            // An old detail that no longer parses costs its Want the reason, not the read.
            let missed =
                serde_json::from_str::<serde_json::Value>(&detail).and_then(|mut value| {
                    if value.get("name").and_then(serde_json::Value::as_str) != Some("missed") {
                        return Ok(None);
                    }
                    serde_json::from_value(value["missed"].take()).map(Some)
                });
            match missed {
                Ok(Some(missed)) => want.missed.push(missed),
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(%error, title_id = %want.title.id, "unreadable missed detail");
                }
            }
        }
    }
    Ok(())
}

/// Fills `collecting` from the engine's collecting Jobs for each Want's Title.
pub fn with_collecting(connection: &Connection, wants: &mut [Want]) -> Result<(), StoreError> {
    if !has_table(connection, "collected_release")? {
        return Ok(());
    }
    let mut jobs = connection.prepare(
        "SELECT id, choose_at FROM job
         WHERE title_id = ?1 AND state = 'running' AND choose_at IS NOT NULL
         ORDER BY id DESC",
    )?;
    // One row per name: two Indexers offering the same file are one Release to a person.
    // Ranked as `rank` does up to seeders, which are not kept: Level, on target, distance,
    // the larger, then a PROPER or REPACK.
    let mut kept = connection.prepare(
        "SELECT json_extract(release, '$.name') AS name, group_concat(DISTINCT indexer_id),
             min(published_at), min(level), max(on_target), max(quality), max(bytes_per_hour)
         FROM collected_release
         WHERE part_id IN (SELECT part_id FROM job_part WHERE job_id = ?1)
         GROUP BY name
         ORDER BY min(level), max(on_target) DESC, min(distance) IS NULL, min(distance),
             max(bytes_per_hour) DESC,
             name LIKE '%.PROPER.%' OR name LIKE '%.REPACK.%' DESC,
             min(published_at), name",
    )?;
    for want in wants {
        let found = jobs
            .query_map([&want.title.id], |row| {
                Ok((row.get::<_, JobId>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        want.collecting.clear();
        for (job_id, choose_at) in found {
            let collected = kept
                .query_map([&job_id], |row| {
                    let indexers: Option<String> = row.get(1)?;
                    let quality: Option<String> = row.get(5)?;
                    let bytes_per_hour: Option<i64> = row.get(6)?;
                    Ok(CollectedRelease {
                        name: row.get::<_, Option<String>>(0)?.unwrap_or_default(),
                        indexers: indexers
                            .iter()
                            .flat_map(|ids| ids.split(','))
                            .map(IndexerId::new)
                            .collect(),
                        published_at: row.get(2)?,
                        level: level_number(row.get(3)?),
                        on_target: row.get(4)?,
                        quality: quality.and_then(|q| serde_json::from_str(&q).ok()),
                        bytes_per_hour: bytes_per_hour.and_then(|b| u64::try_from(b).ok()),
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            let Some(best) = collected.first() else {
                continue;
            };
            want.collecting.push(Collecting {
                job_id,
                choose_at,
                releases: u32::try_from(collected.len()).unwrap_or(u32::MAX),
                best: best.name.clone(),
                level: best.level,
                on_target: best.on_target,
                collected,
            });
        }
    }
    Ok(())
}

/// Stored 0 best; shown 1 best.
fn level_number(stored: i64) -> u32 {
    u32::try_from(stored + 1).unwrap_or(u32::MAX)
}

/// Whether the engine's tables are there; a store run without the engine (some tests) has
/// none.
fn has_table(connection: &Connection, name: &str) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = ?1)",
        [name],
        |row| row.get(0),
    )?)
}

/// Each Part of the Title with whether its Job is collecting and its Download queued.
fn activity(connection: &Connection, title_id: &TitleId) -> Result<Vec<PartActivity>, StoreError> {
    let choosing = if has_table(connection, "job_part")? {
        "EXISTS (SELECT 1 FROM job_part JOIN job ON job.id = job_part.job_id
             WHERE job_part.part_id = part.id AND job.state = 'running'
             AND job.choose_at IS NOT NULL AND job.stage IN ('search', 'decide'))"
    } else {
        "0"
    };
    let mut statement = connection.prepare(&format!(
        "SELECT state, {choosing},
             coalesce(json_extract(download, '$.state') = 'queued', 0)
         FROM part WHERE title_id = ?1"
    ))?;
    let rows = statement.query_map([title_id], |row| {
        Ok(PartActivity {
            state: parsed(row, 0)?,
            choosing: row.get(1)?,
            queued: row.get(2)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The state of the Want open for each Title, by Title; none for a Title without one.
pub fn want_states(
    connection: &Connection,
    title_ids: &[TitleId],
) -> Result<HashMap<TitleId, WantState>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT title.needs_pick, want.matched_at IS NOT NULL FROM want
         JOIN title ON title.id = want.title_id WHERE want.title_id = ?1",
    )?;
    let mut states = HashMap::new();
    for title_id in title_ids {
        let Some((needs_pick, matched)) = statement
            .query_row([title_id], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?
        else {
            continue;
        };
        let progress = WantProgress::of(activity(connection, title_id)?);
        states.insert(
            title_id.clone(),
            WantState::of(needs_pick, matched, &progress),
        );
    }
    Ok(states)
}

/// A file is in the Library for it now, so no shadowed choice stands in for one.
pub fn forget_would_take(connection: &Connection, id: &PartId) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE part SET would_take = NULL WHERE id = ?1 AND would_take IS NOT NULL",
        [id],
    )?;
    Ok(())
}

/// A shadowed choice belongs to the Want that made it: it goes when that Want ends or goes
/// live, so a later Want for the Title starts from what is on disk.
fn forget_would_take_of(connection: &Connection, title_id: &TitleId) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE part SET would_take = NULL WHERE title_id = ?1 AND would_take IS NOT NULL",
        [title_id],
    )?;
    Ok(())
}

/// Shadow mode is off, so no shadowed choice stands for a file any more.
pub fn forget_all_would_take(connection: &Connection) -> Result<usize, StoreError> {
    Ok(connection.execute(
        "UPDATE part SET would_take = NULL WHERE would_take IS NOT NULL",
        [],
    )?)
}

/// The Quality each Part's shadowed choice has; `shadowed_only` leaves out Parts whose
/// Title's Want is live.
pub fn would_take_quality(
    connection: &Connection,
    title_id: Option<&TitleId>,
    shadowed_only: bool,
) -> Result<HashMap<PartId, Quality>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT part.id, part.would_take FROM part
         WHERE part.would_take IS NOT NULL AND (?1 IS NULL OR part.title_id = ?1)
             AND NOT (?2 AND EXISTS (
                 SELECT 1 FROM want WHERE want.title_id = part.title_id AND want.live))",
    )?;
    let rows = statement.query_map((title_id.map(TitleId::as_str), shadowed_only), |row| {
        let text: String = row.get(1)?;
        let would_take: WouldTake = serde_json::from_str(&text).map_err(|e| invalid(1, e))?;
        Ok((row.get::<_, PartId>(0)?, would_take.quality))
    })?;
    Ok(rows.collect::<Result<HashMap<PartId, Quality>, rusqlite::Error>>()?)
}

/// Each shadowed choice standing for the Title's Parts, newest first, with the Parts that
/// still carry it.
pub fn would_take_of(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<Vec<WouldTake>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT id, would_take FROM part WHERE title_id = ?1 AND would_take IS NOT NULL
         ORDER BY season, number, id",
    )?;
    let rows = statement.query_map([title_id], |row| {
        let text: String = row.get(1)?;
        let would_take: WouldTake = serde_json::from_str(&text).map_err(|e| invalid(1, e))?;
        Ok((row.get::<_, PartId>(0)?, would_take))
    })?;
    let mut by_job: Vec<WouldTake> = Vec::new();
    for row in rows {
        let (part_id, would_take) = row?;
        match by_job
            .iter_mut()
            .find(|known| known.job_id == would_take.job_id)
        {
            Some(known) => known.part_ids.push(part_id),
            None => by_job.push(WouldTake {
                part_ids: vec![part_id],
                ..would_take
            }),
        }
    }
    by_job.sort_by(|a, b| b.job_id.cmp(&a.job_id));
    Ok(by_job)
}

/// What [`refresh_title`] changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Refreshed {
    pub added: Vec<PartId>,
    /// Parts whose release dates changed.
    pub redated: Vec<PartId>,
    /// The Want a followed show got for its new episodes.
    pub wanted: Option<WantId>,
    /// Parts with a file on disk the metadata no longer lists; a `parts_unlisted`
    /// Warning names them.
    pub unlisted: Vec<PartId>,
}

/// Brings a matched Title's Parts up to date with its metadata. A Part the metadata has
/// and the Title lacks (by season and number) is added as [`Announced::Later`]: its Want's
/// Scope decides, or without a Want whether the Title is followed. A followed show with no
/// Want gets one for its new episodes, with the Title's Profile. An existing Part only
/// gets its new release dates, never a new state, since it may be mid-Job or in the
/// Library. Parts the metadata dropped stay: a file may hold one.
pub fn refresh_title(
    connection: &mut Connection,
    bus: &EventBus,
    title_id: &TitleId,
    metadata: &TitleMetadata,
    today: &str,
) -> Result<Refreshed, StoreError> {
    let transaction = connection.transaction()?;
    let (refreshed, logged) =
        refresh_in(&transaction, title_id, metadata, Announced::Later, today)?;
    transaction.commit()?;
    publish(bus, logged);
    Ok(refreshed)
}

/// [`refresh_title`] in the caller's transaction; publish the Events after commit.
/// `announced` is when Parts the Title lacks became known: [`Announced::Before`] at a first
/// match, so following a show never fetches its back catalogue.
fn refresh_in(
    transaction: &Connection,
    title_id: &TitleId,
    metadata: &TitleMetadata,
    announced: Announced,
    today: &str,
) -> Result<(Refreshed, Vec<LoggedEvent>), StoreError> {
    let title = title(transaction, title_id)?;
    let want = match held_by(transaction, title_id, None)? {
        Some(id) => Some(get(transaction, &id)?),
        None => None,
    };
    if want.as_ref().is_some_and(|want| !want.matched) {
        return Err(StoreError::Conflict(format!(
            "title {title_id} has a Want not matched yet"
        )));
    }
    // Ids a source learns later, such as a new show's TVDB id, fill in; none is lost.
    transaction.execute(
        "UPDATE title SET tmdb_id = COALESCE(?2, tmdb_id), imdb_id = COALESCE(?3, imdb_id),
         tvdb_id = COALESCE(?4, tvdb_id), poster = COALESCE(?5, poster),
         aliases = ?6, show_type = ?7, metadata_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE id = ?1",
        (
            title_id,
            sql_id(metadata.ids.tmdb_id)?,
            &metadata.ids.imdb_id,
            sql_id(metadata.ids.tvdb_id)?,
            &metadata.poster,
            aliases_json(&metadata.aliases)?,
            show_type(metadata),
        ),
    )?;
    tag::classify_title(transaction, title_id, metadata)?;
    let followed = Scope {
        selection: Selection::Chosen {
            seasons: BTreeSet::new(),
            parts: BTreeSet::new(),
        },
        future: title.follow,
        specials: false,
    };
    let scope = want.as_ref().map_or(&followed, |want| &want.scope);
    let mut refreshed = merge_parts(transaction, title_id, scope, metadata, announced, today)?;
    let want_id = want.as_ref().map(|want| &want.id);
    let mut logged = warn_unlisted(transaction, title_id, want_id, &refreshed.unlisted)?;
    if want.is_none() && !title.removed {
        let new = parts(transaction, title_id)?
            .into_iter()
            .filter(|part| refreshed.added.contains(&part.id) && part.state != PartState::Skipped);
        let numbers: BTreeSet<PartNumber> = new
            .filter_map(|part| {
                Some(PartNumber {
                    season: part.season?,
                    number: part.number?,
                })
            })
            .collect();
        if !numbers.is_empty() && title.profile_id.is_some() {
            let scope = Scope {
                selection: Selection::Chosen {
                    seasons: BTreeSet::new(),
                    parts: numbers,
                },
                future: true,
                specials: false,
            };
            let id = WantId::generate();
            transaction.execute(
                "INSERT INTO want (id, title_id, scope, matched_at)
                 VALUES (?1, ?2, ?3, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))",
                (&id, title_id, serde_json::to_string(&scope)?),
            )?;
            let want = get(transaction, &id)?;
            logged.push(event_log::append(transaction, &Event::WantAdded { want })?);
            refreshed.wanted = Some(id);
        }
    }
    Ok((refreshed, logged))
}

/// Fills a Title a scan adopted, which has no Want, from the metadata source: its name,
/// year, ids, poster, aliases and Tags, and its Parts as a refresh adds them, so what is not
/// on disk is `skipped`. Publishes `title_changed`. The same Title under another row is a
/// conflict: two rows may both hold files, and merging them is a person's call.
pub fn match_adopted(
    connection: &mut Connection,
    bus: &EventBus,
    title_id: &TitleId,
    metadata: &TitleMetadata,
    today: &str,
) -> Result<Title, StoreError> {
    let transaction = connection.transaction()?;
    let adopted = title(&transaction, title_id)?;
    if held_by(&transaction, title_id, None)?.is_some() {
        return Err(StoreError::Conflict(format!(
            "title {title_id} has a Want; want_match matches it"
        )));
    }
    if adopted.kind.is_show() != metadata.kind.is_show() {
        return Err(StoreError::Conflict(format!(
            "title {title_id} is a {}, the match a {}",
            adopted.kind, metadata.kind
        )));
    }
    let named = Named {
        kind: metadata.kind,
        name: &metadata.name,
        year: metadata.year,
        ids: &metadata.ids,
    };
    if let Some(same) = find_title(&transaction, &named, Some(title_id))? {
        return Err(StoreError::Conflict(format!(
            "title {same} is this {} already",
            metadata.kind
        )));
    }
    transaction.execute(
        "UPDATE title SET name = ?2, year = COALESCE(?3, year), needs_pick = 0 WHERE id = ?1",
        (title_id, &metadata.name, metadata.year),
    )?;
    set_kind(&transaction, title_id, metadata.kind)?;
    let (_, mut logged) = refresh_in(&transaction, title_id, metadata, Announced::Before, today)?;
    let title = title(&transaction, title_id)?;
    logged.push(event_log::append(
        &transaction,
        &Event::TitleChanged {
            title: title.clone(),
        },
    )?);
    transaction.commit()?;
    publish(bus, logged);
    Ok(title)
}

/// Marks a Title a scan adopted as needing a pick, in the caller's transaction, and logs
/// `title_changed` to publish after commit; nothing when it already was or has a Want by
/// now.
pub fn mark_adopted_needs_pick_in(
    transaction: &Connection,
    title_id: &TitleId,
) -> Result<Option<LoggedEvent>, StoreError> {
    let changed = transaction.execute(
        "UPDATE title SET needs_pick = 1 WHERE id = ?1 AND needs_pick = 0
         AND NOT EXISTS (SELECT 1 FROM want WHERE want.title_id = title.id)",
        [title_id],
    )?;
    if changed == 0 {
        return Ok(None);
    }
    let title = title(transaction, title_id)?;
    Ok(Some(event_log::append(
        transaction,
        &Event::TitleChanged { title },
    )?))
}

/// In the Library with a file on disk. Macros, not consts, so `concat!` can build on them.
macro_rules! in_library {
    () => {
        "title.removed_at IS NULL
         AND EXISTS (SELECT 1 FROM part JOIN media_file ON media_file.part_id = part.id
             WHERE part.title_id = title.id AND media_file.replaced_by IS NULL
             AND media_file.gone_at IS NULL)"
    };
}

macro_rules! in_library_unwanted {
    () => {
        concat!(
            in_library!(),
            " AND NOT EXISTS (SELECT 1 FROM want WHERE want.title_id = title.id)"
        )
    };
}

/// In the Library with a file on disk: what `title_list` and the gauges call held.
pub const IN_LIBRARY: &str = in_library!();

/// In the Library with a file on disk, and no Want.
const IN_LIBRARY_UNWANTED: &str = in_library_unwanted!();

/// Titles a scan adopted that no metadata source has filled in: [`IN_LIBRARY_UNWANTED`]
/// without metadata, whose match is the worker's other loop.
const ADOPTED_UNMATCHED: &str = concat!("title.metadata_at IS NULL AND ", in_library_unwanted!());

/// Gives `profile_id` to every matched Title the Library holds that has no Profile and is
/// not set to never upgrade, and a show `follow`, through [`set_title_in`]; one logged
/// `title_changed` each, to publish
/// after commit. An unmatched or `needs_pick` Title is known only by a guessed name, so a
/// Release for another film could fit it and replace the person's file: it waits until
/// matched, and the next scan profiles it.
pub fn give_adopted_profile(
    transaction: &Connection,
    profile_id: &ProfileId,
    follow: bool,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let ids = {
        let mut statement = transaction.prepare(concat!(
            "SELECT id FROM title WHERE profile_id IS NULL AND never_upgrade = 0
                 AND metadata_at IS NOT NULL AND needs_pick = 0 AND ",
            in_library!()
        ))?;
        let rows = statement.query_map([], |row| row.get(0))?;
        rows.collect::<Result<Vec<TitleId>, _>>()?
    };
    let mut logged = Vec::with_capacity(ids.len());
    for id in ids {
        let kind = title(transaction, &id)?.kind;
        let change = TitleChange {
            profile_id: Some(profile_id.clone()),
            follow: Some(follow && kind.is_show()),
            never_upgrade: None,
        };
        let title = set_title_in(transaction, &id, &change)?;
        logged.push(event_log::append(
            transaction,
            &Event::TitleChanged { title },
        )?);
    }
    Ok(logged)
}

/// [`ADOPTED_UNMATCHED`] Titles the worker matches on its own, oldest adopted first: not
/// waiting for a pick.
pub fn adopted_to_match(connection: &Connection) -> Result<Vec<Title>, StoreError> {
    let mut statement = connection.prepare(&format!(
        "SELECT {TITLE_COLUMNS} FROM title WHERE {ADOPTED_UNMATCHED} AND title.needs_pick = 0
         ORDER BY title.id"
    ))?;
    let rows = statement.query_map([], |row| read_title(row, 0))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// How far the worker has come with Titles a scan adopted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdoptedProgress {
    /// Still without metadata, those that need a pick included.
    pub waiting: u32,
    pub needs_pick: u32,
    /// In the Library with metadata and no Want, however it got there: a scan's Title
    /// matched since, or a fulfilled Want's. Not how many a scan adopted were matched.
    pub library_matched: u32,
}

pub fn adopted_progress(connection: &Connection) -> Result<AdoptedProgress, StoreError> {
    Ok(connection.query_row(
        &format!(
            "SELECT coalesce(sum({ADOPTED_UNMATCHED}), 0),
                 coalesce(sum(({ADOPTED_UNMATCHED}) AND title.needs_pick), 0),
                 coalesce(sum(title.metadata_at IS NOT NULL AND {IN_LIBRARY_UNWANTED}), 0)
             FROM title"
        ),
        [],
        |row| {
            Ok(AdoptedProgress {
                waiting: row.get(0)?,
                needs_pick: row.get(1)?,
                library_matched: row.get(2)?,
            })
        },
    )?)
}

/// Whether the Title is one [`adopted_to_match`] could return, needing a pick or not.
pub fn is_adopted_unmatched(connection: &Connection, id: &TitleId) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        &format!("SELECT EXISTS (SELECT 1 FROM title WHERE title.id = ?1 AND {ADOPTED_UNMATCHED})"),
        [id],
        |row| row.get(0),
    )?)
}

/// Adds the metadata's Parts the Title lacks, under `scope`, and brings the release dates
/// of those it has up to date, never their state: a Part may be mid-Job or in the
/// Library. A seasonless Part a scan adopted by air date or Absolute number gets the
/// metadata's season and number, so its media file stays with it. `redated` lists those
/// too.
fn merge_parts(
    connection: &Connection,
    title_id: &TitleId,
    scope: &Scope,
    metadata: &TitleMetadata,
    announced: Announced,
    today: &str,
) -> Result<Refreshed, StoreError> {
    let existing = parts(connection, title_id)?;
    let absolutes = AbsoluteNumbers::from_metadata(&metadata.parts);
    let mut taken = HashSet::new();
    let mut refreshed = Refreshed::default();
    for part in &metadata.parts {
        let absolute = absolutes.of(part.season, part.number);
        let same_number = |p: &&Part| (p.season, p.number) == (part.season, part.number);
        let seasonless = |p: &&Part| {
            p.season.is_none()
                && match p.number {
                    Some(number) => Some(number) == absolute,
                    None => {
                        p.release_dates.air.is_some()
                            && p.release_dates.air == part.release_dates.air
                    }
                }
        };
        let free = |p: &&Part| !taken.contains(&p.id);
        let same = existing
            .iter()
            .filter(free)
            .find(same_number)
            .or_else(|| existing.iter().filter(free).find(seasonless));
        let Some(known) = same else {
            refreshed.added.push(add_part(
                connection, title_id, scope, part, announced, today,
            )?);
            continue;
        };
        taken.insert(known.id.clone());
        if (known.season, known.number) == (part.season, part.number)
            && known.release_dates == part.release_dates
        {
            continue;
        }
        let dates = &part.release_dates;
        connection.execute(
            "UPDATE part SET season = ?2, number = ?3, cinema = ?4, digital = ?5, physical = ?6,
             air = ?7 WHERE id = ?1",
            (
                &known.id,
                part.season,
                part.number,
                &dates.cinema,
                &dates.digital,
                &dates.physical,
                &dates.air,
            ),
        )?;
        refreshed.redated.push(known.id.clone());
    }
    set_part_details(connection, title_id, &metadata.parts)?;
    // Numbered only: a seasonless Part a scan adopted waits for a match, not a person.
    let numbered = existing
        .iter()
        .filter(|part| part.season.is_some() && part.number.is_some());
    for part in numbered.filter(|part| !taken.contains(&part.id)) {
        if part_has_live_file(connection, &part.id)? && !unlisted_kept(connection, &part.id)? {
            refreshed.unlisted.push(part.id.clone());
        }
    }
    Ok(refreshed)
}

fn unlisted_kept(connection: &Connection, part_id: &PartId) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT unlisted_kept FROM part WHERE id = ?1",
        [part_id],
        |row| row.get(0),
    )?)
}

fn part_has_live_file(connection: &Connection, part_id: &PartId) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM media_file WHERE part_id = ?1
             AND replaced_by IS NULL AND gone_at IS NULL)",
        [part_id],
        |row| row.get(0),
    )?)
}

/// Raises a `parts_unlisted` Warning naming `unlisted`, in the caller's transaction, unless
/// an open one already names them all; it replaces any other open one. A source switch or
/// renumbering must not drop a held file's link without saying so.
fn warn_unlisted(
    connection: &Connection,
    title_id: &TitleId,
    want_id: Option<&WantId>,
    unlisted: &[PartId],
) -> Result<Vec<LoggedEvent>, StoreError> {
    if unlisted.is_empty() {
        return Ok(Vec::new());
    }
    let asked: BTreeSet<&PartId> = unlisted.iter().collect();
    let open = warning::of_title(connection, title_id, WarningKind::PartsUnlisted)?;
    let covers = |warning: &bowerbird_core::Warning| {
        let named: BTreeSet<&PartId> = warning.parts.iter().map(|part| &part.id).collect();
        asked.is_subset(&named)
    };
    if open.iter().any(covers) {
        return Ok(Vec::new());
    }
    let mut logged = open
        .iter()
        .map(|warning| warning::close(connection, &warning.id))
        .collect::<Result<Vec<_>, _>>()?;
    let mut names = Vec::new();
    for id in unlisted {
        let part = part(connection, id)?;
        names.push(match (part.season, part.number) {
            (Some(season), Some(number)) => format!("S{season:02}E{number:02}"),
            _ => part.name.unwrap_or_else(|| part.id.to_string()),
        });
    }
    let message = format!(
        "The metadata source no longer lists {} held on disk: {}. Their files stay with them; \
         check they are the episodes their names say, then answer keep.",
        if unlisted.len() == 1 {
            "an episode"
        } else {
            "episodes"
        },
        names.join(", "),
    );
    logged.push(warning::raise(
        connection,
        &warning::NewWarning {
            kind: WarningKind::PartsUnlisted,
            metadata_source: None,
            indexer_id: None,
            title_id: Some(title_id.clone()),
            root_id: None,
            want_id: want_id.cloned(),
            part_ids: unlisted.to_vec(),
            paths: Vec::new(),
            reason: None,
            message,
        },
    )?);
    Ok(logged)
}

/// Matched shows still in the Library that are followed or have a matched Want, oldest
/// first: the ones a refresh looks at.
pub fn followed_shows(connection: &Connection) -> Result<Vec<Title>, StoreError> {
    let mut statement = connection.prepare(&format!(
        "SELECT {TITLE_COLUMNS} FROM title WHERE title.kind != ?1
         AND (title.tmdb_id IS NOT NULL OR title.tvdb_id IS NOT NULL
             OR title.imdb_id IS NOT NULL)
         AND title.removed_at IS NULL
         AND (title.follow OR EXISTS (SELECT 1 FROM want WHERE want.title_id = title.id
             AND want.matched_at IS NOT NULL))
         ORDER BY title.id"
    ))?;
    let rows = statement.query_map([Kind::Film.as_str()], |row| read_title(row, 0))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Adds one Part to the Title, `skipped` outside `scope`. Under [`Announced::Later`] the
/// Scope's `future` decides.
pub fn add_part(
    connection: &Connection,
    title_id: &TitleId,
    scope: &Scope,
    metadata: &PartMetadata,
    announced: Announced,
    today: &str,
) -> Result<PartId, StoreError> {
    let part = Part {
        id: PartId::generate(),
        title_id: title_id.clone(),
        state: PartState::Skipped,
        season: metadata.season,
        number: metadata.number,
        name: metadata.name.clone(),
        release_dates: metadata.release_dates.clone(),
        absolute: metadata.absolute,
    };
    let state = scope.resolve(&part, announced, false, today);
    let dates = &part.release_dates;
    connection.execute(
        "INSERT INTO part (id, title_id, state, season, number, cinema, digital, physical, air, name,
             absolute)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        (
            &part.id,
            title_id,
            state.as_str(),
            part.season,
            part.number,
            &dates.cinema,
            &dates.digital,
            &dates.physical,
            &dates.air,
            &part.name,
            part.absolute,
        ),
    )?;
    Ok(part.id)
}

/// Whether a change is only planned (rolled back, no Event) or applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Commit {
    Plan,
    Apply,
}

/// A film has one Part, so only `"all"` fits it.
fn check_scope(kind: Kind, scope: &Scope) -> Result<(), StoreError> {
    if kind == Kind::Film && scope.selection != Selection::All {
        return Err(StoreError::Conflict(
            "a film is one Part; its selection is \"all\"".into(),
        ));
    }
    Ok(())
}

/// What a Scope change did, or would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rescoped {
    pub want: Want,
    pub unskipped: Vec<PartChange>,
    pub skipped: Vec<PartChange>,
    /// Nothing in the new Scope is missing, so the Want went.
    pub fulfilled: bool,
}

/// Sets the Want's Scope and moves its Parts into or out of `skipped`; media files, Jobs
/// and history stay. Every Part counts as [`Announced::Before`] from now on. A Scope with
/// nothing missing fulfils the Want.
pub fn rescope(
    connection: &mut Connection,
    bus: &EventBus,
    id: &WantId,
    scope: Scope,
    today: &str,
    commit: Commit,
) -> Result<Rescoped, StoreError> {
    let transaction = connection.transaction()?;
    let want = get(&transaction, id)?;
    check_scope(want.title.kind, &scope)?;
    let (unskipped, skipped) = set_scope(&transaction, id, &scope, today)?;
    transaction.execute(
        "UPDATE title SET follow = ?2 WHERE id = ?1",
        (&want.title.id, follows(want.title.kind, &scope)),
    )?;
    let want = get(&transaction, id)?;
    let mut logged = vec![event_log::append(
        &transaction,
        &Event::WantRescoped {
            want,
            unskipped: unskipped.clone(),
            skipped: skipped.clone(),
        },
    )?];
    let fulfilled = fulfil(&transaction, &want_title(&transaction, id)?)?;
    let rescoped = Rescoped {
        want: snapshot(&transaction, id, &fulfilled)?,
        unskipped,
        skipped,
        fulfilled: count_fulfilled(&fulfilled) > 0,
    };
    if commit == Commit::Plan {
        // Dropping the transaction rolls it back.
        return Ok(rescoped);
    }
    logged.extend(fulfilled);
    transaction.commit()?;
    publish(bus, logged);
    Ok(rescoped)
}

fn want_title(connection: &Connection, id: &WantId) -> Result<TitleId, StoreError> {
    connection
        .query_row("SELECT title_id FROM want WHERE id = ?1", [id], |row| {
            row.get(0)
        })
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("want {id}")))
}

/// Stores the Want's Scope and, once it is matched, moves its Parts to fit.
fn set_scope(
    connection: &Connection,
    id: &WantId,
    scope: &Scope,
    today: &str,
) -> Result<(Vec<PartChange>, Vec<PartChange>), StoreError> {
    let want = get(connection, id)?;
    connection.execute(
        "UPDATE want SET scope = ?2 WHERE id = ?1",
        (id, serde_json::to_string(scope)?),
    )?;
    if !want.matched {
        return Ok((Vec::new(), Vec::new()));
    }
    apply_scope(connection, &want.title.id, scope, today)
}

/// Moves the Title's Parts into or out of `skipped` under `scope`, every Part counting as
/// [`Announced::Before`]. Returns the moves: unskipped, then skipped.
fn apply_scope(
    connection: &Connection,
    title_id: &TitleId,
    scope: &Scope,
    today: &str,
) -> Result<(Vec<PartChange>, Vec<PartChange>), StoreError> {
    let (mut unskipped, mut skipped) = (Vec::new(), Vec::new());
    for part in parts(connection, title_id)? {
        let has_file = part.state == PartState::Skipped && has_file(connection, &part.id)?;
        let to = scope.resolve(&part, Announced::Before, has_file, today);
        if to == part.state {
            continue;
        }
        set_part_state(connection, &part.id, to)?;
        let change = PartChange { part, to };
        if to == PartState::Skipped {
            skipped.push(change);
        } else {
            unskipped.push(change);
        }
    }
    Ok((unskipped, skipped))
}

/// The Title's Want, if it has one other than `except`.
fn held_by(
    connection: &Connection,
    title_id: &TitleId,
    except: Option<&WantId>,
) -> Result<Option<WantId>, StoreError> {
    Ok(connection
        .query_row(
            "SELECT id FROM want WHERE title_id = ?1 AND id IS NOT ?2",
            (title_id, except.map(WantId::as_str)),
            |row| row.get(0),
        )
        .optional()?)
}

/// One Want per Title: Part state, Scope included, lives on the Title, so a second Want
/// would share the first one's skipped Parts and files. `asking` is the Want being
/// matched.
fn refuse_held(
    connection: &Connection,
    title_id: &TitleId,
    asking: Option<&WantId>,
) -> Result<(), StoreError> {
    let Some(id) = held_by(connection, title_id, asking)? else {
        return Ok(());
    };
    let name = title(connection, title_id)?.name;
    Err(StoreError::Conflict(format!(
        "{name} is already wanted by want {id}: change that one with want_rescope or \
         want_set, or cancel it"
    )))
}

/// When the Title's matched Want has nothing missing, deletes it and logs
/// `want_fulfilled` with the Parts it got. Either way a `still_wanted` Warning none of
/// whose Parts is still waiting closes. Every caller that can complete a Want or move a
/// Part off waiting calls this in its own transaction.
pub fn fulfil(connection: &Connection, title_id: &TitleId) -> Result<Vec<LoggedEvent>, StoreError> {
    let mut logged = warning::close_settled(connection, title_id)?;
    let Some(id) = held_by(connection, title_id, None)? else {
        return Ok(logged);
    };
    let want = get(connection, &id)?;
    if !want.matched || !want.progress.fulfilled() {
        return Ok(logged);
    }
    let got: Vec<Part> = parts(connection, title_id)?
        .into_iter()
        .filter(|part| part.state == PartState::Available)
        .collect();
    let event = Event::WantFulfilled { want, parts: got };
    logged.push(event_log::append(connection, &event)?);
    logged.extend(let_go(connection, &id, title_id)?);
    Ok(logged)
}

fn count_fulfilled(logged: &[LoggedEvent]) -> usize {
    logged
        .iter()
        .filter(|logged| matches!(logged.event, Event::WantFulfilled { .. }))
        .count()
}

/// Every matched Want with nothing missing goes, as [`fulfil`]: what the worker runs for
/// Parts a Library scan filled.
pub fn fulfil_all(connection: &mut Connection, bus: &EventBus) -> Result<u32, StoreError> {
    let transaction = connection.transaction()?;
    let titles: Vec<TitleId> = {
        let mut statement =
            transaction.prepare("SELECT title_id FROM want WHERE matched_at IS NOT NULL")?;
        let rows = statement.query_map([], |row| row.get(0))?;
        rows.collect::<Result<_, _>>()?
    };
    let mut logged = Vec::new();
    for title_id in titles {
        logged.extend(fulfil(&transaction, &title_id)?);
    }
    transaction.commit()?;
    let count = u32::try_from(count_fulfilled(&logged)).unwrap_or(u32::MAX);
    publish(bus, logged);
    Ok(count)
}

/// Deletes the Want. A Part with a live file is `available`, whatever the Scope said; any
/// other Part not available is no longer wanted, so `skipped`, and a running Job for it
/// stops at its next Step. Its open Warnings close rather than vanish by cascade, so the
/// UI hears of it.
fn let_go(
    connection: &Connection,
    id: &WantId,
    title_id: &TitleId,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let logged = warning::close_of_want(connection, id)?;
    connection.execute("DELETE FROM want WHERE id = ?1", [id])?;
    forget_would_take_of(connection, title_id)?;
    for part in parts(connection, title_id)? {
        if part.state == PartState::Available {
            continue;
        }
        let to = if has_file(connection, &part.id)? {
            PartState::Available
        } else {
            PartState::Skipped
        };
        if to != part.state {
            set_part_state(connection, &part.id, to)?;
        }
    }
    Ok(logged)
}

/// Withdraws a Want: it is deleted, nothing more is searched or fetched for it, a running
/// Job stops, and what is in the Library stays. A show stops being followed.
pub fn cancel(
    connection: &mut Connection,
    bus: &EventBus,
    id: &WantId,
) -> Result<Want, StoreError> {
    let transaction = connection.transaction()?;
    let want = get(&transaction, id)?;
    let logged = cancel_in(&transaction, &want)?;
    transaction.commit()?;
    publish(bus, logged);
    Ok(want)
}

pub(crate) fn cancel_in(
    connection: &Connection,
    want: &Want,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let mut logged = vec![event_log::append(
        connection,
        &Event::WantCancelled { want: want.clone() },
    )?];
    logged.extend(let_go(connection, &want.id, &want.title.id)?);
    connection.execute(
        "UPDATE title SET follow = 0 WHERE id = ?1",
        [&want.title.id],
    )?;
    Ok(logged)
}

/// Sets an open Want's Profile, which is its Title's, in the caller's transaction, which
/// logs `want_changed` with what the change did.
pub fn set_profile_in(
    transaction: &Connection,
    id: &WantId,
    profile_id: &ProfileId,
) -> Result<(), StoreError> {
    let title_id = want_title(transaction, id)?;
    transaction.execute(
        "UPDATE title SET profile_id = ?2 WHERE id = ?1",
        (&title_id, profile_id.as_str()),
    )?;
    Ok(())
}

/// A fulfilled Want is gone while its page may still be open: the Profile picked there
/// goes to its Title through [`set_title_in`], publishing `title_changed`. Returns the
/// Want as `want_fulfilled` left it, with its Title as it is now; `not_found` for a Want
/// that never was or was cancelled.
pub fn set_fulfilled_profile(
    connection: &mut Connection,
    bus: &EventBus,
    id: &WantId,
    profile_id: &ProfileId,
) -> Result<Want, StoreError> {
    let transaction = connection.transaction()?;
    let payload: String = transaction
        .query_row(
            "SELECT payload FROM event WHERE name = 'want_fulfilled'
                 AND json_extract(payload, '$.want.id') = ?1
             ORDER BY seq DESC LIMIT 1",
            [id],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("want {id}")))?;
    let Event::WantFulfilled { mut want, .. } = serde_json::from_str(&payload)? else {
        return Err(StoreError::NotFound(format!("want {id}")));
    };
    let change = TitleChange {
        profile_id: Some(profile_id.clone()),
        ..TitleChange::default()
    };
    want.title = set_title_in(&transaction, &want.title.id, &change)?;
    let logged = event_log::append(
        &transaction,
        &Event::TitleChanged {
            title: want.title.clone(),
        },
    )?;
    transaction.commit()?;
    bus.publish(logged);
    Ok(want)
}

/// What [`set_title`] changes; `None` keeps it.
#[derive(Debug, Clone, Default)]
pub struct TitleChange {
    pub profile_id: Option<ProfileId>,
    pub follow: Option<bool>,
    /// `Some(true)` drops the Profile; a `profile_id` clears it too.
    pub never_upgrade: Option<bool>,
}

/// Changes a Title's Profile or whether it is followed, and publishes `title_changed`.
/// Its Want, if any, follows along: same Profile, and `future` as followed.
pub fn set_title(
    connection: &mut Connection,
    bus: &EventBus,
    id: &TitleId,
    change: &TitleChange,
) -> Result<Title, StoreError> {
    let transaction = connection.transaction()?;
    let title = set_title_in(&transaction, id, change)?;
    let logged = event_log::append(
        &transaction,
        &Event::TitleChanged {
            title: title.clone(),
        },
    )?;
    transaction.commit()?;
    bus.publish(logged);
    Ok(title)
}

/// [`set_title`] in the caller's transaction, logging nothing: for a caller that logs one
/// Event for many.
pub fn set_title_in(
    transaction: &Connection,
    id: &TitleId,
    change: &TitleChange,
) -> Result<Title, StoreError> {
    let title = title(transaction, id)?;
    if title.removed {
        return Err(StoreError::Conflict(format!(
            "title {id} is removed; want_add brings it back"
        )));
    }
    if change.follow == Some(true) && !title.kind.is_show() {
        return Err(StoreError::Conflict(
            "only a show has new episodes to follow".into(),
        ));
    }
    let never_upgrade = match (&change.profile_id, change.never_upgrade) {
        (Some(_), _) => false,
        (None, Some(never)) => never,
        (None, None) => title.never_upgrade,
    };
    let profile_id = if never_upgrade {
        if held_by(transaction, id, None)?.is_some() {
            return Err(StoreError::Conflict(format!(
                "title {id} has a Want, which looks with its Profile; want_cancel it first"
            )));
        }
        None
    } else {
        change.profile_id.clone().or(title.profile_id.clone())
    };
    // Following wants new episodes, which needs a Profile to look with.
    let follow = change.follow.unwrap_or(title.follow) && profile_id.is_some();
    if profile_id.is_none() && (change.never_upgrade.is_none() || change.follow == Some(true)) {
        return Err(StoreError::Conflict(format!(
            "title {id} has no Profile; give profile_id"
        )));
    }
    transaction.execute(
        "UPDATE title SET profile_id = ?2, follow = ?3, never_upgrade = ?4 WHERE id = ?1",
        (
            id,
            profile_id.as_ref().map(ProfileId::as_str),
            follow,
            never_upgrade,
        ),
    )?;
    if let Some(want_id) = held_by(transaction, id, None)? {
        let mut scope = get(transaction, &want_id)?.scope;
        if title.kind.is_show() && scope.future != follow {
            scope.future = follow;
            transaction.execute(
                "UPDATE want SET scope = ?2 WHERE id = ?1",
                (&want_id, serde_json::to_string(&scope)?),
            )?;
        }
    }
    self::title(transaction, id)
}

/// Takes the Title out of the Library: hidden from lists, no longer followed, and a scan
/// leaves its files alone. Its Want is cancelled. Run in the caller's transaction, which
/// deletes files when settings permit; the returned Events are logged, to publish after
/// commit.
pub fn remove_title(
    connection: &Connection,
    id: &TitleId,
) -> Result<(Title, Vec<LoggedEvent>), StoreError> {
    let mut logged = Vec::new();
    if let Some(want_id) = held_by(connection, id, None)? {
        let want = get(connection, &want_id)?;
        logged.extend(cancel_in(connection, &want)?);
    }
    connection.execute(
        "UPDATE title SET follow = 0,
             removed_at = coalesce(removed_at, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
         WHERE id = ?1",
        [id],
    )?;
    Ok((title(connection, id)?, logged))
}

/// Reads the library area's `media_file` table, which the binary always migrates. Only
/// live rows count, as in `media_file::live`: a replaced row's file is gone.
fn has_file(connection: &Connection, id: &PartId) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM media_file WHERE part_id = ?1 AND replaced_by IS NULL
             AND gone_at IS NULL)",
        [&id],
        |row| row.get(0),
    )?)
}

/// SQLite's INTEGER is signed.
fn sql_id(id: Option<u64>) -> Result<Option<i64>, rusqlite::Error> {
    id.map(i64::try_from)
        .transpose()
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

pub fn get(connection: &Connection, id: &WantId) -> Result<Want, StoreError> {
    let row = connection
        .query_row(
            &format!("{} WHERE want.id = ?1", select()),
            [&id],
            WantRow::read,
        )
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("want {id}")))?;
    row.into_want(connection)
}

/// In `WantState` order: those needing a person first, then on their way, searching, missing, not out yet; `limit` from `offset`, with how many there are in all.
pub fn list(
    connection: &Connection,
    name: Option<&str>,
    offset: u32,
    limit: u32,
) -> Result<(Vec<Want>, u32), StoreError> {
    let name = name.map(like_pattern);
    // Mirrors `WantState::of` group for group; Queued folds into downloading and Choosing
    // into searching, coarse enough for SQL.
    let has = |states: &str| {
        format!(
            "EXISTS (SELECT 1 FROM part WHERE part.title_id = want.title_id AND part.state IN ({states}))"
        )
    };
    let mut statement = connection.prepare(&format!(
        "{} WHERE (?1 IS NULL OR title.name LIKE ?1 ESCAPE '\\')
         ORDER BY CASE
             WHEN title.needs_pick THEN 0
             WHEN want.matched_at IS NULL THEN 1
             WHEN {} THEN 2
             WHEN {} THEN 3
             WHEN {} THEN 4
             WHEN {} THEN 5
             ELSE 6 END, want.id
         LIMIT ?2 OFFSET ?3",
        select(),
        has("'needs_help'"),
        has("'downloading', 'processing'"),
        has("'searching'"),
        has("'missing'"),
    ))?;
    let rows = statement.query_map((name.as_deref(), limit, offset), WantRow::read)?;
    let mut wants = Vec::new();
    for row in rows {
        wants.push(row?.into_want(connection)?);
    }
    let total = connection.query_row(
        "SELECT count(*) FROM want JOIN title ON title.id = want.title_id
         WHERE (?1 IS NULL OR title.name LIKE ?1 ESCAPE '\\')",
        [name.as_deref()],
        |row| row.get(0),
    )?;
    Ok((wants, total))
}

/// `LIKE` for a name that contains `part`: ASCII case aside, good enough for a filter box.
fn like_pattern(part: &str) -> String {
    let escaped = part
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

/// The Title's Want, if it has one.
pub fn of_title(connection: &Connection, title_id: &TitleId) -> Result<Option<Want>, StoreError> {
    match held_by(connection, title_id, None)? {
        Some(id) => Ok(Some(get(connection, &id)?)),
        None => Ok(None),
    }
}

/// A Title Bowerbird has, with its Want and whether the Library holds it.
#[derive(Debug, Clone, PartialEq)]
pub struct KnownTitle {
    pub title: Title,
    pub want_id: Option<WantId>,
    pub held: bool,
}

fn known_select() -> String {
    format!(
        "SELECT {TITLE_COLUMNS},
             (SELECT want.id FROM want WHERE want.title_id = title.id LIMIT 1),
             {IN_LIBRARY}
         FROM title"
    )
}

fn read_known(row: &Row<'_>) -> rusqlite::Result<KnownTitle> {
    Ok(KnownTitle {
        title: read_title(row, 0)?,
        want_id: row.get(16)?,
        held: row.get(17)?,
    })
}

/// The Title sharing any of these ids, whichever Metadata source gave them. Show Kinds
/// count as one, as in [`is_same`]; a removed Title is absent.
pub fn by_ids(
    connection: &Connection,
    kind: Kind,
    ids: &ExternalIds,
) -> Result<Option<KnownTitle>, StoreError> {
    if ids.tmdb_id.is_none() && ids.imdb_id.is_none() && ids.tvdb_id.is_none() {
        return Ok(None);
    }
    Ok(connection
        .query_row(
            &format!(
                "{} WHERE (title.tmdb_id = ?1 OR title.imdb_id = ?2 OR title.tvdb_id = ?3)
                 AND title.removed_at IS NULL
                 AND (title.kind = ?4 OR (?5 AND title.kind != 'film'))
                 ORDER BY title.id LIMIT 1",
                known_select()
            ),
            (
                sql_id(ids.tmdb_id)?,
                &ids.imdb_id,
                sql_id(ids.tvdb_id)?,
                kind.as_str(),
                kind.is_show(),
            ),
            read_known,
        )
        .optional()?)
}

/// Every Title not removed, held, wanted or neither: what a search by name ranks locally.
pub fn known_titles(connection: &Connection) -> Result<Vec<KnownTitle>, StoreError> {
    let mut statement = connection.prepare(&format!(
        "{} WHERE title.removed_at IS NULL",
        known_select()
    ))?;
    let rows = statement.query_map([], read_known)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// The Title [`ask_in`] with no `title_id` would ask for, removed ones included.
pub fn find(
    connection: &Connection,
    kind: Kind,
    name: &str,
    year: Option<u16>,
    ids: &ExternalIds,
) -> Result<Option<Title>, StoreError> {
    let named = Named {
        kind,
        name,
        year,
        ids,
    };
    match find_title(connection, &named, None)? {
        Some(id) => Ok(Some(title(connection, &id)?)),
        None => Ok(None),
    }
}

pub fn title(connection: &Connection, id: &TitleId) -> Result<Title, StoreError> {
    connection
        .query_row(
            &format!("SELECT {TITLE_COLUMNS} FROM title WHERE title.id = ?1"),
            [&id],
            |row| read_title(row, 0),
        )
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("title {id}")))
}

/// Which Titles `titles` returns. Every filter given narrows: they combine with AND.
#[derive(Debug, Clone, Default)]
pub struct TitleFilter {
    /// Empty: every Kind.
    pub kinds: Vec<Kind>,
    /// Part of the name, case aside.
    pub name: Option<String>,
    /// `Some(true)`: only Titles the Library holds; `Some(false)`: only those it does not;
    /// `None`: both.
    pub held: Option<bool>,
    /// Titles with every one of these Tags.
    pub tags: Vec<Tag>,
    /// Titles with a live file in this Root.
    pub root_id: Option<RootId>,
    /// Titles whose every live file is at least this resolution, and that have one.
    pub min_resolution: Option<Resolution>,
    pub offset: u32,
    pub limit: u32,
}

/// A Title with counts of its Parts and Wants, as `title_list` shows it.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct TitleSummary {
    pub title: Title,
    /// Parts out and not `skipped`, whether a Want covers them or they are already in the
    /// Library.
    pub parts_out: u32,
    /// Of those, the ones `available`.
    pub parts_available: u32,
    /// Parts not out yet and not `skipped`; not in `parts_out`.
    pub parts_unreleased: u32,
    /// Of `parts_out`, the ones in `needs_help`.
    pub parts_needs_help: u32,
    /// Every Part out, `skipped` ones too: those out by their release dates and any counted
    /// in `parts_out`.
    pub parts_out_all: u32,
    /// 1 while a Want for it is open, else 0.
    pub want_count: u32,
    /// Its open Want's `state`.
    pub want_state: Option<WantState>,
    /// In the Library: at least one of its files is on disk. A Title wanted with nothing
    /// held yet is only a Want.
    pub held: bool,
    /// Its running Downloads, one each.
    pub downloads: Vec<DownloadProgress>,
}

/// One page of `title_list`.
#[derive(Debug)]
pub struct TitleListPage {
    pub titles: Vec<TitleSummary>,
    /// Titles matching the filter in all.
    pub total: u32,
}

/// A leading article does not count in the order, so The Godfather sorts under G, beside
/// the initials the UI draws for it.
const SORT_NAME: &str = "CASE
        WHEN title.name LIKE 'the %' THEN substr(title.name, 5)
        WHEN title.name LIKE 'an %' THEN substr(title.name, 4)
        WHEN title.name LIKE 'a %' THEN substr(title.name, 3)
        ELSE title.name
    END COLLATE NOCASE";

/// One page of Titles by name, and how many match the filter in all.
pub fn titles(connection: &Connection, filter: &TitleFilter) -> Result<TitleListPage, StoreError> {
    let kinds = if filter.kinds.is_empty() {
        None
    } else {
        Some(serde_json::to_string(&filter.kinds)?)
    };
    let name = filter.name.as_deref().map(like_pattern);
    let tags = if filter.tags.is_empty() {
        None
    } else {
        Some(serde_json::to_string(&filter.tags)?)
    };
    let root_id = filter.root_id.as_ref().map(RootId::as_str);
    // The resolutions at or above the floor; a file with none read is below every floor.
    let resolutions = filter
        .min_resolution
        .map(|floor| {
            let at_least: Vec<Resolution> = Resolution::ALL
                .iter()
                .copied()
                .filter(|resolution| *resolution >= floor)
                .collect();
            serde_json::to_string(&at_least)
        })
        .transpose()?;
    // `+media_file.root_id` keeps SQLite off the (root_id, path) index, which made it walk
    // every file in the Root for each Title: 1.2 s for 5,000 episodes against 1 ms.
    let condition = concat!(
        "title.removed_at IS NULL
         AND (:kinds IS NULL OR title.kind IN (SELECT value FROM json_each(:kinds)))
         AND (:name IS NULL OR title.name LIKE :name ESCAPE '\\')
         AND (:held IS NULL OR :held = (",
        in_library!(),
        "))
         AND (:tags IS NULL OR NOT EXISTS (SELECT 1 FROM json_each(:tags) AS wanted_tag
             WHERE wanted_tag.value NOT IN (SELECT tag FROM title_tag
                 WHERE title_tag.title_id = title.id AND origin != 'removed')))
         AND (:root_id IS NULL OR EXISTS (SELECT 1 FROM part JOIN media_file
             ON media_file.part_id = part.id
             WHERE part.title_id = title.id AND media_file.replaced_by IS NULL
             AND media_file.gone_at IS NULL AND +media_file.root_id = :root_id))
         AND (:resolutions IS NULL OR (",
        in_library!(),
        " AND NOT EXISTS (SELECT 1 FROM part JOIN media_file ON media_file.part_id = part.id
             WHERE part.title_id = title.id AND media_file.replaced_by IS NULL
             AND media_file.gone_at IS NULL
             AND coalesce(json_extract(media_file.quality, '$.resolution'), '')
                 NOT IN (SELECT value FROM json_each(:resolutions)))))"
    );
    let filtered: [(&str, &dyn ToSql); 6] = [
        (":kinds", &kinds),
        (":name", &name),
        (":held", &filter.held),
        (":tags", &tags),
        (":root_id", &root_id),
        (":resolutions", &resolutions),
    ];
    let total: u32 = connection.query_row(
        &format!("SELECT count(*) FROM title WHERE {condition}"),
        &filtered[..],
        |row| row.get(0),
    )?;
    let mut statement = connection.prepare(&format!(
        "SELECT {TITLE_COLUMNS},
             (SELECT count(*) FROM part WHERE part.title_id = title.id
                 AND part.state NOT IN (:skipped, :unreleased)),
             (SELECT count(*) FROM part WHERE part.title_id = title.id
                 AND part.state = :available),
             (SELECT count(*) FROM part WHERE part.title_id = title.id
                 AND part.state = :unreleased),
             (SELECT count(*) FROM part WHERE part.title_id = title.id
                 AND part.state = :needs_help),
             (SELECT count(*) FROM want WHERE want.title_id = title.id),
             {IN_LIBRARY}
         FROM title WHERE {condition}
         ORDER BY {SORT_NAME}, title.year, title.id
         LIMIT :limit OFFSET :offset"
    ))?;
    let states: [(&str, &dyn ToSql); 6] = [
        (":skipped", &PartState::Skipped.as_str()),
        (":available", &PartState::Available.as_str()),
        (":unreleased", &PartState::Unreleased.as_str()),
        (":needs_help", &PartState::NeedsHelp.as_str()),
        (":limit", &filter.limit),
        (":offset", &filter.offset),
    ];
    let params: Vec<(&str, &dyn ToSql)> = filtered.into_iter().chain(states).collect();
    let rows = statement.query_map(&params[..], |row| {
        Ok(TitleSummary {
            title: read_title(row, 0)?,
            parts_out: row.get(16)?,
            parts_available: row.get(17)?,
            parts_unreleased: row.get(18)?,
            parts_needs_help: row.get(19)?,
            parts_out_all: 0,
            want_count: row.get(20)?,
            want_state: None,
            held: row.get(21)?,
            downloads: Vec::new(),
        })
    })?;
    let mut titles = rows.collect::<Result<Vec<_>, rusqlite::Error>>()?;
    let ids: Vec<TitleId> = titles
        .iter()
        .map(|summary| summary.title.id.clone())
        .collect();
    let mut downloads = downloads(connection, &ids)?;
    let mut states = want_states(connection, &ids)?;
    let mut out_all = out_all(connection, &ids)?;
    for summary in &mut titles {
        summary.downloads = downloads.remove(&summary.title.id).unwrap_or_default();
        summary.want_state = states.remove(&summary.title.id);
        summary.parts_out_all = out_all.remove(&summary.title.id).unwrap_or_default();
    }
    Ok(TitleListPage { titles, total })
}

/// Each Title's Parts out today by their release dates, or held as out (`parts_out`).
/// Read through `ReleaseDates::is_out`, so the count agrees with the worker's.
fn out_all(
    connection: &Connection,
    title_ids: &[TitleId],
) -> Result<HashMap<TitleId, u32>, StoreError> {
    let ids: Vec<&str> = title_ids.iter().map(|id| id.as_str()).collect();
    let mut statement = connection.prepare(&format!(
        "{PART_SELECT} WHERE title_id IN (SELECT value FROM json_each(?1))"
    ))?;
    let rows = statement.query_map([serde_json::to_string(&ids)?], read_part)?;
    let today = bowerbird_core::date::today();
    let mut out_all: HashMap<TitleId, u32> = HashMap::new();
    for part in rows {
        let part = part?;
        let counted = !matches!(part.state, PartState::Skipped | PartState::Unreleased);
        if counted || part.release_dates.is_out(&today) {
            *out_all.entry(part.title_id).or_default() += 1;
        }
    }
    Ok(out_all)
}

/// Wants no metadata source has matched yet, oldest first.
pub fn unmatched(connection: &Connection) -> Result<Vec<Want>, StoreError> {
    unmatched_where(connection, "")
}

/// Unmatched Wants the worker tries on its own: not waiting for a pick.
pub fn to_match(connection: &Connection) -> Result<Vec<Want>, StoreError> {
    unmatched_where(connection, " AND title.needs_pick = 0")
}

fn unmatched_where(connection: &Connection, and: &str) -> Result<Vec<Want>, StoreError> {
    let mut statement = connection.prepare(&format!(
        "{} WHERE want.matched_at IS NULL{and} ORDER BY want.id",
        select()
    ))?;
    let rows = statement.query_map([], WantRow::read)?;
    let mut wants = Vec::new();
    for row in rows {
        wants.push(row?.into_want(connection)?);
    }
    Ok(wants)
}

/// A Part to search for, with its Title's Profile.
#[derive(Debug, Clone, PartialEq)]
pub struct WantedPart {
    pub profile_id: ProfileId,
    pub part: Part,
}

/// Every `missing` Part of a Title with a matched Want, oldest Title first.
pub fn missing(connection: &Connection) -> Result<Vec<WantedPart>, StoreError> {
    wanted(
        connection,
        PartState::Missing,
        "EXISTS (SELECT 1 FROM want WHERE want.title_id = title.id AND want.matched_at IS NOT NULL)",
    )
}

/// Every `available` Part of a Title in the Library with a Profile: what an upgrade may
/// replace, with or without a Want.
pub fn available(connection: &Connection) -> Result<Vec<WantedPart>, StoreError> {
    wanted(connection, PartState::Available, "title.removed_at IS NULL")
}

fn wanted(
    connection: &Connection,
    state: PartState,
    condition: &str,
) -> Result<Vec<WantedPart>, StoreError> {
    let mut statement = connection.prepare(&format!(
        "SELECT title.profile_id, part.id, part.title_id, part.state, part.season,
             part.number, part.cinema, part.digital, part.physical, part.air, part.name,
             part.absolute
         FROM title JOIN part ON part.title_id = title.id
         WHERE title.profile_id IS NOT NULL AND part.state = ?1 AND {condition}
         ORDER BY title.id, part.season, part.number, part.id"
    ))?;
    let rows = statement.query_map([state.as_str()], |row| {
        let part = Part {
            id: row.get(1)?,
            title_id: row.get(2)?,
            state: parsed(row, 3)?,
            season: row.get(4)?,
            number: row.get(5)?,
            name: row.get(10)?,
            release_dates: ReleaseDates {
                cinema: row.get(6)?,
                digital: row.get(7)?,
                physical: row.get(8)?,
                air: row.get(9)?,
            },
            absolute: row.get(11)?,
        };
        Ok(WantedPart {
            profile_id: ProfileId::new(row.get::<_, String>(0)?),
            part,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Every Part of the Title, in scope or not.
pub fn parts(connection: &Connection, title_id: &TitleId) -> Result<Vec<Part>, StoreError> {
    let mut statement = connection.prepare(&format!(
        "{PART_SELECT} WHERE title_id = ?1 ORDER BY season, number, id"
    ))?;
    let rows = statement.query_map([&title_id], read_part)?;
    Ok(rows.collect::<Result<Vec<Part>, rusqlite::Error>>()?)
}

pub fn part(connection: &Connection, id: &PartId) -> Result<Part, StoreError> {
    connection
        .query_row(&format!("{PART_SELECT} WHERE id = ?1"), [&id], read_part)
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("part {id}")))
}

/// The film Title with one of `ids`, else with this year and a name that compares equal, or
/// a new one; `true` when it was created. `None` when that Title was removed: its files are left alone.
pub fn film_title(
    connection: &Connection,
    name: &str,
    year: u16,
    ids: &ExternalIds,
) -> Result<Option<(TitleId, bool)>, StoreError> {
    let named = Named {
        kind: Kind::Film,
        name,
        year: Some(year),
        ids,
    };
    match find_title(connection, &named, None)? {
        Some(id) if title(connection, &id)?.removed => Ok(None),
        Some(id) => Ok(Some((id, false))),
        None => Ok(Some((insert_title(connection, &named)?, true))),
    }
}

/// The Title a person picked for a file on disk: found as [`film_title`] finds one, for any
/// Kind, and given the pick's ids it lacks; or a new one. `true` when created; `None` when
/// that Title was removed.
pub fn picked_title(
    connection: &Connection,
    kind: Kind,
    name: &str,
    year: Option<u16>,
    ids: &ExternalIds,
) -> Result<Option<(TitleId, bool)>, StoreError> {
    let named = Named {
        kind,
        name,
        year,
        ids,
    };
    match find_title(connection, &named, None)? {
        Some(id) if title(connection, &id)?.removed => Ok(None),
        Some(id) => {
            take_pick(connection, &id, &named)?;
            Ok(Some((id, false)))
        }
        None => Ok(Some((insert_title(connection, &named)?, true))),
    }
}

/// A person picked `named` for an existing Title: fill the ids it lacks and take the Kind,
/// since a scan only guessed the show Kind and the person knows it.
fn take_pick(connection: &Connection, id: &TitleId, named: &Named<'_>) -> Result<(), StoreError> {
    set_missing_ids(connection, id, named.ids)?;
    set_kind(connection, id, named.kind)
}

/// A Title as a person, a scan or a metadata source names it, before it has a row.
struct Named<'a> {
    kind: Kind,
    name: &'a str,
    year: Option<u16>,
    ids: &'a ExternalIds,
}

/// Whether `existing` is the Title `named` names. An external id both sides carry decides
/// alone, so a translated or retitled name still matches; otherwise the year must agree
/// (remakes) and the names compare equal. Show Kinds count as one, since a scan can only
/// guess which a show is; a show's year counts only when both sides have one, since
/// Sonarr's default folder name has none.
fn is_same(existing: &Title, named: &Named<'_>) -> bool {
    if existing.kind.is_show() != named.kind.is_show() {
        return false;
    }
    if let (Some(a), Some(b)) = (existing.ids.tmdb_id, named.ids.tmdb_id) {
        return a == b;
    }
    if let (Some(a), Some(b)) = (&existing.ids.imdb_id, &named.ids.imdb_id) {
        return a == b;
    }
    if let (Some(a), Some(b)) = (existing.ids.tvdb_id, named.ids.tvdb_id) {
        return a == b;
    }
    let wanted = comparable(named.name);
    // A name with no letters or digits would match every other such name.
    let years = existing.year == named.year
        || (named.kind.is_show() && (existing.year.is_none() || named.year.is_none()));
    !wanted.is_empty() && years && comparable(&existing.name) == wanted
}

/// The first Title by id [`is_same`] as `named`, other than `except`.
fn find_title(
    connection: &Connection,
    named: &Named<'_>,
    except: Option<&TitleId>,
) -> Result<Option<TitleId>, StoreError> {
    let ids = named.ids;
    let by_id = ids.tmdb_id.is_some() || ids.imdb_id.is_some() || ids.tvdb_id.is_some();
    let show = named.kind.is_show();
    // Without an id only a Title of the same year can match: skip reading the others.
    let mut statement = connection.prepare(&format!(
        "SELECT {TITLE_COLUMNS} FROM title
         WHERE (kind = ?1 OR (?5 AND kind != 'film'))
         AND (?2 OR year IS ?3 OR (?5 AND (year IS NULL OR ?3 IS NULL)))
         AND id IS NOT ?4
         ORDER BY id"
    ))?;
    let rows = statement.query_map(
        (
            named.kind.as_str(),
            by_id,
            named.year,
            except.map(TitleId::as_str),
            show,
        ),
        |row| read_title(row, 0),
    )?;
    for row in rows {
        let title = row?;
        if is_same(&title, named) {
            return Ok(Some(title.id));
        }
    }
    Ok(None)
}

fn insert_title(connection: &Connection, named: &Named<'_>) -> Result<TitleId, StoreError> {
    let id = TitleId::generate();
    connection.execute(
        "INSERT INTO title (id, kind, name, year, tmdb_id, imdb_id, tvdb_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        (
            &id,
            named.kind.as_str(),
            named.name,
            named.year,
            sql_id(named.ids.tmdb_id)?,
            &named.ids.imdb_id,
            sql_id(named.ids.tvdb_id)?,
        ),
    )?;
    tag::classify_bare(connection, &id, named.kind, named.year)?;
    Ok(id)
}

/// Keeps the ids a Title has; fills only those it lacks.
fn set_missing_ids(
    connection: &Connection,
    id: &TitleId,
    ids: &ExternalIds,
) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE title SET tmdb_id = COALESCE(tmdb_id, ?2), imdb_id = COALESCE(imdb_id, ?3),
         tvdb_id = COALESCE(tvdb_id, ?4) WHERE id = ?1",
        (
            &id,
            sql_id(ids.tmdb_id)?,
            &ids.imdb_id,
            sql_id(ids.tvdb_id)?,
        ),
    )?;
    Ok(())
}

/// A film's one Part, with no season or number; created `missing` if the Title has none.
pub fn film_part(connection: &Connection, title_id: &TitleId) -> Result<PartId, StoreError> {
    let existing: Option<PartId> = connection
        .query_row(
            "SELECT id FROM part WHERE title_id = ?1 AND season IS NULL ORDER BY id LIMIT 1",
            [&title_id],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(id) = existing {
        return Ok(id);
    }
    let id = PartId::generate();
    connection.execute(
        "INSERT INTO part (id, title_id, state) VALUES (?1, ?2, ?3)",
        (&id, &title_id, PartState::Missing.as_str()),
    )?;
    Ok(id)
}

/// The show Title with a name that compares equal and no other year, or a new one of
/// `kind`; `true` when it was created. A matched Title counts: its new episodes are adopted
/// into it. `None` when that Title was removed.
pub fn show_title(
    connection: &Connection,
    kind: Kind,
    name: &str,
    year: Option<u16>,
) -> Result<Option<(TitleId, bool)>, StoreError> {
    let named = Named {
        kind,
        name,
        year,
        ids: &ExternalIds::default(),
    };
    match find_title(connection, &named, None)? {
        Some(id) if title(connection, &id)?.removed => Ok(None),
        Some(id) => Ok(Some((id, false))),
        None => Ok(Some((insert_title(connection, &named)?, true))),
    }
}

/// The show's Part the file names; created `missing` if the Title has none. A Part known
/// only by air date or Absolute number is seasonless until a match gives it the metadata's
/// season and number; until then an absolute one holds its Absolute number in `number`.
pub fn show_part(
    connection: &Connection,
    title_id: &TitleId,
    numbering: &FileNumbering,
) -> Result<PartId, StoreError> {
    let title = &title_id;
    let existing: Option<PartId> = match numbering {
        FileNumbering::Numbered(at) => connection
            .query_row(
                "SELECT id FROM part WHERE title_id = ?1 AND season = ?2 AND number = ?3",
                (title, at.season, at.number),
                |row| row.get(0),
            )
            .optional()?,
        FileNumbering::Aired(date) => connection
            .query_row(
                "SELECT id FROM part WHERE title_id = ?1 AND air = ?2
                 ORDER BY season IS NULL, id LIMIT 1",
                (title, date),
                |row| row.get(0),
            )
            .optional()?,
        // Counting is only sound once a match has brought every Part; before that, the
        // seasonless Part holding the number.
        FileNumbering::Absolute(absolute) => {
            let matched: bool = connection.query_row(
                "SELECT metadata_at IS NOT NULL FROM title WHERE id = ?1",
                [title],
                |row| row.get(0),
            )?;
            let all = parts(connection, title_id)?;
            let found = if matched {
                AbsoluteNumbers::from_parts(&all)
                    .part_number(*absolute)
                    .and_then(|at| {
                        all.iter()
                            .find(|p| (p.season, p.number) == (Some(at.season), Some(at.number)))
                    })
            } else {
                None
            };
            found
                .or_else(|| {
                    all.iter()
                        .find(|p| p.season.is_none() && p.number == Some(*absolute))
                })
                .map(|p| p.id.clone())
        }
    };
    if let Some(id) = existing {
        return Ok(id);
    }
    let (season, number, air) = match numbering {
        FileNumbering::Numbered(at) => (Some(at.season), Some(at.number), None),
        FileNumbering::Aired(date) => (None, None, Some(date.as_str())),
        FileNumbering::Absolute(absolute) => (None, Some(*absolute), None),
    };
    let id = PartId::generate();
    connection.execute(
        "INSERT INTO part (id, title_id, state, season, number, air)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        (&id, title, PartState::Missing.as_str(), season, number, air),
    )?;
    Ok(id)
}

/// Show Kinds are one to a scan; the Want's or the match's Kind is the real one.
fn set_kind(connection: &Connection, id: &TitleId, kind: Kind) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE title SET kind = ?2 WHERE id = ?1",
        (&id, kind.as_str()),
    )?;
    Ok(())
}

/// A Part leaving `downloading` forgets its Download progress.
pub fn set_part_state(
    connection: &Connection,
    id: &PartId,
    state: PartState,
) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE part SET state = ?2, download = CASE WHEN ?2 = ?3 THEN download END
         WHERE id = ?1",
        (&id, state.as_str(), PartState::Downloading.as_str()),
    )?;
    Ok(())
}

/// Keeps the progress on each of its Parts still `downloading`.
pub fn set_download(
    connection: &Connection,
    progress: &DownloadProgress,
) -> Result<(), StoreError> {
    let ids: Vec<&str> = progress.part_ids.iter().map(|id| id.as_str()).collect();
    connection.execute(
        "UPDATE part SET download = ?2
         WHERE id IN (SELECT value FROM json_each(?1)) AND state = ?3",
        (
            serde_json::to_string(&ids)?,
            serde_json::to_string(progress)?,
            PartState::Downloading.as_str(),
        ),
    )?;
    Ok(())
}

/// The Download progress of each Title's Parts, one per Download.
pub fn downloads(
    connection: &Connection,
    title_ids: &[TitleId],
) -> Result<HashMap<TitleId, Vec<DownloadProgress>>, StoreError> {
    let ids: Vec<&str> = title_ids.iter().map(|id| id.as_str()).collect();
    let mut statement = connection.prepare(
        "SELECT DISTINCT title_id, download FROM part
         WHERE download IS NOT NULL AND title_id IN (SELECT value FROM json_each(?1))
         ORDER BY title_id, download",
    )?;
    let rows = statement.query_map([serde_json::to_string(&ids)?], |row| {
        let text: String = row.get(1)?;
        let progress: DownloadProgress = serde_json::from_str(&text).map_err(|e| invalid(1, e))?;
        Ok((row.get::<_, TitleId>(0)?, progress))
    })?;
    let mut downloads: HashMap<TitleId, Vec<DownloadProgress>> = HashMap::new();
    for row in rows {
        let (title_id, progress) = row?;
        let of_title = downloads.entry(title_id).or_default();
        // Parts written apart can differ by a poll; Jobs sharing a Download each name their own Parts.
        match of_title
            .iter_mut()
            .find(|known| known.client_download_id == progress.client_download_id)
        {
            Some(known) => {
                known.part_ids.extend(progress.part_ids);
                known.part_ids.sort_unstable();
                known.part_ids.dedup();
            }
            None => of_title.push(progress),
        }
    }
    Ok(downloads)
}

/// The progress of the Download these Parts are in, if one is running.
pub fn download_of(
    connection: &Connection,
    part_ids: &[PartId],
) -> Result<Option<DownloadProgress>, StoreError> {
    let ids: Vec<&str> = part_ids.iter().map(|id| id.as_str()).collect();
    let text: Option<String> = connection
        .query_row(
            "SELECT download FROM part
             WHERE download IS NOT NULL AND id IN (SELECT value FROM json_each(?1))
             ORDER BY id LIMIT 1",
            [serde_json::to_string(&ids)?],
            |row| row.get(0),
        )
        .optional()?;
    Ok(text.map(|text| serde_json::from_str(&text)).transpose()?)
}

/// Gives each Part the metadata's name, running time and Absolute number, matched by season
/// and number. A running time the source stops giving is kept; an Absolute number is not,
/// since another source's numbers would collide with the count that replaces them. That
/// holds for a Part the source no longer lists too: one stale number would put the whole
/// Title in source mode.
fn set_part_details(
    connection: &Connection,
    title_id: &TitleId,
    parts: &[PartMetadata],
) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE part SET absolute = NULL WHERE title_id = ?1 AND absolute IS NOT NULL",
        [title_id],
    )?;
    for part in parts {
        connection.execute(
            "UPDATE part SET name = ?4, running_minutes = coalesce(?5, running_minutes),
                 absolute = ?6
             WHERE title_id = ?1 AND season IS ?2 AND number IS ?3
                 AND (name IS NOT ?4 OR running_minutes IS NOT coalesce(?5, running_minutes)
                     OR absolute IS NOT ?6)",
            (
                &title_id,
                part.season,
                part.number,
                &part.name,
                part.running_minutes,
                part.absolute,
            ),
        )?;
    }
    Ok(())
}

/// Each Part's running time in minutes, where the metadata source gave one.
pub fn running_minutes(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<HashMap<PartId, u32>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT id, running_minutes FROM part WHERE title_id = ?1 AND running_minutes > 0",
    )?;
    let rows = statement.query_map([title_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Moves every `unreleased` Part that is out on `today` to `missing`, and returns them.
pub fn mark_out(connection: &mut Connection, today: &str) -> Result<Vec<PartId>, StoreError> {
    let transaction = connection.transaction()?;
    let unreleased = {
        let mut statement = transaction.prepare(&format!("{PART_SELECT} WHERE state = ?1"))?;
        let rows = statement.query_map([PartState::Unreleased.as_str()], read_part)?;
        rows.collect::<Result<Vec<Part>, rusqlite::Error>>()?
    };
    let mut out = Vec::new();
    for part in unreleased {
        if part.release_dates.is_out(today) {
            set_part_state(&transaction, &part.id, PartState::Missing)?;
            out.push(part.id);
        }
    }
    transaction.commit()?;
    Ok(out)
}

const PART_SELECT: &str =
    "SELECT id, title_id, state, season, number, cinema, digital, physical, air, name, absolute
     FROM part";

fn read_part(row: &Row<'_>) -> rusqlite::Result<Part> {
    Ok(Part {
        id: row.get(0)?,
        title_id: row.get(1)?,
        state: parsed(row, 2)?,
        season: row.get(3)?,
        number: row.get(4)?,
        name: row.get(9)?,
        release_dates: ReleaseDates {
            cinema: row.get(5)?,
            digital: row.get(6)?,
            physical: row.get(7)?,
            air: row.get(8)?,
        },
        absolute: row.get(10)?,
    })
}

/// The sixteen `TITLE_COLUMNS` from `first` on.
fn read_title(row: &Row<'_>, first: usize) -> rusqlite::Result<Title> {
    Ok(Title {
        id: row.get(first)?,
        kind: parsed(row, first + 1)?,
        name: row.get(first + 2)?,
        year: row.get(first + 3)?,
        ids: ExternalIds {
            tmdb_id: row
                .get::<_, Option<i64>>(first + 4)?
                .map(u64::try_from)
                .transpose()
                .map_err(|e| invalid(first + 4, e))?,
            imdb_id: row.get(first + 5)?,
            tvdb_id: row
                .get::<_, Option<i64>>(first + 6)?
                .map(u64::try_from)
                .transpose()
                .map_err(|e| invalid(first + 6, e))?,
        },
        poster: row.get(first + 7)?,
        aliases: row
            .get::<_, Option<String>>(first + 8)?
            .map(|text| serde_json::from_str(&text))
            .transpose()
            .map_err(|e| invalid(first + 8, e))?
            .unwrap_or_default(),
        profile_id: row.get::<_, Option<String>>(first + 9)?.map(ProfileId::new),
        follow: row.get(first + 10)?,
        removed: row.get(first + 11)?,
        needs_pick: row.get(first + 12)?,
        never_upgrade: row.get(first + 14)?,
        show_type: row
            .get::<_, Option<String>>(first + 15)?
            .map(|text| text.parse())
            .transpose()
            .map_err(|e| invalid(first + 15, e))?,
        tags: {
            let text: String = row.get(first + 13)?;
            let mut tags: Vec<Tag> =
                serde_json::from_str(&text).map_err(|e| invalid(first + 13, e))?;
            tags.sort();
            tags
        },
    })
}

fn show_type(metadata: &TitleMetadata) -> Option<&str> {
    metadata.facts.show_type.map(ShowType::as_str)
}

/// `NULL` for none, as on a Title never matched.
fn aliases_json(aliases: &[String]) -> Result<Option<String>, StoreError> {
    if aliases.is_empty() {
        return Ok(None);
    }
    Ok(Some(serde_json::to_string(aliases)?))
}

const TITLE_COLUMNS: &str =
    "title.id, title.kind, title.name, title.year, title.tmdb_id, title.imdb_id, title.tvdb_id,
     title.poster, title.aliases, title.profile_id, title.follow, title.removed_at IS NOT NULL,
     title.needs_pick, (SELECT json_group_array(tag) FROM title_tag
         WHERE title_tag.title_id = title.id AND origin != 'removed'), title.never_upgrade,
     title.show_type";

/// `want` columns then `TITLE_COLUMNS`, which `format!` cannot splice into a `const`.
fn select() -> String {
    format!(
        "SELECT want.id, want.scope, want.matched_at IS NOT NULL, want.added_at, want.live,
             {TITLE_COLUMNS}
         FROM want JOIN title ON title.id = want.title_id"
    )
}

/// A `want` row before its progress is counted from the Parts.
struct WantRow {
    id: WantId,
    scope: Scope,
    matched: bool,
    added_at: String,
    live: bool,
    title: Title,
}

impl WantRow {
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        let scope: String = row.get(1)?;
        Ok(Self {
            id: row.get(0)?,
            scope: serde_json::from_str(&scope).map_err(|e| invalid(1, e))?,
            matched: row.get(2)?,
            added_at: row.get(3)?,
            live: row.get(4)?,
            title: read_title(row, 5)?,
        })
    }

    fn into_want(self, connection: &Connection) -> Result<Want, StoreError> {
        let progress = WantProgress::of(activity(connection, &self.title.id)?);
        let Some(profile_id) = self.title.profile_id.clone() else {
            return Err(StoreError::Conflict(format!(
                "want {}: its Title has no Profile",
                self.id
            )));
        };
        let would_take = would_take_of(connection, &self.title.id)?;
        Ok(Want {
            id: self.id,
            state: WantState::of(self.title.needs_pick, self.matched, &progress),
            title: self.title,
            scope: self.scope,
            profile_id,
            matched: self.matched,
            progress,
            live: self.live,
            would_take,
            added_at: self.added_at,
            searched_at: None,
            missed: Vec::new(),
            collecting: Vec::new(),
        })
    }
}

fn parsed<T>(row: &Row<'_>, index: usize) -> rusqlite::Result<T>
where
    T: FromStr,
    T::Err: std::error::Error + Send + Sync + 'static,
{
    let text: String = row.get(index)?;
    text.parse().map_err(|e| invalid(index, e))
}

pub(crate) fn invalid(
    index: usize,
    error: impl std::error::Error + Send + Sync + 'static,
) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(index, Type::Text, Box::new(error))
}

#[cfg(test)]
#[allow(
    clippy::disallowed_methods,
    reason = "tests set up and remove their own files"
)]
mod tests {
    use std::path::PathBuf;

    use bowerbird_core::{PartNumber, WarningAnswer, WarningKind};

    use super::*;
    use crate::{Store, warning};

    const TODAY: &str = "2026-12-11";

    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bowerbird-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("bowerbird.db")
    }

    /// A store with the library area's stand-in `media_file` table, which the Want
    /// lifecycle reads.
    async fn with_store<T: Send + 'static>(
        name: &str,
        f: impl FnOnce(&mut Connection) -> Result<T, StoreError> + Send + 'static,
    ) -> T {
        let path = temp_path(name);
        let store = Store::new(path.clone(), &[]);
        let out = store
            .call(move |connection| {
                connection.execute_batch(
                    "CREATE TABLE media_file (id TEXT PRIMARY KEY, part_id TEXT,
                         root_id TEXT, quality TEXT, replaced_by TEXT, gone_at TEXT)",
                )?;
                f(connection)
            })
            .await
            .unwrap();
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
        out
    }

    fn input() -> NewWant {
        NewWant {
            kind: Kind::Film,
            name: "Dune".into(),
            year: Some(2021),
            ids: ExternalIds::default(),
            scope: Scope::default(),
            profile_id: ProfileId::new("hd"),
        }
    }

    fn show(scope: Scope) -> NewWant {
        NewWant {
            kind: Kind::Show,
            name: "Severance".into(),
            year: Some(2022),
            scope,
            ..input()
        }
    }

    fn episode(season: u32, number: u32, digital: &str) -> PartMetadata {
        PartMetadata {
            absolute: None,
            running_minutes: None,
            season: Some(season),
            number: Some(number),
            name: None,
            release_dates: ReleaseDates {
                digital: Some(digital.into()),
                ..ReleaseDates::default()
            },
        }
    }

    fn show_metadata() -> TitleMetadata {
        TitleMetadata {
            kind: Kind::Show,
            status: None,
            original_name: None,
            overview: None,
            name: "Severance".into(),
            year: Some(2022),
            ids: ExternalIds {
                tmdb_id: Some(95396),
                ..ExternalIds::default()
            },
            parts: vec![
                episode(1, 1, "2022-02-18"),
                episode(1, 2, "2022-02-18"),
                episode(2, 1, "2025-01-17"),
                episode(3, 1, "2099-01-01"),
            ],
            poster: None,
            aliases: Vec::new(),
            facts: Default::default(),
        }
    }

    fn film_metadata(digital: &str) -> TitleMetadata {
        TitleMetadata {
            kind: Kind::Film,
            status: None,
            original_name: None,
            overview: None,
            name: "Dune".into(),
            aliases: Vec::new(),
            year: Some(2021),
            ids: ExternalIds {
                tmdb_id: Some(438631),
                ..ExternalIds::default()
            },
            parts: vec![PartMetadata {
                absolute: None,
                running_minutes: None,
                season: None,
                number: None,
                name: None,
                release_dates: ReleaseDates {
                    digital: Some(digital.into()),
                    ..ReleaseDates::default()
                },
            }],
            poster: None,
            facts: Default::default(),
        }
    }

    fn states(connection: &Connection, title_id: &TitleId) -> Vec<(u32, u32, PartState)> {
        let parts = parts(connection, title_id).unwrap();
        let rows = parts.iter().map(|p| {
            let (season, number) = (p.season.unwrap(), p.number.unwrap());
            (season, number, p.state)
        });
        rows.collect()
    }

    fn chosen(seasons: &[u32], parts: &[(u32, u32)], future: bool) -> Scope {
        Scope {
            selection: Selection::Chosen {
                seasons: seasons.iter().copied().collect(),
                parts: parts
                    .iter()
                    .map(|&(season, number)| PartNumber { season, number })
                    .collect(),
            },
            future,
            specials: false,
        }
    }

    /// What a Job's Place does to the store: a live media file, the Part `available`, and
    /// the Want fulfilled when that was its last missing Part.
    fn place(connection: &Connection, part_id: &PartId) -> Result<(), StoreError> {
        connection.execute(
            "INSERT INTO media_file (id, part_id, root_id) VALUES (?1, ?2, 'films')",
            (bowerbird_core::id::MediaFileId::generate(), part_id),
        )?;
        set_part_state(connection, part_id, PartState::Available)?;
        fulfil(connection, &part(connection, part_id)?.title_id)?;
        Ok(())
    }

    fn event_names(connection: &Connection) -> Vec<String> {
        let mut statement = connection
            .prepare("SELECT name FROM event ORDER BY seq")
            .unwrap();
        let rows = statement.query_map([], |row| row.get(0)).unwrap();
        rows.collect::<Result<_, _>>().unwrap()
    }

    /// #159 1.8: a film is always exactly one of in the Library, wanted, or neither.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Where {
        Library,
        Wanted,
        Absent,
    }

    fn where_is(connection: &Connection, name: &str) -> Where {
        let named = Named {
            kind: Kind::Film,
            name,
            year: Some(2021),
            ids: &ExternalIds::default(),
        };
        let Some(id) = find_title(connection, &named, None).unwrap() else {
            return Where::Absent;
        };
        let title = title(connection, &id).unwrap();
        let wanted = of_title(connection, &id).unwrap().is_some();
        let held = !title.removed
            && parts(connection, &id)
                .unwrap()
                .iter()
                .any(|part| part.state == PartState::Available);
        match (wanted, held, title.removed) {
            (true, _, false) => Where::Wanted,
            (false, true, false) => Where::Library,
            (false, _, true) | (false, false, false) => Where::Absent,
            (true, _, true) => panic!("a removed Title has a Want"),
        }
    }

    #[derive(Debug, Clone, Copy)]
    enum Step {
        Ask,
        Match,
        Place,
        Cancel,
        Remove,
    }

    #[tokio::test]
    async fn a_film_is_in_the_library_wanted_or_absent() {
        use Step::{Ask, Cancel, Match, Place, Remove};
        use Where::{Absent, Library, Wanted};
        let steps = [
            (Ask, Wanted),
            (Cancel, Absent),
            (Ask, Wanted),
            (Match, Wanted),
            (Place, Library),
            (Remove, Absent),
            (Ask, Wanted),
            (Match, Library),
            (Remove, Absent),
            (Ask, Wanted),
            (Cancel, Library),
        ];
        let seen = with_store("film-lifecycle", move |connection| {
            let bus = EventBus::default();
            let mut want: Option<Want> = None;
            let mut seen = Vec::new();
            for (step, _) in &steps {
                match step {
                    Ask => want = Some(add(connection, &bus, input())?),
                    Match => {
                        let id = want.as_ref().unwrap().id.clone();
                        let matched = match_title(
                            connection,
                            &bus,
                            &id,
                            &film_metadata("2021-11-23"),
                            TODAY,
                        )?;
                        want = Some(matched);
                    }
                    Place => {
                        let title_id = &want.as_ref().unwrap().title.id;
                        let part = film_part(connection, title_id)?;
                        place(connection, &part)?;
                    }
                    Cancel => {
                        cancel(connection, &bus, &want.as_ref().unwrap().id)?;
                    }
                    Remove => {
                        let title_id = want.as_ref().unwrap().title.id.clone();
                        let transaction = connection.transaction()?;
                        remove_title(&transaction, &title_id)?;
                        transaction.commit()?;
                    }
                }
                seen.push(where_is(connection, "Dune"));
            }
            Ok(seen)
        })
        .await;
        let expected: Vec<Where> = steps.iter().map(|(_, at)| *at).collect();
        assert_eq!(seen, expected, "{steps:?}");
    }

    #[tokio::test]
    async fn a_pick_corrects_the_show_kind_a_scan_guessed() {
        with_store("pick-kind", |connection| {
            let Some((scanned, true)) = show_title(connection, Kind::Show, "Frieren", None)? else {
                panic!("the scan creates the Title");
            };
            let ids = ExternalIds {
                tmdb_id: Some(209_867),
                ..ExternalIds::default()
            };
            let picked = picked_title(connection, Kind::Anime, "Frieren", None, &ids)?;
            assert_eq!(picked, Some((scanned.clone(), false)));
            let picked = title(connection, &scanned)?;
            assert_eq!(picked.kind, Kind::Anime);
            assert_eq!(picked.ids.tmdb_id, Some(209_867));
            Ok(())
        })
        .await;
    }

    /// #368: a show with Parts in mixed states reads as the first that holds, a collecting
    /// Job and a queued Download included, in `want_get` and `title_list` alike.
    #[tokio::test]
    async fn a_show_reads_as_the_first_state_its_parts_are_in() {
        with_store("states", |connection| {
            connection.execute_batch(include_str!(
                "../../bowerbird-engine/migrations/0001_job.sql"
            ))?;
            let bus = EventBus::default();
            let want = add(connection, &bus, show(Scope::default()))?;
            assert_eq!(want.state, WantState::NotMatched);
            // S01E01, S01E02 and S02E01 out, S03E01 not.
            let want = match_title(connection, &bus, &want.id, &show_metadata(), TODAY)?;
            assert_eq!(want.state, WantState::Missing);
            let p = parts(connection, &want.title.id)?;
            let read = |c: &Connection| get(c, &want.id).unwrap();

            set_part_state(connection, &p[0].id, PartState::Searching)?;
            assert_eq!(read(connection).state, WantState::Searching);
            connection.execute(
                "INSERT INTO job (id, title_id, stage, state, shadow, started_at, updated_at,
                     choose_at)
                 VALUES ('job_1', ?1, 'decide', 'running', 0, '', '', '2026-12-12T17:33:00Z')",
                [&want.title.id],
            )?;
            connection.execute(
                "INSERT INTO job_part (job_id, part_id) VALUES ('job_1', ?1)",
                [&p[0].id],
            )?;
            assert_eq!(read(connection).state, WantState::Choosing);

            set_part_state(connection, &p[1].id, PartState::Downloading)?;
            let download = |state: &str| {
                connection.execute(
                    "UPDATE part SET download = json_object('client_download_id', 'abc',
                         'part_ids', json_array(id), 'state', ?2, 'progress', 0.5,
                         'reported_at', '2026-12-12T00:00:00Z')
                     WHERE id = ?1",
                    (&p[1].id, state),
                )
            };
            download("queued")?;
            assert_eq!(read(connection).state, WantState::Queued);
            download("downloading")?;
            assert_eq!(read(connection).state, WantState::Downloading);

            set_part_state(connection, &p[2].id, PartState::NeedsHelp)?;
            let want = read(connection);
            assert_eq!(want.state, WantState::NeedsHelp);
            assert_eq!(
                want.progress,
                WantProgress {
                    parts: 4,
                    choosing: 1,
                    downloading: 1,
                    needs_help: 1,
                    unreleased: 1,
                    ..WantProgress::default()
                }
            );
            let filter = TitleFilter {
                limit: 10,
                ..TitleFilter::default()
            };
            let listed = titles(connection, &filter)?;
            assert_eq!(listed.titles[0].want_state, Some(WantState::NeedsHelp));
            Ok(())
        })
        .await;
    }

    /// `parts_out_all` counts a skipped Part that is out, and an `unreleased` one whose
    /// date has passed, but not one still to come.
    #[tokio::test]
    async fn parts_out_all_counts_every_part_out() {
        with_store("out-all", |connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, show(Scope::default()))?;
            let want = match_title(connection, &bus, &want.id, &show_metadata(), TODAY)?;
            let p = parts(connection, &want.title.id)?;
            set_part_state(connection, &p[0].id, PartState::Skipped)?;
            set_part_state(connection, &p[2].id, PartState::Unreleased)?;
            let filter = TitleFilter {
                limit: 10,
                ..TitleFilter::default()
            };
            let listed = &titles(connection, &filter)?.titles[0];
            assert_eq!((listed.parts_out, listed.parts_out_all), (1, 3));
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn a_want_goes_once_fulfilled_and_the_log_keeps_it() {
        with_store("fulfilled", |connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, show(chosen(&[1], &[], false)))?;
            assert!(!want.matched);
            let want = match_title(connection, &bus, &want.id, &show_metadata(), TODAY)?;
            assert_eq!(want.progress.parts, 2);
            assert_eq!(want.progress.missing, 2);
            let title_id = want.title.id.clone();
            let s1 = parts(connection, &title_id)?;

            place(connection, &s1[0].id)?;
            let partly = get(connection, &want.id)?;
            assert_eq!((partly.progress.available, partly.progress.missing), (1, 1));

            place(connection, &s1[1].id)?;
            assert!(matches!(
                get(connection, &want.id),
                Err(StoreError::NotFound(_))
            ));
            let title = title(connection, &title_id)?;
            assert_eq!(
                title.profile_id,
                Some(ProfileId::new("hd")),
                "the Profile stays"
            );
            assert!(!title.follow, "future was off");
            assert_eq!(
                states(connection, &title_id),
                [
                    (1, 1, PartState::Available),
                    (1, 2, PartState::Available),
                    (2, 1, PartState::Skipped),
                    (3, 1, PartState::Skipped)
                ]
            );
            let payload: String = connection.query_row(
                "SELECT payload FROM event WHERE name = 'want_fulfilled'",
                [],
                |row| row.get(0),
            )?;
            let Event::WantFulfilled { want: gone, parts } = serde_json::from_str(&payload)? else {
                panic!("{payload}");
            };
            assert_eq!(gone.id, want.id);
            assert_eq!(gone.title.name, "Severance");
            assert_eq!(parts.len(), 2, "what it got");
            assert_eq!(
                available(connection)?.len(),
                2,
                "upgrades run from the Title"
            );
            assert!(missing(connection)?.is_empty());
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn a_followed_show_gets_a_want_for_a_new_episode() {
        with_store("follow", |connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, show(chosen(&[1], &[], true)))?;
            let want = match_title(connection, &bus, &want.id, &show_metadata(), TODAY)?;
            let title_id = want.title.id.clone();
            for part in parts(connection, &title_id)? {
                if part.state == PartState::Missing {
                    place(connection, &part.id)?;
                }
            }
            assert!(
                of_title(connection, &title_id)?.is_none(),
                "waiting for nothing"
            );
            assert!(title(connection, &title_id)?.follow);

            let mut metadata = show_metadata();
            let refreshed = refresh_title(connection, &bus, &title_id, &metadata, TODAY)?;
            assert_eq!(refreshed.wanted, None, "nothing new");

            metadata.parts.push(episode(3, 2, "2099-01-08"));
            let refreshed = refresh_title(connection, &bus, &title_id, &metadata, TODAY)?;
            let wanted = refreshed.wanted.expect("a Want for S03E02");
            let new = get(connection, &wanted)?;
            assert!(new.matched);
            assert_eq!(new.profile_id, ProfileId::new("hd"), "the Title's Profile");
            assert_eq!(new.scope, chosen(&[], &[(3, 2)], true));
            assert_eq!(new.progress.unreleased, 1);
            let s3e2 = parts(connection, &title_id)?
                .into_iter()
                .find(|part| part.number == Some(2) && part.season == Some(3))
                .unwrap();
            assert_eq!(s3e2.state, PartState::Unreleased);
            set_part_state(connection, &s3e2.id, PartState::Missing)?;
            place(connection, &s3e2.id)?;
            assert!(of_title(connection, &title_id)?.is_none(), "in, so gone");

            let unfollowed = set_title(
                connection,
                &bus,
                &title_id,
                &TitleChange {
                    profile_id: None,
                    follow: Some(false),
                    never_upgrade: None,
                },
            )?;
            assert!(!unfollowed.follow);
            metadata.parts.push(episode(3, 3, "2099-01-15"));
            let refreshed = refresh_title(connection, &bus, &title_id, &metadata, TODAY)?;
            assert_eq!(refreshed.wanted, None, "not followed");
            assert_eq!(refreshed.added.len(), 1);
            assert_eq!(
                part(connection, &refreshed.added[0])?.state,
                PartState::Skipped
            );
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn a_source_without_absolute_numbers_clears_them_on_every_part() {
        with_store("absolute-cleared", |connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, show(chosen(&[1, 2], &[], false)))?;
            let mut metadata = show_metadata();
            for (absolute, part) in (1..).zip(&mut metadata.parts) {
                part.absolute = Some(absolute * 10);
            }
            let want = match_title(connection, &bus, &want.id, &metadata, TODAY)?;
            let title_id = want.title.id.clone();
            let held = parts(connection, &title_id)?
                .into_iter()
                .find(|part| (part.season, part.number) == (Some(2), Some(1)))
                .unwrap();
            assert_eq!(held.absolute, Some(30));
            place(connection, &held.id)?;

            // The new source numbers no Part and no longer lists S02E01.
            let mut switched = show_metadata();
            switched.parts.retain(|part| part.season != Some(2));
            refresh_title(connection, &bus, &title_id, &switched, TODAY)?;
            let parts = parts(connection, &title_id)?;
            assert!(
                parts.iter().all(|part| part.absolute.is_none()),
                "{parts:?}"
            );
            let numbers = AbsoluteNumbers::from_parts(&parts);
            assert_eq!(numbers.of(Some(2), Some(1)), Some(3), "counted");
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn asking_again_changes_the_open_want() {
        with_store("ask-again", |connection| {
            let bus = EventBus::default();
            let first = add(connection, &bus, show(chosen(&[2], &[], false)))?;
            let first = match_title(connection, &bus, &first.id, &show_metadata(), TODAY)?;
            let again = add(
                connection,
                &bus,
                NewWant {
                    profile_id: ProfileId::new("4k"),
                    ..show(chosen(&[1, 2], &[], false))
                },
            )?;
            assert_eq!(again.id, first.id, "one Want per Title");
            assert_eq!(again.profile_id, ProfileId::new("4k"));
            assert_eq!(again.progress.missing, 3);
            assert_eq!(list(connection, None, 0, 100)?.0.len(), 1);
            assert!(event_names(connection).contains(&"want_changed".to_owned()));

            // Same show, named so only the match can tell.
            let typo = add(
                connection,
                &bus,
                NewWant {
                    name: "Severence".into(),
                    ..show(chosen(&[1], &[], false))
                },
            )?;
            assert_ne!(typo.title.id, first.title.id);
            let refused = match_title(connection, &bus, &typo.id, &show_metadata(), TODAY);
            assert!(
                matches!(refused, Err(StoreError::Conflict(_))),
                "{refused:?}"
            );
            assert!(!get(connection, &typo.id)?.matched);
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn cancelling_leaves_the_library_alone() {
        with_store("cancel", |connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, show(Scope::default()))?;
            let want = match_title(connection, &bus, &want.id, &show_metadata(), TODAY)?;
            let title_id = want.title.id.clone();
            let s1e1 = parts(connection, &title_id)?[0].id.clone();
            place(connection, &s1e1)?;
            let s1e2 = parts(connection, &title_id)?[1].id.clone();
            set_part_state(connection, &s1e2, PartState::Downloading)?;

            let cancelled = cancel(connection, &bus, &want.id)?;
            assert_eq!(cancelled.id, want.id);
            assert!(of_title(connection, &title_id)?.is_none());
            assert_eq!(
                states(connection, &title_id),
                [
                    (1, 1, PartState::Available),
                    (1, 2, PartState::Skipped),
                    (2, 1, PartState::Skipped),
                    (3, 1, PartState::Skipped)
                ],
                "the file stays; the rest is no longer wanted, so a running Job stops"
            );
            assert!(!title(connection, &title_id)?.follow);
            assert!(matches!(
                cancel(connection, &bus, &want.id),
                Err(StoreError::NotFound(_))
            ));
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn a_removed_title_is_hidden_and_not_adopted() {
        with_store("removed", |connection| {
            let bus = EventBus::default();
            let (id, created) =
                film_title(connection, "Dune", 2021, &ExternalIds::default())?.unwrap();
            assert!(created);
            let transaction = connection.transaction()?;
            let (removed, logged) = remove_title(&transaction, &id)?;
            transaction.commit()?;
            assert!(removed.removed && logged.is_empty());
            assert_eq!(
                film_title(connection, "Dune", 2021, &ExternalIds::default())?,
                None,
                "a scan leaves it"
            );
            let filter = TitleFilter {
                limit: 10,
                ..TitleFilter::default()
            };
            assert_eq!(titles(connection, &filter)?.total, 0, "hidden");
            let back = add(connection, &bus, input())?;
            assert_eq!(back.title.id, id, "asking again brings it back");
            assert!(!back.title.removed);
            assert_eq!(titles(connection, &filter)?.total, 1);
            Ok(())
        })
        .await;
    }

    /// `ask` wants the gone film again under a new Want; `remove` takes it out.
    #[tokio::test]
    async fn a_gone_file_is_asked_for_again_or_removed() {
        with_store("file-gone", |connection| {
            let bus = EventBus::default();
            let gone = |connection: &mut Connection, name: &str| {
                let (title_id, _) =
                    film_title(connection, name, 2021, &ExternalIds::default())?.unwrap();
                let part_id = film_part(connection, &title_id)?;
                set_part_state(connection, &part_id, PartState::Skipped)?;
                warning::raise(
                    connection,
                    &warning::NewWarning {
                        kind: WarningKind::FileGone,
                        metadata_source: None,
                        indexer_id: None,
                        title_id: Some(title_id.clone()),
                        root_id: None,
                        want_id: None,
                        part_ids: vec![part_id.clone()],
                        paths: Vec::new(),
                        reason: None,
                        message: "gone".into(),
                    },
                )?;
                let id = warning::list(connection)?.pop().unwrap().id;
                Ok::<_, StoreError>((title_id, part_id, id))
            };
            let (dune, part, asked) = gone(connection, "Dune")?;
            let refused = warning::answer(connection, &bus, &asked, WarningAnswer::Want, None);
            assert!(
                matches!(refused, Err(StoreError::Conflict(_))),
                "no Profile: {refused:?}"
            );
            let profile = Some(ProfileId::new("hd"));
            warning::answer(connection, &bus, &asked, WarningAnswer::Want, profile)?;
            assert_eq!(super::part(connection, &part)?.state, PartState::Missing);
            let want = of_title(connection, &dune)?.unwrap();
            assert_eq!(want.profile_id.as_str(), "hd");

            let (heat, _, removed) = gone(connection, "Heat")?;
            warning::answer(connection, &bus, &removed, WarningAnswer::Remove, None)?;
            assert!(title(connection, &heat)?.removed);
            assert!(warning::list(connection)?.is_empty());
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn a_want_long_out_with_nothing_found_asks_if_still_wanted() {
        with_store("still-wanted", |connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, input())?;
            // Out on 2026-06-01: 193 days before TODAY.
            let want = match_title(
                connection,
                &bus,
                &want.id,
                &film_metadata("2026-06-01"),
                TODAY,
            )?;
            assert_eq!(
                warning::ask_still_wanted(connection, &bus, TODAY, 180)?,
                0,
                "just asked for"
            );
            connection.execute(
                "UPDATE want SET matched_at = '2026-06-01T00:00:00Z' WHERE id = ?1",
                [&want.id],
            )?;
            assert_eq!(
                warning::ask_still_wanted(connection, &bus, TODAY, 200)?,
                0,
                "too soon"
            );
            connection.execute(
                "UPDATE want SET matched_at = '2025-01-01T00:00:00Z' WHERE id = ?1",
                [&want.id],
            )?;
            assert_eq!(
                warning::ask_still_wanted(connection, &bus, TODAY, 200)?,
                0,
                "asked for long ago, but out only 193 days"
            );
            assert_eq!(warning::ask_still_wanted(connection, &bus, TODAY, 180)?, 1);
            assert_eq!(
                warning::ask_still_wanted(connection, &bus, TODAY, 180)?,
                0,
                "open"
            );
            let open = warning::list(connection)?;
            assert_eq!(open.len(), 1);
            assert_eq!(open[0].kind, WarningKind::StillWanted);
            assert_eq!(open[0].want_id.as_ref(), Some(&want.id));
            assert_eq!(
                open[0].answers,
                [WarningAnswer::Keep, WarningAnswer::Cancel]
            );

            warning::answer(connection, &bus, &open[0].id, WarningAnswer::Keep, None)?;
            assert!(warning::list(connection)?.is_empty());
            assert!(get(connection, &want.id).is_ok(), "kept, still searched");
            let soon = "2027-01-01";
            assert_eq!(
                warning::ask_still_wanted(connection, &bus, soon, 180)?,
                0,
                "just kept"
            );
            connection.execute(
                "UPDATE want SET kept_at = '2026-01-01T00:00:00Z' WHERE id = ?1",
                [&want.id],
            )?;
            assert_eq!(
                warning::ask_still_wanted(connection, &bus, TODAY, 180)?,
                1,
                "again"
            );

            let open = warning::list(connection)?;
            warning::answer(connection, &bus, &open[0].id, WarningAnswer::Cancel, None)?;
            assert!(matches!(
                get(connection, &want.id),
                Err(StoreError::NotFound(_))
            ));
            let names = event_names(connection);
            for name in ["warning_raised", "warning_answered", "want_cancelled"] {
                assert!(names.contains(&name.to_owned()), "{name}: {names:?}");
            }
            Ok(())
        })
        .await;
    }

    /// A `still_wanted` Warning closes once nothing it asks about is still waiting (#221).
    #[tokio::test]
    async fn a_still_wanted_warning_closes_when_it_no_longer_applies() {
        for (case, closes) in [
            ("searching", false),
            ("downloading", true),
            ("placed", true),
            ("cancelled", true),
            ("removed", true),
        ] {
            with_store(&format!("still-wanted-{case}"), move |connection| {
                let bus = EventBus::default();
                let want = add(connection, &bus, input())?;
                let want = match_title(
                    connection,
                    &bus,
                    &want.id,
                    &film_metadata("2026-06-01"),
                    TODAY,
                )?;
                connection.execute(
                    "UPDATE want SET matched_at = '2026-06-01T00:00:00Z' WHERE id = ?1",
                    [&want.id],
                )?;
                assert_eq!(warning::ask_still_wanted(connection, &bus, TODAY, 180)?, 1);
                let part_id = parts(connection, &want.title.id)?[0].id.clone();
                match case {
                    "searching" => {
                        set_part_state(connection, &part_id, PartState::Searching)?;
                        fulfil(connection, &want.title.id)?;
                    }
                    "downloading" => {
                        set_part_state(connection, &part_id, PartState::Downloading)?;
                        fulfil(connection, &want.title.id)?;
                    }
                    "placed" => place(connection, &part_id)?,
                    "cancelled" => {
                        cancel(connection, &bus, &want.id)?;
                    }
                    _ => {
                        remove_title(connection, &want.title.id)?;
                    }
                }
                let open = warning::list(connection)?;
                assert_eq!(open.is_empty(), closes, "{case}: {open:?}");
                let names = event_names(connection);
                let closed = names.iter().any(|name| name == "warning_closed");
                assert_eq!(closed, closes, "{case}: {names:?}");
                Ok(())
            })
            .await;
        }
    }

    #[tokio::test]
    async fn wants_and_events_survive_a_restart() {
        let path = temp_path("restart");
        let added = Store::new(path.clone(), &[])
            .call(|connection| add(connection, &EventBus::default(), input()))
            .await
            .unwrap();
        assert!(!added.matched);
        assert_eq!(added.title.kind, Kind::Film);

        let store = Store::new(path.clone(), &[]);
        let (wants, _) = store
            .call(|connection| list(connection, None, 0, 100))
            .await
            .unwrap();
        assert_eq!(wants, vec![added.clone()]);
        let (name, payload): (String, String) = store
            .call(|connection| {
                Ok(
                    connection.query_row("SELECT name, payload FROM event", [], |row| {
                        Ok((row.get(0)?, row.get(1)?))
                    })?,
                )
            })
            .await
            .unwrap();
        assert_eq!(name, "want_added");
        let event: Event = serde_json::from_str(&payload).unwrap();
        assert_eq!(event, Event::WantAdded { want: added });

        let tampered = store
            .call(|connection| Ok(connection.execute("DELETE FROM event", [])?))
            .await;
        assert!(tampered.is_err(), "the event log accepted a delete");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[tokio::test]
    async fn titles_filter_page_and_count() {
        let (page, article, shows, literal, held) = with_store("titles", |connection| {
            for (n, kind, name) in [
                (1, Kind::Film, "Alien"),
                (2, Kind::Film, "Aliens"),
                (3, Kind::Show, "Alien: Earth"),
                (4, Kind::Film, "100%_Wolf"),
                (5, Kind::Show, "The Alienist"),
                (6, Kind::Film, "Alien 3"),
            ] {
                connection.execute(
                    "INSERT INTO title (id, kind, name, profile_id)
                     VALUES (printf('title_%017d', ?1), ?2, ?3, 'p')",
                    (n, kind.as_str(), name),
                )?;
            }
            connection.execute(
                "UPDATE title SET removed_at = '2026-12-11T00:00:00Z' WHERE name = 'Alien 3'",
                [],
            )?;
            connection.execute(
                "INSERT INTO part (id, title_id, state)
                 SELECT printf('part_%017d', row_number() OVER ()),
                     printf('title_%017d', column1), column2
                 FROM (VALUES (1, 'available'), (3, 'skipped'), (3, 'missing'),
                     (3, 'needs_help'), (3, 'needs_help'), (3, 'unreleased'))",
                [],
            )?;
            connection.execute(
                "INSERT INTO want (id, title_id, scope)
                 VALUES (printf('want_%017d', 1), printf('title_%017d', 3), '{}')",
                [],
            )?;
            // Alien has a live file beside a replaced one; Alien: Earth's is gone.
            connection.execute(
                "INSERT INTO media_file (id, part_id, replaced_by, gone_at)
                 VALUES ('a', printf('part_%017d', 1), NULL, NULL),
                        ('b', printf('part_%017d', 1), 'a', NULL),
                        ('c', printf('part_%017d', 3), NULL, '2026-12-11T00:00:00Z')",
                [],
            )?;
            let filter = |kinds: Vec<Kind>, name: &str, offset| TitleFilter {
                kinds,
                name: Some(name.to_owned()),
                held: None,
                offset,
                limit: 1,
                ..TitleFilter::default()
            };
            let page = titles(connection, &filter(vec![], "ALIEN", 1))?;
            let article = titles(connection, &filter(vec![], "alien", 2))?;
            let shows = titles(connection, &filter(vec![Kind::Show], "alien", 0))?;
            let literal = titles(connection, &filter(vec![], "%_", 0))?;
            let names = |held| {
                let filter = TitleFilter {
                    held: Some(held),
                    limit: 10,
                    ..filter(vec![], "alien", 0)
                };
                titles(connection, &filter).map(|page| {
                    page.titles
                        .into_iter()
                        .map(|summary| (summary.title.name, summary.held))
                        .collect::<Vec<_>>()
                })
            };
            let held = (names(true)?, names(false)?);
            Ok((page, article, shows, literal, held))
        })
        .await;
        assert_eq!(
            page.total, 4,
            "case aside, every Kind, the removed one hidden"
        );
        assert_eq!(
            held.0,
            [("Alien".to_owned(), true)],
            "held: only a live file counts"
        );
        assert_eq!(
            held.1,
            [
                ("Alien: Earth".to_owned(), false),
                ("The Alienist".to_owned(), false),
                ("Aliens".to_owned(), false)
            ],
            "not held: wanted, gone or never on disk"
        );
        assert_eq!(page.titles[0].title.name, "Alien: Earth", "second by name");
        assert_eq!(
            article.titles[0].title.name, "The Alienist",
            "sorts as Alienist, before Aliens"
        );
        let show = &shows.titles[0];
        assert_eq!(
            (
                show.parts_out,
                show.parts_available,
                show.parts_unreleased,
                show.parts_needs_help,
                show.want_count,
            ),
            (3, 0, 1, 2, 1),
            "wanted, available, unreleased, needs help, open Wants"
        );
        assert_eq!(
            literal.titles[0].title.name, "100%_Wolf",
            "% and _ match themselves"
        );
        assert_eq!(literal.titles.len(), 1);
    }

    #[test]
    fn same_title_by_id_else_by_name_and_year() {
        let ids = |tmdb_id, imdb_id: Option<&str>| ExternalIds {
            tmdb_id,
            imdb_id: imdb_id.map(Into::into),
            tvdb_id: None,
        };
        let existing = |name: &str, year, ids| Title {
            id: TitleId::generate(),
            kind: Kind::Film,
            name: name.into(),
            year,
            ids,
            poster: None,
            aliases: Vec::new(),
            profile_id: None,
            never_upgrade: false,
            follow: false,
            removed: false,
            needs_pick: false,
            tags: Vec::new(),
            show_type: None,
        };
        let named = |name, year, ids| Named {
            kind: Kind::Film,
            name,
            year,
            ids,
        };
        let none = ids(None, None);
        let adopted = existing("Spider-Man - No Way Home", Some(2021), none.clone());
        assert!(is_same(
            &adopted,
            &named("Spider Man: No Way Home", Some(2021), &none)
        ));
        assert!(!is_same(&adopted, &named("Spider-Man", Some(2021), &none)));
        assert!(
            !is_same(&adopted, &named("Spider-Man - No Way Home", None, &none)),
            "remakes"
        );
        let dune = ids(Some(438631), None);
        assert!(
            is_same(
                &existing("Dune", Some(2021), none.clone()),
                &named("Dune", Some(2021), &dune)
            ),
            "an id only one side has is no evidence"
        );
        let matched = existing("Dune: Part One", Some(2021), dune.clone());
        assert!(
            is_same(&matched, &named("Duna", Some(2022), &dune)),
            "the id decides"
        );
        let other = ids(Some(1), None);
        assert!(!is_same(&matched, &named("Dune", Some(2021), &other)));
        let imdb = existing("Dune", Some(2021), ids(None, Some("tt1160419")));
        let other = ids(None, Some("tt0087182"));
        assert!(!is_same(&imdb, &named("Dune", Some(2021), &other)));
        let mut show = existing("Dune", Some(2021), none.clone());
        show.kind = Kind::Show;
        assert!(!is_same(&show, &named("Dune", Some(2021), &none)));
        let anime = |name, year| Named {
            kind: Kind::Anime,
            name,
            year,
            ids: &none,
        };
        assert!(is_same(&show, &anime("Dune", None)), "show Kinds are one");
        show.year = None;
        assert!(
            is_same(&show, &anime("Dune", Some(2021))),
            "a folder without a year"
        );
        assert!(!is_same(&show, &anime("Dune Prophecy", Some(2024))));
        assert!(!is_same(
            &existing("!!", None, none.clone()),
            &named("?", None, &none)
        ));
    }

    #[tokio::test]
    async fn a_want_reuses_the_title_a_scan_adopted() {
        with_store("reuse", |connection| {
            let bus = EventBus::default();
            let (adopted, created) =
                film_title(connection, "Dune", 2021, &ExternalIds::default())?.unwrap();
            assert!(created);
            let part = film_part(connection, &adopted)?;
            place(connection, &part)?;

            // Without a year only the match can tell, and the Want moves then.
            let mut undated = input();
            undated.year = None;
            let undated = add(connection, &bus, undated)?;
            assert_ne!(undated.title.id, adopted);
            let matched = match_title(
                connection,
                &bus,
                &undated.id,
                &film_metadata("2021-11-23"),
                TODAY,
            )?;
            assert_eq!(matched.title.id, adopted);
            assert!(matched.progress.fulfilled(), "the film is on disk");
            assert!(
                of_title(connection, &adopted)?.is_none(),
                "so the Want went"
            );
            assert_eq!(
                title(connection, &adopted)?.profile_id,
                Some(ProfileId::new("hd")),
                "the adopted Title took the Want's Profile"
            );
            assert_eq!(parts(connection, &adopted)?.len(), 1, "no second Part");
            let dropped: i64 = connection.query_row(
                "SELECT count(*) FROM title WHERE id = ?1",
                [&undated.title.id],
                |row| row.get(0),
            )?;
            assert_eq!(dropped, 0, "the empty Title is gone");
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn a_want_clears_never_upgrade_on_the_title_it_moves_to() {
        with_store("never-upgrade-merge", |connection| {
            let bus = EventBus::default();
            let (adopted, _) =
                film_title(connection, "Dune", 2021, &ExternalIds::default())?.unwrap();
            connection.execute(
                "UPDATE title SET never_upgrade = 1 WHERE id = ?1",
                [&adopted],
            )?;
            let mut undated = input();
            undated.year = None;
            let undated = add(connection, &bus, undated)?;
            let matched = match_title(
                connection,
                &bus,
                &undated.id,
                &film_metadata("2021-11-23"),
                TODAY,
            )?;
            assert_eq!(matched.title.id, adopted);
            let title = title(connection, &adopted)?;
            assert_eq!(title.profile_id, Some(ProfileId::new("hd")));
            assert!(
                !title.never_upgrade,
                "the Want's Profile is the newer choice"
            );
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn a_scope_narrows_and_widens_without_losing_files() {
        use PartState::{Available, Missing, Skipped, Unreleased};
        with_store("scope", |connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, show(chosen(&[2], &[], false)))?;
            let want = match_title(connection, &bus, &want.id, &show_metadata(), TODAY)?;
            let title = want.title.id;
            assert_eq!(
                states(connection, &title),
                [
                    (1, 1, Skipped),
                    (1, 2, Skipped),
                    (2, 1, Missing),
                    (3, 1, Skipped)
                ],
                "matched under the Scope"
            );

            let narrow = chosen(&[2, 3], &[(1, 2)], false);
            let plan = rescope(
                connection,
                &bus,
                &want.id,
                narrow.clone(),
                TODAY,
                Commit::Plan,
            )?;
            assert_eq!(plan.want.scope, narrow);
            let moved: Vec<_> = plan.unskipped.iter().map(|c| c.to).collect();
            assert_eq!(moved, [Missing, Unreleased]);
            assert!(plan.skipped.is_empty());
            assert_eq!(get(connection, &want.id)?.scope, chosen(&[2], &[], false));
            assert_eq!(
                states(connection, &title)[1].2,
                Skipped,
                "a plan rolls back"
            );

            rescope(connection, &bus, &want.id, narrow, TODAY, Commit::Apply)?;
            assert_eq!(
                states(connection, &title),
                [
                    (1, 1, Skipped),
                    (1, 2, Missing),
                    (2, 1, Missing),
                    (3, 1, Unreleased)
                ]
            );

            let s2e1 = parts(connection, &title)?[2].id.clone();
            place(connection, &s2e1)?;
            let elsewhere = rescope(
                connection,
                &bus,
                &want.id,
                chosen(&[], &[(1, 1)], false),
                TODAY,
                Commit::Apply,
            )?;
            assert_eq!(
                states(connection, &title),
                [
                    (1, 1, Missing),
                    (1, 2, Skipped),
                    (2, 1, Skipped),
                    (3, 1, Skipped)
                ],
                "the filed Part is outside the Scope"
            );
            assert!(!elsewhere.fulfilled);

            let nothing = rescope(
                connection,
                &bus,
                &want.id,
                chosen(&[2], &[], false),
                TODAY,
                Commit::Apply,
            )?;
            assert!(nothing.fulfilled, "only the filed Part is in scope");
            assert!(of_title(connection, &title)?.is_none());
            assert_eq!(
                states(connection, &title),
                [
                    (1, 1, Skipped),
                    (1, 2, Skipped),
                    (2, 1, Available),
                    (3, 1, Skipped)
                ],
                "a Want gone: what has a file is available"
            );
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn unreleased_parts_go_missing_once_out() {
        let (out, states) = with_store("mark-out", |connection| {
            let want = add(connection, &EventBus::default(), input())?;
            connection.execute(
                "INSERT INTO part (id, title_id, state, digital) VALUES
                 (printf('part_%017d', 1), ?1, 'unreleased', '2021-11-23'),
                 (printf('part_%017d', 2), ?1, 'unreleased', '2099-01-01'),
                 (printf('part_%017d', 3), ?1, 'available', '2021-11-23')",
                [&want.title.id],
            )?;
            let out = mark_out(connection, TODAY)?;
            let states: Vec<PartState> = parts(connection, &want.title.id)?
                .iter()
                .map(|p| p.state)
                .collect();
            Ok((out, states))
        })
        .await;
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(states.contains(&PartState::Missing), "{states:?}");
        assert!(states.contains(&PartState::Unreleased), "{states:?}");
        assert!(states.contains(&PartState::Available), "{states:?}");
    }
}
