//! Media files, and adopting a file found on disk as one.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::FileNumbering;
use bowerbird_core::id::{IndexerId, MediaFileId, MediaPathId, PartId, TitleId};
use bowerbird_core::plugin::{
    ClientDownloadId, Container, Parser as _, Picture, ReadFailure, Tracks, Unchecked, unchecked,
};
use bowerbird_core::store::record::{decode, encode};
use bowerbird_core::store::{StoreError, Tables};
use bowerbird_core::title::comparable;
use bowerbird_core::{
    Announced, ExternalIds, Incomplete, InfoHash, Kind, Language, LibraryPath, Longer, Numbering,
    ParsedRelease, Part, PartState, Quality, Release, Resolution, Revision, Title, date, text_enum,
};
use bowerbird_profiles::parser::ShowParser;
use bowerbird_wants::want;
use rusqlite::{Connection, OptionalExtension, Params, Statement};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::film_matcher::{Identified, Unmatchable};
use crate::found::StoredFound;
use crate::guard::{self, Guard};
use crate::library_config::LibraryConfig;
use crate::library_scan::Unmatched;
use crate::naming::ExistingFolder;
use crate::unmatched;

mod headers_read;

use headers_read::take_read;
pub use headers_read::{HeadersRead, READER, resolution_read};

pub const TABLES: Tables = Tables {
    area: "library",
    sql: include_str!("../tables.sql"),
    at_open: None,
};

/// A film file found on disk and named.
#[derive(Debug, Clone)]
pub struct FoundFilm {
    pub path: LibraryPath,
    pub bytes: u64,
    /// A film certainly stored in several files (`cd1`, `cd2`): the pieces after `path`,
    /// in order.
    pub pieces: Option<Vec<Piece>>,
    pub film: Identified,
    /// What the file carries inside it, or beside it; an id finds a Title its name would
    /// not, such as one under a translated name.
    pub ids: ExternalIds,
    /// Read from the folder's name ([`crate::folder_id`]): only the Title with this id is it.
    pub folder_ids: Option<ExternalIds>,
}

/// One file of a film stored in several.
#[derive(Debug, Clone)]
pub struct Piece {
    pub path: LibraryPath,
    pub bytes: u64,
}

/// A show folder and the episode files found in it.
#[derive(Debug, Clone)]
pub struct FoundShow {
    /// The show folder. Its adopted files lead to its Title, whose name a match may have
    /// changed from the folder's.
    pub folder: LibraryPath,
    /// As the file names say; its Tag goes on a Title only the scan creates.
    pub numbering: Numbering,
    pub name: String,
    pub year: Option<u16>,
    /// Read from the folder's name ([`crate::folder_id`]): only the Title with this id is it.
    pub folder_ids: Option<ExternalIds>,
    pub episodes: Vec<FoundEpisode>,
}

impl FoundShow {
    pub(crate) fn without_episodes(&self) -> Self {
        Self {
            folder: self.folder.clone(),
            numbering: self.numbering,
            name: self.name.clone(),
            year: self.year,
            folder_ids: self.folder_ids.clone(),
            episodes: Vec::new(),
        }
    }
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
    /// The title's name, which may differ from the file's when its ids matched a title.
    pub title_name: String,
    pub part_id: PartId,
    /// No title matched the name and year, so one was created: true on the first adopted
    /// of a new title only.
    pub title_created: bool,
}

#[derive(Debug, Default)]
pub struct Adoption {
    pub adopted: Vec<Adopted>,
    /// Already a media file of this Media path; left as it is.
    pub known: u32,
    /// New files left alone, such as those of a removed Title.
    pub unmatched: Vec<Unmatched>,
    /// Films and shows no Title has, by the path they are listed under.
    pub found: BTreeMap<LibraryPath, StoredFound>,
    /// Each `extra_video` by the Parts already holding its film or episode.
    pub held_parts: HashMap<LibraryPath, Vec<PartId>>,
}

/// Which Title new files join.
#[derive(Debug, Clone, Copy)]
pub enum Joins<'a> {
    /// The one their names say, if there is one; the rest are [`Adoption::found`].
    Named,
    /// The one a person picked.
    Picked(&'a TitleId),
}

/// Records each file as a media file of the Title it joins, and marks its Parts
/// `available`; a multi-episode file is recorded once for each Part it holds. A new file of a
/// Part that [`holds`] another is listed `extra_video` instead. `gone` is what this scan found missing
/// from the Media path. Runs in the caller's transaction, so a file is adopted whole or not
/// at all.
pub fn adopt(
    connection: &Connection,
    media_path_id: &MediaPathId,
    films: Vec<FoundFilm>,
    shows: Vec<FoundShow>,
    joins: Joins<'_>,
    gone: &[LibraryPath],
) -> Result<Adoption, StoreError> {
    let mut adoption = Adoption::default();
    for file in films {
        let set: Vec<LibraryPath> = std::iter::once(&file.path)
            .chain(file.pieces.iter().flatten().map(|piece| &piece.path))
            .cloned()
            .collect();
        if adoption.revive(connection, media_path_id, &file.path, &set, gone)? {
            for piece in &set[1..] {
                adoption.revive(connection, media_path_id, piece, &set, gone)?;
            }
            continue;
        }
        if of_removed(connection, media_path_id, &file.path)? {
            for path in set {
                adoption.leave(path, Unmatchable::Removed);
            }
            continue;
        }
        if is_known(connection, media_path_id, &file.path)? {
            adoption.known += 1;
            // The pieces that went while the first stayed.
            for piece in &set[1..] {
                adoption.revive(connection, media_path_id, piece, &set, gone)?;
            }
            continue;
        }
        let title_id = match joins {
            Joins::Picked(id) => id.clone(),
            Joins::Named => match film_title(connection, media_path_id, &file)? {
                None => {
                    adoption.find_film(file);
                    continue;
                }
                Some(title) if title.removed => {
                    adoption.leave(file.path, Unmatchable::Removed);
                    continue;
                }
                Some(title) => title.id,
            },
        };
        let part_id = want::film_part(connection, &title_id)?;
        let joined = file.pieces.is_some();
        let rest = file.pieces.unwrap_or_default();
        if holds(connection, media_path_id, &part_id, &file.path, gone)? {
            adoption.leave_extra(file.path, vec![part_id.clone()]);
            for piece in rest {
                adoption.leave_extra(piece.path, vec![part_id.clone()]);
            }
            continue;
        }
        want::hold_part(connection, &part_id, Announced::Before)?;
        let title_name = want::title(connection, &title_id)?.name;
        let first = Piece {
            path: file.path,
            bytes: file.bytes,
        };
        for (index, piece) in std::iter::once(first).chain(rest).enumerate() {
            let number = joined.then(|| u32::try_from(index + 1).unwrap_or(u32::MAX));
            let media_file_id = record(
                connection,
                &NewMediaFile {
                    part_id: part_id.clone(),
                    media_path_id: media_path_id.clone(),
                    path: piece.path.clone(),
                    bytes: piece.bytes,
                    quality: file.film.parsed.quality,
                    resolution: scanned_resolution(&file.film.parsed.quality),
                    revision: file.film.parsed.revision,
                    unchecked: unchecked_on_disk(&piece.path),
                    judged_bytes: None,
                    header: Header::default(),
                    tracks: None,
                    piece: number,
                },
            )?;
            adoption.adopted.push(Adopted {
                path: piece.path,
                media_file_id,
                title_id: title_id.clone(),
                title_name: title_name.clone(),
                part_id: part_id.clone(),
                title_created: false,
            });
        }
    }
    for show in shows {
        // Looked up at the first new episode: a rescan finds every file known.
        let mut title: Option<(TitleId, String, want::ShowParts)> = None;
        let mut removed = false;
        let mut unknown = false;
        let mut release = None;
        let shell = show.without_episodes();
        for episode in show.episodes {
            if removed {
                adoption.leave(episode.path, Unmatchable::Removed);
                continue;
            }
            if adoption.revive(connection, media_path_id, &episode.path, &[], gone)? {
                adoption.fill_freed(connection, media_path_id, &episode, gone)?;
                continue;
            }
            if of_removed(connection, media_path_id, &episode.path)? {
                adoption.leave(episode.path, Unmatchable::Removed);
                continue;
            }
            if is_known(connection, media_path_id, &episode.path)? {
                adoption.known += 1;
                adoption.fill_freed(connection, media_path_id, &episode, gone)?;
                continue;
            }
            if unknown {
                adoption.find_or_beside(connection, media_path_id, &shell, &release, episode)?;
                continue;
            }
            let (title_id, title_name, mut show_parts) = match title.take() {
                Some(title) => title,
                None => {
                    let id = match joins {
                        Joins::Picked(id) => id.clone(),
                        Joins::Named => match show_title(connection, media_path_id, &shell)? {
                            None => {
                                unknown = true;
                                release = release_title(connection, &shell)?;
                                adoption.find_or_beside(
                                    connection,
                                    media_path_id,
                                    &shell,
                                    &release,
                                    episode,
                                )?;
                                continue;
                            }
                            Some(title) if title.removed => {
                                adoption.leave(episode.path, Unmatchable::Removed);
                                removed = true;
                                continue;
                            }
                            Some(title) => title.id,
                        },
                    };
                    let name = want::title(connection, &id)?.name;
                    let parts = want::ShowParts::read(connection, &id)?;
                    (id, name, parts)
                }
            };
            // A multi-episode file still holds the episodes that have no file.
            let mut part_ids = Vec::with_capacity(episode.parts.len());
            let mut held = Vec::new();
            for numbering in &episode.parts {
                let part_id = show_parts.part(connection, numbering)?;
                if holds(connection, media_path_id, &part_id, &episode.path, gone)? {
                    held.push(part_id);
                } else {
                    part_ids.push(part_id);
                }
            }
            title = Some((title_id.clone(), title_name.clone(), show_parts));
            if part_ids.is_empty() {
                adoption.leave_extra(episode.path, held);
                continue;
            }
            for part_id in part_ids {
                want::hold_part(connection, &part_id, Announced::Before)?;
                let media_file_id = record(
                    connection,
                    &NewMediaFile {
                        part_id: part_id.clone(),
                        media_path_id: media_path_id.clone(),
                        path: episode.path.clone(),
                        bytes: episode.bytes,
                        quality: episode.quality,
                        resolution: scanned_resolution(&episode.quality),
                        revision: episode.revision,
                        unchecked: unchecked_on_disk(&episode.path),
                        judged_bytes: None,
                        header: Header::default(),
                        tracks: None,
                        piece: None,
                    },
                )?;
                adoption.adopted.push(Adopted {
                    path: episode.path.clone(),
                    media_file_id,
                    title_id: title_id.clone(),
                    title_name: title_name.clone(),
                    part_id,
                    title_created: false,
                });
            }
        }
    }
    Ok(adoption)
}

/// The Title a film's names, or the files beside it, say it is.
fn film_title(
    connection: &Connection,
    media_path_id: &MediaPathId,
    file: &FoundFilm,
) -> Result<Option<Title>, StoreError> {
    let (name, year) = (&file.film.name, Some(file.film.year));
    if let Some(ids) = &file.folder_ids {
        return title_with_id(connection, Kind::Film, ids);
    }
    match film_folder_title(connection, media_path_id, &file.path, name, year)? {
        Some(id) => Ok(Some(want::title(connection, &id)?)),
        None => want::title_named(connection, Kind::Film, name, year, &file.ids),
    }
}

/// The Title an id in a folder's name says: only one carrying it, never one that merely shares
/// the name.
fn title_with_id(
    connection: &Connection,
    kind: Kind,
    ids: &ExternalIds,
) -> Result<Option<Title>, StoreError> {
    (want::title_of_ids(connection, kind, ids)?)
        .map(|id| want::title(connection, &id))
        .transpose()
}

/// The Title a show folder's files, or its name, say it is.
fn show_title(
    connection: &Connection,
    media_path_id: &MediaPathId,
    show: &FoundShow,
) -> Result<Option<Title>, StoreError> {
    if let Some(id) = folder_title(connection, media_path_id, &show.folder)? {
        return Ok(Some(want::title(connection, &id)?));
    }
    match &show.folder_ids {
        Some(ids) => title_with_id(connection, Kind::Show, ids),
        None => want::title_named(
            connection,
            Kind::Show,
            &show.name,
            show.year,
            &ExternalIds::default(),
        ),
    }
}

/// The show a folder named as a Release says, such as `Show.S01.1080p.WEB-DL-GRP`, with the name
/// read. It only tells a second copy: the files of such a folder join no Title by themselves.
fn release_title(
    connection: &Connection,
    show: &FoundShow,
) -> Result<Option<(TitleId, String)>, StoreError> {
    let parsed = ShowParser.parse(show.folder.as_str());
    let (Some(name), false, None) = (parsed.title(), parsed.seasons.is_empty(), &show.folder_ids)
    else {
        return Ok(None);
    };
    let year = parsed.year.or(show.year);
    let title = want::title_named(connection, Kind::Show, name, year, &ExternalIds::default())?;
    Ok(title
        .filter(|title| !title.removed)
        .map(|title| (title.id, comparable(name))))
}

/// The Title of a file already adopted from `folder`.
fn folder_title(
    connection: &Connection,
    media_path_id: &MediaPathId,
    folder: &LibraryPath,
) -> Result<Option<TitleId>, StoreError> {
    let prefix = format!("{folder}/");
    Ok(connection
        .query_row(
            "SELECT part.title_id FROM media_file JOIN part ON part.id = media_file.part_id
             JOIN title ON title.id = part.title_id
             WHERE media_file.media_path_id = ?1 AND substr(media_file.path, 1, length(?2)) = ?2
                 AND json_extract(title.body, '$.removed_at') IS NULL
             LIMIT 1",
            (media_path_id.as_str(), &prefix),
            |row| row.get(0),
        )
        .optional()?)
}

/// The film Title a file already known in `path`'s folder belongs to, when it has the
/// file's name and year: a second file in a plain folder follows the first rather than
/// whichever namesake its name finds. A folder of unrelated films matches none.
fn film_folder_title(
    connection: &Connection,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
    name: &str,
    year: Option<u16>,
) -> Result<Option<TitleId>, StoreError> {
    let Some((folder, _)) = path.as_str().rsplit_once('/') else {
        return Ok(None);
    };
    let Some(id) = folder_title(connection, media_path_id, &LibraryPath::new(folder))? else {
        return Ok(None);
    };
    let title = want::title(connection, &id)?;
    let same =
        !title.kind.is_show() && title.year == year && comparable(&title.name) == comparable(name);
    Ok(same.then_some(id))
}

/// Whether the Part holds a live file this scan did not find missing, so a new file at
/// `path` would be its second. An upgrade retires every live file of its Part, and a video
/// a person put beside the film may be another film. `path` where an upgrade retired the Part's own file is
/// not second: that is the old file put back.
pub(crate) fn holds(
    connection: &Connection,
    media_path_id: &MediaPathId,
    part_id: &PartId,
    path: &LibraryPath,
    gone: &[LibraryPath],
) -> Result<bool, StoreError> {
    Ok(holds_other(connection, media_path_id, part_id, &[], gone)?
        && !ever_at(
            connection,
            media_path_id,
            path.as_str(),
            std::slice::from_ref(part_id),
        )?)
}

