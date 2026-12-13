//! Recording a match attempt, here so `title_refresh` and the worker record alike. The
//! `match_attempt` table is the engine area's, which the binary always creates.

use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::TitleMetadata;
use bowerbird_core::{EventBus, date};
use bowerbird_store::{StoreError, record, want};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::pick::NoMatch;

/// Enough for an agent to pick from; more is noise.
const MAX_CANDIDATES: usize = 5;

/// Why a Title could not be matched to metadata yet, as stored; the engine's
/// `MatchAttempt` adds the Title and its Want.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatchAttemptRecord {
    pub title_id: TitleId,
    /// In a row; the wait before the next try grows with it. A refused try does not count,
    /// so a first one reads 0.
    pub attempts: u32,
    pub reason: String,
    /// Best first, for an agent to pick from with want_match.
    pub candidates: Vec<TitleMetadata>,
    /// The source answered and nothing fits; otherwise the call failed.
    pub not_found: bool,
    /// RFC 3339, UTC.
    pub attempted_at: String,
    /// The source's Rate limit refused the call: tried again then, not after the backoff.
    /// `None` on a try the source answered, and on every attempt stored before the field.
    #[serde(default, with = "date::stored_option")]
    pub refused_until: Option<i64>,
}

/// The one write of a match attempt at `now`: one more try in a row, unless the Rate limit
/// refused it (`refused_until`, from [`NoMatch::refused_until`]). Both Unix seconds.
pub fn record_attempt(
    connection: &Connection,
    title_id: &TitleId,
    reason: &str,
    candidates: &[TitleMetadata],
    not_found: bool,
    now: i64,
    refused_until: Option<i64>,
) -> Result<(), StoreError> {
    let candidates = &candidates[..candidates.len().min(MAX_CANDIDATES)];
    let before: Option<String> = connection
        .query_row(
            "SELECT body FROM match_attempt WHERE title_id = ?1",
            [title_id],
            |row| row.get(0),
        )
        .optional()?;
    let before = match before {
        Some(body) => {
            let before: MatchAttemptRecord =
                record::decode("match_attempt", title_id.as_str(), &body)?;
            before.attempts
        }
        None => 0,
    };
    let attempt = MatchAttemptRecord {
        title_id: title_id.clone(),
        attempts: if refused_until.is_some() {
            before
        } else {
            before.saturating_add(1)
        },
        reason: reason.to_owned(),
        candidates: candidates.to_vec(),
        not_found,
        attempted_at: date::timestamp(now),
        refused_until,
    };
    connection.execute(
        "INSERT INTO match_attempt (title_id, body) VALUES (?1, ?2)
         ON CONFLICT (title_id) DO UPDATE SET body = excluded.body",
        (title_id, record::encode(&attempt)?),
    )?;
    Ok(())
}

/// Records why a Title a scan adopted stayed unmatched and, when several fit, marks it as
/// needing a pick, in one transaction: a mark without an attempt leaves the On disk page
/// nothing to pick from, and the worker never tries it again. `now` is Unix seconds.
pub fn leave_adopted_unmatched(
    connection: &mut Connection,
    bus: &EventBus,
    title_id: &TitleId,
    miss: &NoMatch,
    now: i64,
    by: Option<&str>,
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    record_attempt(
        &transaction,
        title_id,
        &miss.reason,
        &miss.candidates,
        miss.not_found(),
        now,
        miss.refused_until(now),
    )?;
    let logged = if miss.needs_pick {
        want::mark_adopted_needs_pick_in(&transaction, title_id, by)?
    } else {
        None
    };
    transaction.commit()?;
    if let Some(logged) = logged {
        bus.publish(logged);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_attempt_stored_before_refused_until_reads() {
        let record = MatchAttemptRecord {
            title_id: TitleId::generate(),
            attempts: 2,
            reason: "down".to_owned(),
            candidates: Vec::new(),
            not_found: false,
            attempted_at: date::timestamp(0),
            refused_until: None,
        };
        let mut body = serde_json::to_value(&record).unwrap();
        body.as_object_mut().unwrap().remove("refused_until");
        let read: MatchAttemptRecord = serde_json::from_value(body).unwrap();
        assert_eq!(read, record);
    }
}
