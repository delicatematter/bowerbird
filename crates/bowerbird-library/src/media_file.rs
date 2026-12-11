//! Media file rows, and adopting a file found on disk as one.

use std::fmt;

use bowerbird_core::FileNumbering;
use bowerbird_core::id::{MediaFileId, PartId, RootId, TitleId};
use bowerbird_core::{Kind, PartState, Quality, Revision};
use bowerbird_store::want;
use bowerbird_store::{Migrations, StoreError};
use rusqlite::{Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::film_matcher::Identified;

pub const MIGRATIONS: Migrations = Migrations {
    area: "library",
    steps: &[include_str!("../migrations/0001_media_file.sql")],
};

/// A path in the Library, relative to its Root, with `/` between components.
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
pub struct FoundFilm {
    pub path: LibraryPath,
    pub bytes: u64,
    pub film: Identified,
}

/// A show folder and the episode files found in it.
#[derive(Debug, Clone)]
pub struct FoundShow {
    /// The show folder. Its adopted files lead to its Title, whose name a match may have
    /// changed from the folder's.
    pub folder: LibraryPath,
    /// Used only when the scan creates the Title.
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
    pub episodes: Vec<FoundEpisode>,
}

/// A video in a show folder the Episode matcher named, ready to adopt.
#[derive(Debug, Clone)]
pub struct FoundEpisode {
    pub path: LibraryPath,
    pub bytes: u64,
    /// More than one for a multi-episode file.
    pub parts: Vec<FileNumbering>,
    pub quality: Quality,
    pub revision: Revision,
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
    /// Already a media file of this Root; left as it is.
    pub known: u32,
}

/// Records each file as a media file of an existing or new Title, and marks its Parts
/// `available`; a multi-episode file is recorded once for each Part it holds. Runs in the
/// caller's transaction: a failed scan must leave nothing half adopted.
pub fn adopt(
    connection: &Connection,
    root_id: &RootId,
    films: Vec<FoundFilm>,
    shows: Vec<FoundShow>,
) -> Result<Adoption, StoreError> {
    let mut adoption = Adoption::default();
    for file in films {
        if adoption.revive(connection, root_id, &file.path)? {
            continue;
        }
        if is_known(connection, root_id, &file.path)? {
            adoption.known += 1;
            continue;
        }
        let Some((title_id, title_created)) =
            want::film_title(connection, &file.film.name, file.film.year)?
        else {
            // Removed from the Library: its files are left alone.
            continue;
        };
        let part_id = want::film_part(connection, &title_id)?;
        want::set_part_state(connection, &part_id, PartState::Available)?;
        let media_file_id = record(
            connection,
            &NewMediaFile {
                part_id: part_id.clone(),
                root_id: root_id.clone(),
                path: file.path.clone(),
                bytes: file.bytes,
                quality: file.film.parsed.quality,
                revision: file.film.parsed.revision,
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
    for show in shows {
        // Looked up at the first new episode: a rescan finds every file known.
        let mut title: Option<(TitleId, bool)> = None;
        for episode in show.episodes {
            if adoption.revive(connection, root_id, &episode.path)? {
                continue;
            }
            if is_known(connection, root_id, &episode.path)? {
                adoption.known += 1;
                continue;
            }
            let (title_id, title_created) = match &title {
                Some(known) => known.clone(),
                None => {
                    let found = match folder_title(connection, root_id, &show.folder)? {
                        Some(id) => Some((id, false)),
                        None => want::show_title(connection, show.kind, &show.name, show.year)?,
                    };
                    // Removed from the Library: its files are left alone.
                    let Some(found) = found else {
                        break;
                    };
                    title = Some(found.clone());
                    found
                }
            };
            for numbering in &episode.parts {
                let part_id = want::show_part(connection, &title_id, numbering)?;
                want::set_part_state(connection, &part_id, PartState::Available)?;
                let media_file_id = record(
                    connection,
                    &NewMediaFile {
                        part_id: part_id.clone(),
                        root_id: root_id.clone(),
                        path: episode.path.clone(),
                        bytes: episode.bytes,
                        quality: episode.quality,
                        revision: episode.revision,
                    },
                )?;
                adoption.adopted.push(Adopted {
                    path: episode.path.clone(),
                    media_file_id,
                    title_id: title_id.clone(),
                    part_id,
                    title_created,
                });
            }
        }
    }
    Ok(adoption)
}

/// The Title of a file already adopted from `folder`.
fn folder_title(
    connection: &Connection,
    root_id: &RootId,
    folder: &LibraryPath,
) -> Result<Option<TitleId>, StoreError> {
    let prefix = format!("{folder}/");
    Ok(connection
        .query_row(
            "SELECT part.title_id FROM media_file JOIN part ON part.id = media_file.part_id
             JOIN title ON title.id = part.title_id
             WHERE media_file.root_id = ?1 AND substr(media_file.path, 1, length(?2)) = ?2
                 AND title.removed_at IS NULL
             LIMIT 1",
            (root_id.as_str(), &prefix),
            |row| row.get(0),
        )
        .optional()?)
}

impl Adoption {
    /// A file marked gone that is back: its rows are live again and each Part it holds
    /// that went `missing` meanwhile is `available`. `false` when no row at `path` is gone.
    fn revive(
        &mut self,
        connection: &Connection,
        root_id: &RootId,
        path: &LibraryPath,
    ) -> Result<bool, StoreError> {
        let mut statement = connection.prepare(
            "UPDATE media_file SET gone_at = NULL
             WHERE root_id = ?1 AND path = ?2 AND gone_at IS NOT NULL AND replaced_by IS NULL
             RETURNING id, part_id, (SELECT title_id FROM part WHERE part.id = part_id)",
        )?;
        let rows = statement.query_map((root_id.as_str(), path.as_str()), |row| {
            Ok((
                row.get::<_, MediaFileId>(0)?,
                row.get::<_, PartId>(1)?,
                row.get::<_, TitleId>(2)?,
            ))
        })?;
        let revived = rows.collect::<Result<Vec<_>, _>>()?;
        for (media_file_id, part_id, title_id) in &revived {
            // Any other state is a Job's or the Scope's.
            if want::part(connection, part_id)?.state == PartState::Missing {
                want::set_part_state(connection, part_id, PartState::Available)?;
            }
            self.adopted.push(Adopted {
                path: path.clone(),
                media_file_id: media_file_id.clone(),
                title_id: title_id.clone(),
                part_id: part_id.clone(),
                title_created: false,
            });
        }
        Ok(!revived.is_empty())
    }
}

/// Live paths of the Root's media files, one per file however many Parts it holds.
pub fn live_paths(
    connection: &Connection,
    root_id: &RootId,
) -> Result<Vec<LibraryPath>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT DISTINCT path FROM media_file
         WHERE root_id = ?1 AND replaced_by IS NULL AND gone_at IS NULL ORDER BY path",
    )?;
    let rows = statement.query_map([root_id.as_str()], |row| {
        row.get::<_, String>(0).map(LibraryPath::new)
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Marks the files at `paths` gone. Each Part they held that is `available` and has no
/// other live file goes back to `missing`, so the Want's schedule searches it again; a
/// `skipped` Part stays skipped.
pub fn mark_gone(
    connection: &Connection,
    root_id: &RootId,
    paths: &[LibraryPath],
) -> Result<(), StoreError> {
    let mut statement = connection.prepare(
        "UPDATE media_file SET gone_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE root_id = ?1 AND path = ?2 AND replaced_by IS NULL AND gone_at IS NULL
         RETURNING part_id",
    )?;
    for path in paths {
        let rows = statement.query_map((root_id.as_str(), path.as_str()), |row| row.get(0))?;
        for part_id in rows.collect::<Result<Vec<PartId>, _>>()? {
            if want::part(connection, &part_id)?.state == PartState::Available
                && live(connection, &part_id)?.is_empty()
            {
                want::set_part_state(connection, &part_id, PartState::Missing)?;
            }
        }
    }
    Ok(())
}

fn is_known(
    connection: &Connection,
    root_id: &RootId,
    path: &LibraryPath,
) -> Result<bool, StoreError> {
    let mut statement =
        connection.prepare("SELECT 1 FROM media_file WHERE root_id = ?1 AND path = ?2")?;
    Ok(statement.exists((root_id.as_str(), path.as_str()))?)
}

/// A file just put in a Library.
#[derive(Debug, Clone)]
pub struct NewMediaFile {
    pub part_id: PartId,
    pub root_id: RootId,
    pub path: LibraryPath,
    pub bytes: u64,
    pub quality: Quality,
    pub revision: Revision,
}

/// A media file row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct MediaFile {
    pub id: MediaFileId,
    pub part_id: PartId,
    pub root_id: RootId,
    pub path: LibraryPath,
    pub bytes: u64,
    pub quality: Quality,
    pub revision: Revision,
}

/// The Part's row already at the path is taken over: the Placement replaced its file. A
/// multi-episode file is recorded once for each Part it holds.
pub fn record(connection: &Connection, file: &NewMediaFile) -> Result<MediaFileId, StoreError> {
    let bytes = i64::try_from(file.bytes).unwrap_or(i64::MAX);
    // On a conflict the row keeps its id, and RETURNING gives that one.
    let id = connection.query_row(
        "INSERT INTO media_file (id, part_id, root_id, path, bytes, quality, revision)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (root_id, path, part_id) DO UPDATE SET bytes = excluded.bytes,
             quality = excluded.quality, revision = excluded.revision, replaced_by = NULL,
             gone_at = NULL,
             added_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         RETURNING id",
        (
            MediaFileId::generate(),
            &file.part_id,
            file.root_id.as_str(),
            file.path.as_str(),
            bytes,
            serde_json::to_string(&file.quality)?,
            serde_json::to_string(&file.revision)?,
        ),
        |row| row.get(0),
    )?;
    Ok(id)
}

/// The Part's media files that nothing replaced, newest first. More than one only when a
/// Profile without upgrades placed a second file.
pub fn live(connection: &Connection, part_id: &PartId) -> Result<Vec<MediaFile>, StoreError> {
    read(
        connection,
        "SELECT id, part_id, root_id, path, bytes, quality, revision FROM media_file
         WHERE part_id = ?1 AND replaced_by IS NULL AND gone_at IS NULL ORDER BY id DESC",
        part_id.as_str(),
    )
}

/// The live media files of every Part of the Title, by Part.
pub fn live_of_title(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<Vec<MediaFile>, StoreError> {
    read(
        connection,
        "SELECT media_file.id, part_id, root_id, path, bytes, quality, revision
         FROM media_file JOIN part ON part.id = media_file.part_id
         WHERE part.title_id = ?1 AND replaced_by IS NULL AND gone_at IS NULL
         ORDER BY part.season, part.number, part.id, media_file.id DESC",
        title_id.as_str(),
    )
}

fn read(connection: &Connection, sql: &str, id: &str) -> Result<Vec<MediaFile>, StoreError> {
    let mut statement = connection.prepare(sql)?;
    let rows = statement.query_map([id], |row| {
        Ok((
            row.get::<_, MediaFileId>(0)?,
            row.get::<_, PartId>(1)?,
            RootId::new(row.get::<_, String>(2)?),
            LibraryPath::new(row.get::<_, String>(3)?),
            u64::try_from(row.get::<_, i64>(4)?).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    4,
                    rusqlite::types::Type::Integer,
                    e.into(),
                )
            })?,
            row.get::<_, String>(5)?,
            row.get::<_, String>(6)?,
        ))
    })?;
    let mut files = Vec::new();
    for row in rows {
        let (id, part_id, root_id, path, bytes, quality, revision) = row?;
        files.push(MediaFile {
            id,
            part_id,
            root_id,
            path,
            bytes,
            quality: serde_json::from_str(&quality)?,
            revision: serde_json::from_str(&revision)?,
        });
    }
    Ok(files)
}

/// The Root holding the Title's newest live file, where its next ones go too.
pub fn root_of_title(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<Option<RootId>, StoreError> {
    Ok(connection
        .query_row(
            "SELECT media_file.root_id FROM media_file JOIN part ON part.id = media_file.part_id
             WHERE part.title_id = ?1 AND replaced_by IS NULL AND gone_at IS NULL
             ORDER BY media_file.id DESC LIMIT 1",
            [title_id],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .map(RootId::new))
}

/// The other Parts whose live file is this one: the episodes a multi-episode file also holds.
pub fn sharing(connection: &Connection, file: &MediaFile) -> Result<Vec<PartId>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT part_id FROM media_file
         WHERE root_id = ?1 AND path = ?2 AND part_id != ?3 AND replaced_by IS NULL
             AND gone_at IS NULL
         ORDER BY part_id",
    )?;
    let rows = statement.query_map(
        (file.root_id.as_str(), file.path.as_str(), &file.part_id),
        |row| row.get(0),
    )?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Marks the Part's other live rows replaced by `by` and returns them, so the caller
/// removes their files once this commits.
pub fn retire(
    connection: &Connection,
    part_id: &PartId,
    by: &MediaFileId,
) -> Result<Vec<MediaFile>, StoreError> {
    let retired: Vec<MediaFile> = live(connection, part_id)?
        .into_iter()
        .filter(|file| file.id != *by)
        .collect();
    for file in &retired {
        connection.execute(
            "UPDATE media_file SET replaced_by = ?2 WHERE id = ?1",
            (&file.id, &by),
        )?;
    }
    Ok(retired)
}
