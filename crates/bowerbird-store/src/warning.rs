//! Warning rows: open ones only. Answering deletes the row; the event log keeps it.
//!
//! Raised again: a new Warning of the same kind about the same Title or Root while one is
//! open (more files of a Title gone), or a raiser that finds its own Warning still open
//! and the condition back (`again`). Either clears a dismissal. A raiser that keeps the
//! open one as it is (`still_wanted`, `scan_refused` with the same cause) does not.
//! An open `indexer_failing` whose cause changed is reworded in place, clearing a
//! dismissal; `scan_refused` instead closes the old Warning and raises a new one.

use std::collections::BTreeSet;

use bowerbird_core::id::{IndexerId, PartId, ProfileId, RootId, TitleId, WantId, WarningId};
use bowerbird_core::plugin::MetadataSourceName;
use bowerbird_core::{
    Dismissal, Event, EventBus, LoggedEvent, PartNumber, PartState, Scope, Selection, Warning,
    WarningAnswer, WarningKind, date,
};
use rusqlite::{Connection, OptionalExtension, Row};

use crate::event_log;
use crate::store::StoreError;
use crate::want;

/// A Warning to raise.
#[derive(Debug, Clone)]
pub struct NewWarning {
    pub kind: WarningKind,
    pub title_id: Option<TitleId>,
    /// For a `scan_refused`, instead of a Title.
    pub root_id: Option<RootId>,
    /// For a `metadata_unavailable`, instead of a Title.
    pub metadata_source: Option<MetadataSourceName>,
    /// For an `indexer_failing`, instead of a Title.
    pub indexer_id: Option<IndexerId>,
    pub want_id: Option<WantId>,
    pub part_ids: Vec<PartId>,
    /// Relative to their Root.
    pub paths: Vec<String>,
    pub reason: Option<String>,
    pub message: String,
}

/// Logs `warning_raised` in the caller's transaction; publish the Event after commit.
/// Open Warnings of the same kind about the same Title or Root are raised again with it.
pub fn raise(connection: &Connection, new: &NewWarning) -> Result<LoggedEvent, StoreError> {
    connection.execute(
        "UPDATE warning SET dismissed_by = NULL, dismissed_at = NULL
         WHERE kind = ?1 AND title_id IS ?2 AND root_id IS ?3 AND metadata_source IS ?4
         AND indexer_id IS ?5 AND dismissed_at IS NOT NULL",
        (
            new.kind.as_str(),
            new.title_id.as_ref().map(TitleId::as_str),
            new.root_id.as_ref().map(RootId::as_str),
            new.metadata_source.map(MetadataSourceName::as_str),
            new.indexer_id.as_ref().map(IndexerId::as_str),
        ),
    )?;
    let id = WarningId::generate();
    connection.execute(
        "INSERT INTO warning (id, kind, title_id, root_id, want_id, part_ids, message, metadata_source,
             indexer_id, paths, reason)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        (
            &id,
            new.kind.as_str(),
            new.title_id.as_ref().map(TitleId::as_str),
            new.root_id.as_ref().map(RootId::as_str),
            new.want_id.as_ref().map(WantId::as_str),
            serde_json::to_string(&new.part_ids)?,
            &new.message,
            new.metadata_source.map(MetadataSourceName::as_str),
            new.indexer_id.as_ref().map(IndexerId::as_str),
            serde_json::to_string(&new.paths)?,
            &new.reason,
        ),
    )?;
    let warning = get(connection, &id)?;
    event_log::append(connection, &Event::WarningRaised { warning })
}

/// Oldest first.
pub fn list(connection: &Connection) -> Result<Vec<Warning>, StoreError> {
    let mut statement = connection.prepare("SELECT id FROM warning ORDER BY id")?;
    let ids = statement
        .query_map([], |row| row.get::<_, WarningId>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    ids.iter().map(|id| get(connection, id)).collect()
}

/// Which open Warnings `list_page` reads.
#[derive(Debug, Clone, Copy, Default)]
pub struct WarningFilter<'a> {
    pub want_id: Option<&'a WantId>,
    /// Only dismissed ones, or only those not dismissed; `None` for both.
    pub dismissed: Option<bool>,
    pub newest_first: bool,
}

