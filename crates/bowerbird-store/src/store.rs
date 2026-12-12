use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bowerbird_core::{ErrorKind, OperationError};
use rusqlite::trace::{TraceEvent, TraceEventCodes};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};

use crate::store_settings::StoreSettings;

/// One area's tables: migrations in order, embedded with `include_str!`. A crate with
/// tables exports one and the binary passes it to [`Store::new`]; never edit another
/// area's migrations once merged, append a new one.
#[derive(Debug)]
pub struct Migrations {
    /// Key in `migration_version`; never rename it.
    pub area: &'static str,
    pub steps: &'static [&'static str],
}

/// Want, Title, Part and the event log. Applied before every other area's.
pub const MIGRATIONS: Migrations = Migrations {
    area: "store",
    steps: &[
        include_str!("../migrations/0001_model.sql"),
        include_str!("../migrations/0002_title_metadata.sql"),
        include_str!("../migrations/0003_metadata_sources.sql"),
        include_str!("../migrations/0004_last_profile.sql"),
        include_str!("../migrations/0005_part_absolute.sql"),
    ],
};

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("opening {path}: {source}")]
    Open { path: PathBuf, source: OpenError },
    #[error(
        "area {area} is at migration {found}, but this binary knows only up to {known}: the database is from a newer binary, or from before a migration reset"
    )]
    NewerMigrations {
        area: &'static str,
        found: u32,
        known: u32,
    },
    #[error("area {area} migration {version}: {source}")]
    Migration {
        area: &'static str,
        version: u32,
        source: rusqlite::Error,
    },
    #[error("{0} not found")]
    NotFound(String),
    /// The row is not in a state that allows the change.
    #[error("{0}")]
    Conflict(String),
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    /// A Backup's file cannot be used: unreadable, damaged, or from a newer binary.
    #[error("{0}")]
    BadBackup(String),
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
            StoreError::BadBackup(_) => Self::new(ErrorKind::InvalidInput, error.to_string()),
            StoreError::Open { .. } => Self::new(ErrorKind::Unavailable, error.to_string())
                .with_hint("check the store path in settings and that it is writable"),
            StoreError::NewerMigrations { .. } => {
                Self::new(ErrorKind::Unavailable, error.to_string())
                    .with_hint(
                        "run the newer Bowerbird binary that wrote this database; after a migration reset, start from an empty database",
                    )
            }
            StoreError::Poisoned => Self::new(ErrorKind::Unavailable, error.to_string()),
            _ => Self::new(ErrorKind::Internal, error.to_string()),
        }
    }
}

/// The SQLite file holding state. Cheap to clone. Opens and migrates on first use, so
/// commands that never touch it (`--help`, `--server`) create no file; `serve` opens it
/// up front with [`Store::check`].
#[derive(Debug, Clone)]
pub struct Store {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    settings: StoreSettings,
    migrations: &'static [Migrations],
    // One connection: SQLite has one writer anyway, and reads are fast enough to share it.
    connection: Mutex<Option<Connection>>,
}

impl Store {
    /// `migrations` are the other areas' tables, applied after [`MIGRATIONS`] in this order.
    pub fn new(settings: StoreSettings, migrations: &'static [Migrations]) -> Self {
        Self {
            inner: Arc::new(Inner {
                settings,
                migrations,
                connection: Mutex::new(None),
            }),
        }
    }

    /// Opens and migrates if nothing has yet, then checks the connection answers.
    pub async fn check(&self) -> Result<(), StoreError> {
        self.call(|connection| Ok(connection.query_row("SELECT 1", [], |_| Ok(()))?))
            .await
    }

    pub fn path(&self) -> &Path {
        &self.inner.settings.path
    }

