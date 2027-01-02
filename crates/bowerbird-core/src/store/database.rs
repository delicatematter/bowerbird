use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::{Duration, Instant};

use super::event_log;
use super::kept::Changes;
use crate::confined::PRIVATE;
use crate::{ErrorKind, EventBus, OperationError};
use rusqlite::functions::FunctionFlags;
use rusqlite::trace::{TraceEvent, TraceEventCodes};
use rusqlite::{Connection, OpenFlags};

/// One area's tables: `CREATE ... IF NOT EXISTS` statements, embedded with `include_str!`
/// and run at every open, so a new table or index just appears. Any other change to a
/// table is a wipe: [`Store`] refuses a store whose columns, keys, UNIQUE constraints,
/// foreign keys or STRICT differ from the files'. CHECKs and triggers are not compared.
#[derive(Debug)]
pub struct Tables {
    pub area: &'static str,
    pub sql: &'static str,
}

/// The event log. Run before every other area's.
pub const TABLES: Tables = Tables {
    area: "store",
    sql: include_str!("tables.sql"),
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
    #[error("the database at {} is from another version of Bowerbird: start that version, or put back a copy of the config folder that this one wrote ({differences})", path.display())]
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
                .with_hint("check that the config folder is writable"),
            StoreError::Outdated { .. } | StoreError::Record { .. } => {
                Self::new(ErrorKind::Unavailable, error.to_string()).with_hint(
                    "stop Bowerbird and delete bowerbird.db, bowerbird.db-wal and bowerbird.db-shm in the config folder",
                )
            }
            StoreError::Poisoned => Self::new(ErrorKind::Unavailable, error.to_string()),
            _ => Self::new(ErrorKind::Internal, error.to_string()),
        }
    }
}

/// The SQLite file holding state, opened once by the one process that serves. Cheap to
/// clone.
#[derive(Debug, Clone)]
pub struct Store {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    // One writer: SQLite has one anyway.
    connection: Mutex<Connection>,
    /// For [`Store::read`]: WAL lets them read beside the writer and each other
    /// (docs/architecture/store.md).
    readers: [Mutex<Connection>; 4],
    /// For [`Store::look_up`].
    lookups: Mutex<Connection>,
    changes: Changes,
    config: ConfigSources,
    bus: EventBus,
}

/// Each Config kind a statement reads, and where its items come from.
#[derive(Clone, Default)]
struct ConfigSources(Arc<Mutex<BTreeMap<String, ConfigSource>>>);

/// The items of a kind in force, as JSON.
pub type ConfigSource = Arc<dyn Fn() -> serde_json::Result<String> + Send + Sync>;

impl fmt::Debug for ConfigSources {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ConfigSources").finish_non_exhaustive()
    }
}

impl ConfigSources {
    fn set(&self, kind: &str, source: ConfigSource) {
        let mut sources = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        sources.insert(kind.to_owned(), source);
    }

    fn json(&self, kind: &str) -> serde_json::Result<Option<String>> {
        let source = {
            let sources = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            sources.get(kind).cloned()
        };
        source.map(|source| source()).transpose()
    }

    /// SQL `config(kind)`: a step reads the Config it runs by through the connection its
    /// transaction is on, and no table holds a copy. NULL for a kind nothing gives.
    fn add_to(&self, connection: &Connection) -> Result<(), StoreError> {
        let failed = |error: serde_json::Error| rusqlite::Error::UserFunctionError(error.into());
        let sources = self.clone();
        connection.create_scalar_function(
            "config",
            1,
            FunctionFlags::SQLITE_UTF8,
            move |call| sources.json(&call.get::<String>(0)?).map_err(failed),
        )?;
        #[cfg(feature = "fake")]
        {
            let sources = self.clone();
            let flags = FunctionFlags::SQLITE_UTF8;
            connection.create_scalar_function("fake_config", 2, flags, move |call| {
                let json: String = call.get(1)?;
                sources.set(&call.get::<String>(0)?, Arc::new(move || Ok(json.clone())));
                Ok(true)
            })?;
        }
        Ok(())
    }
}

impl Inner {
    /// After a call, with the writer still held, so Events go out in the log's order.
    fn settle(&self, connection: &Connection) {
        let inserted = self.changes.settle();
        if inserted.is_empty() {
            return;
        }
        match event_log::committed(connection, &inserted) {
            Ok(events) => events.into_iter().for_each(|event| self.bus.send(event)),
            Err(error) => tracing::error!(%error, "reading the events just stored"),
        }
    }
}

