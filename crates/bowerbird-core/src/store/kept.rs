//! Answers kept until a table they were read from changes, so a page or a round does not work
//! the whole Library out again when nothing in it moved.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, PoisonError};

use rusqlite::Connection;
use rusqlite::hooks::{Action, AuthAction, AuthContext, Authorization};

use super::{Store, StoreError};

/// How many calls changed each table since the open.
#[derive(Debug, Default)]
pub(super) struct Changes {
    counts: Mutex<HashMap<String, u64>>,
    touched: Arc<Mutex<Touched>>,
}

/// What the running call changed.
#[derive(Debug, Default)]
struct Touched {
    tables: BTreeSet<String>,
    /// The `rowid` of each Event it inserted, also one it rolled back.
    events: Vec<i64>,
}

impl Changes {
    /// Sees every row the writer changes. SQLite leaves out a `DELETE` with no `WHERE`.
    pub(super) fn watch(&self, writer: &mut Connection) -> Result<(), StoreError> {
        let touched = Arc::clone(&self.touched);
        writer.update_hook(Some(
            move |action: Action, _: &str, table: &str, rowid: i64| {
                let mut touched = touched.lock().unwrap_or_else(PoisonError::into_inner);
                if !touched.tables.contains(table) {
                    touched.tables.insert(table.to_owned());
                }
                if table == "event" && action == Action::SQLITE_INSERT {
                    touched.events.push(rowid);
                }
            },
        ))?;
        Ok(())
    }

    /// Counts what a call changed. After its commit, never before: a read between the two would
    /// keep the old rows under the new count. Answers the `rowid` of each Event it inserted.
    pub(super) fn settle(&self) -> Vec<i64> {
        let touched =
            std::mem::take(&mut *self.touched.lock().unwrap_or_else(PoisonError::into_inner));
        if !touched.tables.is_empty() {
            let mut counts = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
            for table in touched.tables {
                *counts.entry(table).or_default() += 1;
            }
        }
        touched.events
    }

