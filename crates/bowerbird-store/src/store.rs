use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bowerbird_core::{ErrorKind, OperationError};
use rusqlite::trace::{TraceEvent, TraceEventCodes};
use rusqlite::{Connection, TransactionBehavior};

/// One area's tables: `CREATE ... IF NOT EXISTS` statements, embedded with `include_str!`
/// and run at every open, so a new table or index just appears. Any other change to a
/// table is a wipe: [`Store`] refuses a store whose columns, keys, UNIQUE constraints,
/// foreign keys or STRICT differ from the files'. CHECKs and triggers are not compared.
#[derive(Debug)]
pub struct Tables {
    pub area: &'static str,
    pub sql: &'static str,
}

/// Want, Title, Part and the event log. Run before every other area's.
pub const TABLES: Tables = Tables {
    area: "store",
    sql: include_str!("../tables.sql"),
};

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("opening {path}: {source}")]
    Open { path: PathBuf, source: OpenError },
    #[error("area {area}'s tables: {source}")]
    Tables {
        area: &'static str,
        source: rusqlite::Error,
    },
    /// Made by a build whose tables differ from this one's.
    #[error("the store at {} was made by another build and must be wiped: {differences}", path.display())]
    Outdated { path: PathBuf, differences: String },
    #[error("{table} {id} cannot be read ({source}); the store needs a wipe")]
    Record {
        table: &'static str,
        id: String,
        source: serde_json::Error,
    },
    #[error("{0} not found")]
    NotFound(String),
    /// The row is not in a state that allows the change.
    #[error("{0}")]
    Conflict(String),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    /// A database call panicked earlier; the connection may be mid-transaction.
    #[error("the store is unusable after an earlier failure; restart")]
    Poisoned,
    #[error("store task: {0}")]
    Task(#[from] tokio::task::JoinError),
}

#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
}

impl From<StoreError> for OperationError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::NotFound(_) => Self::new(ErrorKind::NotFound, error.to_string()),
            StoreError::Conflict(_) => Self::new(ErrorKind::Conflict, error.to_string()),
            StoreError::Open { .. } => Self::new(ErrorKind::Unavailable, error.to_string())
                .with_hint("check that the state folder is writable"),
            StoreError::Outdated { .. } | StoreError::Record { .. } => {
                Self::new(ErrorKind::Unavailable, error.to_string()).with_hint(
                    "stop Bowerbird and delete bowerbird.db, bowerbird.db-wal and bowerbird.db-shm in the state folder",
                )
            }
            StoreError::Poisoned => Self::new(ErrorKind::Unavailable, error.to_string()),
            _ => Self::new(ErrorKind::Internal, error.to_string()),
        }
    }
}

/// The SQLite file holding state. Cheap to clone. Opens on first use; `serve` opens it
/// up front with [`Store::check`]. #530: open it eagerly instead.
#[derive(Debug, Clone)]
pub struct Store {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    /// The SQLite file; created with its directory on first use.
    path: PathBuf,
    areas: &'static [Tables],
    // One connection: SQLite has one writer anyway, and reads are fast enough to share it.
    connection: Mutex<Option<Connection>>,
}

impl Store {
    /// `areas` are the other areas' tables, run after [`TABLES`] in this order.
    pub fn new(path: PathBuf, areas: &'static [Tables]) -> Self {
        Self {
            inner: Arc::new(Inner {
                path,
                areas,
                connection: Mutex::new(None),
            }),
        }
    }

    /// Opens if nothing has yet, then checks the connection answers.
    pub async fn check(&self) -> Result<(), StoreError> {
        self.call(|connection| Ok(connection.query_row("SELECT 1", [], |_| Ok(()))?))
            .await
    }

    pub fn path(&self) -> &Path {
        &self.inner.path
    }

    /// A call panicked holding the connection; every later call fails until a restart.
    pub fn poisoned(&self) -> bool {
        self.inner.connection.is_poisoned()
    }

