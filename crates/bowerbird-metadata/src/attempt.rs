//! Recording a match attempt, here so `title_refresh` and the worker record alike. The
//! `match_attempt` table is the engine area's, which the binary always migrates.

use bowerbird_core::EventBus;
use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::TitleMetadata;
use bowerbird_store::{StoreError, want};
use rusqlite::Connection;

use crate::pick::NoMatch;

/// Enough for an agent to pick from; more is noise.
const MAX_CANDIDATES: usize = 5;

pub fn record_attempt(
    connection: &Connection,
    title_id: &TitleId,
    reason: &str,
    candidates: &[TitleMetadata],
    not_found: bool,
) -> Result<(), StoreError> {
    let candidates = &candidates[..candidates.len().min(MAX_CANDIDATES)];
    connection.execute(
        "INSERT INTO match_attempt (title_id, attempts, reason, candidates, not_found)
         VALUES (?1, 1, ?2, ?3, ?4)
         ON CONFLICT (title_id) DO UPDATE SET attempts = attempts + 1,
             reason = excluded.reason, candidates = excluded.candidates,
             not_found = excluded.not_found, attempted_at = excluded.attempted_at",
        (
            &title_id,
            reason,
            serde_json::to_string(candidates)?,
            not_found,
        ),
    )?;
    Ok(())
}

/// Records why a Title a scan adopted stayed unmatched and, when several fit, marks it as
/// needing a pick, in one transaction: a mark without an attempt leaves the On disk page
/// nothing to pick from, and the worker never tries it again.
pub fn leave_adopted_unmatched(
    connection: &mut Connection,
    bus: &EventBus,
    title_id: &TitleId,
    miss: &NoMatch,
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    record_attempt(
        &transaction,
        title_id,
        &miss.reason,
        &miss.candidates,
        miss.not_found(),
    )?;
    let logged = if miss.needs_pick {
        want::mark_adopted_needs_pick_in(&transaction, title_id)?
    } else {
        None
    };
    transaction.commit()?;
    if let Some(logged) = logged {
        bus.publish(logged);
    }
    Ok(())
}
