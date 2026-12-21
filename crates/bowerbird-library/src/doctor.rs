//! Library Doctor (#2928): a held file that a check Bowerbird already has judges wrong, read
//! for a page of Titles, and what a person did about it: Ignore or Replace. It adds no
//! judgment of its own.

use std::collections::{BTreeMap, HashMap, HashSet};

use bowerbird_core::id::{MediaFileId, MediaPathId, PartId, TitleId};
use bowerbird_core::store::StoreError;
use bowerbird_core::{Incomplete, LibraryPath, text_enum};
use bowerbird_wants::{want, warning};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::Serialize;

use crate::media_file::{self, MediaFile};

text_enum! {
    /// What is wrong with a held file.
    pub enum FindingKind ("finding") {
        /// A film under half its listed time ([`Incomplete`]'s rule).
        Short = "short",
        /// A film half again its listed time or more ([`bowerbird_core::Longer`]'s rule).
        Long = "long",
        /// Its headers do not read as video, or it is empty or cut short.
        Unreadable = "unreadable",
        /// No audio track, or only commentary (5.43's rule on a held file).
        NoAudio = "no_audio",
        /// Another Title holds one of its Title's ids and the two could not merge: an open
        /// `not_merged` names them.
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
    /// A person set the file's findings aside; it no longer counts.
    pub ignored: bool,
}

/// Each Title's findings, its files in path order. A file that will not open is left out: as
/// 8.1 says, that is most often a mount, not a broken file.
pub fn findings(
    connection: &Connection,
    title_ids: &[&TitleId],
    listed: &media_file::Listed,
) -> Result<HashMap<TitleId, Vec<Finding>>, StoreError> {
    let files = media_file::found_of_titles(connection, title_ids)?;
    let title_of = titles_of_parts(connection, &files)?;
    // A file's first row, by path.
    let mut first: BTreeMap<(&MediaPathId, &LibraryPath), &MediaFile> = BTreeMap::new();
    for file in &files {
        first
            .entry((&file.media_path_id, &file.path))
            .or_insert(file);
    }
    let ignored = ignored_of(connection, &files)?;
    let mut found: Vec<(TitleId, Finding)> = Vec::new();
    let mut add = |file: &MediaFile, kind, minutes: Option<(u32, u32)>, reason, other| {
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
                ignored: ignored.contains(&(&file.media_path_id, &file.path)),
            },
        ));
    };
    // The judged files of each Media path, as a scan judges them.
    let mut by_media_path: BTreeMap<&MediaPathId, Vec<MediaFile>> = BTreeMap::new();
    for file in &files {
        by_media_path
            .entry(&file.media_path_id)
            .or_default()
            .push(file.clone());
    }
    for (media_path_id, files) in &by_media_path {
        let (incomplete, longer) = media_file::judged(connection, files, listed)?;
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
                ),
                Incomplete::CannotOpen => {}
                why => add(file, FindingKind::Unreadable, None, Some(why.words()), None),
            }
        }
        for judged in longer {
            if let Some(file) = row(&judged.path) {
                let found = minutes(judged.why.found.as_secs());
                let minutes = Some((found, judged.why.listed_minutes));
                add(file, FindingKind::Long, minutes, None, None);
            }
        }
    }
    for file in first.values() {
        if let Some(why) = file.tracks.as_ref().and_then(|tracks| tracks.no_audio()) {
            add(file, FindingKind::NoAudio, None, Some(why), None);
        }
    }
    let asked: HashSet<&TitleId> = title_ids.iter().copied().collect();
    let mut others: HashMap<&TitleId, Vec<String>> = HashMap::new();
    let pairs = warning::not_merged_pairs(connection)?;
    for (one, other) in &pairs {
        for (this, that) in [(one, other), (other, one)] {
            if asked.contains(this) {
                let that = want::title(connection, that)?;
                let named = match that.year {
                    Some(year) => format!("{} {year}", that.name),
                    None => that.name,
                };
                others.entry(this).or_default().push(named);
            }
        }
    }
    for file in first.values() {
        let Some(title_id) = title_of.get(&file.part_id) else {
            continue;
        };
        for other in others.get(title_id).into_iter().flatten() {
            add(
                file,
                FindingKind::Duplicate,
                None,
                None,
                Some(other.clone()),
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

fn minutes(seconds: u64) -> u32 {
    u32::try_from(seconds / 60).unwrap_or(u32::MAX)
}

fn titles_of_parts(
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

/// The paths of `files` a person ignored.
fn ignored_of<'a>(
    connection: &Connection,
    files: &'a [MediaFile],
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
