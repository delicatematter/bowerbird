//! The `kept_state_all` fixture holds rows of every table bfe6efea had; each area reads its
//! own tables in a test like `reads_every_store_row` (store.md).

use std::collections::BTreeSet;

use bowerbird_core::id::{EventId, PartId, TitleId, WantId, WarningId};
use rusqlite::{Connection, OpenFlags};

use crate::testing::{self, AFTER_KEPT_STATE_ALL, KEPT_STATE_ALL};
use crate::warning::{self, WarningFilter};
use crate::{event_log, want};

fn tables(connection: &Connection) -> BTreeSet<String> {
    let mut statement = connection
        .prepare("SELECT name FROM sqlite_schema WHERE type = 'table'")
        .unwrap();
    statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[tokio::test]
async fn every_table_has_rows_or_is_named_as_newer() {
    // A copy: opening a WAL database, even to read, leaves files beside it.
    let raw = tempfile::tempdir().unwrap();
    let copy = raw.path().join("bowerbird.db");
    std::fs::write(&copy, std::fs::read(KEPT_STATE_ALL).unwrap()).unwrap();
    let fixture = Connection::open_with_flags(&copy, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let frozen = tables(&fixture);
    for table in &frozen {
        let rows: u32 = fixture
            .query_row(&format!("SELECT count(*) FROM \"{table}\""), [], |row| {
                row.get(0)
            })
            .unwrap();
        assert!(rows > 0, "the fixture has no {table} row");
    }
    let dir = tempfile::tempdir().unwrap();
    let store = testing::kept_state_all(&dir).await.unwrap();
    let now = store.call(|c| Ok(tables(c))).await.unwrap();
    let newer: BTreeSet<String> = now.difference(&frozen).cloned().collect();
    let named: BTreeSet<String> = AFTER_KEPT_STATE_ALL
        .iter()
        .map(|(table, _)| (*table).to_owned())
        .collect();
    assert_eq!(
        newer, named,
        "tables made after bfe6efea are named in AFTER_KEPT_STATE_ALL"
    );
}

#[tokio::test]
async fn reads_every_store_row() {
    let dir = tempfile::tempdir().unwrap();
    let store = testing::kept_state_all(&dir).await.unwrap();
    store
        .call(|c| {
            let titles = testing::read_each(c, "title", "id", |id| {
                let id: TitleId = id.parse().unwrap();
                want::read_title(c, &id)?;
                want::parts(c, &id)?;
                want::title(c, &id)
            })?;
            let listed = want::titles(
                c,
                &want::TitleFilter {
                    limit: 100,
                    ..want::TitleFilter::default()
                },
            )?;
            let removed = titles.iter().filter(|title| title.removed).count();
            assert_eq!(listed.total as usize, titles.len() - removed, "title_list");
            testing::read_each(c, "part", "id", |id| {
                let id: PartId = id.parse().unwrap();
                want::read_part(c, &id)?;
                want::part(c, &id)
            })?;
            let wants = testing::read_each(c, "want", "id", |id| {
                let id: WantId = id.parse().unwrap();
                want::read_want(c, &id)?;
                want::get(c, &id)
            })?;
            let (listed, _) = want::list(c, None, 0, 100)?;
            assert_eq!(listed.len(), wants.len(), "want_list");
            let warnings = testing::read_each(c, "warning", "id", |id| {
                warning::get(c, &id.parse::<WarningId>().unwrap())
            })?;
            let (listed, _) = warning::list_page(c, WarningFilter::default(), 0, 100)?;
            assert_eq!(listed.len(), warnings.len(), "warning_list");
            // The log's reader names no Event it cannot read: one at a time names it here.
            let ids = c
                .prepare("SELECT id FROM event ORDER BY seq")?
                .query_map([], |row| row.get::<_, EventId>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            let mut previous: Option<EventId> = None;
            for id in ids {
                let read = event_log::after(c, previous.as_ref(), 1);
                assert!(read.is_ok(), "event {id}: {read:?}");
                previous = Some(id);
            }
            event_log::recent(
                c,
                &event_log::Recent {
                    limit: 1_000,
                    ..event_log::Recent::default()
                },
            )?;
            Ok(())
        })
        .await
        .unwrap();
}
