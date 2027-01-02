//! Watch data: per Title a player lists, when it was last played and how many of its held
//! Parts were played, and the same per season. Each `watch_sync` pass replaces the table whole,
//! so a play a person took back in the player goes too.

use std::collections::{BTreeMap, HashMap};

use bowerbird_core::id::TitleId;
use bowerbird_core::store::{StoreError, record};
use bowerbird_core::{Kind, WatchHistory, WatchedEpisode, date};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::by_ids::ByIds;

/// A title's plays, as pages read them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WatchData {
    /// RFC 3339, UTC: the latest play by any user; null when it was marked played with no
    /// play.
    #[schemars(with = "Option<bowerbird_core::Timestamp>")]
    pub at: Option<String>,
    /// Its held parts played: 1 for a watched film; for a show, of its `parts_available`.
    pub parts: u32,
}

/// A `watched` row. A page reads only its [`WatchData`], and only once something was played.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct StoredWatch {
    #[serde(flatten)]
    data: WatchData,
    /// A player lists it and nobody played any of it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    never_played: bool,
    /// Those with a held episode a player lists; none for a film.
    seasons: Vec<SeasonPlays>,
}

/// The plays of one season's held episodes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeasonPlays {
    /// `None` for episodes with no season.
    pub season: Option<u32>,
    /// Held episodes played.
    pub played: u32,
    /// As [`WatchData::at`].
    pub at: Option<String>,
}

/// What the players say of one Title they list, for an Automation to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub played: bool,
    /// As [`WatchData::at`].
    pub at: Option<String>,
    /// Empty for a film.
    pub seasons: Vec<SeasonPlays>,
}

/// A held episode as matching reads it.
struct HeldEpisode {
    season: Option<u32>,
    number: Option<u32>,
    tvdb_id: Option<u64>,
}

impl HeldEpisode {
    /// By TheTVDB's id when both hold one, else by season and number.
    fn is(&self, listed: &WatchedEpisode) -> bool {
        if let (Some(held), Some(listed)) = (self.tvdb_id, listed.tvdb_id) {
            return held == listed;
        }
        let (Some(season), Some(number), Some(first)) = (self.season, self.number, listed.number)
        else {
            return false;
        };
        listed.season == Some(season)
            && (first..=listed.last_number.unwrap_or(first).max(first)).contains(&number)
    }
}

/// What one pass stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stored {
    /// Titles watched.
    pub titles: usize,
    /// The stored watch data differs from the pass before's.
    pub changed: bool,
}

/// Replaces the stored watch data with `history`'s, matched to the live Titles. An item no
/// Title matches is left out.
pub fn store(connection: &mut Connection, history: &WatchHistory) -> Result<Stored, StoreError> {
    let transaction = connection.transaction()?;
    let titles = crate::want::live_titles(&transaction)?;
    let (mut films, mut shows) = (ByIds::default(), ByIds::default());
    for title in &titles {
        let by_ids = if title.kind.is_show() {
            &mut shows
        } else {
            &mut films
        };
        by_ids.add(title.ids.clone(), &title.id);
    }
    // A Title a player lists: whether any of it was played, its latest play, and for a show its
    // episodes.
    let mut listed: HashMap<&TitleId, (bool, Option<i64>, Vec<&WatchedEpisode>)> = HashMap::new();
    for film in &history.films {
        for &title_id in films.same(&film.ids) {
            let entry = listed.entry(title_id).or_default();
            entry.0 |= film.played;
            // `None` sorts first: a dated play wins.
            entry.1 = entry.1.max(film.at);
        }
    }
    for show in &history.shows {
        for &title_id in shows.same(&show.ids) {
            let entry = listed.entry(title_id).or_default();
            for episode in &show.episodes {
                entry.0 |= episode.played;
                entry.1 = entry.1.max(episode.at);
                entry.2.push(episode);
            }
        }
    }
    let ids: Vec<&str> = listed.keys().map(|id| id.as_str()).collect();
    let held = held_episodes(&transaction, &ids)?;
    let kinds: HashMap<&TitleId, Kind> = (titles.iter())
        .map(|title| (&title.id, title.kind))
        .collect();
    let mut rows: BTreeMap<TitleId, StoredWatch> = BTreeMap::new();
    for (title_id, (played, at, episodes)) in &listed {
        let is_film = kinds.get(title_id) == Some(&Kind::Film);
        let held = held.get(*title_id).map(Vec::as_slice).unwrap_or_default();
        let seasons = if is_film {
            Vec::new()
        } else {
            seasons_of(held, episodes)
        };
        let row = StoredWatch {
            data: WatchData {
                at: at.map(date::timestamp),
                parts: match is_film {
                    true => u32::from(*played),
                    false => seasons.iter().map(|season| season.played).sum(),
                },
            },
            never_played: !played,
            seasons,
        };
        rows.insert((*title_id).clone(), row);
    }
    let before = all(&transaction)?;
    transaction.execute("DELETE FROM watched", [])?;
    for (title_id, watched) in &rows {
        transaction.execute(
            "INSERT INTO watched (title_id, body) VALUES (?1, ?2)",
            (title_id.as_str(), serde_json::to_string(watched)?),
        )?;
    }
    transaction.commit()?;
    Ok(Stored {
        titles: rows.values().filter(|row| !row.never_played).count(),
        changed: plays(&before) != plays(&rows),
    })
}

