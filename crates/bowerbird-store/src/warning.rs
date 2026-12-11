//! Warning rows: open ones only. Answering deletes the row; the event log keeps it.

use bowerbird_core::id::{PartId, TitleId, WantId, WarningId};
use bowerbird_core::{
    Event, EventBus, LoggedEvent, PartState, Warning, WarningAnswer, WarningKind, date,
};
use rusqlite::{Connection, OptionalExtension, Row};

use crate::event_log;
use crate::store::StoreError;
use crate::want;

/// A Warning to raise.
#[derive(Debug, Clone)]
pub struct NewWarning {
    pub kind: WarningKind,
    pub title_id: TitleId,
    pub want_id: Option<WantId>,
    pub part_ids: Vec<PartId>,
    pub message: String,
}

/// Logs `warning_raised` in the caller's transaction; publish the Event after commit.
pub fn raise(connection: &Connection, new: &NewWarning) -> Result<LoggedEvent, StoreError> {
    let id = WarningId::generate();
    connection.execute(
        "INSERT INTO warning (id, kind, title_id, want_id, part_ids, message)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        (
            &id,
            new.kind.as_str(),
            &new.title_id,
            new.want_id.as_ref().map(WantId::as_str),
            serde_json::to_string(&new.part_ids)?,
            &new.message,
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

pub fn get(connection: &Connection, id: &WarningId) -> Result<Warning, StoreError> {
    let row = connection
        .query_row(
            "SELECT kind, title_id, want_id, part_ids, message, raised_at FROM warning
             WHERE id = ?1",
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
        title: want::title(connection, &row.title_id)?,
        want_id: row.want_id,
        parts,
        message: row.message,
        answers: row.kind.answers().to_vec(),
        raised_at: row.raised_at,
    })
}

struct WarningRow {
    kind: WarningKind,
    title_id: TitleId,
    want_id: Option<WantId>,
    part_ids: Vec<PartId>,
    message: String,
    raised_at: String,
}

impl WarningRow {
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        let kind: String = row.get(0)?;
        let part_ids: String = row.get(3)?;
        Ok(Self {
            kind: kind.parse().map_err(|e| want::invalid(0, e))?,
            title_id: row.get(1)?,
            want_id: row.get(2)?,
            part_ids: serde_json::from_str(&part_ids).map_err(|e| want::invalid(3, e))?,
            message: row.get(4)?,
            raised_at: row.get(5)?,
        })
    }
}

/// Acts on the answer and closes the Warning, logging `warning_answered`.
pub fn answer(
    connection: &mut Connection,
    bus: &EventBus,
    id: &WarningId,
    answer: WarningAnswer,
) -> Result<Warning, StoreError> {
    let transaction = connection.transaction()?;
    let warning = get(&transaction, id)?;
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
            logged.push(want::cancel_in(&transaction, &want)?);
        }
        _ => {}
    }
    transaction.commit()?;
    for event in logged {
        bus.publish(event);
    }
    Ok(warning)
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
                matches!(
                    part.state,
                    PartState::Missing | PartState::Searching | PartState::NeedsHelp
                ) && part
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
                title_id: want.title.id,
                want_id: Some(want_id),
                part_ids: waiting.into_iter().map(|part| part.id).collect(),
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
