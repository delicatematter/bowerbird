//! Each page's store queries, and what a scrape and a search read, find their rows
//! through an index instead of walking a table that grows with the Library: a filter by Media
//! path once walked every live file for each Title and took 72 s at 5,000 Titles. The store never
//! runs ANALYZE, so SQLite plans from default estimates and the plan on a store holding one Title
//! is the plan at any size. A sort needs no rule of its own: it is as big as the loop under it,
//! which is checked.

use std::sync::{Arc, Mutex};

use bowerbird_core::id::{JobId, MediaPathId, ProfileId, TitleId, TokenId, UserId};
use bowerbird_core::store::StoreError;
use bowerbird_core::{
    CallContext, Caller, Event, EventBus, ExternalIds, Kind, LibraryPath, Quality, Revision, Scope,
    Tag, TagOrigin,
};
use bowerbird_library::media_file;
use bowerbird_titles::tag;
use bowerbird_titles::want::{self, NewWant};
use rusqlite::Connection;
use rusqlite::trace::{TraceEvent, TraceEventCodes};
use serde_json::{Value, json};

use crate::App;

/// What one screen, or one background read, runs against the store.
enum Run {
    Operation(&'static str, Value),
    /// A `/metrics` scrape, through serve.rs's own gauges.
    Scrape,
    /// A search's and a Feed's reads: `want::missing`, `available` and `available_done`,
    /// then each wanted Title's.
    Search,
}

struct Screen {
    name: &'static str,
    run: Run,
    walks: &'static [Walk],
}

/// A table read whole, once per statement, never once per row of another; only by the
/// statements holding `by`, so the screen's other reads of it (a name by id, say) still
/// need an index. `by` is matched against the statement with its whitespace collapsed.
struct Walk {
    table: &'static str,
    by: &'static str,
}

const fn walk_of(table: &'static str, by: &'static str) -> Walk {
    Walk { table, by }
}

/// The newest run: its key read backward, which stops at the first run whose first Task's kind
/// has a handler.
const TASKS: &[Walk] = &[walk_of(
    "task_counts",
    "FROM task_counts JOIN task ON task.id = task_counts.id",
)];

/// Every filter reads the body: the Titles placed for the counts by Media path, and the page,
/// which counts as it walks. Library Doctor's duplicates walk the open Warnings once a page:
/// open ones only, few, and either Title of a `not_merged` may be on the page.
const LIBRARY: &[Walk] = &[
    // Which Tags there are: only for a filter by one.
    walk_of("title", "SELECT DISTINCT tag.key FROM title"),
    walk_of("title", "media_file.id DESC LIMIT 1) FROM title WHERE"),
    walk_of("title", "SELECT title.id, count(*) OVER () FROM title"),
    walk_of(
        "warning",
        "SELECT id, body FROM warning WHERE json_extract(body, '$.kind') = ?1 ORDER BY id",
    ),
];

/// The page and its count work out every Want's state, done ones too, and filter by
/// name from the body: one walk of the Wants joined to their Titles, one row per Title asked
/// for, the planner walking either side. The Open tab reads the open Wants' ids from the body.
/// `match_at` reads the Wants not matched.
const WANTS: &[Walk] = &[
    walk_of(
        "title",
        "FROM want JOIN title ON title.id = want.title_id WHERE (?1 IS NULL OR",
    ),
    walk_of(
        "want",
        "SELECT want.id FROM want JOIN title ON title.id = want.title_id WHERE ((json_extract",
    ),
    walk_of("want", "WHERE NOT (json_extract(want.body, '$.matched_at')"),
    // When a queued search starts: the newest run, as in `TASKS`.
    walk_of(
        "task_counts",
        "FROM task_counts JOIN task ON task.id = task_counts.id",
    ),
];

/// The page and its count, in `updated_at` order from the body; Retention prunes the history.
const JOBS: &[Walk] = &[walk_of("job", "FROM job WHERE 1 = 1")];

/// The page and its count, newest first by `seq` up to the page's limit. Its Callers'
/// names (a User's, a revoked Token's) are read by id.
const EVENTS: &[Walk] = &[walk_of("event", "FROM event WHERE true")];

/// The page newest first by id, and its count: at most 20 rows a day, pruned with Activity.
const FEEDBACK: &[Walk] = &[walk_of("feedback", "FROM feedback")];

const LIVE_BYTES: Walk = walk_of("media_file", "AS bytes FROM media_file WHERE");
const LAST_SCANS: Walk = walk_of("library_last_scan", "FROM library_last_scan");
const REMOVED_TITLES: Walk = walk_of(
    "title",
    "SELECT id FROM title WHERE json_extract(title.body, '$.removed_at') IS NOT NULL",
);

/// Live files counted and summed per Media path, and their Titles counted from the covering
/// index, once per call; the last-scan table holds a row per Media path. Tags
/// live in each Title's body, so Holds' suggestions read every Title once, and so does
/// leaving out the removed Titles' files.
const MEDIA_PATHS: &[Walk] = &[
    walk_of("title", "SELECT DISTINCT tag.key FROM title"),
    REMOVED_TITLES,
    LIVE_BYTES,
    walk_of("media_file", "WITH held AS MATERIALIZED"),
    LAST_SCANS,
];

/// Counted whole, once per scrape (`event` from its happened_at index: 7.5 ms at 200,000
/// rows); `sink_cursor`, `feed`, `schedule` and `library_last_scan` hold a row per Sink, per
/// Tracker, per Schedule and per Media path.
const SCRAPE: &[Walk] = &[
    LAST_SCANS,
    walk_of("want", "AS added_at FROM want JOIN title"),
    walk_of("title", "want.title_id = title.id)), 0) FROM title"),
    REMOVED_TITLES,
    walk_of("title", "AS kind, count(*) FROM title"),
    walk_of("title", "json_extract(title.body, '$.kind') != 'film')"),
    walk_of("part", "AS state, count(*) FROM part"),
    walk_of(
        "part",
        "FROM part WHERE json_extract(body, '$.download') IS NOT NULL",
    ),
    walk_of("warning", "FROM warning WHERE NOT"),
    walk_of("job", "AS stage, count(*), min("),
    LIVE_BYTES,
    walk_of("event", "unixepoch(min(happened_at)) FROM event"),
    walk_of("sink_cursor", "FROM sink_cursor"),
    walk_of("feed", "FROM feed ORDER BY"),
    walk_of("schedule", "LIMIT 1) FROM schedule"),
];

/// When it is next matched is its place among every Want still to match; its queued search is in the
/// newest run, as in `TASKS`.
const WANT: &[Walk] = &[
    walk_of("want", "json_extract(title.body, '$.needs_pick') = 0 AND"),
    walk_of(
        "task_counts",
        "FROM task_counts JOIN task ON task.id = task_counts.id",
    ),
];

/// A name's Titles are compared without case or punctuation, which no index holds.
const SAME_NAMED: &[Walk] = &[walk_of(
    "title",
    "json_extract(body, '$.aliases') FROM title",
)];

/// Open Warnings only, counted and paged.
const WARNINGS: &[Walk] = &[
    walk_of("warning", "SELECT count(*) FROM warning WHERE (?1"),
    walk_of("warning", "SELECT id FROM warning WHERE (?1"),
];

/// What is marked or kept, read whole: a page, its count and its order.
const CLEANUP: &[Walk] = &[walk_of("cleanup", "season, body FROM cleanup")];

/// Titles have no index by external id, so the Titles both sides name are found in one walk;
/// the Warnings not dismissed are counted whole, as for a scrape.
const COMPARE: &[Walk] = &[
    walk_of(
        "title",
        "FROM title WHERE json_extract(body, '$.removed_at') IS NULL AND",
    ),
    walk_of("warning", "SELECT count(*) FROM warning WHERE NOT"),
];

fn screens(title_id: &str, want_id: &str, event_id: &str) -> Vec<Screen> {
    // Parameters are planned unbound, so every filter's subquery is in each sort's plan.
    // These filters list nothing; the unfiltered page lists Dune, so the per-Title reads run.
    let library = |name, sort| Screen {
        name,
        run: Run::Operation(
            "title_list",
            json!({"kinds": ["film"], "name": "a", "held": null, "tags": ["x"], "media_path_id": "media",
                "min_resolution": "1080p", "below_resolution": "1080p",
                "resolution_unknown": true, "wants_better": true, "unwatched": true, "sort": sort}),
        ),
        walks: LIBRARY,
    };
    vec![
        library("Library by name", "name"),
        library("Library by year", "year"),
        library("Library by added", "added"),
        library("Library by size", "size"),
        library("Library by watched", "watched"),
        Screen {
            name: "Library",
            run: Run::Operation("title_list", json!({"held": null})),
            walks: &LIBRARY[1..],
        },
        Screen {
            name: "Wants",
            // Matches Dune, so the per-Want reads run.
            run: Run::Operation("title_list_wanted", json!({"name": "un"})),
            walks: WANTS,
        },
        Screen {
            name: "Wants by release date",
            run: Run::Operation(
                "title_list_wanted",
                json!({"name": "un", "sort": "released"}),
            ),
            walks: WANTS,
        },
        Screen {
            name: "Wants by last search",
            run: Run::Operation(
                "title_list_wanted",
                json!({"name": "un", "sort": "attempted"}),
            ),
            walks: WANTS,
        },
        Screen {
            name: "Jobs",
            run: Run::Operation("job_list", json!({})),
            walks: JOBS,
        },
        Screen {
            name: "Tasks, on every page",
            run: Run::Operation("task_list", json!({"limit": 1})),
            walks: TASKS,
        },
        Screen {
            name: "Tasks that wait, by when each starts",
            run: Run::Operation("task_list", json!({"waiting": true})),
            walks: TASKS,
        },
        Screen {
            name: "Ended tasks",
            run: Run::Operation("task_list", json!({"ended": true})),
            walks: TASKS,
        },
        Screen {
            name: "Tasks in progress",
            run: Run::Operation("task_list", json!({"in_progress": true})),
            walks: TASKS,
        },
        Screen {
            name: "The reports sent",
            run: Run::Operation("feedback_list", json!({})),
            walks: FEEDBACK,
        },
        Screen {
            name: "A title's jobs",
            run: Run::Operation("job_list", json!({"title_id": title_id})),
            walks: &[],
        },
        Screen {
            name: "Events",
            run: Run::Operation("event_list", json!({})),
            walks: EVENTS,
        },
        Screen {
            name: "Older events",
            run: Run::Operation("event_list", json!({"before": event_id})),
            walks: &[],
        },
        Screen {
            name: "Events by name",
            run: Run::Operation(
                "event_list",
                json!({"names": ["title.requested", "title.request_canceled"]}),
            ),
            walks: &[],
        },
        Screen {
            name: "Older events by name",
            run: Run::Operation(
                "event_list",
                json!({"names": ["title.requested", "title.request_canceled"], "before": event_id}),
            ),
            walks: &[],
        },
        Screen {
            name: "A title's events",
            run: Run::Operation("event_list", json!({"title_id": title_id})),
            walks: &[],
        },
        Screen {
            name: "A title's older events",
            run: Run::Operation(
                "event_list",
                json!({"title_id": title_id, "before": event_id}),
            ),
            walks: &[],
        },
        Screen {
            name: "Title",
            run: Run::Operation(
                "title_read",
                json!({"title_id": title_id, "held_or_wanted": true}),
            ),
            walks: WANT,
        },
        Screen {
            name: "A title's want",
            run: Run::Operation("title_read", json!({"want_id": want_id})),
            walks: WANT,
        },
        Screen {
            name: "Tuner",
            run: Run::Operation("release_rank", json!({"title_id": title_id})),
            walks: SAME_NAMED,
        },
        Screen {
            name: "Warnings",
            run: Run::Operation("warning_list", json!({"dismissed": false})),
            walks: WARNINGS,
        },
        Screen {
            name: "Cleanup",
            run: Run::Operation("cleanup_list", json!({})),
            walks: CLEANUP,
        },
        Screen {
            name: "Media paths",
            run: Run::Operation("media_path_list", json!({})),
            walks: MEDIA_PATHS,
        },
        // With no Tracker saved, `tracker_list` reads nothing from the Store.
        Screen {
            name: "Trackers",
            run: Run::Operation("adapter_list", json!({})),
            walks: &[],
        },
        Screen {
            name: "Compare",
            run: Run::Operation("compare_list", json!({})),
            walks: COMPARE,
        },
        Screen {
            name: "Scrape",
            run: Run::Scrape,
            walks: SCRAPE,
        },
        Screen {
            name: "Search",
            run: Run::Search,
            walks: &[],
        },
    ]
}

/// Statements no one screen runs, whitespace collapsed. The background runs them at start and
/// after each save, at no fixed time, so they land in whichever screen is traced then.
/// Forgetting removed Trackers' Site sessions: one row per Tracker. Every
/// Want's Title, every Part and every file on disk: kept until their table changes, so read in
/// whichever screen asks first.
const BACKGROUND: &[&str] = &[
    "DELETE FROM tracker_site_session WHERE tracker_id NOT IN (SELECT value FROM json_each(?1))",
    "SELECT want.id, want.body, title.id, title.body FROM want JOIN title ON title.id = want.title_id WHERE TRUE",
    "SELECT id, body FROM part WHERE TRUE",
    "SELECT file.id, file.body FROM media_file AS file WHERE TRUE AND json_extract(file.body, '$.replaced_by') IS NULL AND json_extract(file.body, '$.gone_at') IS NULL ORDER BY file.part_id, file.id DESC",
    "SELECT file.id, other.part_id, json_extract(other.body, '$.replaced_by') IS NULL AND json_extract(other.body, '$.gone_at') IS NULL FROM media_file AS file CROSS JOIN media_file AS other ON other.media_path_id = file.media_path_id AND other.path = file.path AND other.part_id != file.part_id WHERE TRUE AND json_extract(file.body, '$.replaced_by') IS NULL AND json_extract(file.body, '$.gone_at') IS NULL ORDER BY other.part_id",
];

/// Collects into `seen` each distinct statement the connection runs from now on, but
/// [`BACKGROUND`]. Replaces the store's own SQL logging from `open`: tests only.
fn record(connection: &mut Connection, seen: &Arc<Mutex<Vec<String>>>) {
    let sink = Arc::clone(seen);
    connection
        .trace_v2(
            TraceEventCodes::SQLITE_TRACE_STMT,
            Some(move |event: TraceEvent<'_>| {
                if let TraceEvent::Stmt(statement, _) = event {
                    let sql = statement.sql().into_owned();
                    let words = sql.split_whitespace().collect::<Vec<_>>().join(" ");
                    if BACKGROUND.contains(&words.as_str()) {
                        return;
                    }
                    let mut seen = sink.lock().expect("statements lock");
                    if !seen.contains(&sql) {
                        seen.push(sql);
                    }
                }
            }),
        )
        .expect("trace registers");
}

