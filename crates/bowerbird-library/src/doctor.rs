//! Library Doctor: a held file that a check Bowerbird already has judges wrong, read
//! for a page of Titles, and what a person did about it: Ignore or Replace. It adds no
//! judgment of its own.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::Metadata;
use std::sync::Arc;

use bowerbird_core::confined;
use bowerbird_core::id::{MediaFileId, MediaPathId, PartId, TitleId};
use bowerbird_core::plugin::{Container, ContainerReader, Parser, ReadFailure, Unchecked};
use bowerbird_core::store::{StoreError, record};
use bowerbird_core::{
    Facts, HdrSeen, Incomplete, Language, Library, LibraryPath, LoggedEvent, MediaPath, PartState,
    Resolution, text_enum,
};
use bowerbird_profiles::parser::{FilmParser, ShowParser};
use bowerbird_wants::{want, warning};
use rusqlite::{Connection, OptionalExtension as _};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::film_matcher::Unmatchable;
use crate::guard::{self, Clearance, Cleared, Guard, Identity};
use crate::library_config::LibraryConfig;
use crate::library_scan::MediaPathUnmatched;
use crate::media_file::{self, Header, MediaFile, NewMediaFile};
use crate::recognize::FileRead;
use crate::unmatched::check_path;

text_enum! {
    /// What is wrong with a held file.
    pub enum FindingKind ("finding") {
        /// A film under half its listed time ([`Incomplete`]'s rule).
        Short = "short",
        /// A film half again its listed time or more ([`bowerbird_core::Longer`]'s rule).
        Long = "long",
        /// Its headers do not read as video, or it is empty or cut short.
        Unreadable = "unreadable",
        /// No audio track, or only commentary (5.40's rule on a held file).
        NoAudio = "no_audio",
        /// Another Title holds one of its Title's ids and a file for the same film or
        /// episode, and the two could not merge: an open `not_merged` names them.
        Duplicate = "duplicate",
    }
}

/// One finding on one held file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Finding {
    pub kind: FindingKind,
    /// The file's first row: what `file.replace` and `file.ignore` name.
    pub media_file_id: MediaFileId,
    pub media_path_id: MediaPathId,
    pub path: LibraryPath,
    /// `short` and `long`: the minutes the file runs.
    pub found_minutes: Option<u32>,
    /// `short` and `long`: the minutes listed for the Parts it holds.
    pub listed_minutes: Option<u32>,
    /// `unreadable` and `no_audio`: what was found, as `no audio track`.
    pub reason: Option<String>,
    /// `duplicate`: the other Title's name and year.
    pub other: Option<String>,
    /// `duplicate`: this file, then the other Title's files for the same film or episode.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileCopy>,
    /// A person set the file's findings aside; it no longer counts.
    pub ignored: bool,
}

/// One of two files for one film or episode, with what `file.keep` weighs it by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FileCopy {
    pub media_path_id: MediaPathId,
    pub path: LibraryPath,
    /// The Title it is a file of; none for a video the Library does not hold.
    pub title_id: Option<TitleId>,
    pub bytes: u64,
    pub resolution: Option<Resolution>,
    /// Why its resolution is not known; none for a file no scan read since this was kept.
    pub no_resolution: Option<Unchecked>,
    /// None without a Profile to read it under.
    pub hdr: Option<HdrSeen>,
    /// The language it is heard in, as a comparison reads it.
    pub language: Option<Language>,
    /// Its Score under its Title's Profile, as a held file ranks against a Release.
    pub score: Option<i64>,
}

/// How the Part's Title's Profile reads `file` as a held file: the engine's `held_facts`.
/// None without a Profile.
pub type FactsOf = Arc<
    dyn Fn(&Connection, &PartId, &MediaFile) -> Result<Option<Facts>, StoreError> + Send + Sync,
>;

impl FileCopy {
    pub fn of(
        connection: &Connection,
        facts_of: &FactsOf,
        file: &MediaFile,
        title_id: Option<TitleId>,
    ) -> Result<Self, StoreError> {
        let facts = facts_of(connection, &file.part_id, file)?;
        Ok(Self {
            media_path_id: file.media_path_id.clone(),
            path: file.path.clone(),
            title_id,
            bytes: file.bytes,
            resolution: (facts.as_ref())
                .and_then(|facts| facts.resolution)
                .or(file.quality.resolution),
            no_resolution: file.no_resolution,
            hdr: facts.as_ref().map(|facts| facts.hdr),
            language: facts.as_ref().map(|facts| facts.language),
            score: facts.and_then(|facts| facts.score).map(|score| score.total),
        })
    }
}

