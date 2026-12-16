//! Whether Onboarding is unfinished. Here, not in `bowerbird-onboarding`, so the engine reads
//! it without that crate's Tracker and Config dependencies.

use bowerbird_store::StoreError;
use rusqlite::{Connection, OptionalExtension};

/// Onboarding is unfinished while the Library has no Media path and nobody skipped it. While
/// unfinished, what it has not set up yet raises no Warning and no Hard error (BEHAVIORS.md 8.12).
pub fn unfinished(connection: &Connection, media_paths: usize) -> Result<bool, StoreError> {
    Ok(media_paths == 0 && !skipped(connection)?)
}

/// Whether somebody skipped Onboarding.
pub fn skipped(connection: &Connection) -> Result<bool, StoreError> {
    let found: Option<i64> = connection
        .query_row("SELECT 1 FROM onboarding_skipped", [], |row| row.get(0))
        .optional()?;
    Ok(found.is_some())
}