/// [`record`] on every connection: a page may read on any of the store's readers, as the Library
/// judged in the background takes one too.
async fn record_all(app: &App) -> Arc<Mutex<Vec<String>>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    let started = (app.store).on_each_connection(move |connection| record(connection, &sink));
    started.await.expect("trace starts");
    seen
}

fn search(connection: &Connection, title_id: &TitleId) -> Result<(), StoreError> {
    want::missing(connection)?;
    want::available(connection)?;
    want::available_done(connection)?;
    want::available_of(connection, title_id)?;
    want::is_open(connection, title_id)?;
    want::is_done(connection, title_id)?;
    want::title(connection, title_id)?;
    want::parts(connection, title_id)?;
    want::running_minutes(connection, title_id)?;
    let part_id = want::film_part(connection, title_id)?;
    bowerbird_engine::job_history(connection, std::slice::from_ref(&part_id))?;
    let file = media_file::on_disk(connection, &part_id)?.expect("Dune's file");
    media_file::sharing(connection, &file)?;
    media_file::part_incomplete(connection, &part_id)?;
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
                trackers: Arc::clone(&app.trackers),
                live_streams: Arc::new(app.outlets.live_streams()),
            });
            set(Arc::new(metrics::NoopRecorder)).await;
        }
        Run::Search => {
            let title_id = title_id.clone();
            app.store
                .call(move |connection| search(connection, &title_id))
                .await
                .expect("the search reads");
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
    // Partial: it holds the running Jobs only.
    if line.detail.ends_with("USING INDEX job_running") {
        return None;
    }
    let (step, rest) = line.detail.split_once(' ')?;
    // A min() or max() with no index to seek plans as a bare `SEARCH`, yet reads every row.
    let whole = step == "SCAN" || (step == "SEARCH" && !rest.contains(" USING "));
    whole.then(|| rest.split(' ').next()).flatten()
}

