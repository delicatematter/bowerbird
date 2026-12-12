//! Media file rows, and adopting a file found on disk as one.

use std::collections::HashSet;
use std::fmt;
use std::path::Path;

use bowerbird_core::FileNumbering;
use bowerbird_core::id::{MediaFileId, PartId, RootId, TitleId};
use bowerbird_core::plugin::{Unchecked, unchecked};
use bowerbird_core::{ExternalIds, Kind, Part, PartState, Quality, Revision, text_enum};
use bowerbird_store::want;
use bowerbird_store::{Migrations, StoreError};
use rusqlite::{Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::film_matcher::{Identified, Unmatchable};
use crate::library_scan::Unmatched;
use crate::naming::ExistingFolder;
use crate::root_choice::TitleRoots;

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
    /// A film stored in several files (`cd1`, `cd2`): the pieces after `path`.
    pub pieces: Option<Pieces>,
    pub film: Identified,
    /// What the file carries inside it, or beside it; an id finds a Title its name would
    /// not, such as one under a translated name.
    pub ids: ExternalIds,
}

/// One file of a film stored in several.
#[derive(Debug, Clone)]
pub struct Piece {
    pub path: LibraryPath,
    pub bytes: u64,
}

/// The pieces of a film after its first, in order, and what made them certainly one film.
#[derive(Debug, Clone)]
pub struct Pieces {
    pub rest: Vec<Piece>,
    pub joined: Joined,
}

text_enum! {
    /// Why numbered files are one film and not several. Anything less is never joined.
    pub enum Joined ("join reason") {
        /// Numbered by disc (`cd`, `disc`, `dvd`), with no two of them feature length.
        Disc = "disc",
        /// Numbered by `part`/`pt`, and every one read as well under a feature's length.
        Length = "length",
    }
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
    /// New files left alone: `auto_import` is off, or their Title was removed.
    pub unmatched: Vec<Unmatched>,
}

