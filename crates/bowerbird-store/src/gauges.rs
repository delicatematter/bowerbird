//! Wants, Parts, Warnings and the Library's Titles, as `/metrics` shows them. Read on a
//! scrape, so they always match the store.

use std::collections::HashMap;

use bowerbird_core::{Kind, PartState, WarningKind};
use rusqlite::Connection;

use crate::store::StoreError;

/// Sets every gauge of this area; `now` is Unix seconds. Every state, kind and Kind gets
/// a value, 0 included, so a series drops to 0 rather than going stale.
pub fn set(connection: &Connection, now: i64) -> Result<(), StoreError> {
    let (unmatched, needs_pick, matched, oldest): (i64, i64, i64, Option<i64>) = connection
        .query_row(
            "SELECT coalesce(sum(matched_at IS NULL AND title.needs_pick = 0), 0),
                 coalesce(sum(matched_at IS NULL AND title.needs_pick = 1), 0),
                 coalesce(sum(matched_at IS NOT NULL), 0), min(unixepoch(want.added_at))
             FROM want JOIN title ON title.id = want.title_id",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )?;
    for (state, count) in [
        ("unmatched", unmatched),
        ("needs_pick", needs_pick),
        ("matched", matched),
    ] {
        metrics::gauge!("bowerbird_wants", "state" => state).set(count as f64);
    }
    let oldest_age = oldest.map_or(0, |added| now.saturating_sub(added).max(0));
    metrics::gauge!("bowerbird_wants_oldest_age_seconds").set(oldest_age as f64);

    let adopted = crate::want::adopted_progress(connection)?;
    for (state, count) in [
        (
            "unmatched",
            adopted.waiting.saturating_sub(adopted.needs_pick),
        ),
        ("needs_pick", adopted.needs_pick),
        ("matched", adopted.library_matched),
    ] {
        metrics::gauge!("bowerbird_adopted_titles", "state" => state).set(f64::from(count));
    }

    let parts = counts(
        connection,
        "SELECT part.state, count(*) FROM part JOIN title ON title.id = part.title_id
         WHERE title.removed_at IS NULL GROUP BY part.state",
    )?;
    for state in PartState::ALL {
        let count = parts.get(state.as_str()).copied().unwrap_or(0);
        metrics::gauge!("bowerbird_parts", "state" => state.as_str()).set(count as f64);
    }

    let warnings = counts(
        connection,
        "SELECT kind, count(*) FROM warning GROUP BY kind",
    )?;
    for kind in WarningKind::ALL {
        let count = warnings.get(kind.as_str()).copied().unwrap_or(0);
        metrics::gauge!("bowerbird_warnings", "kind" => kind.as_str()).set(count as f64);
    }

    // As `title_list` counts the Library: Titles held.
    let titles = counts(
        connection,
        &format!(
            "SELECT kind, count(*) FROM title WHERE {} GROUP BY kind",
            crate::want::IN_LIBRARY
        ),
    )?;
    for kind in Kind::ALL {
        let count = titles.get(kind.as_str()).copied().unwrap_or(0);
        metrics::gauge!("bowerbird_library_titles", "kind" => kind.as_str()).set(count as f64);
    }
    let episodes: i64 = connection.query_row(
        "SELECT count(*) FROM part JOIN title ON title.id = part.title_id
         WHERE title.removed_at IS NULL AND title.kind != 'film' AND part.state = 'available'",
        [],
        |row| row.get(0),
    )?;
    metrics::gauge!("bowerbird_library_episodes").set(episodes as f64);
    Ok(())
}

/// A `(word, count)` query as a map.
fn counts(connection: &Connection, sql: &str) -> Result<HashMap<String, i64>, StoreError> {
    let mut statement = connection.prepare(sql)?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[cfg(test)]
#[allow(
    clippy::disallowed_methods,
    reason = "tests set up and remove their own files"
)]
mod tests {
    use std::path::PathBuf;

    use bowerbird_core::id::ProfileId;
    use bowerbird_core::plugin::{PartMetadata, ReleaseDates, TitleMetadata};
    use bowerbird_core::{EventBus, ExternalIds, Scope};
    use metrics_exporter_prometheus::PrometheusBuilder;

    use super::*;
    use crate::want::{self, NewWant};
    use crate::{Store, StoreSettings};

