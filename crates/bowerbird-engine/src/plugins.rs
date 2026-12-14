use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_core::SeedingRule;
use bowerbird_core::id::IndexerId;
use bowerbird_core::plugin::{
    ContainerReader, DownloadClient, IndexerProtocol, MetadataSource, Placer, Processor,
};
use bowerbird_rules::Profiles;

/// The plugins a Job runs over. Built once in `main.rs`. A missing download client fails
/// Fetch with the reason recorded. The Parser is not one:
/// `bowerbird_parser::for_kind` picks it by the Title's Kind.
#[derive(Clone)]
pub struct Plugins {
    /// Matches pending Wants as the worker paces them.
    pub metadata_source: Arc<dyn MetadataSource>,
    pub indexers: Arc<Indexers>,
    pub profiles: Profiles,
    pub download_client: Option<Arc<dyn DownloadClient>>,
    /// Makes new files from the Download's before Place, in the Unpack folder.
    pub processor: Option<Arc<dyn Processor>>,
    /// Verify reads each matched video's container before Place.
    pub container_reader: Arc<dyn ContainerReader>,
    pub placer: Arc<dyn Placer>,
    pub seeding_rules: Arc<SeedingRules>,
}

/// The seeding rule a Tracker in Config states now, Unmanaged for an id it lacks. Asked at
/// every round, so a saved rule applies to its downloads from the next one.
pub type SeedingRules = dyn Fn(&IndexerId) -> SeedingRule + Send + Sync;

/// The Indexers in Config, built for their protocol. Asked at every Search, so an applied
/// Indexer change reaches the next Job without a restart.
pub type Indexers = dyn Fn() -> BTreeMap<IndexerId, Arc<dyn IndexerProtocol>> + Send + Sync;

/// Whether Config has an Indexer, for the store's Want reads.
pub fn has_indexer(indexers: Arc<Indexers>) -> bowerbird_store::want::HasIndexer {
    Arc::new(move || !indexers().is_empty())
}