/// What pages show of `rows`.
fn plays(rows: &BTreeMap<TitleId, StoredWatch>) -> BTreeMap<&TitleId, &WatchData> {
    (rows.iter())
        .filter(|(_, row)| !row.never_played)
        .map(|(id, row)| (id, &row.data))
        .collect()
}

/// The plays of each season with a held episode the players list among `listed`.
fn seasons_of(held: &[HeldEpisode], listed: &[&WatchedEpisode]) -> Vec<SeasonPlays> {
    let mut seasons: BTreeMap<Option<u32>, (u32, Option<i64>)> = BTreeMap::new();
    for episode in held {
        let mut here = listed.iter().filter(|one| episode.is(one)).peekable();
        if here.peek().is_none() {
            continue;
        }
        let (played, at) = here.fold((false, None), |(played, at), one| {
            (played || one.played, one.at.max(at))
        });
        let season = seasons.entry(episode.season).or_default();
        season.0 += u32::from(played);
        season.1 = season.1.max(at);
    }
    (seasons.into_iter())
        .map(|(season, (played, at))| SeasonPlays {
            season,
            played,
            at: at.map(date::timestamp),
        })
        .collect()
}

fn all(connection: &Connection) -> Result<BTreeMap<TitleId, StoredWatch>, StoreError> {
    let mut statement = connection.prepare("SELECT title_id, body FROM watched")?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, TitleId>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut all = BTreeMap::new();
    for row in rows {
        let (id, body) = row?;
        let read: StoredWatch = record::decode("watched", id.as_str(), &body)?;
        all.insert(id, read);
    }
    Ok(all)
}

/// The episodes of `title_ids` holding a live file.
fn held_episodes(
    connection: &Connection,
    title_ids: &[&str],
) -> Result<HashMap<TitleId, Vec<HeldEpisode>>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT part.title_id, json_extract(part.body, '$.season'),
             json_extract(part.body, '$.number'), json_extract(part.body, '$.tvdb_id')
         FROM part WHERE part.title_id IN (SELECT value FROM json_each(?1))
         AND EXISTS (SELECT 1 FROM media_file WHERE media_file.part_id = part.id
             AND json_extract(media_file.body, '$.replaced_by') IS NULL
             AND json_extract(media_file.body, '$.gone_at') IS NULL)",
    )?;
    let rows = statement.query_map([serde_json::to_string(title_ids)?], |row| {
        Ok((
            row.get::<_, TitleId>(0)?,
            HeldEpisode {
                season: row.get(1)?,
                number: row.get(2)?,
                tvdb_id: row
                    .get::<_, Option<i64>>(3)?
                    .and_then(|id| u64::try_from(id).ok()),
            },
        ))
    })?;
    let mut held: HashMap<TitleId, Vec<HeldEpisode>> = HashMap::new();
    for row in rows {
        let (title_id, episode) = row?;
        held.entry(title_id).or_default().push(episode);
    }
    Ok(held)
}

/// The plays of each of `title_ids` watched.
pub fn of_titles(
    connection: &Connection,
    title_ids: &[TitleId],
) -> Result<HashMap<TitleId, WatchData>, StoreError> {
    let ids = serde_json::to_string(&title_ids.iter().map(TitleId::as_str).collect::<Vec<_>>())?;
    let mut statement = connection.prepare(
        "SELECT title_id, body FROM watched WHERE title_id IN (SELECT value FROM json_each(?1))",
    )?;
    let rows = statement.query_map([ids], |row| {
        Ok((row.get::<_, TitleId>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut watched = HashMap::new();
    for row in rows {
        let (id, body) = row?;
        let read: StoredWatch = record::decode("watched", id.as_str(), &body)?;
        if !read.never_played {
            watched.insert(id, read.data);
        }
    }
    Ok(watched)
}

/// What the players say of the Title; `None` unless one lists it.
pub fn listed(connection: &Connection, title_id: &TitleId) -> Result<Option<Listed>, StoreError> {
    let row: Option<StoredWatch> =
        record::get(connection, "watched", "title_id", title_id.as_str())?;
    Ok(row.map(|row| Listed {
        played: !row.never_played,
        at: row.data.at,
        seasons: row.seasons,
    }))
}
