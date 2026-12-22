//! A Want stored with single episodes chosen (`selection.parts`) becomes one of whole seasons at
//! open, once. Why: [model.md](../../../docs/architecture/model.md).

use std::collections::BTreeSet;

use bowerbird_core::id::WantId;
use bowerbird_core::store::{StoreError, event_log};
use bowerbird_core::want::{season_airing, whole_seasons};
use bowerbird_core::{Event, PartNumber, PartState, Scope, Selection, date};
use rusqlite::Connection;
use serde::Deserialize;

use crate::want::{
    Moves, apply_scope, get, let_go, parts, read_title, read_want, reads_done, write_want,
};

/// The removed key, where a stored Want held it.
#[derive(Default, Deserialize)]
struct Stored {
    #[serde(default)]
    selection: Chosen,
    #[serde(default)]
    canceled_scope: Option<Canceled>,
}

#[derive(Default, Deserialize)]
struct Canceled {
    #[serde(default)]
    selection: Chosen,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Chosen {
    Episodes { parts: BTreeSet<PartNumber> },
    Other(serde::de::IgnoredAny),
}

impl Default for Chosen {
    fn default() -> Self {
        Self::Other(serde::de::IgnoredAny)
    }
}

impl Chosen {
    fn parts(self) -> BTreeSet<PartNumber> {
        match self {
            Self::Episodes { parts } => parts,
            Self::Other(_) => BTreeSet::new(),
        }
    }
}

/// Rounds each such Want down: a season it takes every episode of stays wanted, one it takes
/// in part does not, and its files stay. An airing season taken out turns `future` off, as a
/// person taking it out does. One canceled asks again for the seasons its episodes are of.
/// Answers how many it rewrote; it publishes nothing, as nothing listens yet.
pub(crate) fn round_down(connection: &Connection) -> Result<usize, StoreError> {
    let stored: Vec<(WantId, String)> = {
        let mut statement = connection.prepare(
            "SELECT id, body FROM want
             WHERE json_array_length(body, '$.selection.parts') > 0
                 OR json_array_length(body, '$.canceled_scope.selection.parts') > 0
             ORDER BY id",
        )?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect::<Result<_, _>>()?
    };
    for (id, body) in &stored {
        let old: Stored = serde_json::from_str(body)?;
        round_one(connection, id, old)?;
    }
    Ok(stored.len())
}

fn round_one(connection: &Connection, id: &WantId, old: Stored) -> Result<(), StoreError> {
    let named_by = |parts: &BTreeSet<PartNumber>| -> BTreeSet<u32> {
        parts.iter().map(|part| part.season).collect()
    };
    let mut want = read_want(connection, id)?;
    let canceled = old.canceled_scope.map(|scope| scope.selection.parts());
    if let (Some(scope), Some(parts)) = (&mut want.canceled_scope, canceled) {
        *scope = scope.widened(&Scope::seasons(named_by(&parts), false));
    }
    let named = old.selection.parts();
    if named.is_empty() {
        return write_want(connection, &want);
    }
    let today = date::today();
    let title = read_title(connection, &want.title_id)?;
    let listed = parts(connection, &want.title_id)?;
    let before = want.scope();
    // An unmatched Title lists only what a scan found, so no season is known whole.
    let whole = if want.matched(&title) {
        whole_seasons(&listed, before.future, &today, |part| {
            part.state != PartState::Skipped
                || part
                    .part_number()
                    .is_some_and(|number| named.contains(&number))
        })
    } else {
        BTreeSet::new()
    };
    let mut scope = before.widened(&Scope::seasons(whole, false));
    let Selection::Chosen { seasons, .. } = &scope.selection else {
        return write_want(connection, &want);
    };
    let left: Vec<u32> = named_by(&named).difference(seasons).copied().collect();
    scope.future &=
        !(left.iter()).any(|season| season_airing(*season, title.status, &listed, &today));
    want.selection = scope.selection.clone();
    want.future = Some(scope.future);
    if scope.is_empty() {
        want.canceled_scope = Some(Scope {
            future: before.future,
            ..Scope::seasons(named_by(&named), false)
        });
        write_want(connection, &want)?;
        let_go(connection, id, &want.title_id)?;
    } else {
        write_want(connection, &want)?;
        if want.matched(&title) {
            apply_scope(connection, &want.title_id, &scope, &today, Moves::Both, &[])?;
        }
        let done = reads_done(connection, &get(connection, id)?)?;
        if done != want.done_at.is_some() {
            want.done_at = done.then(|| date::timestamp(date::now_seconds()));
            write_want(connection, &want)?;
        }
    }
    let left: Vec<String> = left.iter().map(u32::to_string).collect();
    let change = if left.is_empty() {
        "whole seasons only".to_owned()
    } else {
        format!(
            "whole seasons only · not wanted: season {}",
            left.join(", ")
        )
    };
    let event = Event::WantChanged {
        by: None,
        want: get(connection, id)?,
        change,
    };
    event_log::append(connection, &event)?;
    Ok(())
}
