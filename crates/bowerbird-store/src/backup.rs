//! Backups: a consistent copy of the database (`VACUUM INTO`) and of the Config directory,
//! one folder each under `backups.dir`. Restoring is by hand while Bowerbird is stopped
//! (docs/restore.md); `check` says whether a copy is fit to restore.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Instant;

use bowerbird_core::confined;
use bowerbird_core::{Event, EventBus, date};
use rusqlite::{Connection, OpenFlags};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::backup_settings::BackupSettings;
use crate::event_log;
use crate::store::{Store, StoreError};

/// The database's file name inside a Backup's folder.
pub const DATABASE: &str = "bowerbird.db";
const CONFIG: &str = "config";

/// A Backup's folder name: `2026-12-12T101500Z-schema9`, when it was made and the
/// database's schema version. One path component, so it never leaves `backups.dir`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
pub struct BackupName(String);

impl BackupName {
    fn new(created_at: i64, schema_version: u32) -> Self {
        let stamp = date::timestamp(created_at).replace(':', "");
        Self(format!("{stamp}-schema{schema_version}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Unix seconds, read back from the name.
    pub fn created_at(&self) -> Option<i64> {
        let stamp = self.0.get(..18)?;
        let (date, time) = stamp.split_at_checked(11)?;
        let time = time.get(..6)?;
        date::seconds(&format!(
            "{date}{}:{}:{}Z",
            &time[..2],
            &time[2..4],
            &time[4..6]
        ))
    }
}

impl FromStr for BackupName {
    type Err = StoreError;

    fn from_str(name: &str) -> Result<Self, StoreError> {
        let plain = name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
        if name.is_empty() || name.len() > 100 || name.starts_with('.') || !plain {
            return Err(StoreError::BadBackup(format!(
                "{name:?} is not a Backup name; backup_list shows them"
            )));
        }
        Ok(Self(name.to_owned()))
    }
}

impl TryFrom<String> for BackupName {
    type Error = StoreError;

    fn try_from(name: String) -> Result<Self, StoreError> {
        name.parse()
    }
}

impl From<BackupName> for String {
    fn from(name: BackupName) -> Self {
        name.0
    }
}

impl fmt::Display for BackupName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Backup {
    pub name: BackupName,
    /// RFC 3339, UTC.
    pub created_at: String,
    /// The database and Config files together.
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Created {
    pub backup: Backup,
    pub duration_ms: u64,
}

/// What a Backup holds, from [`check`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct BackupCheck {
    pub path: PathBuf,
    /// Each area's migration in the file, all at or below what this binary knows.
    pub areas: Vec<AreaVersion>,
    pub titles: u64,
    pub wants: u64,
    pub jobs: u64,
    pub events: u64,
    /// RFC 3339, UTC; none for an empty event log.
    pub newest_event_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct AreaVersion {
    pub area: String,
    pub version: u32,
}

/// Makes, lists and removes Backups. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Backups {
    store: Store,
    bus: EventBus,
    dir: PathBuf,
    config_dir: PathBuf,
}

impl Backups {
    /// `config_dir` is copied into every Backup beside the database.
    pub fn new(
        settings: &BackupSettings,
        store: Store,
        bus: EventBus,
        config_dir: PathBuf,
    ) -> Self {
        Self {
            store,
            bus,
            dir: settings.dir.clone(),
            config_dir,
        }
    }

    /// Writes a Backup as of `now` (Unix seconds) and logs `backup_created`. Writers carry
    /// on meanwhile: the copy reads one snapshot on its own connection.
    pub async fn create(&self, now: i64, by: Option<String>) -> Result<Created, StoreError> {
        let started = Instant::now();
        // Opens and migrates the database if nothing has yet.
        let schema_version = self
            .store
            .call(|connection| schema_version(connection))
            .await?;
        let name = BackupName::new(now, schema_version);
        let database = self.store.path().to_owned();
        let (dir, config_dir) = (self.dir.clone(), self.config_dir.clone());
        let backup =
            tokio::task::spawn_blocking(move || write(&database, &config_dir, &dir, name, now))
                .await??;
        let event = Event::BackupCreated {
            by,
            backup: backup.name.to_string(),
            size_bytes: backup.size_bytes,
        };
        self.log(event).await?;
        Ok(Created {
            backup,
            duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        })
    }

    /// Newest first. Folders not named like a Backup are left out.
    pub async fn list(&self) -> Result<Vec<Backup>, StoreError> {
        let dir = self.dir.clone();
        tokio::task::spawn_blocking(move || list(&dir)).await?
    }

    pub async fn remove(
        &self,
        name: &BackupName,
        by: Option<String>,
    ) -> Result<Backup, StoreError> {
        let backup = self
            .list()
            .await?
            .into_iter()
            .find(|backup| backup.name == *name)
            .ok_or_else(|| StoreError::NotFound(format!("backup {name}")))?;
        let (dir, path) = (self.dir.clone(), self.dir.join(name.as_str()));
        tokio::task::spawn_blocking(move || {
            confined::remove_dir_all(&dir, &path).map_err(|error| io_error(&path, &error))
        })
        .await??;
        let event = Event::BackupRemoved {
            by,
            backup: name.to_string(),
        };
        self.log(event).await?;
        Ok(backup)
    }

    pub(crate) async fn log(&self, event: Event) -> Result<(), StoreError> {
        let logged = self
            .store
            .call(move |connection| event_log::append(connection, &event))
            .await?;
        self.bus.publish(logged);
        Ok(())
    }
}

/// The sum of every area's migration version: a label for names, not a compatibility
/// check (that is [`check`]'s, area by area).
fn schema_version(connection: &Connection) -> Result<u32, StoreError> {
    Ok(connection.query_row(
        "SELECT coalesce(sum(version), 0) FROM migration_version",
        [],
        |row| row.get(0),
    )?)
}

/// Writes into a hidden folder and renames it at the end, so a half-written Backup is
/// never listed or restored.
fn write(
    database: &Path,
    config_dir: &Path,
    dir: &Path,
    name: BackupName,
    now: i64,
) -> Result<Backup, StoreError> {
    let target = dir.join(name.as_str());
    if target.exists() {
        return Err(StoreError::Conflict(format!(
            "backup {name} exists; wait a second and try again"
        )));
    }
    let partial = dir.join(format!(".{name}.partial"));
    confined::remove_dir_all(dir, &partial).map_err(|error| io_error(&partial, &error))?;
    fs::create_dir_all(&partial).map_err(|error| io_error(&partial, &error))?;
    let result = copy_database(database, &partial.join(DATABASE)).and_then(|()| {
        copy_tree(config_dir, &partial.join(CONFIG), dir)
            .map_err(|error| io_error(config_dir, &error))
    });
    if let Err(error) = result {
        let _ = confined::remove_dir_all(dir, &partial);
        return Err(error);
    }
    confined::rename(dir, &partial, &target).map_err(|error| io_error(&target, &error))?;
    Ok(Backup {
        size_bytes: size(&target).map_err(|error| io_error(&target, &error))?,
        created_at: date::timestamp(now),
        name,
    })
}

fn copy_database(database: &Path, copy: &Path) -> Result<(), StoreError> {
    // Its own read-only connection: VACUUM INTO reads one snapshot while the store's
    // connection keeps writing (WAL).
    let source = Connection::open_with_flags(
        database,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    source.busy_timeout(std::time::Duration::from_secs(5))?;
    let target = copy
        .to_str()
        .ok_or_else(|| StoreError::BadBackup(format!("{} is not UTF-8", copy.display())))?;
    source.execute("VACUUM INTO ?1", [target])?;
    // One self-contained file: no -wal beside it to forget when restoring.
    let copy = Connection::open(copy)?;
    copy.pragma_update(None, "journal_mode", "DELETE")?;
    Ok(())
}

/// Plain files and folders only; Config holds nothing else. A missing `from` copies
/// nothing: no Config written yet. `skip` is `backups.dir`, left out should Config sit
/// above it, or the copy would recurse into itself.
fn copy_tree(from: &Path, to: &Path, skip: &Path) -> io::Result<()> {
    let entries = match fs::read_dir(from) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    fs::create_dir_all(to)?;
    for entry in entries {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            if entry.path() != skip {
                copy_tree(&entry.path(), &target, skip)?;
            }
        } else if kind.is_file() {
            confined::copy(to, &entry.path(), &target)?;
        }
    }
    Ok(())
}

fn size(path: &Path) -> io::Result<u64> {
    let mut total = 0;
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            total += size(&entry.path())?;
        } else if kind.is_file() {
            total += entry.metadata()?.len();
        }
    }
    Ok(total)
}

fn list(dir: &Path) -> Result<Vec<Backup>, StoreError> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(io_error(dir, &error)),
    };
    let mut backups = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| io_error(dir, &error))?;
        let Some(name) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<BackupName>().ok())
        else {
            continue;
        };
        let Some(created_at) = name.created_at() else {
            continue;
        };
        let path = entry.path();
        if !path.join(DATABASE).is_file() {
            continue;
        }
        backups.push(Backup {
            size_bytes: size(&path).map_err(|error| io_error(&path, &error))?,
            created_at: date::timestamp(created_at),
            name,
        });
    }
    backups.sort_by(|a, b| b.name.cmp(&a.name));
    Ok(backups)
}