impl Store {
    /// Opens the file, creating it and its directory, and runs [`TABLES`] then `areas` in
    /// this order.
    pub fn open(path: PathBuf, areas: &'static [Tables]) -> Result<Self, StoreError> {
        Self::over(open(&path, areas)?, &path)
    }

    /// [`Store::open`] of a copy of a store it made: the tables are there, so none is made or
    /// checked.
    #[cfg(feature = "fake")]
    pub fn open_copy(path: &Path) -> Result<Self, StoreError> {
        Self::over(connect(path)?, path)
    }

    /// Runs `f` on every connection in turn, waiting for each: [`Store::read`] takes the first
    /// free reader, so what one reader is told a read beside another never sees.
    #[cfg(feature = "fake")]
    pub async fn on_each_connection<F>(&self, f: F) -> Result<(), StoreError>
    where
        F: Fn(&mut Connection) + Send + 'static,
    {
        let inner = Arc::clone(&self.inner);
        tokio::task::spawn_blocking(move || {
            let writer_and_lookups = [&inner.connection, &inner.lookups];
            for connection in writer_and_lookups.into_iter().chain(&inner.readers) {
                f(&mut *connection.lock().map_err(|_| StoreError::Poisoned)?);
            }
            Ok(())
        })
        .await?
    }

    fn over(mut connection: Connection, path: &Path) -> Result<Self, StoreError> {
        let changes = Changes::default();
        changes.watch(&mut connection)?;
        let config = ConfigSources::default();
        config.add_to(&connection)?;
        let reader = || -> Result<Mutex<Connection>, StoreError> {
            let connection = open_reader(path)?;
            config.add_to(&connection)?;
            Ok(Mutex::new(connection))
        };
        let lookups = reader()?;
        let readers = [reader()?, reader()?, reader()?, reader()?];
        Ok(Self {
            inner: Arc::new(Inner {
                connection: Mutex::new(connection),
                readers,
                lookups,
                changes,
                config,
                bus: EventBus::new(),
            }),
        })
    }

    /// Where every Event is heard once it is committed. Nudges go out there too.
    pub fn bus(&self) -> &EventBus {
        &self.inner.bus
    }

    /// Gives every statement the items of `kind` in force, as SQL `config(kind)`.
    pub fn set_config(&self, kind: &str, source: ConfigSource) {
        self.inner.config.set(kind, source);
    }

    /// Checks the connection answers. One busy with a call is answering: waiting for it failed
    /// the readiness probe for minutes after a start, and a proxy in front served 404.
    pub fn check(&self) -> Result<(), StoreError> {
        match self.inner.connection.try_lock() {
            Ok(connection) => Ok(connection.query_row("SELECT 1", [], |_| Ok(()))?),
            Err(TryLockError::WouldBlock) => Ok(()),
            Err(TryLockError::Poisoned(_)) => Err(StoreError::Poisoned),
        }
    }

    /// A call panicked holding the connection; every later call fails until a restart.
    pub fn poisoned(&self) -> bool {
        self.inner.connection.is_poisoned()
    }

