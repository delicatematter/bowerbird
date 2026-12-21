//! Whether Onboarding is unfinished. Here, not in `bowerbird::onboarding`, so the engine reads
//! it without the binary's dependencies.

use bowerbird_core::store::StoreError;
use rusqlite::{Connection, OptionalExtension};

/// Onboarding is unfinished while the Library has no Media path and nobody skipped it. While
/// unfinished, what it has not set up yet raises no Warning and no Hard error (BEHAVIORS.md 8.12).
/// `media_paths` is `None` when `library.yaml` does not load: somebody set it up (#3177).
pub fn unfinished(connection: &Connection, media_paths: Option<usize>) -> Result<bool, StoreError> {
    Ok(media_paths == Some(0) && !skipped(connection)?)
}

/// Whether somebody skipped Onboarding.
pub fn skipped(connection: &Connection) -> Result<bool, StoreError> {
    let found: Option<i64> = connection
        .query_row("SELECT 1 FROM onboarding_skipped", [], |row| row.get(0))
        .optional()?;
    Ok(found.is_some())
}