/// Why `line` of `sql`'s plan walks a growing table, if it does.
fn walk(screen: &Screen, sql: &str, lines: &[PlanLine], line: &PlanLine) -> Option<String> {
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
    if !screen
        .walks
        .iter()
        .any(|walk| walk.table == table && sql.contains(walk.by))
    {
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
    let (dir, app) = crate::test_app();
    let (title_id, want_id, event_id) = app
        .store
        .call(|connection| {
            let dune = NewWant {
                kind: Kind::Film,
                name: "Dune".into(),
                year: Some(2021),
                ids: ExternalIds::default(),
                scope: Scope::default(),
                profile_id: ProfileId::new("any"),
            };
            // Events by a User and by a Token, so the Events screen reads both names.
            let ada = UserId::generate();
            let want = want::add(connection, &EventBus::default(), dune, ada.as_str())?;
            let (title_id, want_id) = (want.title.id, want.id);
            let tag = Tag::new("x").expect("a tag");
            tag::set(connection, &title_id, &tag, TagOrigin::Added)?;
            bowerbird_core::store::event_log::append(
                connection,
                &Event::TokenRemoved {
                    by: TokenId::generate().to_string(),
                    token_id: TokenId::generate(),
                    token: "claude".into(),
                    user: "ada@example.com".into(),
                },
            )?;
            let file = media_file::NewMediaFile {
                part_id: want::film_part(connection, &title_id)?,
                media_path_id: MediaPathId::new("media"),
                path: LibraryPath::new("Dune (2021)/Dune.mkv"),
                bytes: 1,
                quality: Quality::default(),
                revision: Revision::default(),
                resolution: Err(bowerbird_core::plugin::Unchecked::Unreadable),
                unchecked: None,
                judged_bytes: None,
                header: media_file::Header::default(),
                tracks: None,
                piece: None,
            };
            let part_id = file.part_id.clone();
            media_file::record(connection, &file)?;
            // The engine's `JobRecord`, which this crate cannot write: a running one, and a
            // succeeded one holding the Part, whose `placed` reads later Jobs and live files.
            for state in ["running", "succeeded"] {
                let job_id = JobId::generate();
                connection.execute(
                    "INSERT INTO job (id, title_id, body) VALUES (?2, ?1, json_object(
                         'id', ?2, 'title_id', ?1, 'want_id', NULL, 'stage', 'decide',
                         'state', ?3, 'release', NULL, 'offered', json_array(),
                         'picked', json('false'), 'client_download_id', NULL,
                         'client', 'qbittorrent', 'seeding_since', NULL,
                         'placed', json('false'), 'alternatives', json_array(), 'searches', 1,
                         'started_at', '2026-01-01T00:00:00Z',
                         'updated_at', '2026-01-01T00:00:00Z', 'choose_at', NULL,
                         'replaced', json_array(), 'replaced_files', json_array()))",
                    (title_id.as_str(), job_id.as_str(), state),
                )?;
                if state == "succeeded" {
                    connection.execute(
                        "INSERT INTO job_part (job_id, part_id) VALUES (?1, ?2)",
                        (job_id.as_str(), part_id.as_str()),
                    )?;
                }
            }
            let event_id = bowerbird_core::store::event_log::last_id(connection)?
                .expect("title.requested is logged");
            Ok((title_id, want_id, event_id))
        })
        .await
        .expect("a want and a job add");
    // Dune's Media path, so `media_path_list` reads.
    let media = dir.path().join("media");
    std::fs::create_dir_all(&media).expect("the media path's folder");
    let library = json!({"config": [{"kind": "library", "id": "library", "item": {
        "media_paths": [{"id": "media", "path": media, "download_folder": crate::testing::DOWNLOADS, "films": true, "shows": true}],
    }}]});
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let saved = app
        .registry
        .call(context, "settings_save", library)
        .await
        .expect("the library saves");
    assert_eq!(saved["errors"], json!([]), "{saved}");
    let mut faults = Vec::new();
    for screen in screens(title_id.as_str(), want_id.as_str(), event_id.as_str()) {
        let seen = record_all(&app).await;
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
                    .map(|sql| {
                        let words = sql.split_whitespace().collect::<Vec<_>>().join(" ");
                        (plan(connection, &sql), words)
                    })
                    .collect::<Vec<_>>())
            })
            .await
            .expect("plans");
        for (lines, sql) in &plans {
            for line in lines {
                if let Some(why) = walk(&screen, sql, lines, line) {
                    faults.push(format!(
                        "{}: {why}: {}\n  in {sql}",
                        screen.name, line.detail
                    ));
                }
            }
        }
        // Else a walk outlives its statement and lets through the next one holding its words.
        for allowed in screen.walks {
            let used = plans.iter().any(|(lines, sql)| {
                sql.contains(allowed.by)
                    && lines
                        .iter()
                        .any(|line| scanned(line) == Some(allowed.table))
            });
            if !used {
                faults.push(format!(
                    "{}: no statement walks {} by {:?}",
                    screen.name, allowed.table, allowed.by
                ));
            }
        }
    }
    assert!(faults.is_empty(), "\n{}", faults.join("\n"));
    library_page_again(&app).await;
}