/// Oldest first unless `newest_first`, and how many match across every page.
pub fn list_page(
    connection: &Connection,
    filter: WarningFilter<'_>,
    offset: u32,
    limit: u32,
) -> Result<(Vec<Warning>, u32), StoreError> {
    const WHERE: &str = "WHERE (?1 IS NULL OR want_id = ?1)
        AND (?2 IS NULL OR (dismissed_at IS NOT NULL) = ?2)";
    let matches = (filter.want_id, filter.dismissed);
    let total = connection.query_row(
        &format!("SELECT count(*) FROM warning {WHERE}"),
        matches,
        |row| row.get(0),
    )?;
    // Ids are generated in time order: by when it was first raised.
    let order = if filter.newest_first { "DESC" } else { "ASC" };
    let mut statement = connection.prepare(&format!(
        "SELECT id FROM warning {WHERE} ORDER BY id {order} LIMIT ?3 OFFSET ?4"
    ))?;
    let ids = statement
        .query_map((matches.0, matches.1, limit, offset), |row| {
            row.get::<_, WarningId>(0)
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let warnings = ids
        .iter()
        .map(|id| get(connection, id))
        .collect::<Result<_, _>>()?;
    Ok((warnings, total))
}

pub fn get(connection: &Connection, id: &WarningId) -> Result<Warning, StoreError> {
    let row = connection
        .query_row(
            "SELECT kind, title_id, root_id, want_id, part_ids, message, raised_at,
                 dismissed_by, dismissed_at, metadata_source, indexer_id, paths, reason
             FROM warning WHERE id = ?1",
            [id],
            WarningRow::read,
        )
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("warning {id}")))?;
    let mut parts = Vec::new();
    for part_id in &row.part_ids {
        parts.push(want::part(connection, part_id)?);
    }
    Ok(Warning {
        id: id.clone(),
        kind: row.kind,
        title: row
            .title_id
            .map(|title_id| want::title(connection, &title_id))
            .transpose()?,
        root_id: row.root_id,
        metadata_source: row.metadata_source,
        indexer_id: row.indexer_id,
        want_id: row.want_id,
        parts,
        paths: row.paths,
        reason: row.reason,
        message: row.message,
        answers: row.kind.answers().to_vec(),
        raised_at: row.raised_at,
        dismissed: row.dismissed,
    })
}

struct WarningRow {
    kind: WarningKind,
    title_id: Option<TitleId>,
    root_id: Option<RootId>,
    want_id: Option<WantId>,
    part_ids: Vec<PartId>,
    message: String,
    raised_at: String,
    dismissed: Option<Dismissal>,
    metadata_source: Option<MetadataSourceName>,
    indexer_id: Option<IndexerId>,
    paths: Vec<String>,
    reason: Option<String>,
}

impl WarningRow {
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        let kind: String = row.get(0)?;
        let part_ids: String = row.get(4)?;
        let paths: String = row.get(11)?;
        Ok(Self {
            kind: kind.parse().map_err(|e| want::invalid(0, e))?,
            title_id: row.get(1)?,
            root_id: row.get::<_, Option<String>>(2)?.map(RootId::new),
            want_id: row.get(3)?,
            part_ids: serde_json::from_str(&part_ids).map_err(|e| want::invalid(4, e))?,
            message: row.get(5)?,
            raised_at: row.get(6)?,
            dismissed: match (row.get(7)?, row.get(8)?) {
                (Some(by), Some(at)) => Some(Dismissal { by, at }),
                _ => None,
            },
            metadata_source: match row.get::<_, Option<String>>(9)? {
                Some(source) => Some(source.parse().map_err(|e| want::invalid(9, e))?),
                None => None,
            },
            indexer_id: row.get::<_, Option<String>>(10)?.map(IndexerId::new),
            paths: serde_json::from_str(&paths).map_err(|e| want::invalid(11, e))?,
            reason: row.get(12)?,
        })
    }
}