    /// Every area this binary migrates, with the newest migration it knows.
    pub fn known_migrations(&self) -> Vec<(&'static str, u32)> {
        std::iter::once(&MIGRATIONS)
            .chain(self.inner.migrations)
            .map(|area| (area.area, area.steps.len() as u32))
            .collect()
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
                    None => open(&inner.settings, inner.migrations)?,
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

/// Under a Playground clock, SQL's `'now'` must read it too, or a Job's `updated_at` and
/// the worker's clock drift apart by hours a minute. SQLite takes the time only from its
/// VFS, which needs `unsafe` to replace, so `strftime` and `unixepoch` are overridden:
/// `'now'` becomes the clock's time and SQLite's own function, on a plain in-memory
/// connection, does the rest.
fn follow_playground_clock(connection: &Connection) -> Result<(), StoreError> {
    use rusqlite::functions::FunctionFlags;
    use rusqlite::types::Value;

    thread_local! {
        static PLAIN: Result<Connection, String> =
            Connection::open_in_memory().map_err(|error| error.to_string());
    }
    if bowerbird_core::date::playground_clock().is_none() {
        return Ok(());
    }
    // Where each takes its time value; absent means now.
    for (name, at) in [("strftime", 1), ("unixepoch", 0)] {
        connection.create_scalar_function(
            name,
            -1,
            FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_INNOCUOUS,
            move |context| {
                let now = Value::Text(bowerbird_core::date::timestamp(
                    bowerbird_core::date::now_seconds(),
                ));
                let mut args = (0..context.len())
                    .map(|i| context.get::<Value>(i))
                    .collect::<rusqlite::Result<Vec<Value>>>()?;
                match args.get_mut(at) {
                    Some(Value::Text(text)) if text.eq_ignore_ascii_case("now") => {
                        args[at] = now;
                    }
                    Some(_) => {}
                    None => args.push(now),
                }
                let sql = format!("SELECT {name}({})", vec!["?"; args.len()].join(", "));
                PLAIN.with(|plain| {
                    let plain = plain.as_ref().map_err(|error| {
                        rusqlite::Error::UserFunctionError(error.clone().into())
                    })?;
                    plain.query_row(&sql, rusqlite::params_from_iter(args), |row| {
                        row.get::<_, Value>(0)
                    })
                })
            },
        )?;
    }
    Ok(())
}

fn open(settings: &StoreSettings, migrations: &[Migrations]) -> Result<Connection, StoreError> {
    let path = &settings.path;
    let wrap = |source: OpenError| StoreError::Open {
        path: path.clone(),
        source,
    };
    if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        fs::create_dir_all(dir).map_err(|e| wrap(e.into()))?;
    }
    let mut connection = Connection::open(path).map_err(|e| wrap(e.into()))?;
    // WAL lets the CLI read while `serve` writes; the timeout covers the brief overlap
    // of two writers in two processes.
    connection.busy_timeout(Duration::from_secs(5))?;
    let journal_mode: String =
        connection.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))?;
    if !journal_mode.eq_ignore_ascii_case("wal") {
        tracing::warn!(
            path = %path.display(),
            journal_mode,
            "SQLite refused WAL; CLI reads will block while serve writes"
        );
    }
    connection.pragma_update(None, "synchronous", "NORMAL")?;
    connection.pragma_update(None, "foreign_keys", "ON")?;
    time_statements(&mut connection)?;
    follow_playground_clock(&connection)?;
    migrate(&mut connection, &MIGRATIONS)?;
    for area in migrations {
        migrate(&mut connection, area)?;
    }
    Ok(connection)
}

/// Applies the area's pending migrations in one transaction. `IMMEDIATE` takes the write
/// lock before reading the version, so two processes starting at once cannot both apply.
fn migrate(connection: &mut Connection, migrations: &Migrations) -> Result<(), StoreError> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    transaction.execute_batch(
        "CREATE TABLE IF NOT EXISTS migration_version (
            area TEXT PRIMARY KEY,
            version INTEGER NOT NULL
        ) STRICT",
    )?;
    let applied: u32 = transaction
        .query_row(
            "SELECT version FROM migration_version WHERE area = ?1",
            [migrations.area],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or(0);
    let known = migrations.steps.len() as u32;
    if applied > known {
        return Err(StoreError::NewerMigrations {
            area: migrations.area,
            found: applied,
            known,
        });
    }
    if applied == known {
        return Ok(());
    }
    let pending = migrations.steps.iter().zip(1..).skip(applied as usize);
    for (sql, version) in pending {
        transaction
            .execute_batch(sql)
            .map_err(|source| StoreError::Migration {
                area: migrations.area,
                version,
                source,
            })?;
    }
    transaction.execute(
        "INSERT INTO migration_version (area, version) VALUES (?1, ?2)
         ON CONFLICT (area) DO UPDATE SET version = excluded.version",
        (migrations.area, known),
    )?;
    transaction.commit()?;
    Ok(())
}