/// A `title_list` that finds the judged library out of date has it judged, so a later one answers
/// the same and reads no Part or file again; Recently added finds each Title's newest file in an
/// index alone.
async fn library_page_again(app: &App) {
    let call = async |operation: &str| {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        (app.registry
            .call(context, operation, json!({"held": true, "sort": "added"})))
        .await
        .unwrap_or_else(|error| panic!("{operation}: {error:?}"))
    };
    let first = call("title_list").await;
    assert_eq!(first["total"], json!(1), "{first}");
    (app.store)
        .call(|connection| Ok(connection.execute("UPDATE part SET body = body", [])?))
        .await
        .expect("a write puts the judged library out of date");
    // Judged in the background, and out of date again after any write.
    for _ in 0..50 {
        let seen = record_all(app).await;
        let listed = call("title_list").await;
        let statements = seen.lock().expect("statements lock").clone();
        let reads = |sql: &String| sql.contains("file.body FROM") || sql.contains("body FROM part");
        if statements.iter().any(reads) {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            continue;
        }
        assert_eq!(listed, first);
        let added = (statements.into_iter())
            .find(|sql| sql.contains("'$.arrived_at'"))
            .expect("Recently added reads each newest file");
        let lines = (app.store)
            .call(move |connection| Ok(plan(connection, &added)))
            .await
            .expect("plan");
        let seeks = "COVERING INDEX media_file_live_arrived (part_id=? AND <expr>=? AND <expr>=?)";
        assert!(lines.iter().any(|line| line.detail.contains(seeks)));
        return;
    }
    panic!("title_list never answered from the kept library");
}