    fn now(&self) -> HashMap<String, u64> {
        (self.counts.lock())
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// The last answer of one read, for [`Store::read_kept`] and [`Store::call_kept`].
#[derive(Debug)]
pub struct Kept<K, T> {
    /// Held only to copy it out or in: [`Store::kept`] waits for no read.
    answer: Mutex<Option<Arc<Answer<K, T>>>>,
    /// Held through a read, so callers at once share one.
    reading: tokio::sync::Mutex<()>,
}

#[derive(Debug)]
struct Answer<K, T> {
    key: K,
    /// Each table it was read from, at its count then.
    tables: Vec<(String, u64)>,
    value: Arc<T>,
}

impl<K, T> Default for Kept<K, T> {
    fn default() -> Self {
        Self {
            answer: Mutex::new(None),
            reading: tokio::sync::Mutex::new(()),
        }
    }
}

impl<K: PartialEq, T> Kept<K, T> {
    fn fresh(&self, key: &K, changes: &Changes) -> Option<Arc<T>> {
        let answer = (self.answer.lock())
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .filter(|answer| answer.key == *key)?;
        let now = changes.now();
        (answer.tables.iter())
            .all(|(table, count)| now.get(table).copied().unwrap_or(0) == *count)
            .then(|| Arc::clone(&answer.value))
    }
}

impl Store {
    /// The last answer of [`Store::read_kept`] while it is still good; never reads, never waits.
    pub fn kept<K: PartialEq, T>(&self, kept: &Kept<K, T>, key: &K) -> Option<Arc<T>> {
        kept.fresh(key, self.changes())
    }

    /// [`Store::read`], or its last answer while `key` and every table it read are as they
    /// were. `key` holds all `f` reads that is not in the store. Callers at once wait for one
    /// read.
    #[track_caller]
    pub fn read_kept<K, T, F>(
        &self,
        kept: &Kept<K, T>,
        key: K,
        f: F,
    ) -> impl Future<Output = Result<Arc<T>, StoreError>>
    where
        K: PartialEq,
        F: FnOnce(&mut Connection) -> Result<T, StoreError> + Send + 'static,
        T: Send + 'static,
    {
        let read = self.read(move |connection| reads_of(connection, f));
        self.keep(kept, key, read)
    }

    /// [`Store::call`], not run again while `key` and every table it read are as they were. One
    /// that changed a table it reads runs once more.
    #[track_caller]
    pub fn call_kept<K, T, F>(
        &self,
        kept: &Kept<K, T>,
        key: K,
        f: F,
    ) -> impl Future<Output = Result<Arc<T>, StoreError>>
    where
        K: PartialEq,
        F: FnOnce(&mut Connection) -> Result<T, StoreError> + Send + 'static,
        T: Send + 'static,
    {
        let call = self.call(move |connection| reads_of(connection, f));
        self.keep(kept, key, call)
    }

    async fn keep<K: PartialEq, T>(
        &self,
        kept: &Kept<K, T>,
        key: K,
        read: impl Future<Output = Result<(T, BTreeSet<String>), StoreError>>,
    ) -> Result<Arc<T>, StoreError> {
        let _reading = kept.reading.lock().await;
        let changes = self.changes();
        if let Some(value) = kept.fresh(&key, changes) {
            return Ok(value);
        }
        // Before the read: a write beside it makes the answer old, never missed.
        let before = changes.now();
        let (value, tables) = read.await?;
        let value = Arc::new(value);
        let tables = (tables.into_iter())
            .map(|table| {
                let count = before.get(&table).copied().unwrap_or(0);
                (table, count)
            })
            .collect();
        let answer = Arc::new(Answer {
            key,
            tables,
            value: Arc::clone(&value),
        });
        *(kept.answer.lock()).unwrap_or_else(PoisonError::into_inner) = Some(answer);
        Ok(value)
    }
}

/// `f`'s answer and every table its statements read.
fn reads_of<T>(
    connection: &mut Connection,
    f: impl FnOnce(&mut Connection) -> Result<T, StoreError>,
) -> Result<(T, BTreeSet<String>), StoreError> {
    let tables = Arc::new(Mutex::new(BTreeSet::new()));
    let seen = Arc::clone(&tables);
    connection.authorizer(Some(move |context: AuthContext<'_>| {
        if let AuthAction::Read { table_name, .. } = context.action {
            let mut seen = seen.lock().unwrap_or_else(PoisonError::into_inner);
            if !seen.contains(table_name) {
                seen.insert(table_name.to_owned());
            }
        }
        Authorization::Allow
    }))?;
    let answer = f(connection);
    connection.authorizer(None::<fn(AuthContext<'_>) -> Authorization>)?;
    let tables = std::mem::take(&mut *tables.lock().unwrap_or_else(PoisonError::into_inner));
    Ok((answer?, tables))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use tempfile::TempDir;

    use super::*;
    use crate::store::Tables;

    const TWO: Tables = Tables {
        area: "test",
        sql: "CREATE TABLE IF NOT EXISTS thing (id TEXT PRIMARY KEY) STRICT;
              CREATE TABLE IF NOT EXISTS other (id TEXT PRIMARY KEY) STRICT;",
    };

    fn opened(dir: &TempDir) -> Store {
        Store::open(dir.path().join("bowerbird.db"), &[TWO]).unwrap()
    }

    async fn write(store: &Store, sql: &'static str) {
        store
            .call(move |connection| Ok(connection.execute(sql, [])?))
            .await
            .unwrap();
    }

    /// The Library asks for its pages side by side.
    #[tokio::test]
    async fn answers_asked_for_at_once_are_all_kept() {
        let dir = TempDir::new().unwrap();
        let store = opened(&dir);
        let kept = Kept::default();
        store.read_kept(&kept, (), |_| Ok(1)).await.unwrap();
        let found = || (0..20_000).all(|_| store.kept(&kept, &()).is_some());
        std::thread::scope(|scope| {
            let threads = [scope.spawn(found), scope.spawn(found)];
            assert!(threads.into_iter().all(|thread| thread.join().unwrap()));
        });
    }

    #[tokio::test]
    async fn a_kept_read_runs_again_only_when_its_key_or_a_table_it_read_changes() {
        let dir = TempDir::new().unwrap();
        let store = opened(&dir);
        let (kept, runs) = (Kept::default(), Arc::new(AtomicU32::new(0)));
        let read = async |key: &'static str| {
            let ran = Arc::clone(&runs);
            let count = store
                .read_kept(&kept, key, move |connection| {
                    ran.fetch_add(1, Ordering::Relaxed);
                    let sql = "SELECT count(*) FROM thing";
                    Ok(connection.query_row(sql, [], |row| row.get::<_, i64>(0))?)
                })
                .await
                .unwrap();
            (*count, runs.load(Ordering::Relaxed))
        };
        assert_eq!(read("a").await, (0, 1));
        assert_eq!(read("a").await, (0, 1), "nothing changed");
        write(&store, "INSERT INTO other (id) VALUES ('x')").await;
        assert_eq!(read("a").await, (0, 1), "a table it does not read");
        write(&store, "INSERT INTO thing (id) VALUES ('x')").await;
        assert_eq!(read("a").await, (1, 2), "a row added");
        write(&store, "UPDATE thing SET id = 'y'").await;
        assert_eq!(read("a").await, (1, 3), "a row changed");
        write(&store, "DELETE FROM thing WHERE id = 'y'").await;
        assert_eq!(read("a").await, (0, 4), "a row removed");
        assert_eq!(read("b").await, (0, 5), "another key");
        assert_eq!(store.kept(&kept, &"b").as_deref(), Some(&0));
        assert_eq!(store.kept(&kept, &"a"), None, "another key, not read");
        write(&store, "INSERT INTO thing (id) VALUES ('z')").await;
        assert_eq!(store.kept(&kept, &"b"), None, "a row added, not read");
    }

    #[tokio::test]
    async fn a_failed_kept_read_is_not_kept() {
        let dir = TempDir::new().unwrap();
        let store = opened(&dir);
        let kept = Kept::default();
        let failed = store
            .read_kept(&kept, (), |connection| {
                Ok(connection
                    .query_row("SELECT id FROM thing", [], |row| row.get::<_, String>(0))?)
            })
            .await;
        assert!(failed.is_err());
        let read = store
            .read_kept(&kept, (), |_| Ok("read".to_owned()))
            .await
            .unwrap();
        assert_eq!(*read, "read");
    }

    #[tokio::test]
    async fn a_kept_call_that_changed_what_it_reads_runs_once_more_then_rests() {
        let dir = TempDir::new().unwrap();
        let store = opened(&dir);
        let (kept, runs) = (Kept::default(), Arc::new(AtomicU32::new(0)));
        for _ in 0..4 {
            let ran = Arc::clone(&runs);
            store
                .call_kept(&kept, (), move |connection| {
                    ran.fetch_add(1, Ordering::Relaxed);
                    let sql = "INSERT INTO thing (id) SELECT 'x'
                               WHERE NOT EXISTS (SELECT 1 FROM thing)";
                    connection.execute(sql, [])?;
                    Ok(())
                })
                .await
                .unwrap();
        }
        assert_eq!(runs.load(Ordering::Relaxed), 2);
    }
}
