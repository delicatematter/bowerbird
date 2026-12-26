//! Watch data: per Title, when a player last played it and how many of its held
//! Parts were played. Each `watch_sync` pass replaces the table whole, so a play a person
//! took back in the player goes too.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use bowerbird_core::id::TitleId;
use bowerbird_core::store::{StoreError, record};
use bowerbird_core::{ExternalIds, Kind, Title, WatchHistory, WatchedEpisode, date};
use rusqlite::{Connection, OptionalExtension as _};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A Title's watch data, stored and served alike.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WatchData {
    /// RFC 3339, UTC: the latest play by any user; null when it was marked played with no
    /// play.
    #[serde(default)]
    pub at: Option<String>,
    /// Its held Parts played: 1 for a watched film; for a show, of its `parts_available`.
    #[serde(default)]
    pub parts: u32,
}

/// What a syncing player says of a Title it holds, beside [`WatchData`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnPlayer {
    /// RFC 3339, UTC: the latest play by any user, one not finished too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// Someone played some of it.
    #[serde(default)]
    pub begun: bool,
    /// Those who did, by name; a Plex names nobody.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub users: BTreeSet<String>,
}

/// A held episode as matching reads it.
struct HeldEpisode {
    season: Option<u32>,
    number: Option<u32>,
    tvdb_id: Option<u64>,
}

impl HeldEpisode {
    /// By TheTVDB's id when both hold one, else by season and number.
    fn is(&self, played: &WatchedEpisode) -> bool {
        if let (Some(held), Some(played)) = (self.tvdb_id, played.tvdb_id) {
            return held == played;
        }
        let (Some(season), Some(number), Some(first)) = (self.season, self.number, played.number)
        else {
            return false;
        };
        played.season == Some(season)
            && (first..=played.last_number.unwrap_or(first).max(first)).contains(&number)
    }
}

/// Titles of one Kind by each id they hold, so an item finds its Title without a scan.
#[derive(Default)]
struct ByIds<'a> {
    tmdb: HashMap<u64, Vec<&'a Title>>,
    imdb: HashMap<&'a str, Vec<&'a Title>>,
    tvdb: HashMap<u64, Vec<&'a Title>>,
}

impl<'a> ByIds<'a> {
    fn of(titles: &'a [Title], kind: Kind) -> Self {
        let mut by = Self::default();
        for title in titles.iter().filter(|title| title.kind == kind) {
            if let Some(id) = title.ids.tmdb_id {
                by.tmdb.entry(id).or_default().push(title);
            }
            if let Some(id) = &title.ids.imdb_id {
                by.imdb.entry(id).or_default().push(title);
            }
            if let Some(id) = title.ids.tvdb_id {
                by.tvdb.entry(id).or_default().push(title);
            }
        }
        by
    }

    /// The Titles sharing an id with `ids` and holding none that differs; never by name.
    fn matching(&self, ids: &ExternalIds) -> Vec<&'a Title> {
        let found = [
            ids.tmdb_id.and_then(|id| self.tmdb.get(&id)),
            ids.imdb_id.as_deref().and_then(|id| self.imdb.get(id)),
            ids.tvdb_id.and_then(|id| self.tvdb.get(&id)),
        ];
        let mut seen = HashSet::new();
        (found.into_iter().flatten().flatten())
            .filter(|title| !title.ids.conflicts(ids) && seen.insert(&title.id))
            .copied()
            .collect()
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
    let films = ByIds::of(&titles, Kind::Film);
    let shows = ByIds::of(&titles, Kind::Show);
    // A Title watched: its latest play, and for a show its played episodes.
    let mut played: HashMap<&TitleId, (Option<i64>, Vec<&WatchedEpisode>)> = HashMap::new();
    for film in &history.films {
        for title in films.matching(&film.ids) {
            let entry = played.entry(&title.id).or_default();
            // `None` sorts first: a dated play wins.
            entry.0 = entry.0.max(film.at);
        }
    }
    for show in &history.shows {
        for title in shows.matching(&show.ids) {
            let entry = played.entry(&title.id).or_default();
            for episode in &show.episodes {
                entry.0 = entry.0.max(episode.at);
                entry.1.push(episode);
            }
        }
    }
    let ids: Vec<&str> = played.keys().map(|id| id.as_str()).collect();
    let held = held_episodes(&transaction, &ids)?;
    let kinds: HashMap<&TitleId, Kind> = (titles.iter())
        .map(|title| (&title.id, title.kind))
        .collect();
    let mut rows: BTreeMap<TitleId, WatchData> = BTreeMap::new();
    for (title_id, (at, episodes)) in &played {
        let parts = match kinds.get(title_id) {
            Some(Kind::Film) => 1,
            _ => (held
                .get(*title_id)
                .map(Vec::as_slice)
                .unwrap_or_default()
                .iter())
            .filter(|held| episodes.iter().any(|played| held.is(played)))
            .count(),
        };
        let watched = WatchData {
            at: at.map(date::timestamp),
            parts: u32::try_from(parts).unwrap_or(u32::MAX),
        };
        rows.insert((*title_id).clone(), watched);
    }
    let before = all(&transaction)?;
    transaction.execute("DELETE FROM watched", [])?;
    for (title_id, watched) in &rows {
        transaction.execute(
            "INSERT INTO watched (title_id, body) VALUES (?1, ?2)",
            (title_id.as_str(), serde_json::to_string(watched)?),
        )?;
    }
    let on_player = on_player(history, &films, &shows);
    transaction.execute("DELETE FROM on_player", [])?;
    for (title_id, seen) in &on_player {
        record::put(
            &transaction,
            "on_player",
            "title_id",
            title_id.as_str(),
            seen,
        )?;
    }
    transaction.commit()?;
    Ok(Stored {
        titles: rows.len(),
        changed: before != rows,
    })
}