/// Whether the Part holds a live file this scan did not find missing. A piece of `set`,
/// the pieces coming back together, does not count: they come back one by one. A piece of
/// another set does.
fn holds_other(
    connection: &Connection,
    media_path_id: &MediaPathId,
    part_id: &PartId,
    set: &[LibraryPath],
    gone: &[LibraryPath],
) -> Result<bool, StoreError> {
    Ok(live(connection, part_id)?.into_iter().any(|held| {
        let here = held.media_path_id == *media_path_id;
        !(here && gone.contains(&held.path))
            && !(here && held.piece.is_some() && set.contains(&held.path))
    }))
}

/// Whether the Part's file at `path`, just marked gone, has a live file in the same Media
/// path standing in for it: live rows there were found on disk or just placed. A whole film
/// or the same piece stands in for a gone piece; another piece does not, since a film's
/// pieces go one by one.
pub(crate) fn stood_in(
    connection: &Connection,
    media_path_id: &MediaPathId,
    part_id: &PartId,
    path: &LibraryPath,
) -> Result<bool, StoreError> {
    let lost = read(
        connection,
        "SELECT id, body FROM media_file
         WHERE media_path_id = ?1 AND path = ?2 AND part_id = ?3
             AND json_extract(body, '$.replaced_by') IS NULL
             AND json_extract(body, '$.gone_at') IS NOT NULL",
        (media_path_id.as_str(), path.as_str(), part_id),
    )?;
    let whole = lost.iter().any(|file| file.piece.is_none());
    Ok(live(connection, part_id)?.into_iter().any(|held| {
        held.media_path_id == *media_path_id
            && (whole || held.piece.is_none() || lost.iter().any(|file| file.piece == held.piece))
    }))
}

/// Whether the Part's own file went: a row of it is marked gone, or this scan found one
/// missing.
fn lost_own(
    connection: &Connection,
    media_path_id: &MediaPathId,
    part_id: &PartId,
    gone: &[LibraryPath],
) -> Result<bool, StoreError> {
    let marked: bool = connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM media_file
             WHERE part_id = ?1 AND json_extract(body, '$.gone_at') IS NOT NULL)",
        [part_id],
        |row| row.get(0),
    )?;
    Ok(marked
        || live(connection, part_id)?
            .iter()
            .any(|file| file.media_path_id == *media_path_id && gone.contains(&file.path)))
}

impl Adoption {
    /// Adds what a later `adopt` of the same scan did.
    pub(crate) fn extend(&mut self, later: Self) {
        self.adopted.extend(later.adopted);
        self.known += later.known;
        self.unmatched.extend(later.unmatched);
        self.held_parts.extend(later.held_parts);
        for (path, found) in later.found {
            match self.found.entry(path) {
                Entry::Vacant(entry) => {
                    entry.insert(found);
                }
                Entry::Occupied(mut entry) => entry.get_mut().extend(found),
            }
        }
    }

    pub(crate) fn find_film(&mut self, film: FoundFilm) {
        (self.found).insert(film.path.clone(), StoredFound::film(film));
    }

    /// Lists `episode` under its show, `shell`.
    pub(crate) fn find_episode(&mut self, shell: &FoundShow, episode: FoundEpisode) {
        (self.found.entry(shell.folder.clone()))
            .or_insert_with(|| StoredFound::show(shell))
            .add(episode);
    }

    /// Lists `episode` as [`Self::find_episode`] does, or beside the files of `release`, the show
    /// [`release_title`] read, when its own name gives that show and only episodes held already.
    fn find_or_beside(
        &mut self,
        connection: &Connection,
        media_path_id: &MediaPathId,
        shell: &FoundShow,
        release: &Option<(TitleId, String)>,
        episode: FoundEpisode,
    ) -> Result<(), StoreError> {
        let file = episode.path.as_str().rsplit('/').next().unwrap_or_default();
        let named = ShowParser.parse_file(file);
        let mut held = Vec::new();
        if let Some((title_id, name)) = release
            && named.title().is_some_and(|own| comparable(own) == *name)
        {
            for numbering in &episode.parts {
                if matches!(numbering, FileNumbering::Numbered(_))
                    && let Some(part_id) = want::find_show_part(connection, title_id, numbering)?
                    && holds(connection, media_path_id, &part_id, &episode.path, &[])?
                {
                    held.push(part_id);
                }
            }
        }
        if !held.is_empty() && held.len() == episode.parts.len() {
            self.leave_extra(episode.path, held);
        } else {
            self.find_episode(shell, episode);
        }
        Ok(())
    }

    /// A recorded file found again: known, or listed if it is a removed Title's.
    pub fn known_at(
        &mut self,
        connection: &Connection,
        media_path_id: &MediaPathId,
        path: LibraryPath,
    ) -> Result<(), StoreError> {
        if of_removed(connection, media_path_id, &path)? {
            self.leave(path, Unmatchable::Removed);
        } else {
            self.known += 1;
        }
        Ok(())
    }

    fn leave(&mut self, path: LibraryPath, reason: Unmatchable) {
        self.unmatched.push(Unmatched { path, reason });
    }

    fn leave_extra(&mut self, path: LibraryPath, held_by: Vec<PartId>) {
        self.held_parts.insert(path.clone(), held_by);
        self.leave(path, Unmatchable::ExtraVideo);
    }

    /// Records a known multi-episode file for each of its episodes whose own file went and
    /// that holds nothing now. Not where a person said which episodes it is, nor for
    /// an episode that never lost a file: Radarr or Sonarr may have said the file is not
    /// that episode's (`relink`). Unlike [`holds`], with no put-back exception: an upgrade
    /// that retired an episode's row here moved it off this file.
    fn fill_freed(
        &mut self,
        connection: &Connection,
        media_path_id: &MediaPathId,
        episode: &FoundEpisode,
        gone: &[LibraryPath],
    ) -> Result<(), StoreError> {
        if episode.parts.len() < 2 || by_hand(connection, media_path_id, &episode.path)? {
            return Ok(());
        }
        let [title_id] = &titles_at(connection, media_path_id, &episode.path)?[..] else {
            return Ok(());
        };
        let Some(model) = live_rows_at(connection, media_path_id, &episode.path)?
            .into_iter()
            .next()
        else {
            return Ok(());
        };
        for numbering in &episode.parts {
            let Some(part_id) = want::find_show_part(connection, title_id, numbering)? else {
                continue;
            };
            if holds_other(connection, media_path_id, &part_id, &[], gone)?
                || !lost_own(connection, media_path_id, &part_id, gone)?
            {
                continue;
            }
            want::hold_part(connection, &part_id, Announced::Before)?;
            let media_file_id = copy_to(connection, &model, &part_id)?;
            self.adopted.push(Adopted {
                path: episode.path.clone(),
                media_file_id,
                title_id: title_id.clone(),
                title_name: want::title(connection, title_id)?.name,
                part_id,
                title_created: false,
            });
        }
        Ok(())
    }

    /// Lists the video at `path`, found again and in no Title, as the second copy it is known as.
    pub(crate) fn beside_still(&mut self, path: LibraryPath, held_parts: Vec<PartId>) {
        use Unmatchable::{NoEpisode, NoShowFolder, NoTitle, NoYear};
        let listed = self.unmatched.len();
        self.unmatched.retain(|u| {
            u.path != path || !matches!(u.reason, NoTitle | NoYear | NoEpisode | NoShowFolder)
        });
        let mut there = self.unmatched.len() < listed;
        self.found.retain(|_, stored| {
            if !stored.paths().any(|file| *file == path) {
                return true;
            }
            there = true;
            !stored.take_out(&path)
        });
        if there {
            self.leave_extra(path, held_parts);
        }
    }

    /// A file marked gone that is back: its rows are live again and each Part it holds
    /// that is not `available` meanwhile is. A row whose Part holds another file now stays
    /// gone and the file is listed `extra_video`, as a second copy is; a piece's own
    /// `set` coming back with it is not another file. `false` when no row at `path` is gone,
    /// or its Title was removed: a removed Title's files never come back.
    fn revive(
        &mut self,
        connection: &Connection,
        media_path_id: &MediaPathId,
        path: &LibraryPath,
        set: &[LibraryPath],
        gone: &[LibraryPath],
    ) -> Result<bool, StoreError> {
        let mut statement = connection.prepare(
            "SELECT media_file.id, media_file.body, part.title_id,
                 json_extract(title.body, '$.name')
             FROM media_file JOIN part ON part.id = media_file.part_id
                 JOIN title ON title.id = part.title_id
             WHERE media_file.media_path_id = ?1 AND media_file.path = ?2
                 AND json_extract(media_file.body, '$.gone_at') IS NOT NULL
                 AND json_extract(media_file.body, '$.replaced_by') IS NULL
                 AND json_extract(title.body, '$.removed_at') IS NULL",
        )?;
        let rows = statement.query_map((media_path_id.as_str(), path.as_str()), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, TitleId>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?;
        let found = rows.collect::<Result<Vec<_>, _>>()?;
        let mut revived = false;
        for (id, body, title_id, title_name) in &found {
            let file: MediaFile = decode("media_file", id, body)?;
            let set = if file.piece.is_some() { set } else { &[] };
            if holds_other(connection, media_path_id, &file.part_id, set, gone)? {
                continue;
            }
            let file = make_live(connection, file)?;
            revived = true;
            self.adopted.push(Adopted {
                path: path.clone(),
                media_file_id: file.id,
                title_id: title_id.clone(),
                title_name: title_name.clone(),
                part_id: file.part_id,
                title_created: false,
            });
        }
        if !found.is_empty() && !revived {
            let parts = found.iter().map(|(id, body, ..)| {
                decode::<MediaFile>("media_file", id, body).map(|file| file.part_id)
            });
            self.leave_extra(path.clone(), parts.collect::<Result<_, _>>()?);
        }
        Ok(!found.is_empty())
    }
}

/// [`adopt_kept`] over the Library as Config has it now.
pub fn adopt_kept_of(library_config: LibraryConfig) -> want::AdoptKeptOf {
    Arc::new(move |connection, title_id| {
        let Some(library) = library_config.library() else {
            return Ok(());
        };
        let guard = Guard::new(connection, library, &library_config)?;
        adopt_kept(connection, &guard, title_id)
    })
}

/// Gives a removed Title asked for again the files it left on disk, as a scan would find
/// them back: each gone row whose file [`guard::still_its_file`] is live again, its Part
/// `available` if it was `missing` or `skipped`. A path another live row holds is left
/// alone. Every live file of it leaves the unmatched list.
pub fn adopt_kept(
    connection: &Connection,
    guard: &Guard,
    title_id: &TitleId,
) -> Result<(), StoreError> {
    let gone = read(
        connection,
        "SELECT media_file.id, media_file.body FROM media_file
             JOIN part ON part.id = media_file.part_id
         WHERE part.title_id = ?1 AND json_extract(media_file.body, '$.gone_at') IS NOT NULL
             AND json_extract(media_file.body, '$.replaced_by') IS NULL
             AND NOT EXISTS (SELECT 1 FROM media_file AS live
                 WHERE live.media_path_id = media_file.media_path_id AND live.path = media_file.path
                     AND json_extract(live.body, '$.gone_at') IS NULL
                     AND json_extract(live.body, '$.replaced_by') IS NULL)",
        [title_id],
    )?;
    for file in gone {
        if !guard::still_its_file(connection, guard, &file, title_id)? {
            continue;
        }
        make_live(connection, file)?;
    }
    for file in live_of_title(connection, title_id)? {
        unmatched::settle(connection, &file.media_path_id, &file.path)?;
    }
    Ok(())
}

fn make_live(connection: &Connection, mut file: MediaFile) -> Result<MediaFile, StoreError> {
    file.gone_at = None;
    write(connection, &file)?;
    back_available(connection, &file.part_id)?;
    Ok(file)
}

/// A gone file's Part, now that a file is back: `skipped` since it went, or `missing` if
/// someone asked for it again. Any other state is a running Job's.
fn back_available(connection: &Connection, part_id: &PartId) -> Result<(), StoreError> {
    let state = want::part(connection, part_id)?.state;
    if matches!(state, PartState::Missing | PartState::Skipped) {
        want::hold_part(connection, part_id, Announced::Later)?;
    }
    Ok(())
}

/// The size each path's file was recorded at, live or gone, of Titles not removed: what
/// [`replace_in_place`] compares.
pub fn recorded_bytes(
    connection: &Connection,
    media_path_id: &MediaPathId,
) -> Result<HashMap<LibraryPath, u64>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT media_file.path, json_extract(media_file.body, '$.bytes')
         FROM media_file JOIN part ON part.id = media_file.part_id
             JOIN title ON title.id = part.title_id
         WHERE media_file.media_path_id = ?1
             AND json_extract(media_file.body, '$.replaced_by') IS NULL
             AND json_extract(title.body, '$.removed_at') IS NULL",
    )?;
    let rows = statement.query_map([media_path_id.as_str()], |row| {
        let bytes = u64::try_from(row.get::<_, i64>(1)?).unwrap_or_default();
        Ok((LibraryPath::new(row.get::<_, String>(0)?), bytes))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Records the file now at `path`, `bytes` long, as the new file it is: each row there of
/// another size, live or gone, of a Title not removed, gets a new id and is written as a
/// scan adopts a file, for the same Part. `named` is the quality the name gives; without
/// one the row keeps its quality but not its resolution. Returns each row as it was, with
/// the file now recorded.
///
/// A new id, not a second row: the table holds one row per path and Part, and a Job's
/// [`MediaFileId`]s must not take the new file for the old one. Built from the old row, not
/// through [`record`], because it keeps the row's Part, piece and path. Rows an earlier
/// upgrade retired still name the old id in `replaced_by`.
pub fn replace_in_place(
    connection: &Connection,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
    bytes: u64,
    named: Option<(Quality, Revision)>,
) -> Result<Vec<(MediaFile, Adopted)>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT media_file.id, media_file.body, part.title_id,
             json_extract(title.body, '$.name')
         FROM media_file JOIN part ON part.id = media_file.part_id
             JOIN title ON title.id = part.title_id
         WHERE media_file.media_path_id = ?1 AND media_file.path = ?2
             AND json_extract(media_file.body, '$.replaced_by') IS NULL
             AND json_extract(title.body, '$.removed_at') IS NULL",
    )?;
    let rows = statement.query_map((media_path_id.as_str(), path.as_str()), |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, TitleId>(2)?,
            row.get::<_, String>(3)?,
        ))
    })?;
    let mut replaced = Vec::new();
    for row in rows.collect::<Result<Vec<_>, _>>()? {
        let (id, body, title_id, title_name) = row;
        let mut old: MediaFile = decode("media_file", &id, &body)?;
        if old.bytes == bytes {
            continue;
        }
        old.date_from_read();
        let (quality, revision) = named.unwrap_or((
            Quality {
                resolution: None,
                ..old.quality
            },
            old.revision,
        ));
        let new = MediaFile {
            id: MediaFileId::generate(),
            bytes,
            quality,
            revision,
            unchecked: unchecked_on_disk(path),
            no_resolution: None,
            added_at: date::timestamp(date::now_seconds()),
            arrived_at: Some(old.arrived().to_owned()),
            arrival_kept: true,
            replaced_by: None,
            gone_at: None,
            header: Header::default(),
            tracks: None,
            headers_read: None,
            read_failed: false,
            judged_bytes: None,
            declared_bytes: None,
            not_found: false,
            // Another file: a person's word was about the one before.
            by_hand: false,
            release_name: None,
            indexer_id: None,
            info_hash: None,
            info_url: None,
            site_id: None,
            torrent_name: None,
            release_bytes: None,
            placed_before: PlacedBefore::of(&old),
            recognized: None,
            grabbed_at: None,
            category_language: None,
            added_dub: None,
            ..old.clone()
        };
        connection.execute(
            "UPDATE media_file SET id = ?1 WHERE id = ?2",
            (&new.id, &old.id),
        )?;
        write(connection, &new)?;
        if old.gone_at.is_some() {
            back_available(connection, &new.part_id)?;
        }
        let adopted = Adopted {
            path: path.clone(),
            media_file_id: new.id,
            title_id,
            title_name,
            part_id: new.part_id,
            title_created: false,
        };
        replaced.push((old, adopted));
    }
    Ok(replaced)
}

