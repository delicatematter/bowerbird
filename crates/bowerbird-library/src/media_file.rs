//! Media file rows, and adopting a file found on disk as one.

use std::fmt;

use bowerbird_core::id::{LibraryId, MediaFileId, PartId, TitleId};
use bowerbird_core::{PartState, Quality};
use bowerbird_store::{Migrations, StoreError, want};
use rusqlite::{Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::film_matcher::Identified;

pub const MIGRATIONS: Migrations = Migrations {
    area: "library",
    steps: &[include_str!("../migrations/0001_media_file.sql")],
};

/// A path inside a Library, relative to its root, with `/` between components.
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct LibraryPath(String);

impl LibraryPath {
    pub fn new(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for LibraryPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A film file found on disk and named.
#[derive(Debug, Clone)]
pub struct Found {
    pub path: LibraryPath,
    pub bytes: u64,
    pub film: Identified,
}

/// A file the scan recorded as a media file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Adopted {
    pub path: LibraryPath,
    pub media_file_id: MediaFileId,
    pub title_id: TitleId,
    pub part_id: PartId,
    /// No Title matched the name and year, so the scan created one.
    pub title_created: bool,
}

#[derive(Debug, Default)]
pub struct Adoption {
    pub adopted: Vec<Adopted>,
    /// Already a media file of this Library; left as it is.
    pub known: u32,
}

/// Records each file as a media file of an existing or new film Title, and marks its Part
/// `available`. One transaction: a failed scan leaves nothing half adopted.
pub fn adopt(
    connection: &mut Connection,
    library_id: &LibraryId,
    found: Vec<Found>,
) -> Result<Adoption, StoreError> {
    let transaction = connection.transaction()?;
    let mut adoption = Adoption::default();
    for file in found {
        let known = transaction
            .query_row(
                "SELECT 1 FROM media_file WHERE library_id = ?1 AND path = ?2",
                (library_id.as_str(), file.path.as_str()),
                |_| Ok(()),
            )
            .optional()?;
        if known.is_some() {
            adoption.known += 1;
            continue;
        }
        let (title_id, title_created) =
            want::film_title(&transaction, &file.film.name, file.film.year)?;
        let part_id = want::film_part(&transaction, title_id)?;
        want::set_part_state(&transaction, part_id, PartState::Available)?;
        let media_file_id = record(
            &transaction,
            &NewMediaFile {
                part_id,
                library_id: library_id.clone(),
                path: file.path.clone(),
                bytes: file.bytes,
                quality: file.film.parsed.quality,
            },
        )?;
        adoption.adopted.push(Adopted {
            path: file.path,
            media_file_id,
            title_id,
            part_id,
            title_created,
        });
    }
    transaction.commit()?;
    Ok(adoption)
}

/// A file just put in a Library.
#[derive(Debug, Clone)]
pub struct NewMediaFile {
    pub part_id: PartId,
    pub library_id: LibraryId,
    pub path: LibraryPath,
    pub bytes: u64,
    pub quality: Quality,
}

/// A row already at the path is taken over: the Placement replaced its file.
pub fn record(connection: &Connection, file: &NewMediaFile) -> Result<MediaFileId, StoreError> {
    let bytes = i64::try_from(file.bytes).unwrap_or(i64::MAX);
    let id = connection.query_row(
        "INSERT INTO media_file (part_id, library_id, path, bytes, quality)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (library_id, path) DO UPDATE SET part_id = excluded.part_id,
             bytes = excluded.bytes, quality = excluded.quality,
             added_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         RETURNING id",
        (
            file.part_id.get(),
            file.library_id.as_str(),
            file.path.as_str(),
            bytes,
            serde_json::to_string(&file.quality)?,
        ),
        |row| row.get(0),
    )?;
    Ok(MediaFileId::new(id))
}