/// Hides the Warning from the top of the Library, recording who and when; it stays open.
/// Dismissing one already dismissed changes nothing and logs nothing.
pub fn dismiss(
    connection: &mut Connection,
    bus: &EventBus,
    id: &WarningId,
    by: &str,
) -> Result<Warning, StoreError> {
    let transaction = connection.transaction()?;
    let before = get(&transaction, id)?;
    if before.dismissed.is_some() {
        return Ok(before);
    }
    transaction.execute(
        "UPDATE warning SET dismissed_by = ?2,
             dismissed_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE id = ?1",
        (id, by),
    )?;
    let warning = get(&transaction, id)?;
    let logged = event_log::append(
        &transaction,
        &Event::WarningDismissed {
            by: by.to_owned(),
            warning: warning.clone(),
        },
    )?;
    transaction.commit()?;
    bus.publish(logged);
    Ok(warning)
}

/// The condition an open Warning is about came back: a dismissed one shows again, logging
/// `warning_raised` in the caller's transaction. `None` when it was not dismissed.
pub fn again(connection: &Connection, id: &WarningId) -> Result<Option<LoggedEvent>, StoreError> {
    let changed = connection.execute(
        "UPDATE warning SET dismissed_by = NULL, dismissed_at = NULL
         WHERE id = ?1 AND dismissed_at IS NOT NULL",
        [id],
    )?;
    if changed == 0 {
        return Ok(None);
    }
    let warning = get(connection, id)?;
    event_log::append(connection, &Event::WarningRaised { warning }).map(Some)
}

/// Closes a Warning nobody answered because what it asked about settled itself; logs
/// `warning_closed` in the caller's transaction.
pub fn close(connection: &Connection, id: &WarningId) -> Result<LoggedEvent, StoreError> {
    let warning = get(connection, id)?;
    connection.execute("DELETE FROM warning WHERE id = ?1", [id])?;
    event_log::append(connection, &Event::WarningClosed { warning })
}