/// Live paths of the Media path's media files, one per file however many Parts it holds.
pub fn live_paths(
    connection: &Connection,
    media_path_id: &MediaPathId,
) -> Result<Vec<LibraryPath>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT DISTINCT path FROM media_file
         WHERE media_path_id = ?1 AND json_extract(body, '$.replaced_by') IS NULL
             AND json_extract(body, '$.gone_at') IS NULL
         ORDER BY path",
    )?;
    let rows = statement.query_map([media_path_id.as_str()], |row| {
        row.get::<_, String>(0).map(LibraryPath::new)
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// A live file and the Parts it holds, with what a rule on it found: [`Incomplete`] or
/// [`Longer`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JudgedFile<T> {
    pub title_id: TitleId,
    pub part_ids: Vec<PartId>,
    pub path: LibraryPath,
    pub why: T,
}

pub type IncompleteFile = JudgedFile<Incomplete>;
pub type LongerFile = JudgedFile<Longer>;

/// The Media path's live files that are [`Incomplete`]: by what their container said when
/// read, or by [`Incomplete::of_running`] against the minutes listed for every Part they
/// hold. A film in pieces runs as its pieces together.
pub fn incomplete(
    connection: &Connection,
    media_path_id: &MediaPathId,
) -> Result<Vec<IncompleteFile>, StoreError> {
    incomplete_among(connection, &live_in(connection, media_path_id)?)
}

/// The Media path's live films [`Longer`] than listed, by their stored running time, as
/// [`incomplete`] reads it.
pub fn longer(
    connection: &Connection,
    media_path_id: &MediaPathId,
) -> Result<Vec<LongerFile>, StoreError> {
    longer_among(connection, &live_in(connection, media_path_id)?)
}

/// [`longer`] over the live files holding any of `part_ids`, wherever they are.
pub fn longer_at(
    connection: &Connection,
    part_ids: &[PartId],
) -> Result<Vec<LongerFile>, StoreError> {
    let mut found = Vec::new();
    let mut paths = HashSet::new();
    for part_id in part_ids {
        for file in longer_among(connection, &at_paths_of(connection, part_id)?)? {
            if paths.insert(file.path.clone()) {
                found.push(file);
            }
        }
    }
    Ok(found)
}

fn live_in(
    connection: &Connection,
    media_path_id: &MediaPathId,
) -> Result<Vec<MediaFile>, StoreError> {
    read(
        connection,
        "SELECT id, body FROM media_file
         WHERE media_path_id = ?1 AND json_extract(body, '$.replaced_by') IS NULL
             AND json_extract(body, '$.gone_at') IS NULL
         ORDER BY path, part_id",
        [media_path_id.as_str()],
    )
}

/// Every live row at the Part's paths: a multi-episode file runs for all its Parts.
fn at_paths_of(connection: &Connection, part_id: &PartId) -> Result<Vec<MediaFile>, StoreError> {
    read(
        connection,
        // CROSS JOIN keeps the Part's few files outer: the other way round SQLite reads every
        // live file in the Library, once for each Part asked about.
        "SELECT DISTINCT f.id, f.body FROM media_file o CROSS JOIN media_file f
         WHERE o.part_id = ?1 AND o.media_path_id = f.media_path_id AND o.path = f.path
             AND json_extract(o.body, '$.replaced_by') IS NULL
             AND json_extract(o.body, '$.gone_at') IS NULL
             AND +json_extract(f.body, '$.replaced_by') IS NULL
             AND +json_extract(f.body, '$.gone_at') IS NULL
         ORDER BY f.path, f.part_id",
        [part_id.as_str()],
    )
}

/// Whether the Part's live file is [`Incomplete`] and [`Incomplete::holds_nothing`], by
/// [`incomplete`]'s rule, or a person asked to Replace it (Library Doctor): either way it is no
/// copy to better, so any Release that fits replaces it, Locked or not.
pub fn part_incomplete(connection: &Connection, part_id: &PartId) -> Result<bool, StoreError> {
    if crate::doctor::replace_asked_of_part(connection, part_id)? {
        return Ok(true);
    }
    Ok(
        incomplete_among(connection, &at_paths_of(connection, part_id)?)?
            .iter()
            .any(|file| file.why.holds_nothing() && file.part_ids.contains(part_id)),
    )
}

/// Whether the Part is held: it has a live file and none is [`Incomplete`]. An incomplete file
/// holds nothing, Locked or not.
pub fn holds_whole(connection: &Connection, part_id: &PartId) -> Result<bool, StoreError> {
    Ok(!live(connection, part_id)?.is_empty() && !part_incomplete(connection, part_id)?)
}

/// Each Title's kind and its Parts' listed minutes, as a page already read them.
pub type Listed = HashMap<TitleId, (Kind, HashMap<PartId, u32>)>;

/// [`incomplete`] and [`longer`] over `files`, as Library Doctor reads a page of Titles. A
/// Title in `listed` is not read again.
pub fn judged(
    connection: &Connection,
    files: &[&MediaFile],
    titles_of: &HashMap<PartId, TitleId>,
    listed: &Listed,
) -> Result<(Vec<IncompleteFile>, Vec<LongerFile>), StoreError> {
    let known = (titles_of, listed);
    Ok((
        judge_among(connection, files, known, incomplete_of)?,
        judge_among(connection, files, known, longer_of)?,
    ))
}

/// The Title of each file's Part, in one read: a Media path may hold thousands.
fn titles_of(
    connection: &Connection,
    files: &[MediaFile],
) -> Result<HashMap<PartId, TitleId>, StoreError> {
    let part_ids: Vec<&PartId> = files.iter().map(|file| &file.part_id).collect();
    let mut statement = connection
        .prepare("SELECT id, title_id FROM part WHERE id IN (SELECT value FROM json_each(?1))")?;
    let rows = statement.query_map([serde_json::to_string(&part_ids)?], |row| {
        Ok((row.get(0)?, row.get(1)?))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// [`incomplete`] over `files`, ordered by path.
fn incomplete_among(
    connection: &Connection,
    files: &[MediaFile],
) -> Result<Vec<IncompleteFile>, StoreError> {
    let known = (&titles_of(connection, files)?, &Listed::new());
    judge_among(
        connection,
        &files.iter().collect::<Vec<_>>(),
        known,
        incomplete_of,
    )
}

fn incomplete_of(first: &MediaFile, running: Option<(Kind, Duration, u32)>) -> Option<Incomplete> {
    match first.unchecked {
        Some(why) => Incomplete::of_held(why, first.bytes, first.declared_bytes),
        None => running
            .and_then(|(kind, seconds, minutes)| Incomplete::of_running(kind, seconds, minutes)),
    }
}

/// [`longer`] over `files`, ordered by path. An unread file runs for no known time.
fn longer_among(
    connection: &Connection,
    files: &[MediaFile],
) -> Result<Vec<LongerFile>, StoreError> {
    let known = (&titles_of(connection, files)?, &Listed::new());
    judge_among(
        connection,
        &files.iter().collect::<Vec<_>>(),
        known,
        longer_of,
    )
}

fn longer_of(_: &MediaFile, running: Option<(Kind, Duration, u32)>) -> Option<Longer> {
    running.and_then(|(kind, seconds, minutes)| Longer::of_running(kind, seconds, minutes))
}

/// Each path of `files` that `judge` finds something in. `judge` takes its first row and,
/// for a read file, its running time against the minutes listed
/// for every Part it holds, when both are known.
fn judge_among<T>(
    connection: &Connection,
    files: &[&MediaFile],
    (titles_of, known): (&HashMap<PartId, TitleId>, &Listed),
    judge: impl Fn(&MediaFile, Option<(Kind, Duration, u32)>) -> Option<T>,
) -> Result<Vec<JudgedFile<T>>, StoreError> {
    let mut by_path: BTreeMap<&LibraryPath, Vec<&MediaFile>> = BTreeMap::new();
    for file in files {
        by_path.entry(&file.path).or_default().push(file);
    }
    // None when a piece is unread.
    let mut pieces_seconds: BTreeMap<&PartId, Option<u32>> = BTreeMap::new();
    for file in files.iter().filter(|file| file.piece.is_some()) {
        let sum = pieces_seconds.entry(&file.part_id).or_insert(Some(0));
        *sum = sum
            .zip(file.header.running_seconds)
            .map(|(a, b)| a.saturating_add(b));
    }
    let mut listed_of: BTreeMap<TitleId, (Kind, HashMap<PartId, u32>)> = BTreeMap::new();
    let mut found = Vec::new();
    for (path, rows) in by_path {
        let Some(first) = rows.first() else {
            continue;
        };
        // The first piece runs for them all.
        if first.piece.is_some_and(|piece| piece > 1) && first.unchecked.is_none() {
            continue;
        }
        let title_id = (titles_of.get(&first.part_id).cloned())
            .ok_or_else(|| StoreError::NotFound(format!("part {}", first.part_id)))?;
        let running = match first.unchecked {
            Some(_) => None,
            None => {
                let seconds = match first.piece {
                    Some(_) => pieces_seconds.get(&first.part_id).copied().flatten(),
                    None => first.header.running_seconds,
                };
                let (kind, listed) = match listed_of.entry(title_id.clone()) {
                    Entry::Occupied(entry) => entry.into_mut(),
                    Entry::Vacant(entry) => entry.insert(match known.get(&title_id) {
                        Some(listed) => listed.clone(),
                        None => (
                            want::title(connection, &title_id)?.kind,
                            want::running_minutes(connection, &title_id)?,
                        ),
                    }),
                };
                // Listed for every Part, or the source does not say.
                let minutes = rows.iter().try_fold(0u32, |sum, row| {
                    listed.get(&row.part_id).map(|m| sum.saturating_add(*m))
                });
                seconds.zip(minutes).map(|(seconds, minutes)| {
                    (*kind, Duration::from_secs(u64::from(seconds)), minutes)
                })
            }
        };
        if let Some(why) = judge(first, running) {
            found.push(JudgedFile {
                title_id,
                part_ids: rows.iter().map(|row| row.part_id.clone()).collect(),
                path: path.clone(),
                why,
            });
        }
    }
    Ok(found)
}

/// Each path and Part of a row, live or not, ever in the Media path: [`ever_at`] for every
/// path in one read.
pub fn ever_held(
    connection: &Connection,
    media_path_id: &MediaPathId,
) -> Result<HashSet<(String, PartId)>, StoreError> {
    let mut statement =
        connection.prepare("SELECT path, part_id FROM media_file WHERE media_path_id = ?1")?;
    let rows = statement.query_map([media_path_id.as_str()], |row| {
        Ok((row.get(0)?, row.get(1)?))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Whether a row of any of `part_ids`, live or not, was ever at `path` in the Media path.
pub fn ever_at(
    connection: &Connection,
    media_path_id: &MediaPathId,
    path: &str,
    part_ids: &[PartId],
) -> Result<bool, StoreError> {
    let part_ids = serde_json::to_string(part_ids)?;
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM media_file WHERE media_path_id = ?1 AND path = ?2
             AND part_id IN (SELECT value FROM json_each(?3)))",
        (media_path_id.as_str(), path, part_ids),
        |row| row.get(0),
    )?)
}

/// The live rows at `path`, one per Part the file holds.
pub fn live_at(
    connection: &Connection,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
) -> Result<Vec<PartId>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT part_id FROM media_file
         WHERE media_path_id = ?1 AND path = ?2 AND json_extract(body, '$.replaced_by') IS NULL
             AND json_extract(body, '$.gone_at') IS NULL",
    )?;
    let rows = statement.query_map((media_path_id.as_str(), path.as_str()), |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The Titles, not removed, whose live rows hold the file at `path`.
pub fn titles_at(
    connection: &Connection,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
) -> Result<Vec<TitleId>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT DISTINCT part.title_id FROM media_file JOIN part ON part.id = media_file.part_id
             JOIN title ON title.id = part.title_id
         WHERE media_file.media_path_id = ?1 AND media_file.path = ?2
             AND json_extract(media_file.body, '$.replaced_by') IS NULL
             AND json_extract(media_file.body, '$.gone_at') IS NULL
             AND json_extract(title.body, '$.removed_at') IS NULL
         ORDER BY part.title_id",
    )?;
    let rows = statement.query_map((media_path_id.as_str(), path.as_str()), |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The Titles whose live rows hold the file at `path`, removed ones included.
pub fn holding_titles_at(
    connection: &Connection,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
) -> Result<Vec<TitleId>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT DISTINCT part.title_id FROM media_file JOIN part ON part.id = media_file.part_id
         WHERE media_file.media_path_id = ?1 AND media_file.path = ?2
             AND json_extract(media_file.body, '$.replaced_by') IS NULL
             AND json_extract(media_file.body, '$.gone_at') IS NULL
         ORDER BY part.title_id",
    )?;
    let rows = statement.query_map((media_path_id.as_str(), path.as_str()), |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Whether a person said which film or episode the live file at `path` is.
pub fn by_hand(
    connection: &Connection,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM media_file
             WHERE media_path_id = ?1 AND path = ?2 AND json_extract(body, '$.by_hand')
                 AND json_extract(body, '$.replaced_by') IS NULL
                 AND json_extract(body, '$.gone_at') IS NULL)",
        (media_path_id.as_str(), path.as_str()),
        |row| row.get(0),
    )?)
}

/// Moves the live rows of the file at `path` onto `part_ids`, one row per Part, and marks
/// each of those Parts `available`. A row is reused where it can be, a missing one copied, a
/// spare one deleted. Returns the Parts the file left; their states are the caller's.
pub fn relink(
    connection: &Connection,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
    part_ids: &[PartId],
) -> Result<Vec<PartId>, StoreError> {
    let rows = live_rows_at(connection, media_path_id, path)?;
    let Some(model) = rows.first().cloned() else {
        return Ok(Vec::new());
    };
    let held: Vec<PartId> = rows.iter().map(|row| row.part_id.clone()).collect();
    let mut spare: Vec<MediaFile> = rows
        .into_iter()
        .filter(|row| !part_ids.contains(&row.part_id))
        .collect();
    let mut left: Vec<PartId> = spare.iter().map(|row| row.part_id.clone()).collect();
    for part_id in part_ids {
        want::hold_part(connection, part_id, Announced::Before)?;
        if held.contains(part_id) {
            continue;
        }
        match spare.pop() {
            Some(mut row) => {
                clear_retired(connection, media_path_id, path, part_id)?;
                row.part_id = part_id.clone();
                connection.execute(
                    "UPDATE media_file SET part_id = ?2, body = ?3 WHERE id = ?1",
                    (&row.id, part_id, encode(&row)?),
                )?;
            }
            None => {
                copy_to(connection, &model, part_id)?;
            }
        }
    }
    for row in spare {
        connection.execute("DELETE FROM media_file WHERE id = ?1", [&row.id])?;
    }
    left.sort();
    left.dedup();
    Ok(left)
}

/// The live rows of the file at `path`, oldest id first.
pub fn live_rows_at(
    connection: &Connection,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
) -> Result<Vec<MediaFile>, StoreError> {
    read(
        connection,
        "SELECT id, body FROM media_file
         WHERE media_path_id = ?1 AND path = ?2 AND json_extract(body, '$.replaced_by') IS NULL
             AND json_extract(body, '$.gone_at') IS NULL
         ORDER BY id",
        (media_path_id.as_str(), path.as_str()),
    )
}

/// A copy of the live row `model` for `part_id`: the same file, held by one more Part.
fn copy_to(
    connection: &Connection,
    model: &MediaFile,
    part_id: &PartId,
) -> Result<MediaFileId, StoreError> {
    clear_retired(connection, &model.media_path_id, &model.path, part_id)?;
    let id = MediaFileId::generate();
    write(
        connection,
        &MediaFile {
            id: id.clone(),
            part_id: part_id.clone(),
            ..model.clone()
        },
    )?;
    Ok(id)
}

/// Deletes the Part's gone or replaced rows at `path`: they would break the path's
/// uniqueness for the Part's new live row.
fn clear_retired(
    connection: &Connection,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
    part_id: &PartId,
) -> Result<(), StoreError> {
    connection.execute(
        "DELETE FROM media_file WHERE media_path_id = ?1 AND path = ?2 AND part_id = ?3",
        (media_path_id.as_str(), path.as_str(), part_id),
    )?;
    Ok(())
}

/// Every path the Media path has a row for, gone ones too. A path only replaced rows hold
/// is not known: the upgrade deleted that file, so one found there is new.
pub fn known_paths(
    connection: &Connection,
    media_path_id: &MediaPathId,
) -> Result<HashSet<LibraryPath>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT DISTINCT path FROM media_file
         WHERE media_path_id = ?1 AND json_extract(body, '$.replaced_by') IS NULL",
    )?;
    let rows = statement.query_map([media_path_id.as_str()], |row| {
        row.get::<_, String>(0).map(LibraryPath::new)
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The Media path's paths that only replaced rows hold.
pub fn replaced_paths(
    connection: &Connection,
    media_path_id: &MediaPathId,
) -> Result<HashSet<LibraryPath>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT DISTINCT path FROM media_file
         WHERE media_path_id = ?1 AND json_extract(body, '$.replaced_by') IS NOT NULL
         EXCEPT SELECT path FROM media_file
         WHERE media_path_id = ?1 AND json_extract(body, '$.replaced_by') IS NULL",
    )?;
    let rows = statement.query_map([media_path_id.as_str()], |row| {
        row.get::<_, String>(0).map(LibraryPath::new)
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// A file's modified time, in nanoseconds since the Unix epoch.
pub fn modified(metadata: &std::fs::Metadata) -> Option<u64> {
    let since = metadata.modified().ok()?;
    let since = since.duration_since(std::time::UNIX_EPOCH).ok()?;
    u64::try_from(since.as_nanos()).ok()
}

/// Live paths of the Media path whose headers a scan reads: never read by this [`READER`],
/// read before `color_stated` was stored, or changed since their read by their time in
/// `modified` (a new size is a new file). A failed read leaves a file unread. A container
/// Bowerbird does not read is left out.
pub fn to_read(
    connection: &Connection,
    media_path_id: &MediaPathId,
    modified: &HashMap<LibraryPath, u64>,
) -> Result<HashSet<LibraryPath>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT path, json_extract(body, '$.headers_read.version'),
             json_extract(body, '$.headers_read.modified'),
             json_extract(body, '$.headers_read.color_stated') IS NOT NULL
         FROM media_file
         WHERE media_path_id = ?1 AND json_extract(body, '$.replaced_by') IS NULL
             AND json_extract(body, '$.gone_at') IS NULL",
    )?;
    let rows = statement.query_map([media_path_id.as_str()], |row| {
        Ok((
            LibraryPath::new(row.get::<_, String>(0)?),
            row.get::<_, Option<String>>(1)?,
            row.get::<_, Option<i64>>(2)?,
            row.get::<_, bool>(3)?,
        ))
    })?;
    let mut to_read = HashSet::new();
    for row in rows {
        let (path, version, was, color) = row?;
        let read = version.as_deref() == Some(READER)
            && color
            && was.and_then(|was| u64::try_from(was).ok()) == modified.get(&path).copied();
        if !read && unchecked_on_disk(&path).is_none() {
            to_read.insert(path);
        }
    }
    Ok(to_read)
}

/// Live paths of the Media path whose files have no [`MediaFile::arrived_at`] though Bowerbird
/// placed none of them: an older build recorded them.
pub fn undated(
    connection: &Connection,
    media_path_id: &MediaPathId,
) -> Result<HashSet<LibraryPath>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT DISTINCT path FROM media_file
         WHERE media_path_id = ?1 AND json_extract(body, '$.replaced_by') IS NULL
             AND json_extract(body, '$.gone_at') IS NULL
             AND json_extract(body, '$.arrived_at') IS NULL
             AND json_extract(body, '$.release_name') IS NULL",
    )?;
    let rows = statement.query_map([media_path_id.as_str()], |row| {
        row.get::<_, String>(0).map(LibraryPath::new)
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Dates the adopted files at each path by its `modified` time.
pub fn date_all(
    connection: &Connection,
    media_path_id: &MediaPathId,
    modified: &[(LibraryPath, u64)],
) -> Result<(), StoreError> {
    for (path, modified) in modified {
        for mut file in live_rows_at(connection, media_path_id, path)? {
            file.date_by(Some(*modified));
            write(connection, &file)?;
        }
    }
    Ok(())
}

/// Dates the adopted file at `path` by when Radarr or Sonarr took it in, `at` in Unix seconds,
/// over its time on disk. One that took another file's place keeps that one's arrival.
pub fn date_by_source(
    connection: &Connection,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
    at: i64,
) -> Result<(), StoreError> {
    let at = date::timestamp(at);
    for mut file in live_rows_at(connection, media_path_id, path)? {
        // A date after it was recorded here is of another file, which no scan has found yet.
        if file.release_name.is_some()
            || file.arrival_kept
            || at > file.added_at
            || file.arrived() == at
        {
            continue;
        }
        file.arrived_at = Some(at.clone());
        write(connection, &file)?;
    }
    Ok(())
}

/// Gives the adopted file at `path` what `stated`, Radarr's or Sonarr's word, says and it does
/// not. One a Job placed goes by its own Release.
pub fn fill_stated(
    connection: &Connection,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
    stated: &Quality,
) -> Result<(), StoreError> {
    if *stated == Quality::default() {
        return Ok(());
    }
    for mut file in live_rows_at(connection, media_path_id, path)? {
        let before = file.quality;
        if file.release_name.is_some() {
            continue;
        }
        file.quality.fill_same_source(stated);
        if file.quality == before {
            continue;
        }
        file.resolution_filled();
        write(connection, &file)?;
    }
    Ok(())
}

/// Gives the adopted file at `path` the Release Radarr or Sonarr grabbed it as, `at` in Unix
/// seconds. One recognized already keeps its Release, and gains the Tracker it lacks.
pub fn fill_grabbed(
    connection: &Connection,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
    release_name: &str,
    indexer_id: Option<&IndexerId>,
    at: i64,
) -> Result<(), StoreError> {
    for mut file in live_rows_at(connection, media_path_id, path)? {
        if file.release_name.is_some() {
            continue;
        }
        match &mut file.recognized {
            Some(known) => {
                let same = known.release_name.eq_ignore_ascii_case(release_name);
                if !same || known.indexer_id.is_some() || indexer_id.is_none() {
                    continue;
                }
                known.indexer_id = indexer_id.cloned();
            }
            None => {
                file.recognized = Some(Recognized {
                    by: None,
                    release_name: release_name.to_owned(),
                    indexer_id: indexer_id.cloned(),
                    site_id: None,
                    info_hash: None,
                    info_url: None,
                    category_language: None,
                    added_dub: None,
                });
                file.grabbed_at = Some(date::timestamp(at));
            }
        }
        write(connection, &file)?;
    }
    Ok(())
}

/// Gives the live files at `path` what a read of their headers found, the
/// file then `modified`. A read that works gives what the headers say: Header, and HDR over
/// the name's except on a file a Job placed (BEHAVIORS 8.1); a cut-short or empty file is
/// recorded as such, a cut-short one with the HDR its headers state. A read that fails
/// leaves the files unread. A second failure in a row records why, `cannot_open` or
/// `unreadable`.
pub fn fill_read(
    connection: &Connection,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
    found: &Result<Option<Container>, ReadFailure>,
    modified: Option<u64>,
) -> Result<(), StoreError> {
    for mut file in read(
        connection,
        "SELECT id, body FROM media_file
         WHERE media_path_id = ?1 AND path = ?2 AND json_extract(body, '$.replaced_by') IS NULL
             AND json_extract(body, '$.gone_at') IS NULL",
        (media_path_id.as_str(), path.as_str()),
    )? {
        let before = file.clone();
        take_read(&mut file, found, modified);
        file.date_by(modified);
        if file != before {
            write(connection, &file)?;
        }
    }
    Ok(())
}

/// Marks the files at `paths` gone and returns each Part they held, with its path. Part
/// states are the caller's: a scan warns, a removal skips.
pub fn mark_gone(
    connection: &Connection,
    media_path_id: &MediaPathId,
    paths: &[LibraryPath],
) -> Result<Vec<(PartId, LibraryPath)>, StoreError> {
    let now = date::timestamp(date::now_seconds());
    let mut lost = Vec::new();
    for path in paths {
        for mut file in read(
            connection,
            "SELECT id, body FROM media_file
             WHERE media_path_id = ?1 AND path = ?2 AND json_extract(body, '$.replaced_by') IS NULL
                 AND json_extract(body, '$.gone_at') IS NULL",
            (media_path_id.as_str(), path.as_str()),
        )? {
            file.gone_at = Some(now.clone());
            write(connection, &file)?;
            lost.push((file.part_id, path.clone()));
        }
    }
    Ok(lost)
}

/// The rows a moved file may be: not replaced, of a Title not removed, and if gone, of a
/// Part with no live file since. A gone row whose Part holds another file stays gone:
/// bringing it back would give the Part two.
pub(crate) fn followable(
    connection: &Connection,
    media_path_id: &MediaPathId,
) -> Result<Vec<MediaFile>, StoreError> {
    read(
        connection,
        "SELECT media_file.id, media_file.body
         FROM media_file JOIN part ON part.id = media_file.part_id
             JOIN title ON title.id = part.title_id
         WHERE media_file.media_path_id = ?1
             AND json_extract(media_file.body, '$.replaced_by') IS NULL
             AND json_extract(title.body, '$.removed_at') IS NULL
             AND (json_extract(media_file.body, '$.gone_at') IS NULL
                 OR NOT EXISTS (SELECT 1 FROM media_file AS held
                     WHERE held.part_id = media_file.part_id
                         AND json_extract(held.body, '$.replaced_by') IS NULL
                         AND json_extract(held.body, '$.gone_at') IS NULL))
         ORDER BY media_file.path, media_file.id",
        [media_path_id.as_str()],
    )
}

/// Moves the rows `ids` of the file at `from` to `to`, bringing gone ones back: the same
/// rows, so the Part, quality, revision, judged size and header stay. A gone row's Part
/// that is `skipped` or `missing` is `available` again. `false`, changing nothing, when
/// a row is no longer at `from` or was replaced, or `to` has a row not replaced.
pub(crate) fn follow(
    connection: &Connection,
    ids: &[MediaFileId],
    (from_media_path, from): (&MediaPathId, &LibraryPath),
    (to_media_path, to): (&MediaPathId, &LibraryPath),
) -> Result<bool, StoreError> {
    if is_known(connection, to_media_path, to)? {
        return Ok(false);
    }
    let rows = of_ids(connection, ids)?;
    let unchanged = rows.len() == ids.len()
        && rows.iter().all(|row| {
            &row.media_path_id == from_media_path && &row.path == from && row.replaced_by.is_none()
        });
    if !unchanged {
        return Ok(false);
    }
    for mut row in rows {
        if row.gone_at.take().is_some() {
            back_available(connection, &row.part_id)?;
        }
        make_room(connection, to_media_path, to, &row.part_id)?;
        row.media_path_id = to_media_path.clone();
        row.path = to.clone();
        row.not_found = false;
        write(connection, &row)?;
    }
    Ok(true)
}

/// Moves every row of Media path `from` to `to`, at the same path, keeping each row's id. A
/// row `to` already has for that path and Part stays. Returns how many moved.
pub(crate) fn move_media_path(
    connection: &Connection,
    from: &MediaPathId,
    to: &MediaPathId,
) -> Result<usize, StoreError> {
    let mut moved = 0;
    for mut row in read(
        connection,
        "SELECT id, body FROM media_file AS old WHERE media_path_id = ?1
             AND NOT EXISTS (SELECT 1 FROM media_file WHERE media_path_id = ?2
                 AND path = old.path AND part_id = old.part_id)",
        (from.as_str(), to.as_str()),
    )? {
        row.media_path_id = to.clone();
        write(connection, &row)?;
        moved += 1;
    }
    Ok(moved)
}

/// Marks the Media path's live files at `missing` not found, and clears the mark from every
/// other file there.
pub(crate) fn set_not_found(
    connection: &Connection,
    media_path_id: &MediaPathId,
    missing: &HashSet<LibraryPath>,
) -> Result<(), StoreError> {
    let paths =
        serde_json::to_string(&missing.iter().map(LibraryPath::as_str).collect::<Vec<_>>())?;
    for mut file in read(
        connection,
        "SELECT id, body FROM media_file
         WHERE media_path_id = ?1 AND (json_extract(body, '$.not_found') = 1
             OR path IN (SELECT value FROM json_each(?2)))",
        (media_path_id.as_str(), &paths),
    )? {
        let live = file.replaced_by.is_none() && file.gone_at.is_none();
        let not_found = live && missing.contains(&file.path);
        if file.not_found != not_found {
            file.not_found = not_found;
            write(connection, &file)?;
        }
    }
    Ok(())
}

/// A removed Title's file: kept on disk when it was removed, or back since. No Title in the
/// Library holds it, so a scan lists it under `removed` (BEHAVIORS.md 8.27); its rows stay
/// for asking again to take it back.
fn of_removed(
    connection: &Connection,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM media_file JOIN part ON part.id = media_file.part_id
                 JOIN title ON title.id = part.title_id
             WHERE media_file.media_path_id = ?1 AND media_file.path = ?2
                 AND (json_extract(media_file.body, '$.gone_at') IS NOT NULL
                     OR json_extract(media_file.body, '$.replaced_by') IS NULL)
                 AND json_extract(title.body, '$.removed_at') IS NOT NULL)
         AND NOT EXISTS (SELECT 1 FROM media_file JOIN part ON part.id = media_file.part_id
                 JOIN title ON title.id = part.title_id
             WHERE media_file.media_path_id = ?1 AND media_file.path = ?2
                 AND json_extract(media_file.body, '$.gone_at') IS NULL
                 AND json_extract(media_file.body, '$.replaced_by') IS NULL
                 AND json_extract(title.body, '$.removed_at') IS NULL)",
        (media_path_id.as_str(), path.as_str()),
        |row| row.get(0),
    )?)
}

