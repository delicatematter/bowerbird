//! Memory caches and File caches. SQLite holds state, never cache.

mod caches;
mod file_cache;
mod lock;
mod memory_cache;
mod operations;

pub use caches::{CacheError, CacheKind, CacheSettings, CacheUsage, Caches};
pub use file_cache::FileCache;
pub use memory_cache::MemoryCache;
pub use operations::{
    CacheClear, CacheClearInput, CacheClearOutput, CacheStats, CacheStatsOutput, register,
};
