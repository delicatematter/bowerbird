//! What is missing here, before a Tracker is added, which starts a search for all of it, and how
//! much of what Radarr and Sonarr brought in is found. They hold each file whose cutoff they state
//! ([`FileCutoff`](crate::import::FileCutoff)), which both do for every file.

use std::collections::{BTreeMap, HashMap, HashSet};

use bowerbird_core::id::{MediaPathId, TitleId};
use bowerbird_core::store::StoreError;
use bowerbird_core::{Library, PartNumber, Title};
use bowerbird_library::media_path_choice;
use bowerbird_titles::want;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::Serialize;

use crate::ComparedPart;
use crate::their_nothing;

/// What is missing here, beside what Radarr and Sonarr hold.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct LibraryCompared {
    /// Those with anything to count.
    pub media_paths: Vec<MediaPathCompared>,
    /// Open wants not matched yet: `missing` counts theirs once they are.
    pub not_matched: u32,
    /// Whether an import read all a Radarr or a Sonarr holds. Until then nothing here is
    /// theirs.
    pub read: bool,
}

/// One media path's films and episodes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct MediaPathCompared {
    /// Null for what no title here holds: its files lie under no media path.
    pub media_path_id: Option<MediaPathId>,
    /// Those Radarr or Sonarr has a file for.
    pub theirs: u32,
    /// Of `theirs`, those with a file here.
    pub found: u32,
    /// Wanted with no file here: what a search for the missing takes.
    pub missing: u32,
    /// The films and shows with any of `theirs` not `found`.
    pub titles_not_found: u32,
}

/// A Title removed here is not counted.
pub(crate) fn library_compared(
    connection: &Connection,
    library: &Library,
) -> Result<LibraryCompared, StoreError> {
    let held = their_nothing::held(connection)?;
    let read = held.is_some();
    let theirs: HashSet<ComparedPart> = held.unwrap_or_default().into_iter().collect();
    let known = want::known_titles(connection)?;
    let titles: Vec<Title> = known.into_iter().map(|known| known.title).collect();
    let ids: Vec<&TitleId> = titles.iter().map(|title| &title.id).collect();
    let placed = want::media_paths_of_titles(connection, &ids)?;
    let media_path_of: HashMap<&TitleId, Option<MediaPathId>> = titles
        .iter()
        .map(|title| {
            let placed = placed.get(&title.id).cloned().unwrap_or_default();
            let choice = media_path_choice::choose(library, title, &placed);
            (&title.id, choice.map(|choice| choice.media_path_id))
        })
        .collect();
    let mut by_ids: HashMap<(bool, u64), &Title> = HashMap::new();
    for title in &titles {
        let Some(key) = key_of(title) else { continue };
        // One asked for again beside its removed Title.
        let same = by_ids.entry(key).or_insert(title);
        if same.removed {
            *same = title;
        }
    }
    let here = held_here(connection)?;
    let mut compared: BTreeMap<Option<MediaPathId>, MediaPathCompared> = BTreeMap::new();
    let mut not_found: HashSet<(bool, u64)> = HashSet::new();
    for part in &theirs {
        let (key, number) = match *part {
            ComparedPart::Film { tmdb_id } => ((false, tmdb_id), None),
            ComparedPart::Episode {
                tvdb_id,
                season,
                number,
            } => ((true, tvdb_id), Some(PartNumber { season, number })),
        };
        let title = by_ids.get(&key);
        if title.is_some_and(|title| title.removed) {
            continue;
        }
        let media_path_id = title.and_then(|title| media_path_of.get(&title.id).cloned()?);
        let row = compared.entry(media_path_id).or_default();
        row.theirs += 1;
        let found = title.is_some_and(|title| here.contains(&(title.id.clone(), number)));
        row.found += u32::from(found);
        row.titles_not_found += u32::from(!found && not_found.insert(key));
    }
    for wanted in want::missing(connection)? {
        let media_path_id = media_path_of.get(&wanted.part.title_id).cloned().flatten();
        compared.entry(media_path_id).or_default().missing += 1;
    }
    let rows = compared
        .into_iter()
        .map(|(media_path_id, row)| MediaPathCompared {
            media_path_id,
            ..row
        });
    Ok(LibraryCompared {
        media_paths: rows.collect(),
        not_matched: want::wants_waiting(connection)?,
        read,
    })
}

/// Whether it is a show, and its id at the source that holds its Kind.
fn key_of(title: &Title) -> Option<(bool, u64)> {
    let show = title.kind.is_show();
    let id = if show {
        title.ids.tvdb_id
    } else {
        title.ids.tmdb_id
    };
    Some((show, id?))
}

/// Every film and episode with a file on disk: its Title, and an episode's season and number.
fn held_here(
    connection: &Connection,
) -> Result<HashSet<(TitleId, Option<PartNumber>)>, StoreError> {
    let mut held = connection.prepare(
        "SELECT part.title_id, json_extract(part.body, '$.season'), json_extract(part.body, '$.number')
         FROM media_file CROSS JOIN part ON part.id = media_file.part_id
         WHERE json_extract(media_file.body, '$.replaced_by') IS NULL
             AND json_extract(media_file.body, '$.gone_at') IS NULL
             AND json_extract(media_file.body, '$.not_found') IS NOT 1",
    )?;
    let rows = held.query_map([], |row| {
        let number = match (row.get(1)?, row.get(2)?) {
            (Some(season), Some(number)) => Some(PartNumber { season, number }),
            _ => None,
        };
        Ok((row.get(0)?, number))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}