/// The removed Title whose kept file is at `path`, the last removed first; rows as
/// [`of_removed`] takes them, so a file the Title had replaced names none.
pub(crate) fn removed_title_at(
    connection: &Connection,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
) -> Result<Option<TitleId>, StoreError> {
    Ok(connection
        .query_row(
            "SELECT title.id FROM media_file JOIN part ON part.id = media_file.part_id
                 JOIN title ON title.id = part.title_id
             WHERE media_file.media_path_id = ?1 AND media_file.path = ?2
                 AND (json_extract(media_file.body, '$.gone_at') IS NOT NULL
                     OR json_extract(media_file.body, '$.replaced_by') IS NULL)
                 AND json_extract(title.body, '$.removed_at') IS NOT NULL
             ORDER BY json_extract(title.body, '$.removed_at') DESC LIMIT 1",
            (media_path_id.as_str(), path.as_str()),
            |row| row.get::<_, TitleId>(0),
        )
        .optional()?)
}

/// Whether the Media path has a row at the path that is not replaced, a gone one too.
pub fn is_known(
    connection: &Connection,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
) -> Result<bool, StoreError> {
    // The unary `+` keeps the planner off `media_file_live_media_path`, which it would walk
    // over every live file; the UNIQUE key finds the path's rows.
    let mut statement = connection.prepare(
        "SELECT 1 FROM media_file WHERE media_path_id = ?1 AND path = ?2
             AND +json_extract(body, '$.replaced_by') IS NULL",
    )?;
    Ok(statement.exists((media_path_id.as_str(), path.as_str()))?)
}