    /// Runs `f` on the connection on tokio's blocking pool, never on the async runtime.
    /// Wrap writes that belong together in `connection.transaction()`.
    ///
    /// With [`SQL_LOG_TARGET`] at `debug`, a call that waited for or held the connection
    /// over [`SLOW_CALL`] is logged with where it came from: the one connection makes a
    /// slow writer everyone's wait.
    #[track_caller]
    pub fn call<T, F>(&self, f: F) -> impl Future<Output = Result<T, StoreError>> + use<T, F>
    where
        F: FnOnce(&mut Connection) -> Result<T, StoreError> + Send + 'static,
        T: Send + 'static,
    {
        let inner = Arc::clone(&self.inner);
        let caller = std::panic::Location::caller();
        async move {
            tokio::task::spawn_blocking(move || {
                let asked = Instant::now();
                let mut slot = inner.connection.lock().map_err(|_| StoreError::Poisoned)?;
                let waited = asked.elapsed();
                let mut connection = match slot.take() {
                    Some(connection) => connection,
                    None => open(&inner.path, inner.areas)?,
                };
                let result = f(&mut connection);
                *slot = Some(connection);
                let held = asked.elapsed() - waited;
                if waited + held >= SLOW_CALL {
                    tracing::debug!(
                        target: SQL_LOG_TARGET,
                        waited_ms = waited.as_millis() as u64,
                        held_ms = held.as_millis() as u64,
                        %caller,
                        "slow store call"
                    );
                }
                result
            })
            .await?
        }
    }
}

/// The log target that times SQL: `debug` logs statements over [`SLOW_STATEMENT`],
/// `trace` every one.
pub const SQL_LOG_TARGET: &str = "bowerbird_store::sql";

const SLOW_STATEMENT: Duration = Duration::from_millis(10);
const SLOW_CALL: Duration = Duration::from_millis(100);

/// Registered only when the target is on at open, so a normal run pays nothing per
/// statement. The filter is read once: changing `log_level` needs a restart.
fn time_statements(connection: &mut Connection) -> Result<(), StoreError> {
    if !tracing::enabled!(target: SQL_LOG_TARGET, tracing::Level::DEBUG) {
        return Ok(());
    }
    connection.trace_v2(
        TraceEventCodes::SQLITE_TRACE_PROFILE,
        Some(|event: TraceEvent<'_>| {
            if let TraceEvent::Profile(statement, took) = event {
                let ms = took.as_secs_f64() * 1000.0;
                if took >= SLOW_STATEMENT {
                    tracing::debug!(target: SQL_LOG_TARGET, ms, sql = %statement.sql(), "slow statement");
                } else {
                    tracing::trace!(target: SQL_LOG_TARGET, ms, sql = %statement.sql(), "statement");
                }
            }
        }),
    )?;
    Ok(())
}

fn open(path: &Path, areas: &[Tables]) -> Result<Connection, StoreError> {
    let wrap = |source: OpenError| StoreError::Open {
        path: path.to_path_buf(),
        source,
    };
    if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        fs::create_dir_all(dir).map_err(|e| wrap(e.into()))?;
    }
    let mut connection = Connection::open(path).map_err(|e| wrap(e.into()))?;
    // WAL lets readers run while one writes; the timeout covers the brief overlap of
    // two writers. #530: whether one process still needs the timeout.
    connection.busy_timeout(Duration::from_secs(5))?;
    let journal_mode: String =
        connection.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))?;
    if !journal_mode.eq_ignore_ascii_case("wal") {
        tracing::warn!(
            path = %path.display(),
            journal_mode,
            "SQLite refused WAL; reads will block while a write runs"
        );
    }
    connection.pragma_update(None, "synchronous", "NORMAL")?;
    connection.pragma_update(None, "foreign_keys", "ON")?;
    time_statements(&mut connection)?;
    let areas: Vec<&Tables> = std::iter::once(&TABLES).chain(areas).collect();
    let wanted = Connection::open_in_memory()?;
    run(&wanted, &areas)?;
    // `IMMEDIATE`: two processes starting at once cannot both create.
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Checked before the files run: an index on a column an older table lacks would
    // otherwise fail first, with SQLite's message instead of ours.
    let differences = differences(&shapes(&wanted)?, &shapes(&transaction)?);
    if !differences.is_empty() {
        return Err(StoreError::Outdated {
            path: path.to_path_buf(),
            differences: differences.join("; "),
        });
    }
    run(&transaction, &areas)?;
    transaction.commit()?;
    Ok(connection)
}