/// Records each file as a media file of an existing or new Title, and marks its Parts
/// `available`; a multi-episode file is recorded once for each Part it holds. Without
/// `auto_import`, only files known before come back. Runs in the caller's transaction: a
/// failed scan must leave nothing half adopted.
pub fn adopt(
    connection: &Connection,
    root_id: &RootId,
    films: Vec<FoundFilm>,
    shows: Vec<FoundShow>,
    auto_import: bool,
) -> Result<Adoption, StoreError> {
    let mut adoption = Adoption::default();
    for file in films {
        if adoption.revive(connection, root_id, &file.path)? {
            continue;
        }
        if gone_from_removed(connection, root_id, &file.path)? {
            adoption.leave(file.path, Unmatchable::Removed);
            continue;
        }
        if is_known(connection, root_id, &file.path)? {
            adoption.known += 1;
            continue;
        }
        if !auto_import {
            adoption.leave(file.path, Unmatchable::AutoImportOff);
            continue;
        }
        let Some((title_id, title_created)) = want::title_for(
            connection,
            Kind::Film,
            &file.film.name,
            Some(file.film.year),
            &file.ids,
        )?
        else {
            adoption.leave(file.path, Unmatchable::Removed);
            continue;
        };
        let part_id = want::film_part(connection, &title_id)?;
        want::set_part_state(connection, &part_id, PartState::Available)?;
        let first = Piece {
            path: file.path,
            bytes: file.bytes,
        };
        let (rest, joined) = match file.pieces {
            Some(pieces) => (pieces.rest, Some(pieces.joined)),
            None => (Vec::new(), None),
        };
        for (index, piece) in std::iter::once(first).chain(rest).enumerate() {
            let media_file_id = record(
                connection,
                &NewMediaFile {
                    part_id: part_id.clone(),
                    root_id: root_id.clone(),
                    path: piece.path.clone(),
                    bytes: piece.bytes,
                    quality: file.film.parsed.quality,
                    revision: file.film.parsed.revision,
                    unchecked: unchecked_on_disk(&piece.path),
                },
            )?;
            if let Some(joined) = joined {
                connection.execute(
                    "UPDATE media_file SET piece = ?2, joined = ?3 WHERE id = ?1",
                    (
                        &media_file_id,
                        u32::try_from(index + 1).unwrap_or(u32::MAX),
                        joined.as_str(),
                    ),
                )?;
            }
            adoption.adopted.push(Adopted {
                path: piece.path,
                media_file_id,
                title_id: title_id.clone(),
                part_id: part_id.clone(),
                title_created,
            });
        }
    }
    for show in shows {
        // Looked up at the first new episode: a rescan finds every file known.
        let mut title: Option<(TitleId, bool)> = None;
        let mut removed = false;
        for episode in show.episodes {
            if removed {
                adoption.leave(episode.path, Unmatchable::Removed);
                continue;
            }
            if adoption.revive(connection, root_id, &episode.path)? {
                continue;
            }
            if gone_from_removed(connection, root_id, &episode.path)? {
                adoption.leave(episode.path, Unmatchable::Removed);
                continue;
            }
            if is_known(connection, root_id, &episode.path)? {
                adoption.known += 1;
                continue;
            }
            if !auto_import {
                adoption.leave(episode.path, Unmatchable::AutoImportOff);
                continue;
            }
            let (title_id, title_created) = match &title {
                Some(known) => known.clone(),
                None => {
                    let found = match folder_title(connection, root_id, &show.folder)? {
                        Some(id) => Some((id, false)),
                        None => want::title_for(
                            connection,
                            show.kind,
                            &show.name,
                            show.year,
                            &ExternalIds::default(),
                        )?,
                    };
                    let Some(found) = found else {
                        adoption.leave(episode.path, Unmatchable::Removed);
                        removed = true;
                        continue;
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
                        unchecked: unchecked_on_disk(&episode.path),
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
    fn leave(&mut self, path: LibraryPath, reason: Unmatchable) {
        self.unmatched.push(Unmatched { path, reason });
    }

    /// A file marked gone that is back: its rows are live again and each Part it holds
    /// that is not `available` meanwhile is. `false` when no row at `path` is gone, or its
    /// Title was removed: a removed Title's files never come back.
    fn revive(
        &mut self,
        connection: &Connection,
        root_id: &RootId,
        path: &LibraryPath,
    ) -> Result<bool, StoreError> {
        let mut statement = connection.prepare(
            "UPDATE media_file SET gone_at = NULL
             WHERE root_id = ?1 AND path = ?2 AND gone_at IS NOT NULL AND replaced_by IS NULL
                 AND NOT EXISTS (SELECT 1 FROM part JOIN title ON title.id = part.title_id
                     WHERE part.id = media_file.part_id AND title.removed_at IS NOT NULL)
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
            // `skipped` since it went, or `missing` if someone asked for it again. Any other
            // state is a running Job's.
            let state = want::part(connection, part_id)?.state;
            if matches!(state, PartState::Missing | PartState::Skipped) {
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

/// The live rows at `path`, one per Part the file holds.
pub fn live_at(
    connection: &Connection,
    root_id: &RootId,
    path: &LibraryPath,
) -> Result<Vec<PartId>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT part_id FROM media_file
         WHERE root_id = ?1 AND path = ?2 AND replaced_by IS NULL AND gone_at IS NULL",
    )?;
    let rows = statement.query_map((root_id.as_str(), path.as_str()), |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Every path the Root has a row for, gone and replaced ones too.
pub fn known_paths(
    connection: &Connection,
    root_id: &RootId,
) -> Result<HashSet<LibraryPath>, StoreError> {
    let mut statement =
        connection.prepare("SELECT DISTINCT path FROM media_file WHERE root_id = ?1")?;
    let rows = statement.query_map([root_id.as_str()], |row| {
        row.get::<_, String>(0).map(LibraryPath::new)
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Marks the files at `paths` gone and returns each Part they held, with its path. Part
/// states are the caller's: a scan warns, a removal skips.
pub fn mark_gone(
    connection: &Connection,
    root_id: &RootId,
    paths: &[LibraryPath],
) -> Result<Vec<(PartId, LibraryPath)>, StoreError> {
    let mut statement = connection.prepare(
        "UPDATE media_file SET gone_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE root_id = ?1 AND path = ?2 AND replaced_by IS NULL AND gone_at IS NULL
         RETURNING part_id",
    )?;
    let mut lost = Vec::new();
    for path in paths {
        let rows = statement.query_map((root_id.as_str(), path.as_str()), |row| row.get(0))?;
        for part_id in rows.collect::<Result<Vec<PartId>, _>>()? {
            lost.push((part_id, path.clone()));
        }
    }
    Ok(lost)
}

/// A path whose only rows are gone ones of a removed Title: its file is back on disk.
fn gone_from_removed(
    connection: &Connection,
    root_id: &RootId,
    path: &LibraryPath,
) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM media_file JOIN part ON part.id = media_file.part_id
                 JOIN title ON title.id = part.title_id
             WHERE media_file.root_id = ?1 AND media_file.path = ?2
                 AND media_file.gone_at IS NOT NULL AND title.removed_at IS NOT NULL)
         AND NOT EXISTS (SELECT 1 FROM media_file WHERE root_id = ?1 AND path = ?2
             AND gone_at IS NULL AND replaced_by IS NULL)",
        (root_id.as_str(), path.as_str()),
        |row| row.get(0),
    )?)
}

pub(crate) fn is_known(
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
    /// The container is one Bowerbird does not read. A placed one had only its size held
    /// to the Profile's Levels; an adopted one, like every adopted file, was not checked.
    pub unchecked: Option<Unchecked>,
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
    /// The container is one Bowerbird does not read. A placed one had only its size held
    /// to the Profile's Levels; an adopted one, like every adopted file, was not checked.
    pub unchecked: Option<Unchecked>,
}

/// An adopted file is never verified; this records only whether its container is one
/// Bowerbird reads.
pub(crate) fn unchecked_on_disk(path: &LibraryPath) -> Option<Unchecked> {
    unchecked(Path::new(path.as_str()))
}

/// The Part's row already at the path is taken over: the Placement replaced its file. A
/// multi-episode file is recorded once for each Part it holds. Its shadowed choice goes.
pub fn record(connection: &Connection, file: &NewMediaFile) -> Result<MediaFileId, StoreError> {
    let bytes = i64::try_from(file.bytes).unwrap_or(i64::MAX);
    // On a conflict the row keeps its id, and RETURNING gives that one.
    let id = connection.query_row(
        "INSERT INTO media_file (id, part_id, root_id, path, bytes, quality, revision,
             unchecked)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT (root_id, path, part_id) DO UPDATE SET bytes = excluded.bytes,
             quality = excluded.quality, revision = excluded.revision, replaced_by = NULL,
             gone_at = NULL, unchecked = excluded.unchecked, piece = NULL, joined = NULL,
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
            file.unchecked.map(Unchecked::as_str),
        ),
        |row| row.get(0),
    )?;
    want::forget_would_take(connection, &file.part_id)?;
    Ok(id)
}

/// The Part's media files that nothing replaced, newest first. More than one only when a
/// Profile without upgrades placed a second file.
pub fn live(connection: &Connection, part_id: &PartId) -> Result<Vec<MediaFile>, StoreError> {
    read(
        connection,
        "SELECT id, part_id, root_id, path, bytes, quality, revision, unchecked FROM media_file
         WHERE part_id = ?1 AND replaced_by IS NULL AND gone_at IS NULL ORDER BY id DESC",
        part_id.as_str(),
    )
}

/// The Part's file as Decide weighs it: the newest live one, or a film stored in pieces
/// as one file, their sizes summed.
pub fn on_disk(connection: &Connection, part_id: &PartId) -> Result<Option<MediaFile>, StoreError> {
    let Some(mut file) = live(connection, part_id)?.into_iter().next() else {
        return Ok(None);
    };
    let pieces: Option<i64> = connection.query_row(
        "SELECT sum(bytes) FROM media_file
         WHERE part_id = ?1 AND replaced_by IS NULL AND gone_at IS NULL AND piece IS NOT NULL
             AND EXISTS (SELECT 1 FROM media_file WHERE id = ?2 AND piece IS NOT NULL)",
        (part_id, &file.id),
        |row| row.get(0),
    )?;
    if let Some(bytes) = pieces.and_then(|bytes| u64::try_from(bytes).ok()) {
        file.bytes = bytes;
    }
    Ok(Some(file))
}

/// The live media files of every Part of the Title, by Part.
pub fn live_of_title(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<Vec<MediaFile>, StoreError> {
    read(
        connection,
        "SELECT media_file.id, part_id, root_id, path, bytes, quality, revision, unchecked
         FROM media_file JOIN part ON part.id = media_file.part_id
         WHERE part.title_id = ?1 AND replaced_by IS NULL AND gone_at IS NULL
         ORDER BY part.season, part.number, part.id, media_file.piece, media_file.id DESC",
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
            row.get::<_, Option<String>>(7)?
                .map(|word| word.parse::<Unchecked>())
                .transpose()
                .map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        7,
                        rusqlite::types::Type::Text,
                        e.into(),
                    )
                })?,
        ))
    })?;
    let mut files = Vec::new();
    for row in rows {
        let (id, part_id, root_id, path, bytes, quality, revision, unchecked) = row?;
        files.push(MediaFile {
            id,
            part_id,
            root_id,
            path,
            bytes,
            quality: serde_json::from_str(&quality)?,
            revision: serde_json::from_str(&revision)?,
            unchecked,
        });
    }
    Ok(files)
}

/// Whether no file was ever recorded in the Root, live, replaced or gone.
pub fn root_is_new(connection: &Connection, root_id: &RootId) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT NOT EXISTS (SELECT 1 FROM media_file WHERE root_id = ?1)",
        [root_id.as_str()],
        |row| row.get(0),
    )?)
}