/// Deletes the Part's replaced row at `path`, for a file recorded there now: the table holds
/// one row per path and Part. The upgrading Job keeps the replaced file as it was.
fn make_room(
    connection: &Connection,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
    part_id: &PartId,
) -> Result<(), StoreError> {
    connection.execute(
        "DELETE FROM media_file WHERE media_path_id = ?1 AND path = ?2 AND part_id = ?3
             AND json_extract(body, '$.replaced_by') IS NOT NULL",
        (media_path_id.as_str(), path.as_str(), part_id),
    )?;
    Ok(())
}

/// A file just put in a Library.
#[derive(Debug, Clone)]
pub struct NewMediaFile {
    pub part_id: PartId,
    pub media_path_id: MediaPathId,
    pub path: LibraryPath,
    pub bytes: u64,
    pub quality: Quality,
    /// Its picture's, or why that is not known: `quality`'s then stands, or none. No default, so
    /// nothing records a file without reading it.
    pub resolution: Result<Resolution, Unchecked>,
    pub revision: Revision,
    /// Why Bowerbird did not read its container: one it does not read, or a scan could not
    /// read this file. A placed one had only its size held to the Profile's Levels; an
    /// adopted one, like every adopted file, was not checked.
    pub unchecked: Option<Unchecked>,
    /// See [`MediaFile::judged_bytes`]; none for an adopted file.
    pub judged_bytes: Option<u64>,
    pub header: Header,
    /// See [`MediaFile::tracks`].
    pub tracks: Option<Tracks>,
    /// See [`MediaFile::piece`].
    pub piece: Option<u32>,
}

impl NewMediaFile {
    /// A file on disk taken in as it is: its quality from its name, its picture from `read`.
    pub fn on_disk(
        part_id: PartId,
        media_path_id: MediaPathId,
        path: LibraryPath,
        bytes: u64,
        parsed: &ParsedRelease,
        read: &Result<Option<Container>, ReadFailure>,
    ) -> Self {
        Self {
            part_id,
            media_path_id,
            bytes,
            quality: parsed.quality,
            resolution: resolution_read(read),
            revision: parsed.revision,
            unchecked: unchecked_on_disk(&path),
            path,
            judged_bytes: None,
            header: Header::default(),
            tracks: None,
            piece: None,
        }
    }
}

#[cfg(any(test, feature = "testing"))]
impl NewMediaFile {
    /// For tests. Unread: default quality and revision, no header, tracks or piece; a struct
    /// update fills the rest.
    pub fn new(part_id: PartId, media_path_id: MediaPathId, path: LibraryPath, bytes: u64) -> Self {
        Self {
            part_id,
            media_path_id,
            path,
            bytes,
            quality: Quality::default(),
            resolution: Err(Unchecked::Unreadable),
            revision: Revision::default(),
            unchecked: None,
            judged_bytes: None,
            header: Header::default(),
            tracks: None,
            piece: None,
        }
    }
}

/// What a media file's container headers say, as `verify` or a scan read them. Each is absent
/// when unread or unsaid; a scan fills a file that has none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Header {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running_seconds: Option<u32>,
    /// The first video track's picture size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
}

impl Header {
    /// Its picture's, or why it has none, given why the file was not read.
    pub fn resolution(self, unread: Option<Unchecked>) -> Result<Resolution, Unchecked> {
        match (unread, self.width, self.height) {
            (None, Some(width), Some(height)) => Ok(Picture { width, height }.resolution()),
            (why, ..) => Err(why.unwrap_or(Unchecked::Unreadable)),
        }
    }
}

impl From<&Container> for Header {
    fn from(container: &Container) -> Self {
        Self {
            running_seconds: container
                .duration
                .map(|duration| u32::try_from(duration.as_secs()).unwrap_or(u32::MAX)),
            width: container.picture.map(|picture| picture.width),
            height: container.picture.map(|picture| picture.height),
        }
    }
}

/// The resolution a scan gave a file it read: its picture's, else its name's.
fn scanned_resolution(quality: &Quality) -> Result<Resolution, Unchecked> {
    quality.resolution.ok_or(Unchecked::Unreadable)
}

impl MediaFile {
    /// The one way a held file's resolution is set: what its picture has, or why that is not
    /// known. One it has already then stands.
    fn set_resolution(&mut self, read: Result<Resolution, Unchecked>) {
        let resolution = &mut self.quality.resolution;
        *resolution = read.ok().or(*resolution);
        self.no_resolution = read.err().filter(|_| resolution.is_none());
    }

    /// After [`Quality::fill`]: a resolution it gave needs no reason for having none.
    fn resolution_filled(&mut self) {
        if self.quality.resolution.is_some() {
            self.no_resolution = None;
        }
    }
}

/// A media file: one file in the library, for one part it holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MediaFile {
    pub id: MediaFileId,
    pub part_id: PartId,
    pub media_path_id: MediaPathId,
    pub path: LibraryPath,
    pub bytes: u64,
    pub quality: Quality,
    pub revision: Revision,
    /// Why Bowerbird did not read its container: one it does not read, or a scan could not
    /// read this file. A placed one had only its size held to the profile's levels; an
    /// adopted one, like every adopted file, was not checked.
    pub unchecked: Option<Unchecked>,
    /// Why `quality` has no resolution; none when it has one, or in a record made before this
    /// was kept, until the next scan. [`Self::set_resolution`] writes both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub no_resolution: Option<Unchecked>,
    /// RFC 3339, UTC: when it arrived; an upgrade has the time of the file it replaced.
    // That is what `title_read` serves ([`Self::arrived`]). In the store it is when the file was
    // recorded, or last recorded again at its path.
    pub added_at: String,
    /// RFC 3339, UTC: when its film or episode arrived, where that is not `added_at`: an adopted
    /// file's time on disk, or when Radarr or Sonarr took it in. A file that takes another's place
    /// keeps that one's. Stored, not served.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub arrived_at: Option<String>,
    /// `arrived_at` is of the file whose place it took.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schemars(skip)]
    pub arrival_kept: bool,
    /// The file an upgrade put in its place; its own is gone from the library. Left out of
    /// the schema: only `job_list`'s `replaced` serves a replaced file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub replaced_by: Option<MediaFileId>,
    /// RFC 3339, UTC: when a scan found it missing from disk. Stored, not served.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub gone_at: Option<String>,
    /// 1, 2, ... for a film stored in several files (cd1, cd2): together they are its file.
    pub piece: Option<u32>,
    #[serde(flatten)]
    pub header: Header,
    /// What its headers state of each track, as the last read of them that worked found;
    /// none until a build that reads tracks read them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracks: Option<Tracks>,
    /// Its headers' last read, unless that read failed. A scan reads them again only when
    /// this build has not or the file changed since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub headers_read: Option<HeadersRead>,
    /// The last read of its headers failed; a second in a row records why.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schemars(skip)]
    pub read_failed: bool,
    /// What a level measures a file a job placed by: its share, by running time, of the
    /// size its release was judged at, so a sample left out of the library does not move it
    /// out of the level that took it. None: its own `bytes`, as for an adopted file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub judged_bytes: Option<u64>,
    /// For a `cut_short` file: the size its container says the whole file is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declared_bytes: Option<u64>,
    /// A refused scan found it missing from its path, and no scan has since found it moved
    /// or marked it gone. No warning, search or part state reads it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not_found: bool,
    /// A person said which film or episode it is (`library_adopt`), so an import leaves it
    /// where they put it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schemars(skip)]
    pub by_hand: bool,
    /// The release a job placed it from; none for an adopted file or one placed before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_name: Option<String>,
    /// The tracker of that release: an upgrade ranks it as a release is ranked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indexer_id: Option<IndexerId>,
    /// That release's info hash; none when neither the tracker nor the client stated it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub info_hash: Option<InfoHash>,
    /// The tracker's page for that release, never its download link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub info_url: Option<String>,
    /// The tracker's own id for that torrent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site_id: Option<String>,
    /// The name inside the torrent file, where it is not `release_name`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub torrent_name: Option<String>,
    /// The size its tracker listed for the whole release.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub release_bytes: Option<u64>,
    /// The release a job placed the file from that was at this path before a scan found another
    /// size there. None for a file that never changed, and for one that changed before this was
    /// kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub placed_before: Option<PlacedBefore>,
    /// The release a file with no `release_name` was recognized as.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recognized: Option<Recognized>,
    /// RFC 3339, UTC: when its job, or Radarr or Sonarr, sent its release to the download client.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grabbed_at: Option<String>,
    /// That release's `category_language`: a bare-named dub stays a dub once placed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub category_language: Option<Language>,
    /// That release's `added_dub`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub added_dub: Option<Language>,
}

text_enum! {
    /// What told that a file is a release's.
    pub enum RecognizedBy ("evidence") {
        /// The Release is one video, exactly as long as the file.
        Size = "size",
        /// The torrent's file list holds a video exactly as long as the file.
        FileList = "file_list",
    }
}

/// What tells a release again, of a file a job placed ([`MediaFile::placed_before`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PlacedBefore {
    pub release_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indexer_id: Option<IndexerId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub info_hash: Option<InfoHash>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_bytes: Option<u64>,
}

impl PlacedBefore {
    /// `file`'s own Release, else the one it kept of the file before it.
    fn of(file: &MediaFile) -> Option<Self> {
        let Some(release_name) = file.release_name.clone() else {
            return file.placed_before.clone();
        };
        Some(Self {
            release_name,
            indexer_id: file.indexer_id.clone(),
            site_id: file.site_id.clone(),
            info_hash: file.info_hash.clone(),
            release_bytes: file.release_bytes,
        })
    }
}

/// The release an adopted file is taken to be: never what a job recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Recognized {
    /// None when it was not inferred: Radarr or Sonarr grabbed the file as this release.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<RecognizedBy>,
    /// As its tracker listed it.
    pub release_name: String,
    /// None when Radarr or Sonarr grabbed it from a tracker that is not here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indexer_id: Option<IndexerId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub info_hash: Option<InfoHash>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub info_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub category_language: Option<Language>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub added_dub: Option<Language>,
}

/// Records `release`, told `by` and whose name states `named`, as what the Parts' adopted files are. A file
/// that already has a Release keeps it. A fact the file does not have is taken from the name.
pub fn recognize(
    connection: &Connection,
    part_ids: &[PartId],
    release: &Release,
    named: &Quality,
    by: RecognizedBy,
) -> Result<(), StoreError> {
    for part_id in part_ids {
        for mut file in live(connection, part_id)? {
            if file.release_name.is_some() || file.recognized.is_some() {
                continue;
            }
            file.quality.fill(named);
            file.resolution_filled();
            file.recognized = Some(Recognized {
                by: Some(by),
                release_name: release.name.clone(),
                indexer_id: Some(release.indexer_id.clone()),
                site_id: release.site_id.clone(),
                info_hash: release.info_hash.clone(),
                info_url: release.info_url.clone(),
                category_language: release.category_language,
                added_dub: release.added_dub,
            });
            write(connection, &file)?;
        }
    }
    Ok(())
}

impl MediaFile {
    /// When its film or episode arrived, as Recently added sorts it (`want::added_at`).
    pub fn arrived(&self) -> &str {
        self.arrived_at.as_deref().unwrap_or(&self.added_at)
    }

    /// Dates an adopted file with no date yet by its `modified` time, never after it was recorded.
    fn date_by(&mut self, modified: Option<u64>) {
        if self.arrived_at.is_some() || self.release_name.is_some() {
            return;
        }
        let Some(seconds) = modified.and_then(|at| i64::try_from(at / 1_000_000_000).ok()) else {
            return;
        };
        self.arrived_at = Some(date::timestamp(seconds).min(self.added_at.clone()));
    }

    /// [`Self::date_by`] the time the last read of its headers found.
    fn date_from_read(&mut self) {
        self.date_by(self.headers_read.as_ref().and_then(|read| read.modified));
    }