/// Closes every open Warning about the Want, which is going.
pub fn close_of_want(
    connection: &Connection,
    want_id: &WantId,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let mut statement = connection.prepare("SELECT id FROM warning WHERE want_id = ?1")?;
    let ids = statement
        .query_map([want_id], |row| row.get::<_, WarningId>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    ids.iter().map(|id| close(connection, id)).collect()
}

/// Closes each `still_wanted` Warning about the Title none of whose Parts is still
/// waiting: found, placed or no longer wanted, the question no longer applies.
pub fn close_settled(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let mut logged = Vec::new();
    for warning in of_title(connection, title_id, WarningKind::StillWanted)? {
        if !warning.parts.iter().any(|part| waiting(part.state)) {
            logged.push(close(connection, &warning.id)?);
        }
    }
    Ok(logged)
}

/// A Part `still_wanted` asks about: wanted, and nothing found for it yet.
fn waiting(state: PartState) -> bool {
    matches!(
        state,
        PartState::Missing | PartState::Searching | PartState::NeedsHelp
    )
}

/// Open Warnings of `kind` about the Title, oldest first.
pub fn of_title(
    connection: &Connection,
    title_id: &TitleId,
    kind: WarningKind,
) -> Result<Vec<Warning>, StoreError> {
    let mut statement = connection
        .prepare("SELECT id FROM warning WHERE title_id = ?1 AND kind = ?2 ORDER BY id")?;
    let ids = statement
        .query_map((title_id, kind.as_str()), |row| row.get::<_, WarningId>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    ids.iter().map(|id| get(connection, id)).collect()
}

/// Open Warnings of `kind` about the Root, oldest first.
pub fn of_root(
    connection: &Connection,
    root_id: &RootId,
    kind: WarningKind,
) -> Result<Vec<Warning>, StoreError> {
    let mut statement = connection
        .prepare("SELECT id FROM warning WHERE root_id = ?1 AND kind = ?2 ORDER BY id")?;
    let ids = statement
        .query_map((root_id.as_str(), kind.as_str()), |row| {
            row.get::<_, WarningId>(0)
        })?
        .collect::<Result<Vec<_>, _>>()?;
    ids.iter().map(|id| get(connection, id)).collect()
}

/// Raises a `metadata_unavailable` about `source` and publishes it, unless one is open.
pub fn source_unavailable(
    connection: &mut Connection,
    bus: &EventBus,
    source: MetadataSourceName,
    reason: String,
    message: String,
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    if !of_metadata_source(&transaction, source)?.is_empty() {
        return Ok(());
    }
    let logged = raise(
        &transaction,
        &NewWarning {
            kind: WarningKind::MetadataUnavailable,
            metadata_source: Some(source),
            indexer_id: None,
            title_id: None,
            root_id: None,
            want_id: None,
            part_ids: Vec::new(),
            paths: Vec::new(),
            reason: Some(reason),
            message,
        },
    )?;
    transaction.commit()?;
    bus.publish(logged);
    Ok(())
}

/// `source` answered: closes its `metadata_unavailable`, if open. Whether one was.
pub fn source_available(
    connection: &mut Connection,
    bus: &EventBus,
    source: MetadataSourceName,
) -> Result<bool, StoreError> {
    let transaction = connection.transaction()?;
    let open = of_metadata_source(&transaction, source)?;
    let logged = open
        .iter()
        .map(|warning| close(&transaction, &warning.id))
        .collect::<Result<Vec<_>, _>>()?;
    transaction.commit()?;
    let closed = !logged.is_empty();
    for logged in logged {
        bus.publish(logged);
    }
    Ok(closed)
}

fn of_metadata_source(
    connection: &Connection,
    source: MetadataSourceName,
) -> Result<Vec<Warning>, StoreError> {
    let mut statement = connection
        .prepare("SELECT id FROM warning WHERE metadata_source = ?1 AND kind = ?2 ORDER BY id")?;
    let ids = statement
        .query_map(
            (source.as_str(), WarningKind::MetadataUnavailable.as_str()),
            |row| row.get::<_, WarningId>(0),
        )?
        .collect::<Result<Vec<_>, _>>()?;
    ids.iter().map(|id| get(connection, id)).collect()
}

/// Raises the Indexer's `indexer_failing`, or rewords the open one when `reason`
/// changed: one per Indexer, saying since when it has failed. Logs `warning_raised` in
/// the caller's transaction; `None` when the open one already says so.
pub fn indexer_failing(
    connection: &Connection,
    indexer_id: &IndexerId,
    reason: &str,
    now: i64,
) -> Result<Option<LoggedEvent>, StoreError> {
    let open: Option<(WarningId, String)> = connection
        .query_row(
            "SELECT id, raised_at FROM warning WHERE indexer_id = ?1 AND kind = ?2",
            (indexer_id.as_str(), WarningKind::IndexerFailing.as_str()),
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((id, since)) = open else {
        let since = date::timestamp(now);
        let new = NewWarning {
            kind: WarningKind::IndexerFailing,
            indexer_id: Some(indexer_id.clone()),
            title_id: None,
            root_id: None,
            metadata_source: None,
            want_id: None,
            part_ids: Vec::new(),
            paths: Vec::new(),
            reason: Some(reason.to_owned()),
            message: format!("{indexer_id}: {reason} since {since}"),
        };
        return raise(connection, &new).map(Some);
    };
    let message = format!("{indexer_id}: {reason} since {since}");
    let changed = connection.execute(
        "UPDATE warning SET message = ?2, reason = ?3, dismissed_by = NULL, dismissed_at = NULL
         WHERE id = ?1 AND message != ?2",
        (&id, &message, reason),
    )?;
    if changed == 0 {
        return Ok(None);
    }
    let warning = get(connection, &id)?;
    event_log::append(connection, &Event::WarningRaised { warning }).map(Some)
}

/// The Indexer is no longer failing: closes its `indexer_failing`, if open, logging
/// `warning_closed` in the caller's transaction.
pub fn indexer_working(
    connection: &Connection,
    indexer_id: &IndexerId,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let mut statement =
        connection.prepare("SELECT id FROM warning WHERE indexer_id = ?1 AND kind = ?2")?;
    let ids = statement
        .query_map(
            (indexer_id.as_str(), WarningKind::IndexerFailing.as_str()),
            |row| row.get::<_, WarningId>(0),
        )?
        .collect::<Result<Vec<_>, _>>()?;
    ids.iter().map(|id| close(connection, id)).collect()
}

/// Acts on the answer and closes the Warning, logging `warning_answered`. `profile_id`
/// is for `want` on a Title that has no Profile yet, as one only a scan adopted.
pub fn answer(
    connection: &mut Connection,
    bus: &EventBus,
    id: &WarningId,
    answer: WarningAnswer,
    profile_id: Option<ProfileId>,
) -> Result<Warning, StoreError> {
    let transaction = connection.transaction()?;
    let warning = get(&transaction, id)?;
    if warning.answers.is_empty() {
        return Err(StoreError::Conflict(format!(
            "a {} Warning takes no answer: it closes by itself once what it is about is fixed",
            warning.kind
        )));
    }
    if !warning.answers.contains(&answer) {
        let answers: Vec<&str> = warning.answers.iter().map(|a| a.as_str()).collect();
        return Err(StoreError::Conflict(format!(
            "a {} Warning takes {}",
            warning.kind,
            answers.join(" or ")
        )));
    }
    transaction.execute("DELETE FROM warning WHERE id = ?1", [id])?;
    let mut logged = vec![event_log::append(
        &transaction,
        &Event::WarningAnswered {
            warning: warning.clone(),
            answer,
        },
    )?];
    match (warning.kind, answer, &warning.want_id) {
        (WarningKind::StillWanted, WarningAnswer::Keep, Some(want_id)) => {
            transaction.execute(
                "UPDATE want SET kept_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now') WHERE id = ?1",
                [want_id],
            )?;
        }
        (WarningKind::StillWanted, WarningAnswer::Cancel, Some(want_id)) => {
            let want = want::get(&transaction, want_id)?;
            logged.extend(want::cancel_in(&transaction, &want)?);
        }
        (WarningKind::PartsUnlisted, WarningAnswer::Keep, _) => {
            for part in &warning.parts {
                transaction.execute(
                    "UPDATE part SET unlisted_kept = 1 WHERE id = ?1",
                    [&part.id],
                )?;
            }
        }
        (WarningKind::FileGone, WarningAnswer::Want, _) => {
            logged.extend(want_again(&transaction, &warning, profile_id)?);
        }
        (WarningKind::FileGone, WarningAnswer::Remove, _) => {
            // A show with other files on disk keeps them; its gone Parts stay unwanted.
            // Otherwise this is Engine::remove_title with no live files to delete: keep
            // the two in step.
            let title_id = &titled(&warning)?.id;
            if !has_live_file(&transaction, title_id)? {
                let (_, cancelled) = want::remove_title(&transaction, title_id)?;
                logged.extend(cancelled);
                let title = want::title(&transaction, title_id)?;
                logged.push(event_log::append(
                    &transaction,
                    &Event::TitleRemoved {
                        title,
                        files_deleted: false,
                        files: Vec::new(),
                        kept: Vec::new(),
                    },
                )?);
            }
        }
        _ => {}
    }
    transaction.commit()?;
    for event in logged {
        bus.publish(event);
    }
    Ok(warning)
}

/// The gone Parts are wanted again: `missing`, under the Title's Want, or a new Want for
/// just them with the Title's Profile (or `profile_id`).
fn want_again(
    connection: &Connection,
    warning: &Warning,
    profile_id: Option<ProfileId>,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let title = titled(warning)?;
    for part in &warning.parts {
        if want::part(connection, &part.id)?.state == PartState::Skipped {
            want::set_part_state(connection, &part.id, PartState::Missing)?;
        }
    }
    if want::of_title(connection, &title.id)?.is_some() {
        return Ok(Vec::new());
    }
    let Some(profile_id) = profile_id.or_else(|| title.profile_id.clone()) else {
        return Err(StoreError::Conflict(format!(
            "{} has no Profile yet: answer want with a profile_id",
            title.name
        )));
    };
    let parts: BTreeSet<PartNumber> = warning
        .parts
        .iter()
        .filter_map(|part| {
            Some(PartNumber {
                season: part.season?,
                number: part.number?,
            })
        })
        .collect();
    let selection = if title.kind.is_show() && !parts.is_empty() {
        Selection::Chosen {
            seasons: BTreeSet::new(),
            parts,
        }
    } else {
        Selection::All
    };
    let input = want::NewWant {
        kind: title.kind,
        name: title.name.clone(),
        year: title.year,
        ids: title.ids.clone(),
        scope: Scope {
            selection,
            // Wanting again what was lost does not follow the show.
            future: false,
            specials: false,
        },
        profile_id,
    };
    let (_, logged) = want::add_in(connection, input, Some(title.id.clone()))?;
    Ok(logged)
}

/// A `file_gone` always names its Title.
fn titled(warning: &Warning) -> Result<&bowerbird_core::Title, StoreError> {
    warning
        .title
        .as_ref()
        .ok_or_else(|| StoreError::Conflict(format!("Warning {} names no Title", warning.id)))
}

/// Reads the library area's `media_file` table, which the binary always migrates.
fn has_live_file(connection: &Connection, title_id: &TitleId) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM media_file JOIN part ON part.id = media_file.part_id
             WHERE part.title_id = ?1 AND replaced_by IS NULL AND gone_at IS NULL)",
        [title_id],
        |row| row.get(0),
    )?)
}

