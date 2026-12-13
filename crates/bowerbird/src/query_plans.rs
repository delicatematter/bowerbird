//! Each page's store queries, and what a scrape and the comb read, find their rows through
//! an index instead of walking a table that grows with the Library: #631's filter by Media path
//! walked every live file for each Title and took 72 s at 5,000 Titles (#649). The store
//! never runs ANALYZE, so SQLite plans from default estimates and the plan on a store
//! holding one Title is the plan at any size. A sort needs no rule of its own: it is as big
//! as the loop under it, which is checked.

use std::sync::{Arc, Mutex};

use bowerbird_core::id::{JobId, MediaPathId, ProfileId, TitleId};
use bowerbird_core::{CallContext, Caller, EventBus, ExternalIds, Kind, Quality, Revision, Scope};
use bowerbird_library::media_file;
use bowerbird_store::StoreError;
use bowerbird_store::want::{self, NewWant};
use rusqlite::Connection;
use rusqlite::trace::{TraceEvent, TraceEventCodes};
use serde_json::{Value, json};

use crate::App;

/// What one screen, or one background read, runs against the store.
enum Run {
    Operation(&'static str, Value),
    /// A `/metrics` scrape, through serve.rs's own gauges.
    Scrape,
    /// The comb's reads: `want::missing` and `available`, then each wanted Title's.
    // #733: `job::history` is not reached from here.
    Comb,
}

struct Screen {
    name: &'static str,
    run: Run,
    /// Tables read whole, once per statement, never once per row of another.
    walks: &'static [&'static str],
}

fn screens(title_id: &str, event_id: &str) -> Vec<Screen> {
    // Parameters are planned unbound, so every filter's subquery is in each sort's plan.
    // These filters list nothing; the unfiltered page lists Dune, so the per-Title reads run.
    let library = |name, sort| Screen {
        name,
        run: Run::Operation(
            "title_list",
            json!({"kinds": ["film"], "name": "a", "held": null, "tags": ["x"], "holds": "film",
                "min_resolution": "1080p", "below_resolution": "1080p",
                "resolution_unknown": true, "wants_better": true, "sort": sort}),
        ),
        // Every filter reads the body.
        walks: &["title"],
    };
    vec![
        library("Library by name", "name"),
        library("Library by year", "year"),
        library("Library by added", "added"),
        library("Library by size", "size"),
        Screen {
            name: "Library",
            run: Run::Operation("title_list", json!({"held": null})),
            walks: &["title"],
        },
        Screen {
            name: "Wants",
            // Matches Dune, so the per-Want reads run.
            run: Run::Operation("want_list", json!({"name": "un"})),
            // The name filter reads the body.
            walks: &["title"],
        },
        Screen {
            name: "Wants by out",
            run: Run::Operation("want_list", json!({"name": "un", "sort": "out"})),
            walks: &["title"],
        },
        Screen {
            name: "Jobs",
            run: Run::Operation("job_list", json!({})),
            // In `updated_at` order, from the body; Retention prunes the history.
            walks: &["job"],
        },
        Screen {
            name: "A Title's Jobs",
            run: Run::Operation("job_list", json!({"title_id": title_id})),
            walks: &[],
        },
        Screen {
            name: "Events",
            run: Run::Operation("event_list", json!({})),
            // Counted, and read newest first by `seq` up to the page's limit.
            walks: &["event"],
        },
        Screen {
            name: "Older Events",
            run: Run::Operation("event_list", json!({"before": event_id})),
            walks: &[],
        },
        Screen {
            name: "A Title's Events",
            run: Run::Operation("event_list", json!({"title_id": title_id})),
            walks: &[],
        },
        Screen {
            name: "A Title's older Events",
            run: Run::Operation(
                "event_list",
                json!({"title_id": title_id, "before": event_id}),
            ),
            walks: &[],
        },
        Screen {
            name: "Title",
            run: Run::Operation(
                "title_get",
                json!({"title_id": title_id, "held_or_wanted": true}),
            ),
            walks: &[],
        },
        Screen {
            name: "Scrape",
            run: Run::Scrape,
            // Counted whole, once per scrape (`event` from its happened_at index: 7.5 ms at
            // 200,000 rows); `sink_cursor`, `feed` and `schedule` hold a row per Sink, per
            // Indexer and per Schedule.
            walks: &[
                "want",
                "title",
                "part",
                "warning",
                "media_file",
                "job",
                "event",
                "sink_cursor",
                "feed",
                "schedule",
            ],
        },
        Screen {
            name: "Comb",
            run: Run::Comb,
            walks: &[],
        },
    ]
}

