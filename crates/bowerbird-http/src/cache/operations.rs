use std::sync::Arc;

use bowerbird_core::{
    CallContext, ErrorKind, NoInput, Operation, OperationError, Registry, RegistryError, ToolClass,
};
use futures::future::BoxFuture;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::cache::caches::{CacheUsage, Caches};

/// What follows once `cache_clear` emptied a cache.
pub type Cleared = Arc<dyn Fn() -> BoxFuture<'static, Result<(), OperationError>> + Send + Sync>;

pub fn register(
    registry: &mut Registry,
    caches: &Caches,
    cleared: Cleared,
) -> Result<(), RegistryError> {
    registry
        .register(CacheStats {
            caches: caches.clone(),
        })?
        .register(CacheClear {
            caches: caches.clone(),
            cleared,
        })?;
    Ok(())
}

fn internal(name: &str, error: std::io::Error) -> OperationError {
    OperationError::new(ErrorKind::Internal, format!("cache {name}: {error}"))
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct CacheStatsOutput {
    pub caches: Vec<CacheUsage>,
}

pub struct CacheStats {
    caches: Caches,
}

impl Operation for CacheStats {
    const NAME: &'static str = "cache_stats";
    const DESCRIPTION: &'static str =
        "Entries, size, time-to-live, hits and misses of every memory cache and file cache.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = CacheStatsOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<CacheStatsOutput, OperationError> {
        let mut caches = Vec::new();
        for (name, cache) in self.caches.all() {
            caches.push(cache.usage().await.map_err(|e| internal(name, e))?);
        }
        Ok(CacheStatsOutput { caches })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CacheClearInput {
    /// As `cache_stats` names it. Omit for every cache.
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct CacheClearOutput {
    pub cleared: Vec<String>,
}

pub struct CacheClear {
    caches: Caches,
    cleared: Cleared,
}

impl Operation for CacheClear {
    const NAME: &'static str = "cache_clear";
    const DESCRIPTION: &'static str =
        "Empty one cache, or all. The next metadata_refresh looks every title up.";
    const CLASS: ToolClass = ToolClass::Settings;
    type Input = CacheClearInput;
    type Output = CacheClearOutput;

    async fn call(
        &self,
        _: CallContext,
        input: CacheClearInput,
    ) -> Result<CacheClearOutput, OperationError> {
        let all = self.caches.all();
        let mut cleared = Vec::new();
        for (name, cache) in &all {
            if input.name.as_deref().is_some_and(|wanted| wanted != *name) {
                continue;
            }
            cache.clear().await.map_err(|e| internal(name, e))?;
            cleared.push((*name).to_owned());
        }
        if let Some(wanted) = input.name
            && cleared.is_empty()
        {
            let names: Vec<&str> = all.iter().map(|(name, _)| *name).collect();
            let hint = if names.is_empty() {
                "no caches exist yet".to_owned()
            } else {
                format!("caches: {}", names.join(", "))
            };
            return Err(OperationError::new(
                ErrorKind::NotFound,
                format!("no cache named {wanted}"),
            )
            .with_hint(hint));
        }
        (self.cleared)().await?;
        Ok(CacheClearOutput { cleared })
    }
}
