//! Whether Onboarding is unfinished. Here, not in `bowerbird::onboarding`, so the engine reads
//! it without the binary's dependencies.

use bowerbird_core::store::StoreError;
use rusqlite::{Connection, OptionalExtension};

/// Whether the Library has no Media path and nobody skipped Onboarding. Until one of them,
/// what it has not set up yet raises no Warning and no Hard error (BEHAVIORS.md 8.12).
/// `media_paths` is `None` when `library.yaml` does not load: somebody set it up.
pub fn unfinished(connection: &Connection, media_paths: Option<usize>) -> Result<bool, StoreError> {
    Ok(media_paths == Some(0) && !skipped(connection)?)
}

/// Whether Onboarding still asks: it began here, and nobody ended it. An install that had a
/// Media path before it ever began is not asked.
pub fn asking(connection: &Connection) -> Result<bool, StoreError> {
    let began: Option<i64> = connection
        .query_row("SELECT 1 FROM onboarding_begun", [], |row| row.get(0))
        .optional()?;
    Ok(began.is_some() && !skipped(connection)?)
}

/// Whether setup is unfinished: the web UI opens no other page.
pub fn setup_unfinished(
    connection: &Connection,
    media_paths: Option<usize>,
) -> Result<bool, StoreError> {
    Ok(unfinished(connection, media_paths)? || asking(connection)?)
}

/// At start: Onboarding begins while the Library has no Media path and nobody ended it.
pub fn begin(connection: &Connection, media_paths: Option<usize>) -> Result<(), StoreError> {
    if unfinished(connection, media_paths)? {
        connection.execute("INSERT OR IGNORE INTO onboarding_begun (id) VALUES (1)", [])?;
    }
    Ok(())
}

/// Whether somebody ended Onboarding, or skipped it.
pub fn skipped(connection: &Connection) -> Result<bool, StoreError> {
    let found: Option<i64> = connection
        .query_row("SELECT 1 FROM onboarding_skipped", [], |row| row.get(0))
        .optional()?;
    Ok(found.is_some())
}
