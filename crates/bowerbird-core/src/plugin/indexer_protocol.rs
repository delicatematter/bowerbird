use futures::future::BoxFuture;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::operation::OperationError;
use crate::release::Release;
use crate::title::{ExternalIds, Kind};

/// How an Indexer turns a query into Releases. One value per configured Indexer: it holds
/// that Indexer's URL and key and stamps its `IndexerId` on every Release.
pub trait IndexerProtocol: Send + Sync {
    fn search<'a>(
        &'a self,
        query: &'a SearchQuery,
    ) -> BoxFuture<'a, Result<Vec<Release>, OperationError>>;
}

/// What the Search stage asks every Indexer. A protocol uses the ids when its Indexer
/// supports them and falls back to the name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SearchQuery {
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
    pub ids: ExternalIds,
}