/// Each Title's findings, its files in path order. A file that will not open is left out: as
/// 8.1 says, that is most often a mount, not a broken file.
/// A not-merged other Title: its name and its live files by Spot.
type Other = (String, Vec<(Spot, MediaFile)>);

pub fn findings(
    connection: &Connection,
    title_ids: &[&TitleId],
    held: &[(TitleId, Arc<MediaFile>)],
    listed: &media_file::Listed,
    facts_of: &FactsOf,
) -> Result<HashMap<TitleId, Vec<Finding>>, StoreError> {
    let title_of: HashMap<PartId, TitleId> = (held.iter())
        .map(|(title_id, file)| (file.part_id.clone(), title_id.clone()))
        .collect();
    let mut files: Vec<&MediaFile> = (held.iter())
        .map(|(_, file)| file.as_ref())
        .filter(|file| !file.not_found)
        .collect();
    files.sort_by_key(|file| (&file.media_path_id, &file.path, &file.part_id));
    // A file's first row, by path.
    let mut first: BTreeMap<(&MediaPathId, &LibraryPath), &MediaFile> = BTreeMap::new();
    for file in files.iter().copied() {
        first
            .entry((&file.media_path_id, &file.path))
            .or_insert(file);
    }
    let ignored = ignored_of(connection, &files)?;
    let mut found: Vec<(TitleId, Finding)> = Vec::new();
    let mut add = |file: &MediaFile, kind, minutes: Option<(u32, u32)>, reason, other, files| {
        let Some(title_id) = title_of.get(&file.part_id) else {
            return;
        };
        let first = first
            .get(&(&file.media_path_id, &file.path))
            .copied()
            .unwrap_or(file);
        found.push((
            title_id.clone(),
            Finding {
                kind,
                media_file_id: first.id.clone(),
                media_path_id: file.media_path_id.clone(),
                path: file.path.clone(),
                found_minutes: minutes.map(|(found, _)| found),
                listed_minutes: minutes.map(|(_, listed)| listed),
                reason,
                other,
                files,
                ignored: ignored.contains(&(&file.media_path_id, &file.path)),
            },
        ));
    };
    // The judged files of each Media path, as a scan judges them.
    let mut by_media_path: BTreeMap<&MediaPathId, Vec<&MediaFile>> = BTreeMap::new();
    for file in files.iter().copied() {
        by_media_path
            .entry(&file.media_path_id)
            .or_default()
            .push(file);
    }
    for (media_path_id, files) in &by_media_path {
        let (incomplete, longer) = media_file::judged(connection, files, &title_of, listed)?;
        let row = |path: &LibraryPath| first.get(&(*media_path_id, path)).copied();
        for judged in incomplete {
            let Some(file) = row(&judged.path) else {
                continue;
            };
            match judged.why {
                Incomplete::UnderHalf {
                    listed_minutes,
                    found,
                } => add(
                    file,
                    FindingKind::Short,
                    Some((minutes(found.as_secs()), listed_minutes)),
                    None,
                    None,
                    Vec::new(),
                ),
                Incomplete::CannotOpen => {}
                why => add(
                    file,
                    FindingKind::Unreadable,
                    None,
                    Some(why.words()),
                    None,
                    Vec::new(),
                ),
            }
        }
        for judged in longer {
            if let Some(file) = row(&judged.path) {
                let found = minutes(judged.why.found.as_secs());
                let minutes = Some((found, judged.why.listed_minutes));
                add(file, FindingKind::Long, minutes, None, None, Vec::new());
            }
        }
    }
    for file in first.values() {
        if let Some(why) = file.tracks.as_ref().and_then(|tracks| tracks.no_audio()) {
            add(
                file,
                FindingKind::NoAudio,
                None,
                Some(why),
                None,
                Vec::new(),
            );
        }
    }
    let asked: HashSet<&TitleId> = title_ids.iter().copied().collect();
    let mut others: HashMap<&TitleId, Vec<Other>> = HashMap::new();
    let pairs = warning::not_merged_pairs(connection)?;
    for (one, other) in &pairs {
        for (this, that) in [(one, other), (other, one)] {
            if asked.contains(this) {
                let title = want::title(connection, that)?;
                let named = match title.year {
                    Some(year) => format!("{} {year}", title.name),
                    None => title.name,
                };
                let held = spotted(connection, media_file::live_of_title(connection, that)?)?;
                others.entry(this).or_default().push((named, held));
            }
        }
    }
    for file in first.values() {
        let Some(title_id) = title_of.get(&file.part_id) else {
            continue;
        };
        let Some(others) = others.get(title_id) else {
            continue;
        };
        let spot = Spot::of(&want::part(connection, &file.part_id)?);
        for (named, held) in others {
            let same: Vec<&MediaFile> = (held.iter())
                .filter(|(at, _)| *at == spot)
                .map(|(_, held)| held)
                .collect();
            if same.is_empty() {
                continue;
            }
            let mut files = vec![FileCopy::of(
                connection,
                facts_of,
                file,
                Some(title_id.clone()),
            )?];
            for held in same {
                let owner = want::part(connection, &held.part_id)?.title_id;
                files.push(FileCopy::of(connection, facts_of, held, Some(owner))?);
            }
            add(
                file,
                FindingKind::Duplicate,
                None,
                None,
                Some(named.clone()),
                files,
            );
        }
    }
    let mut by_title: HashMap<TitleId, Vec<Finding>> = HashMap::new();
    for (title_id, finding) in found {
        by_title.entry(title_id).or_default().push(finding);
    }
    for list in by_title.values_mut() {
        list.sort_by(|a, b| {
            (&a.media_path_id, &a.path, a.kind.as_str()).cmp(&(
                &b.media_path_id,
                &b.path,
                b.kind.as_str(),
            ))
        });
    }
    Ok(by_title)
}

