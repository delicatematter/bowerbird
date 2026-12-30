//! Work that waits for a Tracker, each in a task of its own so the round goes on meanwhile
//! (engine.md). Nothing of it is stored: a restart does it again.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Mutex, MutexGuard, PoisonError};

use tokio::task::JoinHandle;

/// One piece of work per `K`, done from a `B`: asked for with another one, it starts over.
pub(crate) struct Beside<K, B, T>(Mutex<HashMap<K, Work<B, T>>>);

struct Work<B, T> {
    basis: B,
    task: JoinHandle<T>,
}

impl<B, T> Drop for Work<B, T> {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl<K, B, T> Default for Beside<K, B, T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<K: Eq + Hash, B: PartialEq, T: Send + 'static> Beside<K, B, T> {
    /// What `work` for `key` came to, handed out once: `None` while it runs, which this starts.
    /// With `in_line` (a tick) it is awaited here.
    pub(crate) async fn step(
        &self,
        key: K,
        basis: B,
        in_line: bool,
        work: impl Future<Output = T> + Send + 'static,
    ) -> Option<T> {
        let mut ended = {
            let mut all = self.all();
            let running = all.remove(&key).filter(|running| running.basis == basis);
            let running = running.unwrap_or_else(|| Work {
                basis,
                task: tokio::spawn(work),
            });
            if !in_line && !running.task.is_finished() {
                all.insert(key, running);
                return None;
            }
            running
        };
        match (&mut ended.task).await {
            Ok(output) => Some(output),
            // A panic: the next round does it again.
            Err(error) => {
                tracing::error!(%error, "working beside the round");
                None
            }
        }
    }

    /// Starts `work` for `key` in place of what ran.
    pub(crate) fn start(&self, key: K, basis: B, work: impl Future<Output = T> + Send + 'static) {
        let task = tokio::spawn(work);
        self.all().insert(key, Work { basis, task });
    }

    /// Whether work for `key` from `basis` runs, or ended and was not handed out.
    pub(crate) fn has(&self, key: &K, basis: &B) -> bool {
        (self.all().get(key)).is_some_and(|work| work.basis == *basis)
    }

    /// Ends the work for `key`; its wait at a Tracker gives up its turn.
    pub(crate) fn stop(&self, key: &K) {
        self.all().remove(key);
    }

    /// Ends the work of every other key.
    pub(crate) fn retain(&self, keep: impl Fn(&K) -> bool) {
        self.all().retain(|key, _| keep(key));
    }

    fn all(&self) -> MutexGuard<'_, HashMap<K, Work<B, T>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
