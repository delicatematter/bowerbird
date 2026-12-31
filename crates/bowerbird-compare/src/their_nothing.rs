//! Why their side chose nothing for a film or episode: the quality cutoff of the file
//! their Sonarr or Radarr holds, as the last whole Import read it.

use crate::import::{FileCutoff, ImportSource, SourceItem};
use bowerbird_core::store::StoreError;
use bowerbird_core::{Kind, date};
use rusqlite::{Connection, OptionalExtension as _};

use crate::ComparedPart;

bowerbird_core::text_enum! {
    /// Why their side chose nothing where Bowerbird chose: no grab in their history, and
    /// what Compare knows of their file.
    pub enum TheirNothing ("their nothing") {
        /// Their file meets its quality cutoff: they look for nothing better.
        Met = "met",
        /// They look for better.
        NotMet = "not_met",
        /// They hold no file.
        NoFile = "no_file",
        /// Compare has not read their file for it: no whole read yet, or no ids to join.
        NotRead = "not_read",
        /// No Sonarr or Radarr is stored for its Kind.
        NotConnected = "not_connected",
    }
}

/// The source that holds `part`'s Kind.
pub(crate) fn source_of(part: &ComparedPart) -> ImportSource {
    match part {
        ComparedPart::Film { .. } => ImportSource::Radarr,
        ComparedPart::Episode { .. } => ImportSource::Sonarr,
    }
}

/// What an Import read of its sources' films and shows.
#[derive(Debug, Default)]
pub(crate) struct TheirRead {
    cutoffs: Vec<FileCutoff>,
    titles: Vec<(ImportSource, u64)>,
}

impl TheirRead {
    pub(crate) fn add(&mut self, item: &SourceItem) {
        self.cutoffs.extend(FileCutoff::of(item));
        let (source, id) = match item.kind {
            Kind::Film => (ImportSource::Radarr, item.ids.tmdb_id),
            Kind::Show => (ImportSource::Sonarr, item.ids.tvdb_id),
        };
        if let Some(id) = id {
            self.titles.push((source, id));
        }
    }
}

/// Keeps what was read of `source`, read at `read_at`, in one transaction. A whole read replaces
/// what was kept, so a file they deleted reads no file; a read stopped short only adds and
/// updates.
pub(crate) fn keep(
    connection: &mut Connection,
    source: ImportSource,
    read: &TheirRead,
    whole: bool,
    read_at: i64,
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    if whole {
        transaction.execute(
            "DELETE FROM compare_cutoff WHERE source = ?1",
            [source.as_str()],
        )?;
        transaction.execute(
            "INSERT INTO compare_cutoff_read (source, read_at) VALUES (?1, ?2)
             ON CONFLICT (source) DO UPDATE SET read_at = excluded.read_at",
            (source.as_str(), date::timestamp(read_at)),
        )?;
        transaction.execute(
            "DELETE FROM import_title WHERE source = ?1",
            [source.as_str()],
        )?;
        for (_, id) in read.titles.iter().filter(|(of, _)| *of == source) {
            let Ok(id) = i64::try_from(*id) else { continue };
            transaction.execute(
                "INSERT OR REPLACE INTO import_title (source, external_id) VALUES (?1, ?2)",
                (source.as_str(), id),
            )?;
        }
    }
    {
        let mut upsert = transaction.prepare(
            "INSERT INTO compare_cutoff (source, part, met) VALUES (?1, ?2, ?3)
             ON CONFLICT (source, part) DO UPDATE SET met = excluded.met",
        )?;
        for cutoff in &read.cutoffs {
            for part in parts(cutoff)
                .into_iter()
                .filter(|part| source_of(part) == source)
            {
                upsert.execute((source.as_str(), serde_json::to_string(&part)?, cutoff.met))?;
            }
        }
    }
    transaction.commit()?;
    Ok(())
}

/// Every film and episode a source held a file for at its last whole read; `None` before one.
pub(crate) fn held(connection: &Connection) -> Result<Option<Vec<ComparedPart>>, StoreError> {
    let read: bool = connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM compare_cutoff_read)",
        [],
        |row| row.get(0),
    )?;
    if !read {
        return Ok(None);
    }
    let mut held = connection.prepare(
        "SELECT part FROM compare_cutoff WHERE source IN (SELECT source FROM compare_cutoff_read)",
    )?;
    let mut parts = Vec::new();
    for part in held.query_map([], |row| row.get::<_, String>(0))? {
        parts.push(serde_json::from_str(&part?)?);
    }
    Ok(Some(parts))
}

/// The ids a file's cutoff is kept under: its film, or each of its episodes.
fn parts(cutoff: &FileCutoff) -> Vec<ComparedPart> {
    match (cutoff.kind, cutoff.ids.tmdb_id, cutoff.ids.tvdb_id) {
        (Kind::Film, Some(tmdb_id), _) => vec![ComparedPart::Film { tmdb_id }],
        (Kind::Show, _, Some(tvdb_id)) => (cutoff.episodes.iter())
            .map(|episode| ComparedPart::Episode {
                tvdb_id,
                season: episode.season,
                number: episode.number,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Whether an import has read all `source` holds.
pub(crate) fn read_whole(
    connection: &Connection,
    source: ImportSource,
) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM compare_cutoff_read WHERE source = ?1)",
        [source.as_str()],
        |row| row.get(0),
    )?)
}

/// Their word for `part`, from the source that holds its Kind: not read before that
/// source's first whole read, when a missing row means only that nothing was read.
pub(crate) fn of(connection: &Connection, part: &ComparedPart) -> Result<TheirNothing, StoreError> {
    if !read_whole(connection, source_of(part))? {
        return Ok(TheirNothing::NotRead);
    }
    let source = source_of(part).as_str();
    let met: Option<bool> = connection
        .query_row(
            "SELECT met FROM compare_cutoff WHERE source = ?1 AND part = ?2",
            (source, serde_json::to_string(part)?),
            |row| row.get(0),
        )
        .optional()?;
    Ok(match met {
        Some(true) => TheirNothing::Met,
        Some(false) => TheirNothing::NotMet,
        None => TheirNothing::NoFile,
    })
}
