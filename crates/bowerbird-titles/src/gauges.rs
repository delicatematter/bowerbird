//! Wants, Parts, Warnings, the Library's Titles, the store's size and the event log, as
//! `/metrics` shows them. Read on a scrape and kept for bowerbird::observability's
//! `GAUGES_EVERY`, so they lag the store by up to that (docs/metrics.md).

use std::collections::HashMap;

use bowerbird_core::{Kind, PartState, WarningKind};
use rusqlite::Connection;

use crate::want::{matched_want, open_want};
use bowerbird_core::store::StoreError;

/// Sets every gauge of this area; `now` is Unix seconds. Every state, kind and Kind gets
/// a value, 0 included, so a series drops to 0 rather than going stale.
pub fn set(connection: &Connection, now: i64) -> Result<(), StoreError> {
    let (unmatched, needs_pick, matched, oldest): (i64, i64, i64, Option<i64>) = connection
        .query_row(
            concat!(
                "SELECT coalesce(sum(NOT matched AND needs_pick = 0), 0),
                 coalesce(sum(NOT matched AND needs_pick = 1), 0),
                 coalesce(sum(matched), 0), min(unixepoch(added_at))
             FROM (SELECT ",
                matched_want!(),
                " AS matched,
                     json_extract(title.body, '$.needs_pick') AS needs_pick,
                     json_extract(want.body, '$.added_at') AS added_at
                 FROM want JOIN title ON title.id = want.title_id
                 WHERE ",
                open_want!(),
                ")"
            ),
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

    // NOT IN the few removed Titles lets SQLite count from `part_state` alone: 6 ms against
    // 40 over 50,000 Parts.
    let parts = counts(
        connection,
        "SELECT json_extract(body, '$.state') AS state, count(*) FROM part
         WHERE title_id NOT IN
             (SELECT id FROM title WHERE json_extract(title.body, '$.removed_at') IS NOT NULL)
         GROUP BY state",
    )?;
    // As `want::shown_parts` leaves them out. Counted apart, so the count above stays in the index.
    let dropped = counts(
        connection,
        "SELECT json_extract(body, '$.state') AS state, count(*) FROM part
         WHERE json_extract(body, '$.state') IN ('missing', 'unreleased')
             AND json_extract(body, '$.dropped') AND json_extract(body, '$.download') IS NULL
             AND title_id NOT IN
             (SELECT id FROM title WHERE json_extract(title.body, '$.removed_at') IS NOT NULL)
         GROUP BY state",
    )?;
    for state in PartState::ALL {
        let of = |counts: &HashMap<String, i64>| counts.get(state.as_str()).copied().unwrap_or(0);
        let count = of(&parts) - of(&dropped);
        metrics::gauge!("bowerbird_parts", "state" => state.as_str()).set(count as f64);
    }

    let warnings = counts(
        connection,
        &format!(
            "SELECT json_extract(body, '$.kind') AS kind, count(*) FROM warning
             WHERE NOT {} GROUP BY kind",
            crate::warning::IS_DISMISSED
        ),
    )?;
    for kind in WarningKind::ALL {
        let count = warnings.get(kind.as_str()).copied().unwrap_or(0);
        metrics::gauge!("bowerbird_warnings", "kind" => kind.as_str()).set(count as f64);
    }

    // As `title_list` counts the Library: Titles held.
    let titles = counts(
        connection,
        &format!(
            "SELECT json_extract(title.body, '$.kind') AS kind, count(*) FROM title
             WHERE {} GROUP BY kind",
            crate::want::IN_LIBRARY
        ),
    )?;
    for kind in Kind::ALL {
        let count = titles.get(kind.as_str()).copied().unwrap_or(0);
        metrics::gauge!("bowerbird_library_titles", "kind" => kind.as_str()).set(count as f64);
    }
    // `want::held_state`: a `skipped` Part holding a live file is held too.
    let episodes: i64 = connection.query_row(
        "SELECT count(*) FROM part
         WHERE (json_extract(body, '$.state') = 'available'
                 OR (json_extract(body, '$.state') = 'skipped' AND EXISTS (SELECT 1
                     FROM media_file WHERE media_file.part_id = part.id
                     AND json_extract(media_file.body, '$.replaced_by') IS NULL
                     AND json_extract(media_file.body, '$.gone_at') IS NULL)))
             AND title_id IN (SELECT id FROM title
                 WHERE json_extract(title.body, '$.removed_at') IS NULL
                     AND json_extract(title.body, '$.kind') != 'film')",
        [],
        |row| row.get(0),
    )?;
    metrics::gauge!("bowerbird_library_episodes").set(episodes as f64);

    let (pages, free_pages, page_size): (i64, i64, i64) = connection.query_row(
        "SELECT page_count, freelist_count, page_size
         FROM pragma_page_count(), pragma_freelist_count(), pragma_page_size()",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    metrics::gauge!("bowerbird_store_bytes").set((pages * page_size) as f64);
    metrics::gauge!("bowerbird_store_free_bytes").set((free_pages * page_size) as f64);

    let (events, oldest): (i64, Option<i64>) = connection.query_row(
        "SELECT count(*), unixepoch(min(happened_at)) FROM event",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    metrics::gauge!("bowerbird_event_log_events").set(events as f64);
    let oldest_age = oldest.map_or(0, |at| now.saturating_sub(at).max(0));
    metrics::gauge!("bowerbird_event_log_oldest_age_seconds").set(oldest_age as f64);
    Ok(())
}

/// A `(word, count)` query as a map.
fn counts(connection: &Connection, sql: &str) -> Result<HashMap<String, i64>, StoreError> {
    let mut statement = connection.prepare(sql)?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::ProfileId;
    use bowerbird_core::plugin::{MetadataSourceName, PartMetadata, ReleaseDates, TitleMetadata};
    use bowerbird_core::prometheus::PrometheusRecorder;
    use bowerbird_core::{EventBus, ExternalIds, Scope};

    use super::*;
    use crate::testing;
    use crate::want::{self, NewWant};
    use crate::warning;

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
                tvdb_id: None,
            }],
            ..TitleMetadata::new(Kind::Film, name, Some(2021))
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
        let dir = tempfile::tempdir().unwrap();
        let store = testing::store(&dir);
        let recorder = PrometheusRecorder::default();
        let handle = recorder.clone();
        let events: i64 = store
            .call(move |connection| {
                let bus = EventBus::default();
                let today = "2026-12-11";
                let (dune, dune_metadata) = film("Dune", 438631, "2021-10-22");
                let dune = want::add(connection, &bus, dune, "local")?;
                want::match_title(
                    connection,
                    &bus,
                    &dune.id,
                    &dune_metadata,
                    None,
                    today,
                    bowerbird_core::date::now_seconds(),
                    &want::adopts_nothing(),
                    None,
                )?;
                let dune_part = want::film_part(connection, &dune.title.id)?;
                want::set_part_state(connection, &dune_part, PartState::Available)?;
                connection.execute(
                    "INSERT INTO media_file (id, part_id, media_path_id, path, body)
                     VALUES ('dune', ?1, 'films', 'Dune.mkv', '{}')",
                    [&dune_part],
                )?;
                let (future, future_metadata) = film("Future", 1, "2099-01-01");
                let future = want::add(connection, &bus, future, "local")?;
                want::match_title(
                    connection,
                    &bus,
                    &future.id,
                    &future_metadata,
                    None,
                    today,
                    bowerbird_core::date::now_seconds(),
                    &want::adopts_nothing(),
                    None,
                )?;
                // One its source dropped, missing: counted in no state.
                let (off, off_metadata) = film("Off", 3, "2000-01-01");
                let off = want::add(connection, &bus, off, "local")?;
                want::match_title(
                    connection,
                    &bus,
                    &off.id,
                    &off_metadata,
                    None,
                    today,
                    bowerbird_core::date::now_seconds(),
                    &want::adopts_nothing(),
                    None,
                )?;
                connection.execute(
                    "UPDATE part SET body = json_set(body, '$.dropped', json('true'))
                     WHERE title_id = ?1",
                    [&off.title.id],
                )?;
                want::add(
                    connection,
                    &bus,
                    film("Unmatched", 2, "2000-01-01").0,
                    "local",
                )?;
                let mut record = want::read_want(connection, &dune.id)?;
                record.added_at = "2026-12-01T00:00:00Z".into();
                want::write_want(connection, &record)?;
                let now = 1_797_120_000; // 2026-12-13T00:00:00Z
                metrics::with_local_recorder(&recorder, || set(connection, now))?;
                Ok(connection.query_row("SELECT count(*) FROM event", [], |row| row.get(0))?)
            })
            .await
            .unwrap();
        let rendered = handle.render();
        assert!(events > 0);
        assert_eq!(
            value(&rendered, "bowerbird_event_log_events"),
            Some(events as f64)
        );
        assert!(value(&rendered, "bowerbird_store_bytes").unwrap() > 0.0);
        assert!(value(&rendered, "bowerbird_store_free_bytes").is_some());
        let expect = [
            (r#"bowerbird_wants{state="matched"}"#, 3.0),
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

    /// The gauges count Warnings as the badge does, without dismissed ones.
    #[tokio::test]
    async fn dismissed_warnings_are_not_counted() {
        let dir = tempfile::tempdir().unwrap();
        let store = testing::store(&dir);
        let recorder = PrometheusRecorder::default();
        let handle = recorder.clone();
        store
            .call(move |connection| {
                let bus = EventBus::default();
                for source in [
                    MetadataSourceName::Tmdb,
                    MetadataSourceName::Relay,
                    MetadataSourceName::Tvdb,
                ] {
                    warning::source_unavailable(
                        connection,
                        &bus,
                        source,
                        "down".into(),
                        "down".into(),
                    )?;
                }
                let first = warning::list(connection)?.remove(0);
                warning::dismiss(connection, &bus, Some(&first.id), false, "test")?;
                metrics::with_local_recorder(&recorder, || set(connection, 1_797_120_000))
            })
            .await
            .unwrap();
        let rendered = handle.render();
        let series = r#"bowerbird_warnings{kind="metadata_unavailable"}"#;
        assert_eq!(value(&rendered, series), Some(2.0), "{rendered}");
    }

    /// A fulfilled Want is timed from when it was added.
    #[tokio::test]
    async fn a_fulfilled_want_records_its_wait() {
        let dir = tempfile::tempdir().unwrap();
        let store = testing::store(&dir);
        let recorder = PrometheusRecorder::default();
        let handle = recorder.clone();
        store
            .call(move |connection| {
                let bus = EventBus::default();
                let (dune, metadata) = film("Dune", 438631, "2021-10-22");
                let dune = want::add(connection, &bus, dune, "local")?;
                want::match_title(
                    connection,
                    &bus,
                    &dune.id,
                    &metadata,
                    None,
                    "2026-12-11",
                    bowerbird_core::date::now_seconds(),
                    &want::adopts_nothing(),
                    None,
                )?;
                let mut record = want::read_want(connection, &dune.id)?;
                let two_hours_ago = bowerbird_core::date::now_seconds() - 7_200;
                record.added_at = bowerbird_core::date::timestamp(two_hours_ago);
                want::write_want(connection, &record)?;
                let part = want::film_part(connection, &dune.title.id)?;
                want::set_part_state(connection, &part, PartState::Available)?;
                metrics::with_local_recorder(&recorder, || want::fulfill_all(connection, &bus))
            })
            .await
            .unwrap();
        let rendered = handle.render();
        assert_eq!(
            value(&rendered, "bowerbird_want_placed_seconds_count"),
            Some(1.0),
            "{rendered}"
        );
        let waited = value(&rendered, "bowerbird_want_placed_seconds_sum").unwrap();
        assert!((7_200.0..7_260.0).contains(&waited), "{rendered}");
    }
}