    /// Runs `f` on the connection on tokio's blocking pool, never on the async runtime.
    /// Wrap writes that belong together in `connection.transaction()`. Each Event `f` committed
    /// goes to [`Store::bus`] before this returns, also when the caller hung up.
    ///
    /// At the `debug` log level, a call that waited for or held the connection over
    /// [`SLOW_CALL`] is logged with where it came from: the one connection makes a slow
    /// writer everyone's wait.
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
                timed(
                    caller,
                    || inner.connection.lock().map_err(|_| StoreError::Poisoned),
                    |connection| {
                        let result = f(connection);
                        inner.settle(connection);
                        result
                    },
                )
            })
            .await?
        }
    }

    /// [`Store::call`] on this thread, for a rewrite at start: nothing is served yet.
    pub fn call_at_start<T>(
        &self,
        f: impl FnOnce(&mut Connection) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        let mut connection = (self.inner.connection.lock()).map_err(|_| StoreError::Poisoned)?;
        let result = f(&mut connection);
        self.inner.settle(&connection);
        result
    }

    pub(super) fn changes(&self) -> &Changes {
        &self.inner.changes
    }

    /// [`Store::call`] for rows read by their key on every request, such as its sign-in: on a
    /// connection of their own, so a request waits for neither the writer nor a long read.
    #[track_caller]
    pub fn look_up<T, F>(&self, f: F) -> impl Future<Output = Result<T, StoreError>> + use<T, F>
    where
        F: FnOnce(&Connection) -> Result<T, StoreError> + Send + 'static,
        T: Send + 'static,
    {
        let inner = Arc::clone(&self.inner);
        let caller = std::panic::Location::caller();
        async move {
            tokio::task::spawn_blocking(move || {
                // Each statement is its own snapshot: a panicked lookup leaves nothing open.
                let lock = || Ok((inner.lookups.lock()).unwrap_or_else(PoisonError::into_inner));
                timed(caller, lock, |connection| f(connection))
            })
            .await?
        }
    }

    /// [`Store::call`] for a long read, on a reader connection: neither a write nor a short
    /// read waits for it, and four long reads run side by side; a fifth waits. `f` sees one
    /// snapshot of the store and cannot write (`query_only`).
    #[track_caller]
    pub fn read<T, F>(&self, f: F) -> impl Future<Output = Result<T, StoreError>> + use<T, F>
    where
        F: FnOnce(&mut Connection) -> Result<T, StoreError> + Send + 'static,
        T: Send + 'static,
    {
        let inner = Arc::clone(&self.inner);
        let caller = std::panic::Location::caller();
        async move {
            tokio::task::spawn_blocking(move || {
                // A read that panicked wrote nothing: its open snapshot is all it can leave.
                let lock = || {
                    // The first free reader.
                    let free = inner
                        .readers
                        .iter()
                        .find_map(|reader| match reader.try_lock() {
                            Ok(reader) => Some(reader),
                            Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
                            Err(TryLockError::WouldBlock) => None,
                        });
                    let reader = match free {
                        Some(reader) => reader,
                        None => inner.readers[0]
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner),
                    };
                    if !reader.is_autocommit() {
                        reader.execute_batch("ROLLBACK")?;
                    }
                    Ok(reader)
                };
                timed(caller, lock, |reader| {
                    reader.execute_batch("BEGIN")?;
                    let result = f(reader);
                    reader.execute_batch("ROLLBACK")?;
                    result
                })
            })
            .await?
        }
    }
}

/// Runs `f` on the connection `lock` gives; at the `debug` log level, logs a call that waited
/// for or held it over [`SLOW_CALL`] with where it came from.
fn timed<'a, T>(
    caller: &std::panic::Location<'_>,
    lock: impl FnOnce() -> Result<MutexGuard<'a, Connection>, StoreError>,
    f: impl FnOnce(&mut Connection) -> Result<T, StoreError>,
) -> Result<T, StoreError> {
    let asked = Instant::now();
    let mut connection = lock()?;
    let waited = asked.elapsed();
    let result = f(&mut connection);
    drop(connection);
    let held = asked.elapsed() - waited;
    if waited + held >= SLOW_CALL {
        tracing::debug!(
            waited_ms = waited.as_millis() as u64,
            held_ms = held.as_millis() as u64,
            %caller,
            "slow store call"
        );
    }
    result
}

const SLOW_STATEMENT: Duration = Duration::from_millis(10);
const SLOW_CALL: Duration = Duration::from_millis(100);

/// Registered at every open, since the log level changes without a restart: each statement
/// pays one callback.
fn time_statements(connection: &mut Connection) -> Result<(), StoreError> {
    connection.trace_v2(
        TraceEventCodes::SQLITE_TRACE_PROFILE,
        Some(|event: TraceEvent<'_>| {
            if let TraceEvent::Profile(statement, took) = event
                && took >= SLOW_STATEMENT
            {
                let ms = took.as_secs_f64() * 1000.0;
                tracing::debug!(ms, sql = %statement.sql(), "slow statement");
            }
        }),
    )?;
    Ok(())
}

/// SQL `comparable(text)`: [`crate::title::comparable`], so a name filter in SQL
/// reads names as every other name comparison does. NULL stays NULL.
fn add_comparable(connection: &Connection) -> Result<(), StoreError> {
    connection.create_scalar_function(
        "comparable",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |context| {
            let name: Option<String> = context.get(0)?;
            Ok(name.map(|name| crate::title::comparable(&name)))
        },
    )?;
    Ok(())
}