    /// The Release it came from: the one a Job placed, else the one it was recognized as.
    pub fn from_release(&self) -> Option<&str> {
        (self.release_name.as_deref()).or_else(|| Some(&self.recognized.as_ref()?.release_name))
    }

    /// The Tracker of [`MediaFile::from_release`].
    pub fn from_tracker(&self) -> Option<&IndexerId> {
        (self.indexer_id.as_ref()).or_else(|| self.recognized.as_ref()?.indexer_id.as_ref())
    }

    /// No HDR recorded, and no read of its headers that worked stated a color fact: that it
    /// has none is not known. A placed file Verify read holds its Release's HDR as Verify
    /// measured it.
    pub fn hdr_unread(&self) -> bool {
        self.quality.hdr.is_none()
            && !(self.headers_read.as_ref()).is_some_and(|read| read.color_stated == Some(true))
            && !self.verified()
    }

    /// A Job placed it and Verify read its headers: a disc image or a container Bowerbird
    /// does not read was placed on its size alone.
    fn verified(&self) -> bool {
        self.release_name.is_some() && self.unchecked.is_none()
    }
}

/// An adopted file is never verified; this records only whether its container is one
/// Bowerbird reads.
pub(crate) fn unchecked_on_disk(path: &LibraryPath) -> Option<Unchecked> {
    unchecked(Path::new(path.as_str()))
}

/// The Part's row already at the path is taken over: the Placement replaced its file. A
/// replaced row there gives way to a new id instead. A multi-episode file is recorded once
/// for each Part it holds.
pub fn record(connection: &Connection, file: &NewMediaFile) -> Result<MediaFileId, StoreError> {
    record_with(connection, file, false, None)
}

/// Where a Job's placed file came from.
#[derive(Debug, Clone, Copy)]
pub struct Origin<'a> {
    pub release: &'a Release,
    /// The client's id for the Download: a torrent client's is its info hash, which a
    /// Release from a Tracker that states none still has.
    pub client_download_id: Option<&'a ClientDownloadId>,
    pub grabbed_at: Option<&'a str>,
    pub torrent_name: Option<&'a str>,
}

impl<'a> From<&'a Release> for Origin<'a> {
    fn from(release: &'a Release) -> Self {
        Self {
            release,
            client_download_id: None,
            grabbed_at: None,
            torrent_name: None,
        }
    }
}

/// [`record`] for a file a Job placed.
pub fn record_placed<'a>(
    connection: &Connection,
    file: &NewMediaFile,
    origin: impl Into<Origin<'a>>,
) -> Result<MediaFileId, StoreError> {
    record_with(connection, file, false, Some(origin.into()))
}

/// [`record`] for a file a person said the film or episode of.
pub fn record_by_hand(
    connection: &Connection,
    file: &NewMediaFile,
) -> Result<MediaFileId, StoreError> {
    record_with(connection, file, true, None)
}

/// When the film or episode arrived that `file` is a new file of: a replacement is no arrival.
/// None when its Part holds none. A film's pieces come together, so none keeps another's.
fn arrival_kept_by(
    connection: &Connection,
    file: &NewMediaFile,
) -> Result<Option<String>, StoreError> {
    let mut held = live(connection, &file.part_id)?;
    held.retain(|held| held.arrival_kept || held.piece.is_none() || file.piece.is_none());
    let arrivals = held.iter_mut().map(|held| {
        held.date_from_read();
        held.arrived().to_owned()
    });
    Ok(arrivals.min())
}

fn record_with(
    connection: &Connection,
    file: &NewMediaFile,
    by_hand: bool,
    origin: Option<Origin<'_>>,
) -> Result<MediaFileId, StoreError> {
    let placed_from = origin.map(|origin| origin.release);
    let kept = arrival_kept_by(connection, file)?;
    make_room(connection, &file.media_path_id, &file.path, &file.part_id)?;
    let taken_over: Option<MediaFileId> = connection
        .query_row(
            "SELECT id FROM media_file WHERE media_path_id = ?1 AND path = ?2 AND part_id = ?3",
            (
                file.media_path_id.as_str(),
                file.path.as_str(),
                &file.part_id,
            ),
            |row| row.get(0),
        )
        .optional()?;
    let mut recorded = MediaFile {
        id: taken_over.unwrap_or_else(MediaFileId::generate),
        part_id: file.part_id.clone(),
        media_path_id: file.media_path_id.clone(),
        path: file.path.clone(),
        bytes: file.bytes,
        quality: file.quality.as_file(file.unchecked),
        revision: file.revision,
        unchecked: file.unchecked,
        no_resolution: None,
        added_at: date::timestamp(date::now_seconds()),
        arrival_kept: kept.is_some(),
        arrived_at: kept,
        replaced_by: None,
        gone_at: None,
        piece: file.piece,
        header: file.header,
        tracks: file.tracks.clone(),
        headers_read: None,
        read_failed: false,
        judged_bytes: file.judged_bytes,
        declared_bytes: None,
        not_found: false,
        by_hand,
        release_name: placed_from.map(|release| release.name.clone()),
        indexer_id: placed_from.map(|release| release.indexer_id.clone()),
        info_hash: origin.and_then(|origin| {
            (origin.release.info_hash.clone()).or_else(|| {
                origin
                    .client_download_id
                    .and_then(|id| id.as_str().parse().ok())
            })
        }),
        info_url: placed_from.and_then(|release| release.info_url.clone()),
        site_id: placed_from.and_then(|release| release.site_id.clone()),
        torrent_name: (origin.and_then(|origin| origin.torrent_name))
            .filter(|name| placed_from.is_some_and(|release| release.name != *name))
            .map(str::to_owned),
        release_bytes: placed_from.and_then(|release| release.bytes),
        placed_before: None,
        recognized: None,
        grabbed_at: origin.and_then(|origin| origin.grabbed_at.map(str::to_owned)),
        category_language: placed_from.and_then(|release| release.category_language),
        added_dub: placed_from.and_then(|release| release.added_dub),
    };
    recorded.set_resolution(file.resolution);
    write(connection, &recorded)?;
    Ok(recorded.id)
}

/// `file` as [`record`] would store it once a scan read its headers, but not stored: what a
/// video beside a held file is weighed as.
pub fn unrecorded(file: &NewMediaFile, read: &Result<Option<Container>, ReadFailure>) -> MediaFile {
    let mut unrecorded = MediaFile {
        id: MediaFileId::generate(),
        part_id: file.part_id.clone(),
        media_path_id: file.media_path_id.clone(),
        path: file.path.clone(),
        bytes: file.bytes,
        quality: file.quality.as_file(file.unchecked),
        revision: file.revision,
        unchecked: file.unchecked,
        no_resolution: None,
        added_at: date::timestamp(date::now_seconds()),
        arrived_at: None,
        arrival_kept: false,
        replaced_by: None,
        gone_at: None,
        piece: None,
        header: Header::default(),
        tracks: None,
        headers_read: None,
        read_failed: false,
        judged_bytes: None,
        declared_bytes: None,
        not_found: false,
        by_hand: false,
        release_name: None,
        indexer_id: None,
        info_hash: None,
        info_url: None,
        site_id: None,
        torrent_name: None,
        release_bytes: None,
        placed_before: None,
        recognized: None,
        grabbed_at: None,
        category_language: None,
        added_dub: None,
    };
    take_read(&mut unrecorded, read, None);
    unrecorded
}

/// The one write of a media file; its columns are copies from `file`.
fn write(connection: &Connection, file: &MediaFile) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO media_file (id, part_id, media_path_id, path, body) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (id) DO UPDATE SET media_path_id = excluded.media_path_id, path = excluded.path,
             body = excluded.body",
        (
            &file.id,
            &file.part_id,
            file.media_path_id.as_str(),
            file.path.as_str(),
            encode(file)?,
        ),
    )?;
    Ok(())
}

/// `sql` selects `id, body`.
fn read(
    connection: &Connection,
    sql: &str,
    params: impl Params,
) -> Result<Vec<MediaFile>, StoreError> {
    let mut statement = connection.prepare(sql)?;
    let rows = statement.query_map(params, |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut files = Vec::new();
    for row in rows {
        let (id, body) = row?;
        files.push(decode("media_file", &id, &body)?);
    }
    Ok(files)
}

/// The media file, unless it was replaced or is gone.
pub fn live_by_id(
    connection: &Connection,
    id: &MediaFileId,
) -> Result<Option<MediaFile>, StoreError> {
    Ok(read_one(connection, id)?
        .filter(|file| file.replaced_by.is_none() && file.gone_at.is_none()))
}

fn read_one(connection: &Connection, id: &MediaFileId) -> Result<Option<MediaFile>, StoreError> {
    Ok(read(
        connection,
        "SELECT id, body FROM media_file WHERE id = ?1",
        [id],
    )?
    .pop())
}

/// The rows of `ids`, in that order: live, replaced or gone.
pub fn of_ids(connection: &Connection, ids: &[MediaFileId]) -> Result<Vec<MediaFile>, StoreError> {
    let mut files = Vec::with_capacity(ids.len());
    for id in ids {
        files.extend(read_one(connection, id)?);
    }
    Ok(files)
}

/// The Part's media files that nothing replaced, newest first. More than one only when a
/// Profile without upgrades placed a second file.
pub fn live(connection: &Connection, part_id: &PartId) -> Result<Vec<MediaFile>, StoreError> {
    read(
        connection,
        "SELECT id, body FROM media_file
         WHERE part_id = ?1 AND json_extract(body, '$.replaced_by') IS NULL
             AND json_extract(body, '$.gone_at') IS NULL
         ORDER BY id DESC",
        [part_id],
    )
}

/// The Part's file as Decide weighs it: the newest live one, or a film stored in pieces
/// as one file, their sizes summed.
pub fn on_disk(connection: &Connection, part_id: &PartId) -> Result<Option<MediaFile>, StoreError> {
    Ok(weighed(&live(connection, part_id)?))
}

/// [`on_disk`] at `at`, RFC 3339: the files recorded by then that no scan had found gone
/// and no upgrade had replaced. A replaced file ends at its replacement's `added_at`. A
/// file recorded again at its path keeps only its newest record, so before that it reads
/// as none.
pub fn on_disk_at(
    connection: &Connection,
    part_id: &PartId,
    at: &str,
) -> Result<Option<MediaFile>, StoreError> {
    let files = read(
        connection,
        &format!("SELECT held.id, held.body FROM {HELD_AT} ORDER BY held.id DESC"),
        (part_id, at),
    )?;
    Ok(weighed(&files))
}

/// Whether [`on_disk_at`] finds one, prepared once: Compare asks for each choice, and preparing
/// it costs more than running it.
pub struct WasOnDisk<'c>(Statement<'c>);

impl<'c> WasOnDisk<'c> {
    pub fn prepare(connection: &'c Connection) -> Result<Self, StoreError> {
        let sql = format!("SELECT EXISTS (SELECT 1 FROM {HELD_AT})");
        Ok(Self(connection.prepare(&sql)?))
    }

    pub fn at(&mut self, part_id: &PartId, at: &str) -> Result<bool, StoreError> {
        Ok(self.0.query_row((part_id, at), |row| row.get(0))?)
    }
}

/// The files of Part `?1` on disk at `?2`.
const HELD_AT: &str = "media_file AS held
    LEFT JOIN media_file AS replacement
        ON replacement.id = json_extract(held.body, '$.replaced_by')
    WHERE held.part_id = ?1 AND json_extract(held.body, '$.added_at') <= ?2
        AND coalesce(json_extract(held.body, '$.gone_at') > ?2, 1)
        AND (json_extract(held.body, '$.replaced_by') IS NULL
            OR json_extract(replacement.body, '$.added_at') > ?2)";

/// The newest of a Part's files, `files` newest first, with a film's pieces summed.
fn weighed(files: &[MediaFile]) -> Option<MediaFile> {
    let mut file = files.first().cloned()?;
    if file.piece.is_some() {
        file.bytes = pieces_bytes(files.iter());
    }
    Some(file)
}

fn pieces_bytes<'a>(files: impl Iterator<Item = &'a MediaFile>) -> u64 {
    files
        .filter(|file| file.piece.is_some())
        .fold(0, |sum, file| sum.saturating_add(file.bytes))
}