/// The Root holding the Title's newest live file, where its next ones go too, and the one
/// picked for it.
pub fn roots_of_title(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<TitleRoots, StoreError> {
    let current = connection
        .query_row(
            "SELECT media_file.root_id FROM media_file JOIN part ON part.id = media_file.part_id
             WHERE part.title_id = ?1 AND replaced_by IS NULL AND gone_at IS NULL
             ORDER BY media_file.id DESC LIMIT 1",
            [title_id],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .map(RootId::new);
    let picked = want::picked_root(connection, title_id)?;
    Ok(TitleRoots { current, picked })
}

/// Where the Title's live files in `root_id` already are, for the Part's next file: its
/// own file's folder, else one of the same season's, else the show's folder.
pub fn existing_folder(
    connection: &Connection,
    part: &Part,
    root_id: &RootId,
) -> Result<Option<ExistingFolder>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT media_file.path, part.id, part.season FROM media_file
         JOIN part ON part.id = media_file.part_id
         WHERE part.title_id = ?1 AND media_file.root_id = ?2 AND replaced_by IS NULL
             AND gone_at IS NULL
         ORDER BY media_file.added_at DESC",
    )?;
    let rows = statement.query_map((&part.title_id, root_id.as_str()), |row| {
        Ok((
            LibraryPath::new(row.get::<_, String>(0)?),
            row.get::<_, PartId>(1)?,
            row.get::<_, Option<u32>>(2)?,
        ))
    })?;
    let files = rows.collect::<Result<Vec<_>, _>>()?;
    let parent = |path: &LibraryPath| {
        LibraryPath::new(path.as_str().rsplit_once('/').map_or("", |(dir, _)| dir))
    };
    if let Some((path, ..)) = files.iter().find(|(_, id, _)| *id == part.id) {
        return Ok(Some(ExistingFolder::Folder(parent(path))));
    }
    if part.season.is_none() {
        return Ok(None);
    }
    if let Some((path, ..)) = files.iter().find(|(_, _, season)| *season == part.season) {
        return Ok(Some(ExistingFolder::Folder(parent(path))));
    }
    // A show's files sit one or two levels down: `Show/S01E01.mkv`, `Show/Season 01/...`.
    Ok(files.iter().find_map(|(path, ..)| {
        let (show, _) = path.as_str().split_once('/')?;
        Some(ExistingFolder::Show(LibraryPath::new(show)))
    }))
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

/// The Part's other live rows, which `by` replaces; the caller asks the Guard about each
/// file, then marks the row with [`replace`]. A piece joined by a guess may be another
/// film (#159 8.9): its row goes here instead, so the file stays on disk, no
/// longer this Part's, and the next scan lists it.
pub fn retiring(
    connection: &Connection,
    part_id: &PartId,
    by: &MediaFileId,
) -> Result<Vec<MediaFile>, StoreError> {
    connection.execute(
        "DELETE FROM media_file
         WHERE part_id = ?1 AND id != ?2 AND piece IS NOT NULL AND joined IS NULL
             AND replaced_by IS NULL AND gone_at IS NULL",
        (part_id, by),
    )?;
    Ok(live(connection, part_id)?
        .into_iter()
        .filter(|file| file.id != *by)
        .collect())
}

pub fn replace(
    connection: &Connection,
    id: &MediaFileId,
    by: &MediaFileId,
) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE media_file SET replaced_by = ?2 WHERE id = ?1",
        (id, by),
    )?;
    Ok(())
}