/// Collects each distinct statement the connection runs from now on. Replaces the store's
/// own SQL logging from `open`: tests only.
fn record(connection: &mut Connection) -> Arc<Mutex<Vec<String>>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    connection
        .trace_v2(
            TraceEventCodes::SQLITE_TRACE_STMT,
            Some(move |event: TraceEvent<'_>| {
                if let TraceEvent::Stmt(statement, _) = event {
                    let sql = statement.sql().into_owned();
                    let mut seen = sink.lock().expect("statements lock");
                    if !seen.contains(&sql) {
                        seen.push(sql);
                    }
                }
            }),
        )
        .expect("trace registers");
    seen
}

fn comb(connection: &Connection, title_id: &TitleId) -> Result<(), StoreError> {
    want::missing(connection)?;
    want::available(connection)?;
    want::title(connection, title_id)?;
    want::parts(connection, title_id)?;
    want::running_minutes(connection, title_id)?;
    let part_id = want::film_part(connection, title_id)?;
    let file = media_file::on_disk(connection, &part_id)?.expect("Dune's file");
    media_file::sharing(connection, &file)?;
    Ok(())
}

async fn run(app: &App, run: &Run, title_id: &TitleId) {
    match run {
        Run::Operation(operation, input) => {
            let context = CallContext {
                caller: Caller::User(bowerbird_core::id::UserId::generate()),
            };
            app.registry
                .call(context, operation, input.clone())
                .await
                .unwrap_or_else(|error| panic!("{operation}: {error:?}"));
        }
        Run::Scrape => {
            let set = crate::serve::set_gauges(crate::serve::Gauged {
                store: app.store.clone(),
                engine: app.engine.clone(),
                indexers: Arc::clone(&app.indexers),
                live_streams: Arc::new(app.events.live_streams()),
            });
            set(Arc::new(metrics::NoopRecorder)).await;
        }
        Run::Comb => {
            let title_id = title_id.clone();
            app.store
                .call(move |connection| comb(connection, &title_id))
                .await
                .expect("the comb reads");
        }
    }
}

struct PlanLine {
    id: i64,
    parent: i64,
    detail: String,
}

fn plan(connection: &Connection, sql: &str) -> Vec<PlanLine> {
    let mut statement = connection
        .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
        .expect("plan prepares");
    // `raw_query`: the parameters stay unbound, as they are when SQLite plans.
    let mut rows = statement.raw_query();
    let mut lines = Vec::new();
    while let Some(row) = rows.next().expect("plan row") {
        lines.push(PlanLine {
            id: row.get(0).expect("id"),
            parent: row.get(1).expect("parent"),
            detail: row.get(3).expect("detail"),
        });
    }
    lines
}

/// The table a line scans, named as the query names it, so an alias too.
fn scanned(line: &PlanLine) -> Option<&str> {
    // The by-Media-path indexes lead with `replaced_by` and `gone_at`, null on nearly every
    // file: searching one walks every live file, or a whole Media path's.
    if line.detail.contains("media_file_live_media_path") {
        return Some("media_file");
    }
    line.detail.strip_prefix("SCAN ")?.split(' ').next()
}