/// Where a Part sits: a film's one Part, or an episode by season and number. Two Titles'
/// Parts at one spot are the same film or episode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Spot(Option<u32>, Option<u32>);

impl Spot {
    fn of(part: &bowerbird_core::Part) -> Self {
        Self(part.season, part.number)
    }
}

/// Each file's first row, by path, with its Part's spot.
fn spotted(
    connection: &Connection,
    files: Vec<MediaFile>,
) -> Result<Vec<(Spot, MediaFile)>, StoreError> {
    let mut seen = HashSet::new();
    let mut spotted = Vec::new();
    for file in files {
        if seen.insert((file.media_path_id.clone(), file.path.clone())) {
            spotted.push((Spot::of(&want::part(connection, &file.part_id)?), file));
        }
    }
    Ok(spotted)
}

fn minutes(seconds: u64) -> u32 {
    u32::try_from(seconds / 60).unwrap_or(u32::MAX)
}

/// The paths of `files` a person ignored.
fn ignored_of<'a>(
    connection: &Connection,
    files: &[&'a MediaFile],
) -> Result<HashSet<(&'a MediaPathId, &'a LibraryPath)>, StoreError> {
    let ids: Vec<&MediaFileId> = files.iter().map(|file| &file.id).collect();
    let mut statement = connection.prepare(
        "SELECT media_file_id FROM finding_ignored
         WHERE media_file_id IN (SELECT value FROM json_each(?1))",
    )?;
    let ignored: HashSet<MediaFileId> = statement
        .query_map([serde_json::to_string(&ids)?], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    Ok((files.iter())
        .filter(|file| ignored.contains(&file.id))
        .map(|file| (&file.media_path_id, &file.path))
        .collect())
}

/// A held file's Title and every live row at its path: what Ignore and Replace act on.
/// Refused when `media_file_id` is no live file.
pub fn held_file(
    connection: &Connection,
    media_file_id: &MediaFileId,
) -> Result<(TitleId, Vec<MediaFile>), StoreError> {
    let gone = || StoreError::NotFound(format!("media file {media_file_id}"));
    let named = media_file::live_by_id(connection, media_file_id)?.ok_or_else(gone)?;
    let title_id = want::part(connection, &named.part_id)?.title_id;
    let rows = (media_file::live_of_title(connection, &title_id)?.into_iter())
        .filter(|file| file.media_path_id == named.media_path_id && file.path == named.path)
        .collect();
    Ok((title_id, rows))
}

/// Ignore, or with `ignored` false Unignore, the file's findings.
pub fn set_ignored(
    connection: &Connection,
    rows: &[MediaFile],
    ignored: bool,
) -> Result<(), StoreError> {
    for row in rows {
        if ignored {
            connection.execute(
                "INSERT OR IGNORE INTO finding_ignored (media_file_id) VALUES (?1)",
                [&row.id],
            )?;
        } else {
            connection.execute(
                "DELETE FROM finding_ignored WHERE media_file_id = ?1",
                [&row.id],
            )?;
        }
    }
    Ok(())
}

/// Marks the file as one a person asked to Replace.
pub fn ask_replace(connection: &Connection, rows: &[MediaFile]) -> Result<(), StoreError> {
    for row in rows {
        connection.execute(
            "INSERT OR IGNORE INTO replace_asked (media_file_id) VALUES (?1)",
            [&row.id],
        )?;
    }
    Ok(())
}

/// Whether the Part's live file is one a person asked to Replace.
pub(crate) fn replace_asked_of_part(
    connection: &Connection,
    part_id: &PartId,
) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM media_file JOIN replace_asked
                 ON replace_asked.media_file_id = media_file.id
             WHERE media_file.part_id = ?1
                 AND json_extract(media_file.body, '$.replaced_by') IS NULL
                 AND json_extract(media_file.body, '$.gone_at') IS NULL)",
        [part_id],
        |row| row.get(0),
    )?)
}