/// Opens a Backup read-only (its folder or the database file), checks its integrity and
/// that every area's migration is one `known` covers, and counts what it holds.
pub fn check(path: &Path, known: &[(&'static str, u32)]) -> Result<BackupCheck, StoreError> {
    let file = if path.is_dir() {
        path.join(DATABASE)
    } else {
        path.to_owned()
    };
    let bad = |what: &str, error: &dyn fmt::Display| {
        StoreError::BadBackup(format!("{}: {what}: {error}", file.display()))
    };
    if !file.is_file() {
        return Err(StoreError::BadBackup(format!(
            "{} is not a file",
            file.display()
        )));
    }
    let connection = Connection::open_with_flags(
        &file,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| bad("opening", &error))?;
    let integrity: String = connection
        .query_row("PRAGMA integrity_check(1)", [], |row| row.get(0))
        .map_err(|error| bad("reading", &error))?;
    if integrity != "ok" {
        return Err(bad("damaged", &integrity));
    }
    let mut statement = connection
        .prepare("SELECT area, version FROM migration_version ORDER BY area")
        .map_err(|error| bad("not a Bowerbird database", &error))?;
    let areas: Vec<AreaVersion> = statement
        .query_map([], |row| {
            Ok(AreaVersion {
                area: row.get(0)?,
                version: row.get(1)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    for found in &areas {
        match known.iter().find(|(area, _)| *area == found.area) {
            Some((_, version)) if found.version <= *version => {}
            Some((_, version)) => {
                return Err(bad(
                    "from a newer Bowerbird",
                    &format!(
                        "area {} is at migration {}, this binary knows up to {version}",
                        found.area, found.version
                    ),
                ));
            }
            None => {
                return Err(bad(
                    "from a newer Bowerbird",
                    &format!("this binary has no area {}", found.area),
                ));
            }
        }
    }
    let count = |table: &str| -> Result<u64, StoreError> {
        let sql = format!("SELECT count(*) FROM {table}");
        let count: i64 = connection.query_row(&sql, [], |row| row.get(0))?;
        Ok(u64::try_from(count).unwrap_or_default())
    };
    Ok(BackupCheck {
        path: file.clone(),
        titles: count("title")?,
        wants: count("want")?,
        jobs: count("job")?,
        events: count("event")?,
        newest_event_at: connection
            .query_row("SELECT max(happened_at) FROM event", [], |row| row.get(0))?,
        areas,
    })
}

fn io_error(path: &Path, error: &io::Error) -> StoreError {
    StoreError::Io {
        path: path.to_owned(),
        source: io::Error::new(error.kind(), error.to_string()),
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests forge backups by hand")]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;
    use crate::testing::{event_at, ids, store};

    const NOW: i64 = 1_781_258_115;

    fn backups(dir: &tempfile::TempDir, store: &Store) -> Backups {
        let settings = BackupSettings {
            dir: dir.path().join("data/backups"),
            ..BackupSettings::default()
        };
        Backups::new(
            &settings,
            store.clone(),
            EventBus::default(),
            dir.path().join("data/config"),
        )
    }

    fn event_ids(path: &Path) -> Vec<String> {
        let connection = Connection::open(path).unwrap();
        ids(&connection, "SELECT id FROM event ORDER BY seq")
    }

    #[tokio::test]
    async fn a_backup_taken_while_a_writer_runs_is_a_consistent_prefix_with_the_config() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir);
        store.check().await.unwrap();
        let config = dir.path().join("data/config/indexers");
        fs::create_dir_all(&config).unwrap();
        fs::write(config.join("stubs.yaml"), "url: http://stubs\n").unwrap();

        let stop = Arc::new(AtomicBool::new(false));
        let (wrote, mut written) = tokio::sync::watch::channel(0_usize);
        let writer = {
            let (store, stop) = (store.clone(), Arc::clone(&stop));
            tokio::spawn(async move {
                while !stop.load(Ordering::Relaxed) {
                    store.call(|c| Ok(event_at(c, NOW, &[]))).await.unwrap();
                    wrote.send_modify(|count| *count += 1);
                }
            })
        };
        written.wait_for(|count| *count >= 2).await.unwrap();
        let created = backups(&dir, &store).create(NOW, None).await.unwrap();
        let at_backup = *written.borrow();
        written
            .wait_for(|count| *count >= at_backup + 2)
            .await
            .unwrap();
        stop.store(true, Ordering::Relaxed);
        writer.await.unwrap();

        let folder = dir
            .path()
            .join("data/backups")
            .join(created.backup.name.as_str());
        assert_eq!(
            fs::read_to_string(folder.join("config/indexers/stubs.yaml")).unwrap(),
            "url: http://stubs\n"
        );
        let copied = event_ids(&folder.join(DATABASE));
        let live = event_ids(store.path());
        assert!(
            !copied.is_empty() && copied.len() + 1 < live.len(),
            "copied mid-write"
        );
        assert_eq!(copied[..], live[..copied.len()], "a prefix of the live log");

        let checked = check(&folder, &store.known_migrations()).unwrap();
        assert_eq!(checked.events, copied.len() as u64);
        assert_eq!(checked.titles, 0);
        assert_eq!(
            checked.newest_event_at.as_deref(),
            Some("2026-06-12T09:55:15Z")
        );
        let listed = backups(&dir, &store).list().await.unwrap();
        assert_eq!(listed, [created.backup]);
        assert_eq!(listed[0].name.created_at(), Some(NOW));
    }

    #[tokio::test]
    async fn check_refuses_a_truncated_file_and_a_newer_schema() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir);
        store.call(|c| Ok(event_at(c, NOW, &[]))).await.unwrap();
        let backups = backups(&dir, &store);
        let folder = dir.path().join("data/backups").join(
            backups
                .create(NOW, None)
                .await
                .unwrap()
                .backup
                .name
                .as_str(),
        );
        let known = store.known_migrations();
        assert!(check(&folder, &known).is_ok());

        let newer = dir.path().join("newer.db");
        fs::copy(folder.join(DATABASE), &newer).unwrap();
        Connection::open(&newer)
            .unwrap()
            .execute(
                "UPDATE migration_version SET version = 99 WHERE area = 'engine'",
                [],
            )
            .unwrap();
        let error = check(&newer, &known).unwrap_err().to_string();
        assert!(error.contains("newer Bowerbird"), "{error}");

        let truncated = dir.path().join("truncated.db");
        let bytes = fs::read(folder.join(DATABASE)).unwrap();
        fs::write(&truncated, &bytes[..bytes.len() / 2]).unwrap();
        assert!(matches!(
            check(&truncated, &known),
            Err(StoreError::BadBackup(_))
        ));
        assert!(matches!(
            check(&dir.path().join("missing"), &known),
            Err(StoreError::BadBackup(_))
        ));
    }

    #[test]
    fn a_name_is_one_plain_path_component() {
        for name in ["../data", "a/b", ".hidden", "", "x y"] {
            assert!(name.parse::<BackupName>().is_err(), "{name:?}");
        }
        let name = BackupName::new(NOW, 5);
        assert_eq!(name.as_str(), "2026-06-12T095515Z-schema5");
        assert_eq!(name.as_str().parse::<BackupName>().unwrap(), name);
    }
}