/// Why `line` walks a growing table, if it does.
fn walk(screen: &Screen, lines: &[PlanLine], line: &PlanLine) -> Option<String> {
    // Built from the whole table on every call.
    if line.detail.contains("AUTOMATIC") {
        return Some("indexes a table on every call".into());
    }
    let table = scanned(line)?;
    let subquery = |up: &PlanLine| {
        [
            format!("CO-ROUTINE {table}"),
            format!("MATERIALIZE {table}"),
        ]
        .contains(&up.detail)
    };
    if line.detail.contains("VIRTUAL TABLE")
        || line.detail == "SCAN CONSTANT ROW"
        || lines.iter().any(subquery)
    {
        return None;
    }
    let mut parent = line.parent;
    while let Some(up) = lines.iter().find(|up| up.id == parent) {
        if up.detail.starts_with("CORRELATED") {
            return Some(format!("walks {table} once per row"));
        }
        parent = up.parent;
    }
    if !screen.walks.contains(&table) {
        return Some(format!("walks {table}"));
    }
    // A second scan of it in one statement can be the inner loop of a join.
    let scans = lines
        .iter()
        .filter(|other| scanned(other) == Some(table))
        .count();
    (scans > 1).then(|| format!("walks {table} {scans} times"))
}

#[tokio::test]
async fn every_page_finds_its_rows_through_an_index() {
    let (_dir, app) = crate::test_app();
    let (title_id, event_id) = app
        .store
        .call(|connection| {
            let dune = NewWant {
                kind: Kind::Film,
                name: "Dune".into(),
                year: Some(2021),
                ids: ExternalIds::default(),
                scope: Scope::default(),
                profile_id: ProfileId::new("hd"),
            };
            let title_id = want::add(connection, &EventBus::default(), dune, "local")?
                .title
                .id;
            let file = media_file::NewMediaFile {
                part_id: want::film_part(connection, &title_id)?,
                media_path_id: MediaPathId::new("media"),
                path: media_file::LibraryPath::new("Dune (2021)/Dune.mkv"),
                bytes: 1,
                quality: Quality::default(),
                revision: Revision::default(),
                unchecked: None,
                header: media_file::Header::default(),
            };
            media_file::record(connection, &file)?;
            // The engine's `JobRecord`, which this crate cannot write.
            connection.execute(
                "INSERT INTO job (id, title_id, body) VALUES (?2, ?1, json_object(
                     'id', ?2, 'title_id', ?1, 'want_id', NULL, 'stage', 'decide',
                     'state', 'running', 'release', NULL, 'offered', json_array(),
                     'take', NULL, 'client_download_id', NULL, 'seeding_since', NULL,
                     'searches', 1, 'started_at', '2026-01-01T00:00:00Z',
                     'updated_at', '2026-01-01T00:00:00Z', 'choose_at', NULL,
                     'replaced', json_array()))",
                (title_id.as_str(), JobId::generate().as_str()),
            )?;
            let event_id =
                bowerbird_store::event_log::last_id(connection)?.expect("want_added is logged");
            Ok((title_id, event_id))
        })
        .await
        .expect("a Want and a Job add");
    let mut faults = Vec::new();
    for screen in screens(title_id.as_str(), event_id.as_str()) {
        let seen = app
            .store
            .call(|connection| Ok(record(connection)))
            .await
            .expect("trace starts");
        run(&app, &screen.run, &title_id).await;
        let statements = seen.lock().expect("statements lock").clone();
        assert!(
            !statements.is_empty(),
            "{}: no statements recorded",
            screen.name
        );
        let plans = app
            .store
            .call(move |connection| {
                connection.trace_v2(TraceEventCodes::empty(), None::<fn(TraceEvent<'_>)>)?;
                Ok(statements
                    .into_iter()
                    .map(|sql| (plan(connection, &sql), sql))
                    .collect::<Vec<_>>())
            })
            .await
            .expect("plans");
        for (lines, sql) in &plans {
            for line in lines {
                if let Some(why) = walk(&screen, lines, line) {
                    let sql = sql.split_whitespace().collect::<Vec<_>>().join(" ");
                    faults.push(format!(
                        "{}: {why}: {}\n  in {sql}",
                        screen.name, line.detail
                    ));
                }
            }
        }
    }
    assert!(faults.is_empty(), "\n{}", faults.join("\n"));
}
