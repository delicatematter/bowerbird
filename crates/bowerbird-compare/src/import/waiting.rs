//! Setup's Import once its sources are read whole: it waits until every folder of theirs is seen,
//! and is kept in the store until all of it is in, so a restart asks for nothing twice
//! (BEHAVIORS.md 8.7).

use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_core::id::ProfileId;
use bowerbird_core::store::StoreError;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::import::import_source::ImportSource;
use crate::import::monitored::SourceItem;
use crate::import::operations::{ImportFound, SourceFound};
use crate::import::source_profile::ProfileMapped;
use crate::import::source_tag_rule::SourceTagRule;
use crate::import::unseen::{Looked, Read, UnseenFolder};

pub(crate) struct Waiting {
    pub kept: Kept,
    /// Each of the kept sources', in the same order.
    pub reads: Arc<Vec<Read>>,
    pub looked: Arc<Looked>,
}

/// The one row of `import_waiting`. Its items have a row each, and where its folders are is in
/// `import_root_folder` and `import_unseen_folder`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Kept {
    pub sources: Vec<KeptSource>,
    pub profile_id: ProfileId,
    pub by: Option<String>,
    pub typed: Vec<Typed>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct KeptSource {
    pub source: ImportSource,
    /// By the source's own id.
    pub profiles: BTreeMap<u64, ProfileMapped>,
    #[serde(default)]
    pub tag_rules: Vec<SourceTagRule>,
}

/// What a person last typed for a folder. One answered since is seen, so it no longer counts.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Typed {
    pub source: ImportSource,
    pub folder: String,
    /// None leaves the folder's files out.
    pub path: Option<String>,
}

impl Waiting {
    /// What was read, as `import_check` counts it.
    pub fn found(&self) -> ImportFound {
        let mut found = ImportFound::default();
        for (read, kept) in self.reads.iter().zip(&self.kept.sources) {
            let items = read.items.iter().map(|item| (item, item.files.len()));
            let of = SourceFound {
                tag_rules: kept.tag_rules.clone(),
                ..SourceFound::of(items, &read.root_folders, kept.profiles.clone())
            };
            found.set(read.source, of);
        }
        found
    }

    /// The folders not seen, each with what was typed for it.
    pub fn shown(&self) -> Vec<UnseenFolder> {
        let groups = self.looked.groups.iter();
        groups
            .map(|group| {
                let mut shown = group.shown(items_of(&self.reads, group.source));
                let mut typed = self.kept.typed.iter();
                let typed = typed.find(|t| t.source == shown.source && t.folder == shown.folder);
                if let Some(typed) = typed {
                    shown.left_out = typed.path.is_none();
                    shown.typed.clone_from(&typed.path);
                }
                shown
            })
            .collect()
    }
}

pub(crate) fn items_of(reads: &[Read], source: ImportSource) -> &[SourceItem] {
    let read = reads.iter().find(|read| read.source == source);
    read.map_or(&[], |read| &read.items)
}

/// Keeps a run that has read its sources, in the place of any other.
pub(crate) fn keep(
    connection: &mut Connection,
    kept: &Kept,
    reads: &[Read],
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    forget(&transaction)?;
    keep_typed(&transaction, kept)?;
    {
        let mut insert = transaction.prepare(
            "INSERT INTO import_waiting_item (source, position, body) VALUES (?1, ?2, ?3)",
        )?;
        for read in reads {
            for (position, item) in (0_i64..).zip(&read.items) {
                let body = serde_json::to_string(item)?;
                insert.execute((read.source.as_str(), position, body))?;
            }
        }
    }
    Ok(transaction.commit()?)
}

/// Keeps what a run read of each source it was given.
pub(crate) fn keep_found(connection: &Connection, found: &ImportFound) -> Result<(), StoreError> {
    let each = [
        (ImportSource::Radarr, &found.radarr),
        (ImportSource::Sonarr, &found.sonarr),
    ];
    for (source, found) in each {
        if let Some(found) = found {
            connection.execute(
                "INSERT INTO import_found (source, body) VALUES (?1, ?2)
                 ON CONFLICT (source) DO UPDATE SET body = excluded.body",
                (source.as_str(), serde_json::to_string(found)?),
            )?;
        }
    }
    Ok(())
}

/// What setup last read of `source`.
pub(crate) fn found(
    connection: &Connection,
    source: ImportSource,
) -> Result<Option<SourceFound>, StoreError> {
    let body = connection
        .query_row(
            "SELECT body FROM import_found WHERE source = ?1",
            [source.as_str()],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    Ok(body.map(|body| serde_json::from_str(&body)).transpose()?)
}

/// Keeps all of a run but its items, which never change.
pub(crate) fn keep_typed(connection: &Connection, kept: &Kept) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO import_waiting (id, body) VALUES (1, ?1)
         ON CONFLICT (id) DO UPDATE SET body = excluded.body",
        [serde_json::to_string(kept)?],
    )?;
    Ok(())
}

type EachItems = Vec<Vec<SourceItem>>;

/// The run a restart stopped, with each source's items.
pub(crate) fn kept(connection: &Connection) -> Result<Option<(Kept, EachItems)>, StoreError> {
    let body = connection
        .query_row("SELECT body FROM import_waiting", [], |row| {
            row.get::<_, String>(0)
        })
        .optional()?;
    let Some(body) = body else {
        return Ok(None);
    };
    let kept: Kept = serde_json::from_str(&body)?;
    let mut read = connection
        .prepare("SELECT body FROM import_waiting_item WHERE source = ?1 ORDER BY position")?;
    let mut items = Vec::new();
    for one in &kept.sources {
        let bodies = read.query_map([one.source.as_str()], |row| row.get::<_, String>(0))?;
        let of: Result<Vec<SourceItem>, StoreError> = bodies
            .map(|body| Ok(serde_json::from_str(&body?)?))
            .collect();
        items.push(of?);
    }
    Ok(Some((kept, items)))
}

/// All of it is in, or another run takes its place.
pub(crate) fn forget(connection: &Connection) -> Result<(), StoreError> {
    connection.execute_batch("DELETE FROM import_waiting_item; DELETE FROM import_waiting;")?;
    Ok(())
}