/// One the Library holds or a video beside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FileAt {
    pub media_path_id: MediaPathId,
    pub path: LibraryPath,
}

/// What [`keep`] did, for its caller to finish once the transaction commits.
#[derive(Debug, Default)]
pub struct Kept {
    /// The kept file's Title.
    pub title_id: Option<TitleId>,
    /// Files to delete with [`guard::delete`].
    pub cleared: Vec<Cleared>,
    /// The Titles a drop left with no file, removed.
    pub removed: Vec<TitleId>,
    pub logged: Vec<LoggedEvent>,
}

/// The headers of the file to keep; [`keep`] refuses one that is not there.
pub async fn read_kept(
    reader: &dyn ContainerReader,
    library_config: &LibraryConfig,
    kept: &FileAt,
) -> FileRead {
    let library = library_config.library();
    let media_path = (library.as_ref()).and_then(|library| library.media_path(&kept.media_path_id));
    match media_path {
        Some(media_path) => FileRead::of(reader, &media_path.path, &kept.path).await,
        None => FileRead::failed("no such Media path"),
    }
}

/// `file.keep`: `kept` becomes the file of its film or episode and each of `dropped`
/// leaves the Library. With a `guard`, `storage.delete_files_of_removed_titles` is on and a dropped file
/// is deleted; without, it is marked gone and its path ignored, so no scan takes it in again.
/// A video the Library did not hold, kept, is recorded for the dropped files' Parts as `read`
/// found it. A Part
/// of another Title that loses its file is skipped, so nothing searches for it; a Title left
/// with no file is removed, and the `not_merged` of the two closes. `Err` names a refusal;
/// nothing changes then: `kept` is not on disk or is one of `dropped` under another
/// spelling, or a dropped file is not known as a copy of what `kept` holds.
pub fn keep(
    connection: &Connection,
    library: &Library,
    guard: Option<&Guard>,
    kept: &FileAt,
    read: &FileRead,
    dropped: &[FileAt],
    by: &str,
) -> Result<Result<Kept, String>, StoreError> {
    if dropped.is_empty() || dropped.contains(kept) {
        return Ok(Err("drops no other file".to_owned()));
    }
    for at in std::iter::once(kept).chain(dropped) {
        if let Err(error) = check_path(&at.path) {
            return Ok(Err(error.message));
        }
    }
    let on_disk = match kept_on_disk(library, kept) {
        Ok(metadata) => metadata,
        Err(refused) => return Ok(Err(refused)),
    };
    for at in dropped {
        match metadata(library, at) {
            // Hard links too: dropping one frees nothing, and a mount can show one name twice.
            Ok(Some(found)) if Identity::from(&found) == Identity::from(&on_disk) => {
                return Ok(Err(format!("{} and {} are one file", kept.path, at.path)));
            }
            Ok(_) => {}
            Err(error) => return Ok(Err(format!("{}: {error}", at.path))),
        }
    }
    let kept_rows = media_file::live_rows_at(connection, &kept.media_path_id, &kept.path)?;
    let mut dropped_rows = Vec::new();
    let mut unrecorded = Vec::new();
    for at in dropped {
        let rows = media_file::live_rows_at(connection, &at.media_path_id, &at.path)?;
        if rows.is_empty() {
            unrecorded.push(at);
        }
        dropped_rows.extend(rows);
    }
    let Some(first) = kept_rows.first().or(dropped_rows.first()) else {
        return Ok(Err("neither file is in the Library".to_owned()));
    };
    let part = want::part(connection, &first.part_id)?;
    let (title_id, spot) = (part.title_id.clone(), Spot::of(&part));
    // The Parts each second video was listed beside.
    let mut listed: Vec<Vec<PartId>> = Vec::new();
    for at in (unrecorded.iter().copied()).chain(kept_rows.is_empty().then_some(kept)) {
        let beside = listed_beside(connection, at)?;
        if !beside.contains(&part.id) {
            return Ok(Err(format!(
                "{} is not listed as a second video of the same film or episode; scan again",
                at.path
            )));
        }
        listed.push(beside);
    }
    let pairs = warning::not_merged_pairs(connection)?;
    for row in &dropped_rows {
        let other = want::part(connection, &row.part_id)?;
        // Every film sits at one spot, so another Title's file must be a known duplicate.
        let duplicate = other.title_id == title_id
            || listed.iter().any(|beside| beside.contains(&other.id))
            || pairs.iter().any(|(one, two)| {
                (one == &title_id && *two == other.title_id)
                    || (two == &title_id && *one == other.title_id)
            });
        if Spot::of(&other) != spot || !duplicate {
            return Ok(Err(format!("{} is not the same film or episode", row.path)));
        }
        if row.piece.is_some() && kept_rows.iter().any(|held| held.part_id == row.part_id) {
            return Ok(Err(format!("{} is a piece of the same film", row.path)));
        }
    }
    let mut done = Kept {
        title_id: Some(title_id.clone()),
        ..Kept::default()
    };
    if let Some(guard) = guard {
        let going: Vec<MediaFileId> = dropped_rows.iter().map(|row| row.id.clone()).collect();
        for row in &dropped_rows {
            match guard::clear(connection, guard, &row.id, &row.part_id, &going)? {
                Clearance::Delete(cleared) => done.cleared.push(cleared),
                Clearance::Keep => {}
                Clearance::Refused(reason) => return Ok(Err(reason)),
            }
        }
        for at in &unrecorded {
            match guard::clear_unrecorded(connection, guard, &at.media_path_id, &at.path)? {
                Clearance::Delete(cleared) => done.cleared.push(cleared),
                Clearance::Keep => {}
                Clearance::Refused(reason) => return Ok(Err(reason)),
            }
            connection.execute(
                "DELETE FROM library_unmatched WHERE media_path_id = ?1 AND path = ?2",
                (at.media_path_id.as_str(), at.path.as_str()),
            )?;
        }
    } else {
        for at in dropped {
            connection.execute(
                "INSERT OR IGNORE INTO library_ignored (media_path_id, path) VALUES (?1, ?2)",
                (at.media_path_id.as_str(), at.path.as_str()),
            )?;
        }
    }
    for row in &dropped_rows {
        media_file::mark_gone(
            connection,
            &row.media_path_id,
            std::slice::from_ref(&row.path),
        )?;
    }
    if kept_rows.is_empty() {
        let mut parts: Vec<&PartId> = dropped_rows.iter().map(|row| &row.part_id).collect();
        parts.dedup();
        for part_id in parts {
            let file = beside_file(connection, part_id, kept, on_disk.len(), &read.found)?;
            media_file::record(connection, &file)?;
        }
        let (media_path_id, path) = (&kept.media_path_id, &kept.path);
        media_file::fill_read(connection, media_path_id, path, &read.found, read.modified)?;
        connection.execute(
            "DELETE FROM library_unmatched WHERE media_path_id = ?1 AND path = ?2",
            (kept.media_path_id.as_str(), kept.path.as_str()),
        )?;
    }
    let mut losers: Vec<TitleId> = Vec::new();
    for row in &dropped_rows {
        let part = want::part(connection, &row.part_id)?;
        if part.title_id == title_id {
            continue;
        }
        want::set_part_state(connection, &part.id, PartState::Skipped)?;
        if !losers.contains(&part.title_id) {
            losers.push(part.title_id);
        }
    }
    for loser in losers {
        done.logged.extend(warning::close_not_merged_between(
            connection, &title_id, &loser,
        )?);
        if media_file::live_of_title(connection, &loser)?.is_empty() {
            done.logged
                .extend(want::remove_title(connection, &loser, by)?.1);
            done.removed.push(loser);
        }
    }
    Ok(Ok(done))
}