/// The writer's connection, its tables not looked at.
fn connect(path: &Path) -> Result<Connection, StoreError> {
    let wrap = |source: OpenError| StoreError::Open {
        path: path.to_path_buf(),
        source,
    };
    if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        fs::create_dir_all(dir).map_err(|e| wrap(e.into()))?;
    }
    make_private(path).map_err(|e| wrap(e.into()))?;
    let mut connection = Connection::open(path).map_err(|e| wrap(e.into()))?;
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
    // The scratch image has no temporary folder (docs/architecture/store.md).
    connection.pragma_update(None, "temp_store", "MEMORY")?;
    time_statements(&mut connection)?;
    add_comparable(&connection)?;
    Ok(connection)
}

fn open(path: &Path, areas: &[Tables]) -> Result<Connection, StoreError> {
    let mut connection = connect(path)?;
    let areas: Vec<&Tables> = std::iter::once(&TABLES).chain(areas).collect();
    let wanted = Connection::open_in_memory()?;
    run(&wanted, &areas)?;
    let transaction = connection.transaction()?;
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

/// Makes the database its owner's alone, one put back from a copy included. SQLite gives the
/// `-wal` and `-shm` files it makes the database's own mode.
fn make_private(path: &Path) -> io::Result<()> {
    fs::OpenOptions::new()
        .append(true)
        .create(true)
        .mode(PRIVATE)
        .open(path)?;
    for end in ["", "-wal", "-shm"] {
        let mut file = path.as_os_str().to_owned();
        file.push(end);
        match fs::set_permissions(&file, fs::Permissions::from_mode(PRIVATE)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                // Another user's file, or a mount without modes: the store still works.
                tracing::warn!(path = %path.display(), %error, "the database stays readable by others");
            }
            _ => {}
        }
    }
    Ok(())
}

/// Negative is KiB. A Library page walks the same rows once a statement, and SQLite's 2 MB does
/// not hold them.
const READER_CACHE_KIB: i64 = -16_384;