    fn temp_path() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bowerbird-{}-gauges", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("bowerbird.db")
    }

    fn film(name: &str, tmdb_id: u64, digital: &str) -> (NewWant, TitleMetadata) {
        let want = NewWant {
            kind: Kind::Film,
            name: name.into(),
            year: Some(2021),
            ids: ExternalIds::default(),
            scope: Scope::default(),
            profile_id: ProfileId::new("hd"),
        };
        let metadata = TitleMetadata {
            kind: Kind::Film,
            status: None,
            original_name: None,
            overview: None,
            name: name.into(),
            aliases: Vec::new(),
            year: Some(2021),
            ids: ExternalIds {
                tmdb_id: Some(tmdb_id),
                ..ExternalIds::default()
            },
            parts: vec![PartMetadata {
                absolute: None,
                running_minutes: None,
                season: None,
                number: None,
                name: None,
                release_dates: ReleaseDates {
                    digital: Some(digital.into()),
                    ..ReleaseDates::default()
                },
            }],
            poster: None,
            facts: Default::default(),
        };
        (want, metadata)
    }

    /// The rendered sample of `series`, e.g. `bowerbird_parts{state="missing"}`.
    fn value(rendered: &str, series: &str) -> Option<f64> {
        rendered.lines().find_map(|line| {
            let rest = line.strip_prefix(series)?.strip_prefix(' ')?;
            rest.parse().ok()
        })
    }

    #[tokio::test]
    async fn a_scrape_counts_wants_and_parts_by_state() {
        let path = temp_path();
        let store = Store::new(StoreSettings { path: path.clone() }, &[]);
        let recorder = PrometheusBuilder::new().build_recorder();
        let handle = recorder.handle();
        store
            .call(move |connection| {
                // The library area's table, which the Want lifecycle reads.
                connection.execute_batch(
                    "CREATE TABLE media_file (id TEXT PRIMARY KEY, part_id TEXT,
                         root_id TEXT, replaced_by TEXT, gone_at TEXT)",
                )?;
                let bus = EventBus::default();
                let today = "2026-12-11";
                let (dune, dune_metadata) = film("Dune", 438631, "2021-10-22");
                let dune = want::add(connection, &bus, dune)?;
                want::match_title(connection, &bus, &dune.id, &dune_metadata, today)?;
                let dune_part = want::film_part(connection, &dune.title.id)?;
                want::set_part_state(connection, &dune_part, PartState::Available)?;
                connection.execute(
                    "INSERT INTO media_file (id, part_id) VALUES ('dune', ?1)",
                    [&dune_part],
                )?;
                let (future, future_metadata) = film("Future", 1, "2099-01-01");
                let future = want::add(connection, &bus, future)?;
                want::match_title(connection, &bus, &future.id, &future_metadata, today)?;
                want::add(connection, &bus, film("Unmatched", 2, "2000-01-01").0)?;
                connection.execute(
                    "UPDATE want SET added_at = '2026-12-01T00:00:00Z' WHERE id = ?1",
                    [&dune.id],
                )?;
                let now = 1_797_120_000; // 2026-12-13T00:00:00Z
                metrics::with_local_recorder(&recorder, || set(connection, now))
            })
            .await
            .unwrap();
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
        let rendered = handle.render();
        let expect = [
            (r#"bowerbird_wants{state="matched"}"#, 2.0),
            (r#"bowerbird_wants{state="unmatched"}"#, 1.0),
            (r#"bowerbird_wants{state="needs_pick"}"#, 0.0),
            (r#"bowerbird_parts{state="missing"}"#, 0.0),
            (r#"bowerbird_parts{state="unreleased"}"#, 1.0),
            (r#"bowerbird_parts{state="available"}"#, 1.0),
            (r#"bowerbird_warnings{kind="still_wanted"}"#, 0.0),
            (r#"bowerbird_library_titles{kind="film"}"#, 1.0),
            ("bowerbird_library_episodes", 0.0),
        ];
        for (series, expected) in expect {
            assert_eq!(
                value(&rendered, series),
                Some(expected),
                "{series}\n{rendered}"
            );
        }
        let oldest = value(&rendered, "bowerbird_wants_oldest_age_seconds").unwrap();
        assert_eq!(oldest, f64::from(12 * 86_400), "{rendered}");
    }
}