/// The live media files of every Part of the Title, by Part.
pub fn live_of_title(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<Vec<MediaFile>, StoreError> {
    read(
        connection,
        "SELECT media_file.id, media_file.body
         FROM part CROSS JOIN media_file ON media_file.part_id = part.id
         WHERE part.title_id = ?1 AND json_extract(media_file.body, '$.replaced_by') IS NULL
             AND json_extract(media_file.body, '$.gone_at') IS NULL
         ORDER BY json_extract(part.body, '$.season'), json_extract(part.body, '$.number'), part.id,
             json_extract(media_file.body, '$.piece'),
             media_file.id DESC",
        [title_id],
    )
}

/// [`on_disk`] of each of the Titles' Parts holding a file, with the Parts it is [`sharing`]
/// with: two statements for them all, not two a Part.
pub fn on_disk_of_titles(
    connection: &Connection,
    title_ids: &[&TitleId],
) -> Result<OnDisk, StoreError> {
    let ids = serde_json::to_string(&title_ids.iter().map(|id| id.as_str()).collect::<Vec<_>>())?;
    on_disk_among(
        connection,
        "part CROSS JOIN media_file AS file ON file.part_id = part.id",
        "part.title_id IN (SELECT value FROM json_each(?1))",
        [&ids],
    )
}

/// [`on_disk_of_titles`] of every Title.
pub fn on_disk_of_all(connection: &Connection) -> Result<OnDisk, StoreError> {
    on_disk_among(connection, "media_file AS file", "TRUE", [])
}

pub type OnDisk = HashMap<PartId, PartOnDisk>;

/// A Part's file on disk.
#[derive(Debug, Clone)]
pub struct PartOnDisk {
    /// As [`on_disk`] gives it.
    pub file: Arc<MediaFile>,
    /// The other Parts it holds.
    pub others: Vec<PartId>,
    /// Every live row of the Part, each piece of a file in pieces too.
    pub rows: Vec<Arc<MediaFile>>,
}

/// [`OnDisk`] of the rows `file` in `from` that `condition` takes.
fn on_disk_among(
    connection: &Connection,
    from: &str,
    condition: &str,
    params: impl Params + Copy,
) -> Result<OnDisk, StoreError> {
    let files = read(
        connection,
        &format!(
            "SELECT file.id, file.body FROM {from}
             WHERE {condition}
                 AND json_extract(file.body, '$.replaced_by') IS NULL
                 AND json_extract(file.body, '$.gone_at') IS NULL
             ORDER BY file.part_id, file.id DESC"
        ),
        params,
    )?;
    let mut by_part: HashMap<PartId, Vec<Arc<MediaFile>>> = HashMap::new();
    for file in files {
        let rows = by_part.entry(file.part_id.clone()).or_default();
        rows.push(Arc::new(file));
    }
    let mut on_disk = OnDisk::new();
    let mut weighed_ids = HashMap::new();
    for (part_id, rows) in by_part {
        let Some(first) = rows.first() else {
            continue;
        };
        let file = match first.piece {
            Some(_) => {
                let mut file = MediaFile::clone(first);
                file.bytes = pieces_bytes(rows.iter().map(Arc::as_ref));
                Arc::new(file)
            }
            None => Arc::clone(first),
        };
        weighed_ids.insert(file.id.clone(), part_id.clone());
        let others = Vec::new();
        on_disk.insert(part_id, PartOnDisk { file, others, rows });
    }
    // Liveness of the other row is selected, as in `sharing`, so the UNIQUE key finds it.
    let mut statement = connection.prepare(&format!(
        "SELECT file.id, other.part_id, json_extract(other.body, '$.replaced_by') IS NULL
                 AND json_extract(other.body, '$.gone_at') IS NULL
         FROM {from} CROSS JOIN media_file AS other ON other.media_path_id = file.media_path_id
                 AND other.path = file.path AND other.part_id != file.part_id
         WHERE {condition}
             AND json_extract(file.body, '$.replaced_by') IS NULL
             AND json_extract(file.body, '$.gone_at') IS NULL
         ORDER BY other.part_id"
    ))?;
    let rows = statement.query_map(params, |row| {
        Ok((
            row.get::<_, MediaFileId>(0)?,
            row.get::<_, PartId>(1)?,
            row.get::<_, bool>(2)?,
        ))
    })?;
    for row in rows {
        let (file_id, other, live) = row?;
        if let (true, Some(part_id)) = (live, weighed_ids.get(&file_id))
            && let Some(part) = on_disk.get_mut(part_id)
        {
            part.others.push(other);
        }
    }
    Ok(on_disk)
}

/// The Titles other than `title_id`, removed ones too, with a live file under `folder` in the
/// Media path: a move of that folder would take their files along.
pub fn other_titles_in(
    connection: &Connection,
    media_path_id: &MediaPathId,
    folder: &LibraryPath,
    title_id: &TitleId,
) -> Result<Vec<TitleId>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT DISTINCT part.title_id FROM media_file JOIN part ON part.id = media_file.part_id
         WHERE media_file.media_path_id = ?1
             AND substr(media_file.path, 1, length(?2) + 1) = ?2 || '/'
             AND json_extract(media_file.body, '$.replaced_by') IS NULL
             AND json_extract(media_file.body, '$.gone_at') IS NULL
             AND part.title_id != ?3
         ORDER BY part.title_id",
    )?;
    let rows = statement.query_map((media_path_id.as_str(), folder.as_str(), title_id), |row| {
        row.get(0)
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Points the Title's live rows at `path` in Media path `from` at the same path in `to`, once a
/// move put the file there; how many. A gone or replaced row of the same Part at the new path
/// is deleted: it would break the path's uniqueness.
pub fn move_file(
    connection: &Connection,
    title_id: &TitleId,
    from: &MediaPathId,
    path: &LibraryPath,
    to: &MediaPathId,
) -> Result<usize, StoreError> {
    let moving = read(
        connection,
        "SELECT media_file.id, media_file.body
         FROM part CROSS JOIN media_file ON media_file.part_id = part.id
         WHERE part.title_id = ?1 AND media_file.media_path_id = ?2 AND media_file.path = ?3
             AND json_extract(media_file.body, '$.replaced_by') IS NULL
             AND json_extract(media_file.body, '$.gone_at') IS NULL",
        (title_id, from.as_str(), path.as_str()),
    )?;
    for row in &moving {
        clear_retired(connection, to, &row.path, &row.part_id)?;
        write(
            connection,
            &MediaFile {
                media_path_id: to.clone(),
                ..row.clone()
            },
        )?;
    }
    Ok(moving.len())
}

/// Whether the Title has a live row in Media path `media_path_id`.
pub fn title_has_file_in(
    connection: &Connection,
    title_id: &TitleId,
    media_path_id: &MediaPathId,
) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM part CROSS JOIN media_file ON media_file.part_id = part.id
             WHERE part.title_id = ?1 AND media_file.media_path_id = ?2
             AND json_extract(media_file.body, '$.replaced_by') IS NULL
             AND json_extract(media_file.body, '$.gone_at') IS NULL)",
        (title_id, media_path_id.as_str()),
        |row| row.get(0),
    )?)
}

/// Whether no file was ever recorded in the Media path, live, replaced or gone.
pub fn media_path_is_new(
    connection: &Connection,
    media_path_id: &MediaPathId,
) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT NOT EXISTS (SELECT 1 FROM media_file WHERE media_path_id = ?1)",
        [media_path_id.as_str()],
        |row| row.get(0),
    )?)
}

/// What the store holds in a media path.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct MediaPathHeld {
    /// Held titles with a live file in the media path, found or not.
    pub titles: u32,
    /// The films of `titles`.
    pub films: u32,
    /// The shows of `titles`.
    pub shows: u32,
    /// Live files in the media path, not a removed title's kept ones: the library lists
    /// neither. Nor not found ones: a refused scan did not find them.
    pub files: u32,
    /// Those files' bytes.
    pub bytes: u64,
}

/// [`MediaPathHeld`] of every Media path with a live file, and of some of them together.
#[derive(Debug, Default)]
pub struct Held {
    pub by_media_path: BTreeMap<MediaPathId, MediaPathHeld>,
    /// The asked-for Media paths together: a Title in two of them counts once.
    pub all: MediaPathHeld,
}

/// Each Media path's live files and their bytes, its Titles left at 0: the one definition of the
/// Library's bytes.
pub fn live_files_by_media_path(
    connection: &Connection,
) -> Result<BTreeMap<MediaPathId, MediaPathHeld>, StoreError> {
    // Covered by `media_file_live_media_path`. A multi-episode file is one row per Part, so a
    // file is a path. Only a refused Media path's files can be not found, so only theirs
    // read the body; scan_refusal.rs keeps `library_scan_refusal`.
    let mut files = connection.prepare(
        "SELECT media_path_id, count(*), coalesce(sum(bytes), 0) FROM (
             SELECT media_path_id, max(json_extract(body, '$.bytes')) AS bytes
             FROM media_file
             WHERE json_extract(body, '$.replaced_by') IS NULL
                 AND json_extract(body, '$.gone_at') IS NULL
                 AND NOT (media_path_id IN (SELECT media_path_id FROM library_scan_refusal)
                     AND json_extract(body, '$.not_found') IS 1)
                 AND part_id NOT IN (SELECT part.id FROM part WHERE part.title_id IN
                     (SELECT id FROM title WHERE json_extract(title.body, '$.removed_at') IS NOT NULL))
             GROUP BY media_path_id, path)
         GROUP BY media_path_id",
    )?;
    let rows = files.query_map([], |row| {
        Ok((
            MediaPathId::new(row.get::<_, String>(0)?),
            MediaPathHeld {
                files: row.get(1)?,
                // A sum of file sizes, never negative.
                bytes: row.get::<_, i64>(2)?.cast_unsigned(),
                ..MediaPathHeld::default()
            },
        ))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// [`Held`], with `media_path_ids` together.
pub fn held_by_media_path(
    connection: &Connection,
    media_path_ids: &[MediaPathId],
) -> Result<Held, StoreError> {
    let mut held = live_files_by_media_path(connection)?;
    // Covered by `media_file_live_media_path_part`. Distinct first: each Title's body is read
    // once, not once per file. Materialized, so the total's row reads no body again; it has a
    // null Media path.
    let mut titles = connection.prepare(
        "WITH held AS MATERIALIZED (SELECT placed.media_path_id, placed.title_id,
                 json_extract(title.body, '$.kind') = 'film' AS film
             FROM (SELECT DISTINCT media_file.media_path_id, part.title_id
                 FROM media_file CROSS JOIN part ON part.id = media_file.part_id
                 WHERE json_extract(media_file.body, '$.replaced_by') IS NULL
                     AND json_extract(media_file.body, '$.gone_at') IS NULL) AS placed
             CROSS JOIN title ON title.id = placed.title_id
             WHERE json_extract(title.body, '$.removed_at') IS NULL)
         SELECT media_path_id, count(*), sum(film) FROM held GROUP BY media_path_id
         UNION ALL SELECT NULL, count(DISTINCT title_id), count(DISTINCT iif(film, title_id, NULL)) FROM held
             WHERE media_path_id IN (SELECT value FROM json_each(?1))",
    )?;
    let ids = serde_json::to_string(media_path_ids)?;
    let mut total = MediaPathHeld::default();
    for row in titles.query_map([ids], |row| {
        let id: Option<String> = row.get(0)?;
        Ok((id, row.get::<_, u32>(1)?, row.get::<_, u32>(2)?))
    })? {
        let (id, count, films) = row?;
        let of = match id {
            Some(id) => held.entry(MediaPathId::new(id)).or_default(),
            None => &mut total,
        };
        (of.titles, of.films, of.shows) = (count, films, count.saturating_sub(films));
    }
    for id in media_path_ids {
        if let Some(one) = held.get(id) {
            total.files += one.files;
            total.bytes += one.bytes;
        }
    }
    Ok(Held {
        by_media_path: held,
        all: total,
    })
}

/// Where the Title's live files in `media_path_id` already are, for the Part's next file: its
/// own file's folder, else one of the same season's, else the show's folder. A second copy
/// ([`second_copies`], which says what `there` is) does not count.
pub fn existing_folder(
    connection: &Connection,
    part: &Part,
    media_path_id: &MediaPathId,
    there: impl Fn(&MediaFile) -> bool,
) -> Result<Option<ExistingFolder>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT media_file.path, part.id, json_extract(part.body, '$.season'), media_file.id
         FROM media_file JOIN part ON part.id = media_file.part_id
         WHERE part.title_id = ?1 AND media_file.media_path_id = ?2
             AND json_extract(media_file.body, '$.replaced_by') IS NULL
             AND json_extract(media_file.body, '$.gone_at') IS NULL
         ORDER BY json_extract(media_file.body, '$.added_at') DESC, media_file.id DESC",
    )?;
    let rows = statement.query_map((&part.title_id, media_path_id.as_str()), |row| {
        Ok((
            LibraryPath::new(row.get::<_, String>(0)?),
            row.get::<_, PartId>(1)?,
            row.get::<_, Option<u32>>(2)?,
            row.get::<_, MediaFileId>(3)?,
        ))
    })?;
    let files = rows.collect::<Result<Vec<_>, _>>()?;
    let parent = |path: &LibraryPath| {
        LibraryPath::new(path.as_str().rsplit_once('/').map_or("", |(dir, _)| dir))
    };
    // Asked of a matching file only: a long show has a thousand.
    let newest = |matches: &dyn Fn(&LibraryPath, &PartId, Option<u32>) -> bool| {
        for (path, part_id, season, id) in &files {
            if matches(path, part_id, *season)
                && !second_copies(connection, part_id, &there)?
                    .iter()
                    .any(|copy| copy.id == *id)
            {
                return Ok::<_, StoreError>(Some(path));
            }
        }
        Ok(None)
    };
    if let Some(path) = newest(&|_, id, _| *id == part.id)? {
        return Ok(Some(ExistingFolder::Folder(parent(path))));
    }
    if part.season.is_none() {
        return Ok(None);
    }
    if let Some(path) = newest(&|_, _, season| season == part.season)? {
        return Ok(Some(ExistingFolder::Folder(parent(path))));
    }
    // A show's files sit one or two levels down: `Show/S01E01.mkv`, `Show/Season 01/...`.
    let below = newest(&|path, _, _| path.as_str().contains('/'))?;
    Ok(below
        .and_then(|path| path.as_str().split_once('/'))
        .map(|(show, _)| ExistingFolder::Show(LibraryPath::new(show))))
}

/// The other Parts whose live file is this one: the episodes a multi-episode file also holds.
pub fn sharing(connection: &Connection, file: &MediaFile) -> Result<Vec<PartId>, StoreError> {
    // Liveness is selected, not filtered on: in the WHERE clause SQLite seeks a liveness
    // index by Media path alone and reads every live file in it; the UNIQUE key finds the
    // path's few rows.
    let mut statement = connection.prepare(
        "SELECT part_id, json_extract(body, '$.replaced_by') IS NULL
                 AND json_extract(body, '$.gone_at') IS NULL
         FROM media_file
         WHERE media_path_id = ?1 AND path = ?2 AND part_id != ?3
         ORDER BY part_id",
    )?;
    let rows = statement.query_map(
        (
            file.media_path_id.as_str(),
            file.path.as_str(),
            &file.part_id,
        ),
        |row| Ok((row.get::<_, PartId>(0)?, row.get::<_, bool>(1)?)),
    )?;
    Ok(rows
        .filter_map(|row| row.map(|(id, live)| live.then_some(id)).transpose())
        .collect::<Result<_, _>>()?)
}

/// The Part's other live rows, which `by` replaces; the caller asks the Guard about each
/// file, then marks the row with [`replace`].
pub fn retiring(
    connection: &Connection,
    part_id: &PartId,
    by: &MediaFileId,
) -> Result<Vec<MediaFile>, StoreError> {
    let mut going = live(connection, part_id)?;
    going.retain(|file| file.id != *by);
    Ok(going)
}

/// Of the Part's live files that are `there`, those recorded while it held another and not placed
/// by Bowerbird: second copies of the film or episode, which only a person drops.
pub fn second_copies(
    connection: &Connection,
    part_id: &PartId,
    there: impl Fn(&MediaFile) -> bool,
) -> Result<Vec<MediaFile>, StoreError> {
    let mut files = live(connection, part_id)?;
    files.retain(there);
    // Newest first: the last is the Part's first file.
    files.pop();
    files.retain(|file| file.piece.is_none() && file.release_name.is_none());
    Ok(files)
}

/// Takes the second copy `file` off its Part and lists it `extra_video` beside what the Part
/// holds. The file stays on disk.
pub fn let_go(connection: &Connection, file: &MediaFile) -> Result<(), StoreError> {
    drop_row(connection, file)?;
    if live_at(connection, &file.media_path_id, &file.path)?.is_empty() {
        unmatched::list_beside(
            connection,
            &file.media_path_id,
            &file.path,
            vec![file.part_id.clone()],
        )?;
    }
    Ok(())
}

fn drop_row(connection: &Connection, file: &MediaFile) -> Result<(), StoreError> {
    connection.execute("DELETE FROM media_file WHERE id = ?1", [&file.id])?;
    Ok(())
}

/// [`let_go`] for each second copy in the Media path that an older build recorded when a person
/// said which film or episode it is.
pub(crate) fn split_second_copies(
    connection: &Connection,
    media_path_id: &MediaPathId,
) -> Result<Vec<LibraryPath>, StoreError> {
    let by_hand = read(
        connection,
        "SELECT id, body FROM media_file
         WHERE media_path_id = ?1 AND json_extract(body, '$.by_hand')
             AND json_extract(body, '$.replaced_by') IS NULL
             AND json_extract(body, '$.gone_at') IS NULL",
        [media_path_id.as_str()],
    )?;
    let mut split = Vec::new();
    for file in by_hand {
        let copies = second_copies(connection, &file.part_id, |_| true)?;
        if copies.iter().any(|copy| copy.id == file.id) {
            let_go(connection, &file)?;
            split.push(file.path);
        }
    }
    Ok(split)
}