/// A connection for [`Store::read`], on the store [`open`] made.
fn open_reader(path: &Path) -> Result<Connection, StoreError> {
    let mut connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| StoreError::Open {
        path: path.to_path_buf(),
        source: e.into(),
    })?;
    connection.pragma_update(None, "query_only", "ON")?;
    connection.pragma_update(None, "temp_store", "MEMORY")?;
    connection.pragma_update(None, "cache_size", READER_CACHE_KIB)?;
    time_statements(&mut connection)?;
    add_comparable(&connection)?;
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

    use crate::{Event, LoggedEvent};

    use super::*;

    const OLD: Tables = Tables {
        area: "test",
        sql: "CREATE TABLE IF NOT EXISTS thing (
                  id TEXT PRIMARY KEY,
                  name TEXT NOT NULL UNIQUE
              ) STRICT;
              CREATE TABLE IF NOT EXISTS gone (id TEXT PRIMARY KEY) STRICT;",
    };

    fn opened(dir: &TempDir, areas: &'static [Tables]) -> Result<Store, StoreError> {
        Store::open(dir.path().join("bowerbird.db"), areas)
    }

    fn skipped(by: &str) -> Event {
        Event::OnboardingSkipped { by: by.into() }
    }

    /// The caller of each Event told of since the last look.
    fn told(events: &mut tokio::sync::broadcast::Receiver<LoggedEvent>) -> Vec<String> {
        std::iter::from_fn(|| events.try_recv().ok())
            .map(|logged| match logged.event {
                Event::OnboardingSkipped { by } => by,
                event => panic!("{event:?}"),
            })
            .collect()
    }

    #[tokio::test]
    async fn every_event_committed_is_told_of_in_order_and_none_rolled_back() {
        let dir = TempDir::new().unwrap();
        let store = opened(&dir, &[]).unwrap();
        let mut events = store.bus().subscribe();
        store
            .call(|connection| {
                let dropped = connection.transaction()?;
                event_log::append(&dropped, &skipped("rolled back"))?;
                drop(dropped);
                // Takes the `rowid` the one rolled back had.
                event_log::append(connection, &skipped("a"))?;
                let kept = connection.transaction()?;
                event_log::append(&kept, &skipped("b"))?;
                event_log::append(&kept, &skipped("c"))?;
                kept.commit()?;
                Ok(())
            })
            .await
            .unwrap();
        assert_eq!(told(&mut events), ["a", "b", "c"]);
        let failed: Result<(), _> = store
            .call(|connection| {
                event_log::append(connection, &skipped("before the failure"))?;
                let transaction = connection.transaction()?;
                event_log::append(&transaction, &skipped("rolled back"))?;
                Err(StoreError::Conflict("no".into()))
            })
            .await;
        assert!(failed.is_err());
        assert_eq!(told(&mut events), ["before the failure"]);
    }

    /// Nobody hears of an Event while its transaction can still roll back.
    #[tokio::test]
    async fn an_event_is_told_of_after_its_commit_though_the_caller_hung_up() {
        let dir = TempDir::new().unwrap();
        let store = opened(&dir, &[]).unwrap();
        let mut listener = store.bus().listen(|_| true);
        let mut events = store.bus().subscribe();
        let (stored, seen) = tokio::sync::oneshot::channel();
        let (go, gate) = std::sync::mpsc::channel::<()>();
        let call = tokio::spawn(store.call(move |connection| {
            let transaction = connection.transaction()?;
            event_log::append(&transaction, &skipped("a"))?;
            stored.send(()).unwrap();
            gate.recv().unwrap();
            transaction.commit()?;
            Ok(())
        }));
        seen.await.unwrap();
        assert!(events.try_recv().is_err(), "not committed yet");
        call.abort();
        assert!(call.await.unwrap_err().is_cancelled());
        go.send(()).unwrap();
        listener.heard().await.unwrap();
        assert_eq!(told(&mut events), ["a"]);
    }

    #[tokio::test]
    async fn a_listener_hears_once_of_all_it_acts_on_and_never_of_the_rest() {
        let dir = TempDir::new().unwrap();
        let store = opened(&dir, &[]).unwrap();
        let mut listener =
            (store.bus()).listen(|event| matches!(event, Event::OnboardingSkipped { .. }));
        let pruned = || Event::HistoryPruned { events: 1, jobs: 0 };
        let quiet = async |listener: &mut crate::Listener| {
            let waited = Duration::from_millis(20);
            tokio::time::timeout(waited, listener.heard())
                .await
                .is_err()
        };
        let log = async |events: Vec<Event>| {
            let all = move |c: &mut Connection| {
                events
                    .iter()
                    .try_for_each(|event| event_log::append(c, event))
            };
            store.call(all).await.unwrap();
        };
        log(vec![pruned()]).await;
        assert!(quiet(&mut listener).await);
        log(vec![pruned(), skipped("a"), pruned(), skipped("b")]).await;
        listener.heard().await.unwrap();
        assert!(quiet(&mut listener).await, "both were stored by then");
        log((0..2000).map(|_| pruned()).collect()).await;
        listener.heard().await.unwrap();
        drop(store);
        assert!(listener.heard().await.is_none());
    }

    #[test]
    fn a_table_of_another_shape_refuses_to_start_and_names_the_way_back() {
        const NEW: Tables = Tables {
            area: "test",
            sql: "CREATE TABLE IF NOT EXISTS thing (
                      id TEXT PRIMARY KEY,
                      name TEXT NOT NULL UNIQUE,
                      body TEXT NOT NULL
                  ) STRICT;",
        };
        let dir = TempDir::new().unwrap();
        opened(&dir, &[OLD]).unwrap();
        let refused = opened(&dir, &[NEW]).unwrap_err().to_string();
        assert!(
            refused.contains("is from another version of Bowerbird"),
            "{refused}"
        );
        assert!(
            refused.contains(
                "table thing: the file has `column body TEXT NOT NULL`, the store has `UNIQUE (name)`"
            ),
            "{refused}"
        );
        assert!(refused.contains("table gone is in no file"), "{refused}");
    }

    #[test]
    fn a_comment_or_whitespace_edit_opens_and_an_added_index_appears() {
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
        opened(&dir, &[OLD]).unwrap();
        opened(&dir, &[EDITED]).unwrap();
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

    /// The Library's long read held the one connection, and every other request, a
    /// short read or a write, waited for it. Gates the test holds stand in for long calls.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_long_read_and_a_long_write_each_leave_the_other_connection_free() {
        let dir = TempDir::new().unwrap();
        let store = opened(&dir, &[OLD]).unwrap();
        let short = |store: &Store| {
            let store = store.clone();
            async move {
                let call = store.call(|connection| {
                    Ok(connection
                        .query_row("SELECT count(*) FROM thing", [], |row| row.get::<_, i64>(0))?)
                });
                tokio::time::timeout(Duration::from_secs(30), call)
                    .await
                    .expect("the short call never waits for the long one")
            }
        };
        // A long read: the short call and a write finish while it holds its connection.
        let (entered, inside) = std::sync::mpsc::channel();
        let (release, gate) = std::sync::mpsc::channel::<()>();
        let long = store.read(move |connection| {
            let before: i64 =
                connection.query_row("SELECT count(*) FROM thing", [], |row| row.get(0))?;
            entered.send(()).unwrap();
            gate.recv().unwrap();
            let after: i64 =
                connection.query_row("SELECT count(*) FROM thing", [], |row| row.get(0))?;
            Ok((before, after))
        });
        let long = tokio::spawn(long);
        tokio::task::spawn_blocking(move || inside.recv().unwrap())
            .await
            .unwrap();
        let wrote = store.call(|connection| {
            Ok(connection.execute("INSERT INTO thing (id, name) VALUES ('a', 'A')", [])?)
        });
        tokio::time::timeout(Duration::from_secs(30), wrote)
            .await
            .expect("a write never waits for a long read")
            .unwrap();
        assert_eq!(short(&store).await.unwrap(), 1);
        release.send(()).unwrap();
        // One snapshot: the write landed mid-read and the read never saw it.
        assert_eq!(long.await.unwrap().unwrap(), (0, 0));

        // A long write: a read finishes while it holds the writer.
        let (entered, inside) = std::sync::mpsc::channel();
        let (release, gate) = std::sync::mpsc::channel::<()>();
        let writing = tokio::spawn(store.call(move |connection| {
            let transaction = connection.transaction()?;
            transaction.execute("INSERT INTO thing (id, name) VALUES ('b', 'B')", [])?;
            entered.send(()).unwrap();
            gate.recv().unwrap();
            transaction.commit()?;
            Ok(())
        }));
        tokio::task::spawn_blocking(move || inside.recv().unwrap())
            .await
            .unwrap();
        let read = store.read(|connection| {
            Ok(connection
                .query_row("SELECT count(*) FROM thing", [], |row| row.get::<_, i64>(0))?)
        });
        let read = tokio::time::timeout(Duration::from_secs(30), read)
            .await
            .expect("a read never waits for a write")
            .unwrap();
        assert_eq!(read, 1, "the write is not committed yet");
        store
            .check()
            .expect("a busy writer is answering, and the check waits for nothing");
        release.send(()).unwrap();
        writing.await.unwrap().unwrap();
    }

    /// The Library page's first rows and `media_path_list`'s read are both long reads,
    /// sent together; neither waits for the other.
    #[tokio::test(flavor = "multi_thread")]
    async fn two_long_reads_run_side_by_side() {
        let dir = TempDir::new().unwrap();
        let store = opened(&dir, &[OLD]).unwrap();
        let (entered, inside) = std::sync::mpsc::channel();
        let (release, gate) = std::sync::mpsc::channel::<()>();
        let long = tokio::spawn(store.read(move |_| {
            entered.send(()).unwrap();
            gate.recv().unwrap();
            Ok(())
        }));
        tokio::task::spawn_blocking(move || inside.recv().unwrap())
            .await
            .unwrap();
        let other = store.read(|connection| {
            Ok(connection
                .query_row("SELECT count(*) FROM thing", [], |row| row.get::<_, i64>(0))?)
        });
        let other = tokio::time::timeout(Duration::from_secs(30), other)
            .await
            .expect("a second long read never waits for the first")
            .unwrap();
        assert_eq!(other, 0);
        release.send(()).unwrap();
        long.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn a_read_cannot_write() {
        let dir = TempDir::new().unwrap();
        let store = opened(&dir, &[OLD]).unwrap();
        let wrote = store
            .read(|connection| {
                Ok(connection.execute("INSERT INTO thing (id, name) VALUES ('a', 'A')", [])?)
            })
            .await;
        assert!(wrote.is_err(), "{wrote:?}");
        let read = store
            .read(|connection| {
                Ok(connection
                    .query_row("SELECT count(*) FROM thing", [], |row| row.get::<_, i64>(0))?)
            })
            .await
            .unwrap();
        assert_eq!(read, 0);
    }

    #[test]
    fn the_database_is_its_owners_alone_one_an_older_build_made_included() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("bowerbird.db");
        fs::write(&path, b"").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        let _store = opened(&dir, &[OLD]).unwrap();
        for file in ["bowerbird.db", "bowerbird.db-wal", "bowerbird.db-shm"] {
            let mode = fs::metadata(dir.path().join(file))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600, "{file}");
        }
    }
}
