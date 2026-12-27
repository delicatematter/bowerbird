//! Recording a match attempt, here so `title_refresh` and the worker record alike. The
//! `match_attempt` table is the engine area's, which the binary always creates.

use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::TitleMetadata;
use bowerbird_core::store::{StoreError, record};
use bowerbird_core::{EventBus, date};
use bowerbird_wants::want;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::pick::NoMatch;

/// Enough for an agent to pick from; more is noise.
const MAX_CANDIDATES: usize = 5;

/// Why a Title could not be matched to metadata yet, as stored; the engine's
/// `MatchAttempt` adds the Title and its Want.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatchAttemptRecord {
    pub title_id: TitleId,
    /// Tries the source answered, in a row; the wait before the next grows with it. One that
    /// failed or was refused does not count, so a first one reads 0.
    pub attempts: u32,
    /// Tries in a row that failed by no fault of the Title's: no answer, or an error. An
    /// answer ends the row.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub faults: u32,
    /// Tried again then, not after the backoff.
    #[serde(
        default,
        with = "date::stored_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub next_at: Option<i64>,
    /// In this row of `faults`, the source's answer about another Title set `next_at` already.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resumed: bool,
    pub reason: String,
    /// Best first, for an agent to pick from with title_update.
    pub candidates: Vec<TitleMetadata>,
    /// The source answered and nothing fits; otherwise the call failed.
    pub not_found: bool,
    /// The source answered and the store refused the match: another Want holds that Title,
    /// or it is kept apart. Absent on a row an older build wrote.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub match_refused: bool,
    /// RFC 3339, UTC.
    pub attempted_at: String,
    /// The source's Rate limit refused the call: tried again then, not after the backoff.
    /// `None` on a try the source answered.
    #[serde(with = "date::stored_option")]
    pub refused_until: Option<i64>,
    /// Tries in a row the source answered and nothing fit; a refused try keeps the count.
    #[serde(default)]
    pub not_found_in_row: u32,
    /// The ids the last try looked up one by one, as `tmdb:693423`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ids_tried: Vec<String>,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde passes it so")]
fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// The one write of a match attempt at `now`, Unix seconds: one more try in a row, unless
/// the Rate limit refused it ([`NoMatch::refused_until`]).
pub fn record_attempt(
    connection: &Connection,
    title_id: &TitleId,
    miss: &NoMatch,
    now: i64,
) -> Result<MatchAttemptRecord, StoreError> {
    let candidates = &miss.candidates[..miss.candidates.len().min(MAX_CANDIDATES)];
    let before: Option<MatchAttemptRecord> =
        record::get(connection, "match_attempt", "title_id", title_id.as_str())?;
    let (attempts, not_found_in_row, faults, resumed) = before.map_or((0, 0, 0, false), |b| {
        (b.attempts, b.not_found_in_row, b.faults, b.resumed)
    });
    let refused_until = miss.refused_until(now);
    let answered = miss.answered();
    let attempt = MatchAttemptRecord {
        title_id: title_id.clone(),
        attempts: attempts.saturating_add(answered.into()),
        faults: match (answered, refused_until) {
            (true, _) => 0,
            (false, Some(_)) => faults,
            (false, None) => faults.saturating_add(1),
        },
        next_at: None,
        resumed: resumed && !answered,
        reason: miss.reason.clone(),
        candidates: candidates.to_vec(),
        not_found: miss.not_found(),
        match_refused: miss.refused,
        attempted_at: date::timestamp(now),
        refused_until,
        not_found_in_row: if miss.not_found() {
            not_found_in_row.saturating_add(1)
        } else if refused_until.is_some() {
            not_found_in_row
        } else {
            0
        },
        ids_tried: miss.ids_tried.clone(),
    };
    record::put(
        connection,
        "match_attempt",
        "title_id",
        title_id.as_str(),
        &attempt,
    )?;
    Ok(attempt)
}

/// The source answers: each Title whose last try failed is due at `now`, Unix seconds, once in
/// its row of failures, so one that always fails still waits.
pub fn source_answered(connection: &Connection, now: i64) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE match_attempt SET body = json_set(body, '$.next_at', ?1, '$.resumed', json('true'))
         WHERE json_extract(body, '$.faults') > 0 AND json_extract(body, '$.resumed') IS NULL",
        [date::timestamp(now)],
    )?;
    Ok(())
}

/// Forgets the Title's last try, so the worker tries it again at once.
pub fn clear_attempt(connection: &Connection, title_id: &TitleId) -> Result<(), StoreError> {
    record::delete(connection, "match_attempt", "title_id", title_id.as_str())?;
    Ok(())
}

/// Records why a Title a scan adopted stayed unmatched and, when several fit, marks it as
/// needing a match, in one transaction: a mark without an attempt leaves the Unmatched tab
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
    record_attempt(&transaction, title_id, miss, now)?;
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
    fn an_attempt_an_older_build_stored_reads() {
        let body = r#"{"title_id":"title_0VdnWzY1RwjrvOwBl","attempts":2,"reason":"r","candidates":[],
            "not_found":true,"attempted_at":"2026-12-14T00:00:00Z","refused_until":null}"#;
        let attempt: MatchAttemptRecord = record::decode("match_attempt", "t", body).unwrap();
        assert_eq!((attempt.not_found_in_row, attempt.ids_tried.len()), (0, 0));
        assert_eq!((attempt.faults, attempt.next_at), (0, None));
        assert!(!attempt.match_refused);
    }
}