/// `by` is read in the same transaction: no foreign key covers a field inside the body.
pub fn replace(
    connection: &Connection,
    id: &MediaFileId,
    by: &MediaFileId,
) -> Result<(), StoreError> {
    if read_one(connection, by)?.is_none() {
        return Err(StoreError::NotFound(by.to_string()));
    }
    let Some(mut file) = read_one(connection, id)? else {
        return Err(StoreError::NotFound(id.to_string()));
    };
    file.replaced_by = Some(by.clone());
    write(connection, &file)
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
    media_path_id: &MediaPathId,
    set: &[LibraryPath],
) -> Result<Vec<LibraryPath>, StoreError> {
    let mut kept: Vec<PartId> = Vec::new();
    let mut split = Vec::new();
    for path in set {
        let pieces = read(
            connection,
            "SELECT id, body FROM media_file
             WHERE media_path_id = ?1 AND path = ?2 AND json_extract(body, '$.piece') IS NOT NULL
                 AND json_extract(body, '$.replaced_by') IS NULL
                 AND json_extract(body, '$.gone_at') IS NULL",
            (media_path_id.as_str(), path.as_str()),
        )?;
        for mut file in pieces {
            if kept.contains(&file.part_id) {
                drop_row(connection, &file)?;
                split.push(path.clone());
            } else {
                file.piece = None;
                write(connection, &file)?;
                kept.push(file.part_id);
            }
        }
    }
    Ok(split)
}

#[cfg(test)]
mod tests {
    use bowerbird_wants::testing;

    use super::*;

    /// A row stored before `not_found` existed still reads: the store is frozen at 9e687df6.
    #[test]
    fn a_media_file_stored_without_not_found_decodes() {
        let body = r#"{"id":"media_file_0VdiXxKILCbPcajs4","part_id":"part_0VdiXxKH7oSf2u4qy",
            "media_path_id":"movies","path":"Night Ferry (2003)/Night.Ferry.2003.720p.HDTV.x264-GRP.mkv",
            "bytes":0,"quality":{"source":"tv","resolution":"720p","modifier":null,"codec":"h264",
            "hdr":null,"audio":null,"size":null},"revision":{"version":1,"repack":false},
            "unchecked":null,"added_at":"2026-12-13T20:45:35Z","piece":null}"#;
        let file: MediaFile = decode("media_file", "media_file_a", body).unwrap();
        assert!(!file.not_found);
        assert!(
            !file.by_hand,
            "a row stored before by_hand reads as a scan's or a job's"
        );
        assert_eq!(
            file.release_name, None,
            "a row stored before reads as unknown"
        );
        assert_eq!(file.indexer_id, None, "so does its tracker");
        assert_eq!(
            (file.info_hash, file.info_url, file.grabbed_at),
            (None, None, None),
            "and where it came from"
        );
    }

    #[tokio::test]
    async fn title_list_sums_each_file_once_and_reads_unknown_as_lowest() {
        use bowerbird_wants::want::{self, TitleFilter, TitleSort};
        let dir = tempfile::tempdir().unwrap();
        let store = testing::store(&dir);
        let names = |filter: TitleFilter| {
            let store = store.clone();
            async move {
                store
                    .call(move |c| {
                        let page = want::titles(
                            c,
                            &bowerbird_wants::testing::served(),
                            &TitleFilter {
                                held: Some(true),
                                limit: 10,
                                ..filter
                            },
                        )?;
                        Ok(page
                            .titles
                            .into_iter()
                            .map(|s| (s.title.name, s.bytes, s.resolution))
                            .collect::<Vec<_>>())
                    })
                    .await
                    .unwrap()
            }
        };
        store
            .call(|c| {
                let file = |part_id: &PartId, path: &str, bytes, resolution| NewMediaFile {
                    quality: Quality {
                        resolution,
                        ..Quality::default()
                    },
                    ..NewMediaFile::new(
                        part_id.clone(),
                        MediaPathId::new("media"),
                        LibraryPath::new(path),
                        bytes,
                    )
                };
                let title = |kind, name| {
                    want::title_for(c, kind, name, None, &ExternalIds::default())
                        .map(|found| found.unwrap().0)
                };
                let remux = want::film_part(c, &title(Kind::Film, "Remux")?)?;
                let old = record(c, &file(&remux, "Remux/old.mkv", 9, Some(Resolution::P720)))?;
                let new = record(
                    c,
                    &file(&remux, "Remux/new.mkv", 40_000, Some(Resolution::P2160)),
                )?;
                retire(c, &remux, &new)?;
                assert!(read_one(c, &old)?.unwrap().replaced_by.is_some());
                let rip = want::film_part(c, &title(Kind::Film, "Rip")?)?;
                record(c, &file(&rip, "Rip.mkv", 2_000, Some(Resolution::P720)))?;
                let show = title(Kind::Show, "Show")?;
                let episode = |number| {
                    want::show_part(
                        c,
                        &show,
                        &FileNumbering::Numbered(bowerbird_core::PartNumber { season: 1, number }),
                    )
                };
                // A multi-episode file: one row per Part, counted once.
                for number in [1, 2] {
                    record(
                        c,
                        &file(
                            &episode(number)?,
                            "S01E01E02.mkv",
                            3_000,
                            Some(Resolution::P1080),
                        ),
                    )?;
                }
                record(c, &file(&episode(3)?, "S01E03.mkv", 1_000, None))?;
                Ok(())
            })
            .await
            .unwrap();
        let remux = ("Remux".to_owned(), 40_000, Some(Resolution::P2160));
        let rip = ("Rip".to_owned(), 2_000, Some(Resolution::P720));
        let show = ("Show".to_owned(), 4_000, None);
        let size = TitleFilter {
            sort: TitleSort::Size,
            ..TitleFilter::default()
        };
        assert_eq!(
            names(size.clone()).await,
            [remux.clone(), show.clone(), rip.clone()]
        );
        let below = TitleFilter {
            below_resolution: Some(Resolution::P1080),
            ..size.clone()
        };
        assert_eq!(names(below).await, [show.clone(), rip]);
        let at_least = TitleFilter {
            min_resolution: Some(Resolution::P1080),
            ..size.clone()
        };
        assert_eq!(names(at_least).await, [remux]);
        let unknown = TitleFilter {
            resolution_unknown: true,
            ..size
        };
        assert_eq!(names(unknown).await, [show]);
    }

    /// An upgrade placed at the old file's path deletes the replaced row; the film still
    /// arrived when the file before it did.
    #[tokio::test]
    async fn an_upgrade_at_the_same_path_keeps_the_titles_place_in_recently_added() {
        use bowerbird_wants::want::{self, TitleFilter, TitleSort};
        let dir = tempfile::tempdir().unwrap();
        let store = testing::store(&dir);
        let order = store
            .call(|c| {
                let file = |part_id: &PartId, path: &str| {
                    NewMediaFile::new(
                        part_id.clone(),
                        MediaPathId::new("media"),
                        LibraryPath::new(path),
                        10,
                    )
                };
                let film = |name| {
                    let title =
                        want::title_for(c, Kind::Film, name, None, &ExternalIds::default())?;
                    want::film_part(c, &title.unwrap().0)
                };
                let first = film("First")?;
                record(c, &file(&first, "First/First.mkv"))?;
                let later = film("Later")?;
                record(c, &file(&later, "Later/Later.mkv"))?;
                for (part, day) in [(&first, "2026-12-01"), (&later, "2026-12-02")] {
                    c.execute(
                        "UPDATE media_file SET body = json_set(body, '$.added_at', ?2 || 'T00:00:00Z')
                         WHERE part_id = ?1",
                        (part, day),
                    )?;
                }
                // The upgrade: placed beside the old file, which it replaces, then renamed onto
                // the old file's path.
                let upgrade = record(c, &file(&first, "First/First.upgrade.mkv"))?;
                retire(c, &first, &upgrade)?;
                record(c, &file(&first, "First/First.mkv"))?;
                let page = want::titles(
                    c,
                    &testing::served(),
                    &TitleFilter {
                        held: Some(true),
                        sort: TitleSort::Added,
                        limit: 10,
                        ..TitleFilter::default()
                    },
                )?;
                Ok(page
                    .titles
                    .into_iter()
                    .map(|summary| summary.title.name)
                    .collect::<Vec<_>>())
            })
            .await
            .unwrap();
        assert_eq!(order, ["Later", "First"]);
    }

    /// Only a video that joined a held film by itself is its second copy: not the first file, one
    /// Bowerbird placed, or one gone from the disk.
    #[tokio::test]
    async fn a_second_copy_is_neither_placed_nor_gone() {
        let dir = tempfile::tempdir().unwrap();
        let store = testing::store(&dir);
        store
            .call(|c| {
                let title = want::title_for(c, Kind::Film, "Dune", None, &ExternalIds::default())?;
                let part = want::film_part(c, &title.unwrap().0)?;
                let add = |path: &str| {
                    let (media, path) = (MediaPathId::new("media"), LibraryPath::new(path));
                    record(c, &NewMediaFile::new(part.clone(), media, path, 9))
                };
                add("first.mkv")?;
                let placed = add("placed.mkv")?;
                c.execute(
                    "UPDATE media_file SET body = json_set(body, '$.release_name', 'Dune') WHERE id = ?1",
                    [&placed],
                )?;
                add("gone.mkv")?;
                add("copy.mkv")?;
                let there = |file: &MediaFile| file.path.as_str() != "gone.mkv";
                let copies: Vec<_> = (second_copies(c, &part, there)?.into_iter())
                    .map(|file| file.path)
                    .collect();
                assert_eq!(copies, [LibraryPath::new("copy.mkv")]);
                Ok(())
            })
            .await
            .unwrap();
    }

    /// The next file joins the newest file that is no second copy: the Part's own, else its
    /// season's, else the show's. A copy whose first file went is the Part's own file.
    #[tokio::test]
    async fn a_second_copys_folder_is_not_the_titles() {
        let dir = tempfile::tempdir().unwrap();
        let store = testing::store(&dir);
        store
            .call(|c| {
                let media = MediaPathId::new("media");
                let title = |name, kind| {
                    let title = want::title_for(c, kind, name, None, &ExternalIds::default())?;
                    Ok::<_, StoreError>(title.unwrap().0)
                };
                // The first file's row is the older: `added_at` counts whole seconds.
                let held = |part: &PartId, first: &str, copy: &str| {
                    for (path, day) in [(first, "2026-12-01"), (copy, "2026-12-02")] {
                        let path = LibraryPath::new(path);
                        let id =
                            record(c, &NewMediaFile::new(part.clone(), media.clone(), path, 9))?;
                        c.execute(
                            "UPDATE media_file
                             SET body = json_set(body, '$.added_at', ?2 || 'T00:00:00Z')
                             WHERE id = ?1",
                            (&id, day),
                        )?;
                    }
                    Ok::<_, StoreError>(())
                };
                let folder = |part: &PartId, gone: &str| {
                    let part = want::part(c, part)?;
                    let there = |file: &MediaFile| file.path.as_str() != gone;
                    existing_folder(c, &part, &media, there)
                };
                let at = |path| Some(ExistingFolder::Folder(LibraryPath::new(path)));

                let film = want::film_part(c, &title("Dune", Kind::Film)?)?;
                held(&film, "Dune (2021)/first.mkv", "copy.mkv")?;
                assert_eq!(folder(&film, "")?, at("Dune (2021)"), "a film");
                assert_eq!(
                    folder(&film, "Dune (2021)/first.mkv")?,
                    at(""),
                    "first gone"
                );

                let show = title("Quiet Harbor", Kind::Show)?;
                let episode = |season, number| {
                    let at = bowerbird_core::PartNumber { season, number };
                    want::show_part(c, &show, &FileNumbering::Numbered(at))
                };
                held(&episode(1, 1)?, "Quiet Harbor/S1/E01.mkv", "Other/E01.mkv")?;
                let same = folder(&episode(1, 2)?, "")?;
                assert_eq!(same, at("Quiet Harbor/S1"), "the season's");
                let next = folder(&episode(2, 1)?, "")?;
                let shows = ExistingFolder::Show(LibraryPath::new("Quiet Harbor"));
                assert_eq!(next, Some(shows), "the show's");
                Ok(())
            })
            .await
            .unwrap();
    }

    /// A placed file's resolution: its picture's over the claimed one, else that, else why not.
    #[tokio::test]
    async fn a_file_recorded_without_a_resolution_says_why() {
        use Unchecked::Container as NotRead;
        let dir = tempfile::tempdir().unwrap();
        let store = bowerbird_wants::testing::store(&dir);
        let (hd, uhd) = (Some(Resolution::P720), Resolution::P2160);
        for (claimed, read, resolution, why) in [
            (hd, Ok(uhd), Some(uhd), None),
            (hd, Err(NotRead), hd, None),
            (None, Err(NotRead), None, Some(NotRead)),
        ] {
            let recorded = store
                .call(move |c| {
                    let ids = ExternalIds::default();
                    let title = want::title_for(c, Kind::Film, "Dune", None, &ids)?;
                    let part_id = want::film_part(c, &title.unwrap().0)?;
                    let path = LibraryPath::new("Dune.mkv");
                    let mut file = NewMediaFile::new(part_id, MediaPathId::new("films"), path, 100);
                    file.quality.resolution = claimed;
                    file.resolution = read;
                    let id = record(c, &file)?;
                    Ok(read_one(c, &id)?.unwrap())
                })
                .await
                .unwrap();
            let got = (recorded.quality.resolution, recorded.no_resolution);
            assert_eq!(got, (resolution, why), "{claimed:?}, {read:?}");
        }
    }

    #[tokio::test]
    async fn the_database_refuses_a_second_file_at_the_same_media_path_and_part() {
        let dir = tempfile::tempdir().unwrap();
        let store = bowerbird_wants::testing::store(&dir);
        let refused = store
            .call(|connection| {
                let (title_id, _) = bowerbird_wants::want::title_for(
                    connection,
                    Kind::Film,
                    "Dune",
                    None,
                    &ExternalIds::default(),
                )?
                .unwrap();
                let part_id = bowerbird_wants::want::film_part(connection, &title_id)?;
                bowerbird_wants::want::set_part_state(connection, &part_id, PartState::Available)?;
                let id = record(
                    connection,
                    &NewMediaFile::new(
                        part_id,
                        MediaPathId::new("films"),
                        LibraryPath::new("Dune (2021)/Dune (2021).mkv"),
                        100,
                    ),
                )?;
                let mut second = read_one(connection, &id)?.unwrap();
                second.id = MediaFileId::generate();
                Ok(write(connection, &second).unwrap_err().to_string())
            })
            .await
            .unwrap();
        assert!(
            refused.contains(
                "UNIQUE constraint failed: media_file.media_path_id, media_file.path, media_file.part_id"
            ),
            "{refused}"
        );
    }
}