fn run(connection: &Connection, areas: &[&Tables]) -> Result<(), StoreError> {
    for area in areas {
        connection
            .execute_batch(area.sql)
            .map_err(|source| StoreError::Tables {
                area: area.area,
                source,
            })?;
    }
    Ok(())
}

/// Each table's shape, one line per column, UNIQUE and foreign key, read through SQLite's
/// pragmas rather than the CREATE text, so a comment or whitespace edit changes nothing.
/// `CREATE INDEX` indexes are left out: one added just appears.
type Shapes = BTreeMap<String, Vec<String>>;

fn shapes(connection: &Connection) -> Result<Shapes, StoreError> {
    let mut tables = connection.prepare(
        "SELECT name, strict FROM pragma_table_list
         WHERE schema = 'main' AND type = 'table' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\'",
    )?;
    let tables = tables
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut shapes = Shapes::new();
    for (table, strict) in tables {
        let mut shape = Vec::new();
        if strict {
            shape.push("STRICT".to_owned());
        }
        let mut columns = connection.prepare(
            "SELECT name, upper(type), \"notnull\", dflt_value, pk, hidden
             FROM pragma_table_xinfo(?1) ORDER BY cid",
        )?;
        let columns = columns.query_map([&table], |row| {
            let mut column = format!(
                "column {} {}",
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?
            );
            if row.get(2)? {
                column.push_str(" NOT NULL");
            }
            if let Some(default) = row.get::<_, Option<String>>(3)? {
                column.push_str(&format!(" DEFAULT {default}"));
            }
            match row.get::<_, i64>(4)? {
                0 => {}
                key => column.push_str(&format!(" PRIMARY KEY {key}")),
            }
            match row.get::<_, i64>(5)? {
                0 => {}
                hidden => column.push_str(&format!(" HIDDEN {hidden}")),
            }
            Ok(column)
        })?;
        shape.extend(columns.collect::<Result<Vec<_>, _>>()?);
        let mut rest = unique(connection, &table)?;
        rest.extend(foreign_keys(connection, &table)?);
        rest.sort();
        shape.extend(rest);
        shapes.insert(table, shape);
    }
    Ok(shapes)
}