/// What is at `at`, its symlinks followed; `None` when nothing is, or its Media path left the
/// Config.
fn metadata(library: &Library, at: &FileAt) -> std::io::Result<Option<Metadata>> {
    let Some(media_path) = library.media_path(&at.media_path_id) else {
        return Ok(None);
    };
    match std::fs::metadata(media_path.path.join(at.path.as_str())) {
        Ok(found) => Ok(Some(found)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// The file to keep, or why nothing may be dropped for it.
fn kept_on_disk(library: &Library, kept: &FileAt) -> Result<Metadata, String> {
    let path = &kept.path;
    let outside = |media_path: &MediaPath| {
        confined::leads_outside(&media_path.path, &media_path.path.join(path.as_str()))
    };
    if library.media_path(&kept.media_path_id).is_some_and(outside) {
        return Err(format!("{path} leads out of its Media path"));
    }
    match metadata(library, kept) {
        Ok(Some(found)) if !found.is_file() => Err(format!("{path} is not a file")),
        Ok(Some(found)) if found.len() == 0 => Err(format!("{path} is empty")),
        Ok(Some(found)) => Ok(found),
        Ok(None) => Err(format!("{path} is not on disk")),
        Err(error) => Err(format!("{path}: {error}")),
    }
}

/// The Parts holding the film or episode `at` was listed a second video of; empty when the
/// last scan did not list it as one.
fn listed_beside(connection: &Connection, at: &FileAt) -> Result<Vec<PartId>, StoreError> {
    let body: Option<String> = connection
        .query_row(
            "SELECT body FROM library_unmatched WHERE media_path_id = ?1 AND path = ?2",
            (at.media_path_id.as_str(), at.path.as_str()),
            |row| row.get(0),
        )
        .optional()?;
    let Some(body) = body else {
        return Ok(Vec::new());
    };
    let listed: MediaPathUnmatched = record::decode("library_unmatched", at.path.as_str(), &body)?;
    Ok(if listed.reason == Unmatchable::ExtraVideo {
        listed.held_parts
    } else {
        Vec::new()
    })
}

/// A video beside `part_id`'s file as that Part's, its quality from its name and `read`.
pub(crate) fn beside_file(
    connection: &Connection,
    part_id: &PartId,
    at: &FileAt,
    bytes: u64,
    read: &Result<Option<Container>, ReadFailure>,
) -> Result<NewMediaFile, StoreError> {
    let part = want::part(connection, part_id)?;
    let name = at
        .path
        .as_str()
        .rsplit('/')
        .next()
        .unwrap_or(at.path.as_str());
    let parsed = if part.season.is_some() {
        ShowParser.parse_file(name)
    } else {
        FilmParser.parse_file(name)
    };
    Ok(NewMediaFile {
        part_id: part_id.clone(),
        media_path_id: at.media_path_id.clone(),
        path: at.path.clone(),
        bytes,
        quality: parsed.quality,
        resolution: media_file::resolution_read(read),
        revision: parsed.revision,
        unchecked: media_file::unchecked_on_disk(&at.path),
        judged_bytes: None,
        header: Header::default(),
        tracks: None,
        piece: None,
    })
}
