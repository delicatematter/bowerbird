use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_core::id::{IndexerId, ProfileId};
use bowerbird_core::plugin::{
    DownloadClient, IndexerProtocol, Matcher, Parser, Placer, Processor, Rule,
};
use bowerbird_core::{OperationError, Profile};

/// The plugins a Job runs over. Built once in `main.rs`. A missing one fails the Step that
/// needs it, with the reason recorded, so shadow mode runs without a download client.
#[derive(Clone)]
pub struct Plugins {
    pub indexers: BTreeMap<IndexerId, Arc<dyn IndexerProtocol>>,
    pub parser: Arc<dyn Parser>,
    pub rule_chains: Option<Arc<dyn RuleChains>>,
    pub download_client: Option<Arc<dyn DownloadClient>>,
    pub processors: Vec<Named<dyn Processor>>,
    pub matcher: Option<Arc<dyn Matcher>>,
    pub placer: Arc<dyn Placer>,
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

/// A Profile's Rules, built and in order: what Decide runs.
#[derive(Clone)]
pub struct RuleChain {
    pub profile: Profile,
    pub rules: Vec<Named<dyn Rule>>,
}

/// Builds the rule chain of a Want's Profile. Asked at every Decide, so an applied Profile
/// change reaches the next Job.
pub trait RuleChains: Send + Sync {
    /// `not_found` for an unknown Profile; `invalid_input` when a Rule cannot read its
    /// arguments.
    fn rule_chain(&self, profile_id: &ProfileId) -> Result<RuleChain, OperationError>;
}