/// [`retiring`] and [`replace`] without the Guard, for tests that only need the rows.
#[cfg(test)]
pub(crate) fn retire(
    connection: &Connection,
    part_id: &PartId,
    by: &MediaFileId,
) -> Result<Vec<MediaFile>, StoreError> {
    let retired = retiring(connection, part_id, by)?;
    for file in &retired {
        replace(connection, &file.id, by)?;
    }
    Ok(retired)
}

/// Undoes a join a scan no longer finds certain. `set` is the numbered files of one
/// folder, largest first: of each Part holding pieces among them, the largest it holds
/// stays its one file, and the others' rows go so the scan lists them as extra videos.
/// The Title, with its Profile and Tags, is untouched. Returns the rows that went.
pub fn split(
    connection: &Connection,
    root_id: &RootId,
    set: &[LibraryPath],
) -> Result<Vec<LibraryPath>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT id, part_id FROM media_file
         WHERE root_id = ?1 AND path = ?2 AND piece IS NOT NULL AND replaced_by IS NULL
             AND gone_at IS NULL",
    )?;
    let mut kept: Vec<PartId> = Vec::new();
    let mut split = Vec::new();
    for path in set {
        let rows = statement
            .query_map((root_id.as_str(), path.as_str()), |row| {
                Ok((row.get::<_, MediaFileId>(0)?, row.get::<_, PartId>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        for (id, part_id) in rows {
            if kept.contains(&part_id) {
                connection.execute("DELETE FROM media_file WHERE id = ?1", [&id])?;
                split.push(path.clone());
            } else {
                connection.execute(
                    "UPDATE media_file SET piece = NULL, joined = NULL WHERE id = ?1",
                    [&id],
                )?;
                kept.push(part_id);
            }
        }
    }
    Ok(split)
}
