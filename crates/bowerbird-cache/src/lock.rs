use std::sync::{Mutex, MutexGuard};

/// Locks `mutex`; if a panic poisoned it, the contents are reset rather than read.
/// Everything behind these locks is cache state, safe to lose.
pub(crate) fn lock_or_reset<T: Default>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => {
            let mut guard = poisoned.into_inner();
            *guard = T::default();
            mutex.clear_poison();
            guard
        }
    }
}