/// Raises a `still_wanted` Warning for each matched Want with a Part out at least
/// `after_days` and nothing found yet, unless one is open or the Want was matched or kept
/// less than `after_days` ago: asking for an old film must not ask right back. Searching
/// goes on meanwhile. Returns how many it raised.
pub fn ask_still_wanted(
    connection: &mut Connection,
    bus: &EventBus,
    today: &str,
    after_days: u32,
) -> Result<u32, StoreError> {
    let Some(today) = date::days(today) else {
        return Ok(0);
    };
    let cutoff = today - i64::from(after_days);
    let transaction = connection.transaction()?;
    let candidates: Vec<(WantId, String, Option<String>)> = {
        let mut statement = transaction.prepare(
            "SELECT id, matched_at, kept_at FROM want WHERE matched_at IS NOT NULL
             AND NOT EXISTS (SELECT 1 FROM warning WHERE warning.want_id = want.id
                 AND warning.kind = ?1)
             ORDER BY id",
        )?;
        let rows = statement.query_map([WarningKind::StillWanted.as_str()], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?;
        rows.collect::<Result<_, _>>()?
    };
    let mut logged = Vec::new();
    for (want_id, matched_at, kept_at) in candidates {
        let recent = |at: Option<&str>| at.and_then(date::days).is_some_and(|at| at > cutoff);
        if recent(Some(&matched_at)) || recent(kept_at.as_deref()) {
            continue;
        }
        let want = want::get(&transaction, &want_id)?;
        let waiting: Vec<_> = want::parts(&transaction, &want.title.id)?
            .into_iter()
            .filter(|part| {
                waiting(part.state)
                    && part
                        .release_dates
                        .out_day()
                        .is_some_and(|out| out <= cutoff)
            })
            .collect();
        if waiting.is_empty() {
            continue;
        }
        let what = match waiting.as_slice() {
            [part] if part.season.is_none() => want.title.name.clone(),
            [_] => format!("{}: 1 episode", want.title.name),
            _ => format!("{}: {} episodes", want.title.name, waiting.len()),
        };
        let message =
            format!("{what} out over {after_days} days and nothing found yet. Still wanted?");
        logged.push(raise(
            &transaction,
            &NewWarning {
                kind: WarningKind::StillWanted,
                metadata_source: None,
                indexer_id: None,
                title_id: Some(want.title.id),
                root_id: None,
                want_id: Some(want_id),
                part_ids: waiting.into_iter().map(|part| part.id).collect(),
                paths: Vec::new(),
                reason: None,
                message,
            },
        )?);
    }
    transaction.commit()?;
    let raised = u32::try_from(logged.len()).unwrap_or(u32::MAX);
    for event in logged {
        bus.publish(event);
    }
    Ok(raised)
}
