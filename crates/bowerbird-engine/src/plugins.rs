use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_core::id::IndexerId;
use bowerbird_core::plugin::{
    ContainerReader, DownloadClient, IndexerProtocol, Matcher, MetadataSource, Placer, Processor,
};
use bowerbird_rules::Profiles;

/// The plugins a Job runs over. Built once in `main.rs`. A missing download client fails
/// Fetch with the reason recorded, so shadow mode runs without one. The Parser is not one:
/// `bowerbird_parser::for_kind` picks it by the Title's Kind.
#[derive(Clone)]
pub struct Plugins {
    /// Matches pending Wants as the worker paces them.
    pub metadata_source: Arc<dyn MetadataSource>,
    pub indexers: Arc<dyn Indexers>,
    pub profiles: Profiles,
    pub download_client: Option<Arc<dyn DownloadClient>>,
    pub processors: Vec<Named<dyn Processor>>,
    pub matcher: Arc<dyn Matcher>,
    /// Verify reads each matched video's container before Place.
    pub container_reader: Arc<dyn ContainerReader>,
    pub placer: Arc<dyn Placer>,
}

/// The Indexers in Config, built for their protocol. Asked at every Search, so an applied
/// Indexer change reaches the next Job without a restart.
pub trait Indexers: Send + Sync {
    fn indexers(&self) -> BTreeMap<IndexerId, Arc<dyn IndexerProtocol>>;
}

impl<F> Indexers for F
where
    F: Fn() -> BTreeMap<IndexerId, Arc<dyn IndexerProtocol>> + Send + Sync,
{
    fn indexers(&self) -> BTreeMap<IndexerId, Arc<dyn IndexerProtocol>> {
        self()
    }
}

/// A plugin with the name its step results carry.
pub struct Named<T: ?Sized> {
    pub name: String,
    pub plugin: Arc<T>,
}

impl<T: ?Sized> Clone for Named<T> {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            plugin: Arc::clone(&self.plugin),
        }
    }
}