fn on_player(
    history: &WatchHistory,
    films: &ByIds<'_>,
    shows: &ByIds<'_>,
) -> BTreeMap<TitleId, OnPlayer> {
    let of_kind = |kind| if kind == Kind::Film { films } else { shows };
    let mut seen: BTreeMap<TitleId, OnPlayer> = BTreeMap::new();
    for (kind, ids) in &history.present {
        for title in of_kind(*kind).matching(ids) {
            seen.entry(title.id.clone()).or_default();
        }
    }
    let played = (history.films.iter())
        .map(|film| (Kind::Film, &film.ids, film.at, &film.user))
        .chain((history.shows.iter()).map(|show| {
            let at = show.episodes.iter().filter_map(|episode| episode.at).max();
            (Kind::Show, &show.ids, at, &show.user)
        }))
        .chain((history.started.iter()).map(|one| (one.kind, &one.ids, one.at, &one.user)));
    for (kind, ids, at, user) in played {
        for title in of_kind(kind).matching(ids) {
            let one = seen.entry(title.id.clone()).or_default();
            one.begun = true;
            // Every timestamp is of one length and zone, so the latest sorts last.
            one.at = one.at.take().max(at.map(date::timestamp));
            one.users.extend(user.clone());
        }
    }
    seen
}

/// Keeps whether the last pass read every player: `None` while none syncs.
pub fn set_fresh(connection: &Connection, fresh: Option<bool>) -> Result<(), StoreError> {
    connection.execute("DELETE FROM plays_read", [])?;
    if let Some(fresh) = fresh {
        connection.execute("INSERT INTO plays_read (id, fresh) VALUES (1, ?1)", [fresh])?;
    }
    Ok(())
}

/// Whether what is stored is what every syncing player last said.
pub fn is_fresh(connection: &Connection) -> Result<bool, StoreError> {
    let fresh = connection
        .query_row("SELECT fresh FROM plays_read", [], |row| row.get(0))
        .optional()?;
    Ok(fresh.unwrap_or(false))
}

/// Every Title a syncing player holds.
pub fn players(connection: &Connection) -> Result<HashMap<TitleId, OnPlayer>, StoreError> {
    let mut statement = connection.prepare("SELECT title_id, body FROM on_player")?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, TitleId>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut players = HashMap::new();
    for row in rows {
        let (id, body) = row?;
        let read = record::decode("on_player", id.as_str(), &body)?;
        players.insert(id, read);
    }
    Ok(players)
}

pub fn all(connection: &Connection) -> Result<BTreeMap<TitleId, WatchData>, StoreError> {
    let mut statement = connection.prepare("SELECT title_id, body FROM watched")?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, TitleId>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut all = BTreeMap::new();
    for row in rows {
        let (id, body) = row?;
        let read: WatchData = record::decode("watched", id.as_str(), &body)?;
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

/// The stored watch data of each of `title_ids` watched.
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
        let read: WatchData = record::decode("watched", id.as_str(), &body)?;
        watched.insert(id, read);
    }
    Ok(watched)
}
