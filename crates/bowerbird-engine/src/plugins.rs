use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bowerbird_core::id::IndexerId;
use bowerbird_core::plugin::{
    ContainerReader, DownloadClient, DownloadClientKind, IndexerProtocol, MetadataSource, Placer,
    Processor,
};
use bowerbird_core::{Percent, SeedingRule, Title};
use bowerbird_profiles::Profiles;
use bowerbird_titles::want::TrackerOrderOf;

/// The plugins a Job runs over. Built once in `main.rs`. A missing download client fails
/// Fetch with the reason recorded. The Parser is not one:
/// `bowerbird_profiles::parser::for_kind` picks it by the Title's Kind.
#[derive(Clone)]
pub struct Plugins {
    /// Matches pending Wants as the worker paces them.
    pub metadata_source: Arc<dyn MetadataSource>,
    pub indexers: Arc<Indexers>,
    /// Every Tracker's points, on or off: a held file keeps those of the one it came from.
    pub tracker_order: TrackerOrderOf,
    pub profiles: Profiles,
    pub download_client: Arc<DownloadClientNow>,
    pub former_client: Arc<FormerClient>,
    /// Makes new files from the Download's before Place, in the Unpack folder.
    pub processor: Option<Arc<dyn Processor>>,
    /// Verify reads each matched video's container before Place.
    pub container_reader: Arc<dyn ContainerReader>,
    pub placer: Arc<dyn Placer>,
    pub seeding_rules: Arc<SeedingRules>,
    pub cross_seeding: Arc<CrossSeeding>,
    pub hit_and_run_threshold: Arc<HitAndRunThreshold>,
}

/// Where a Tracker's downloads must finish.
#[derive(Debug, Clone, PartialEq)]
pub struct MustFinish {
    /// The share of the whole torrent, once downloaded.
    pub at: Percent,
    /// The Tracker's name, as pages show it.
    pub tracker: String,
}

/// A Tracker's [`MustFinish`]; `None` when its downloads may always be canceled. Asked at every
/// round, as [`SeedingRules`] is.
pub type HitAndRunThreshold = dyn Fn(&IndexerId) -> Option<MustFinish> + Send + Sync;

/// The seeding rule a Tracker in Config states now, Unmanaged for an id it lacks. Asked at
/// every round, so a saved rule applies to its downloads from the next one.
pub type SeedingRules = dyn Fn(&IndexerId) -> SeedingRule + Send + Sync;

/// What is cross-seeded to a Tracker in Config, `None` while its `cross_seeding.enabled` is off
/// or for an id it lacks. Asked at every round, as [`SeedingRules`] is.
pub type CrossSeeding = dyn Fn(&IndexerId) -> Option<CrossSeedTo> + Send + Sync;

/// A Tracker's `cross_seeding.match`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrossSeedTo {
    Strict,
    /// Within the `security` settings' limits.
    Partial,
}

/// The download client the settings name now, `None` when there is none. Asked at each use,
/// so a saved change reaches the next call; a call in flight finishes on the client it got.
pub type DownloadClientNow = dyn Fn() -> Option<Arc<dyn DownloadClient>> + Send + Sync;

/// A download client that was chosen before, to remove what is left in it: its kind, and its
/// address, `None` for the one its settings hold. Signs in as its settings say now.
pub type FormerClient =
    dyn Fn(DownloadClientKind, Option<&str>) -> Option<Arc<dyn DownloadClient>> + Send + Sync;

/// The Indexers in Config, built for their protocol. Asked at every Search, so an applied
/// Indexer change reaches the next Job without a restart.
pub type Indexers = dyn Fn() -> BTreeMap<IndexerId, Arc<dyn IndexerProtocol>> + Send + Sync;

/// Whether a Tracker, saved or about to be, is searched for a Title.
pub type SearchedFor = Box<dyn Fn(&Title) -> bool + Send + Sync>;

/// Whether some Tracker in Config is used for the Title, for the store's Want reads.
pub fn has_indexer(indexers: Arc<Indexers>) -> bowerbird_titles::want::HasIndexer {
    Arc::new(move |title| indexers().values().any(|indexer| indexer.used_for(title)))
}

/// The Trackers a search for the Title asks.
pub(crate) fn searched_trackers(
    indexers: &Indexers,
    title: &bowerbird_core::Title,
) -> BTreeSet<IndexerId> {
    (indexers().into_iter())
        .filter(|(_, indexer)| indexer.searched_for(title))
        .map(|(id, _)| id)
        .collect()
}

/// Whether a search for the Title asks some Tracker in Config, for the store's Want reads.
pub fn is_searched(indexers: Arc<Indexers>) -> bowerbird_titles::want::HasIndexer {
    Arc::new(move |title| !searched_trackers(indexers.as_ref(), title).is_empty())
}
