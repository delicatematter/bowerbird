//! What setup shows before a Tracker is added, which starts a search for everything missing:
//! how much Bowerbird counts as missing, and which of it Radarr or Sonarr does not. They hold
//! each file whose cutoff they state ([`FileCutoff`](crate::import::FileCutoff)), which both do for every file.

use std::collections::{BTreeMap, HashMap, HashSet};

use bowerbird_core::id::{MediaPathId, TitleId};
use bowerbird_core::store::StoreError;
use bowerbird_core::{Kind, Library, Part, PartNumber, Title};
use bowerbird_library::media_path_choice;
use bowerbird_wants::want;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::Serialize;

use crate::ComparedPart;
use crate::their_nothing;

/// Titles a Media path lists in `only_here`; `only_here_titles` counts them all.
const LISTED: usize = 20;

/// What is missing here, beside what Radarr and Sonarr hold.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct LibraryCompared {
    /// Those with anything to count.
    pub media_paths: Vec<MediaPathCompared>,
    /// Open Wants not matched yet: `missing` counts theirs once they are.
    pub not_matched: u32,
    /// Whether an Import read all a Radarr or a Sonarr holds. Until then nothing here is
    /// theirs.
    pub read: bool,
}

bowerbird_core::text_enum! {
    /// Why a film or an episode is missing here and not in Radarr or Sonarr.
    pub enum OnlyHere ("only here") {
        /// They have a file for it, and none is known here.
        NotFound = "not_found",
        /// They do not hold the film or show at all.
        NotTheirs = "not_theirs",
    }
}

/// A Title with something missing here that is not missing in Radarr or Sonarr.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct TitleOnlyHere {
    pub title_id: TitleId,
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
    /// One for a film, else its episodes.
    pub parts: u32,
    pub cause: OnlyHere,
    /// The folder or file its files lie at, as Radarr or Sonarr sees it.
    pub path: Option<String>,
}

/// One Media path's films and episodes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct MediaPathCompared {
    /// Null for what no Title here holds: its files lie under no Media path.
    pub media_path_id: Option<MediaPathId>,
    /// Those Radarr or Sonarr has a file for.
    pub theirs: u32,
    /// Of `theirs`, those with a file here.
    pub found: u32,
    /// Wanted with no file here: what a search for the missing takes.
    pub missing: u32,
    /// Of `missing`, those missing in Radarr or Sonarr too.
    pub missing_there: u32,
    /// How many Titles the rest of `missing` is of.
    pub only_here_titles: u32,
    /// The first of them, most missing first.
    pub only_here: Vec<TitleOnlyHere>,
}

/// A Title removed here is not counted.
pub(crate) fn library_compared(
    connection: &Connection,
    library: &Library,
) -> Result<LibraryCompared, StoreError> {
    let held = their_nothing::held(connection)?;
    let read = held.is_some();
    let theirs: HashSet<ComparedPart> = held.unwrap_or_default().into_iter().collect();
    let their_titles: HashMap<(bool, u64), Option<String>> = their_nothing::titles(connection)?
        .into_iter()
        .map(|title| ((title.show, title.id), title.path))
        .collect();
    // A source not read says nothing of its Kind.
    let their_kinds: HashSet<bool> = their_titles.keys().map(|(show, _)| *show).collect();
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
    }
    let titles_by_id: HashMap<&TitleId, &Title> = titles.iter().map(|t| (&t.id, t)).collect();
    let mut only_here: HashMap<(&TitleId, OnlyHere), u32> = HashMap::new();
    for wanted in want::missing(connection)? {
        let title_id = &wanted.part.title_id;
        let media_path_id = media_path_of.get(title_id).cloned().flatten();
        let row = compared.entry(media_path_id).or_default();
        row.missing += 1;
        let title = titles_by_id.get(title_id).copied();
        let cause = title.and_then(|title| {
            let key = key_of(title).filter(|(show, _)| their_kinds.contains(show))?;
            if !their_titles.contains_key(&key) {
                return Some(OnlyHere::NotTheirs);
            }
            let part = part_of(key, &wanted.part)?;
            theirs.contains(&part).then_some(OnlyHere::NotFound)
        });
        match (title, cause) {
            (Some(title), Some(cause)) => *only_here.entry((&title.id, cause)).or_default() += 1,
            _ => row.missing_there += 1,
        }
    }
    for ((title_id, cause), parts) in only_here {
        let Some(title) = titles_by_id.get(title_id) else {
            continue;
        };
        let media_path_id = media_path_of.get(title_id).cloned().flatten();
        let row = compared.entry(media_path_id).or_default();
        row.only_here_titles += 1;
        row.only_here.push(TitleOnlyHere {
            title_id: title.id.clone(),
            kind: title.kind,
            name: title.name.clone(),
            year: title.year,
            parts,
            cause,
            path: key_of(title).and_then(|key| their_titles.get(&key).cloned().flatten()),
        });
    }
    for row in compared.values_mut() {
        row.only_here
            .sort_by(|a, b| (b.parts, &a.name, &a.title_id).cmp(&(a.parts, &b.name, &b.title_id)));
        row.only_here.truncate(LISTED);
    }
    let rows = compared
        .into_iter()
        .map(|(media_path_id, row)| MediaPathCompared {
            media_path_id,
            ..row
        });
    Ok(LibraryCompared {
        media_paths: rows.collect(),
        not_matched: want::not_matched(connection)?,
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

fn part_of((show, id): (bool, u64), part: &Part) -> Option<ComparedPart> {
    if !show {
        return Some(ComparedPart::Film { tmdb_id: id });
    }
    Some(ComparedPart::Episode {
        tvdb_id: id,
        season: part.season?,
        number: part.number?,
    })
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