fn unique(connection: &Connection, table: &str) -> Result<Vec<String>, StoreError> {
    let mut indexes = connection
        .prepare("SELECT name FROM pragma_index_list(?1) WHERE origin = 'u' AND \"unique\"")?;
    let indexes = indexes
        .query_map([table], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut unique = Vec::new();
    for index in indexes {
        let mut columns =
            connection.prepare("SELECT name FROM pragma_index_info(?1) ORDER BY seqno")?;
        let columns = columns
            .query_map([&index], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        unique.push(format!("UNIQUE ({})", columns.join(", ")));
    }
    Ok(unique)
}

fn foreign_keys(connection: &Connection, table: &str) -> Result<Vec<String>, StoreError> {
    let mut keys = connection.prepare(
        "SELECT id, \"table\", \"from\", \"to\", on_update, on_delete
         FROM pragma_foreign_key_list(?1) ORDER BY id, seq",
    )?;
    let rows = keys
        .query_map([table], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut keys: BTreeMap<i64, (Vec<String>, String, Vec<String>, String)> = BTreeMap::new();
    for (id, parent, from, to, on_update, on_delete) in rows {
        let key = keys.entry(id).or_insert_with(|| {
            let actions = format!("ON UPDATE {on_update} ON DELETE {on_delete}");
            (Vec::new(), parent, Vec::new(), actions)
        });
        key.0.push(from);
        key.2.extend(to);
    }
    Ok(keys
        .into_values()
        .map(|(from, parent, to, actions)| {
            format!(
                "FOREIGN KEY ({}) REFERENCES {parent} ({}) {actions}",
                from.join(", "),
                to.join(", ")
            )
        })
        .collect())
}

/// Each stored table that differs from its file, at its first difference, and each no file
/// defines. A table only the files have is not one: running them creates it.
fn differences(wanted: &Shapes, found: &Shapes) -> Vec<String> {
    found
        .iter()
        .filter_map(|(table, found)| {
            let Some(wanted) = wanted.get(table) else {
                return Some(format!("table {table} is in no file"));
            };
            let line = |shape: &[String], at: usize| {
                shape
                    .get(at)
                    .map_or("nothing".to_owned(), |line| format!("`{line}`"))
            };
            (0..wanted.len().max(found.len()))
                .find(|&at| wanted.get(at) != found.get(at))
                .map(|at| {
                    format!(
                        "table {table}: the file has {}, the store has {}",
                        line(wanted, at),
                        line(found, at)
                    )
                })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    const OLD: Tables = Tables {
        area: "test",
        sql: "CREATE TABLE IF NOT EXISTS thing (
                  id TEXT PRIMARY KEY,
                  name TEXT NOT NULL UNIQUE
              ) STRICT;
              CREATE TABLE IF NOT EXISTS gone (id TEXT PRIMARY KEY) STRICT;",
    };

    async fn opened(dir: &TempDir, areas: &'static [Tables]) -> Result<(), StoreError> {
        Store::new(dir.path().join("bowerbird.db"), areas)
            .check()
            .await
    }

    #[tokio::test]
    async fn a_table_of_an_older_shape_refuses_to_start_and_says_wipe() {
        const NEW: Tables = Tables {
            area: "test",
            sql: "CREATE TABLE IF NOT EXISTS thing (
                      id TEXT PRIMARY KEY,
                      name TEXT NOT NULL UNIQUE,
                      body TEXT NOT NULL
                  ) STRICT;",
        };
        let dir = TempDir::new().unwrap();
        opened(&dir, &[OLD]).await.unwrap();
        let refused = opened(&dir, &[NEW]).await.unwrap_err().to_string();
        assert!(refused.contains("must be wiped"), "{refused}");
        assert!(
            refused.contains(
                "table thing: the file has `column body TEXT NOT NULL`, the store has `UNIQUE (name)`"
            ),
            "{refused}"
        );
        assert!(refused.contains("table gone is in no file"), "{refused}");
    }

    #[tokio::test]
    async fn a_comment_or_whitespace_edit_opens_and_an_added_index_appears() {
        const EDITED: Tables = Tables {
            area: "test",
            sql: "-- A thing, named once.
                  create table if not exists thing (id text primary key,
                      name TEXT   NOT NULL UNIQUE -- shown
                  ) STRICT;
                  CREATE TABLE IF NOT EXISTS gone (id TEXT PRIMARY KEY) STRICT;
                  CREATE INDEX IF NOT EXISTS thing_name ON thing (name);",
        };
        let dir = TempDir::new().unwrap();
        opened(&dir, &[OLD]).await.unwrap();
        opened(&dir, &[EDITED]).await.unwrap();
        let connection = Connection::open(dir.path().join("bowerbird.db")).unwrap();
        let index: String = connection
            .query_row(
                "SELECT name FROM sqlite_schema WHERE type = 'index' AND tbl_name = 'thing'
                 AND sql IS NOT NULL",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(index, "thing_name");
    }
}
