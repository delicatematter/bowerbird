use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_core::id::IndexerId;
use bowerbird_core::plugin::{Dropped, SearchQuery};
use bowerbird_core::{
    Access, CallContext, ErrorKind, Operation, OperationError, Registry, RegistryError, Release,
};
use bowerbird_torznab::{Capabilities, Fixture, Protocol, Torznab, parse_releases};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::indexers::Indexers;
use crate::listing::ListingReport;
use crate::recent_responses::RecentResponse;

pub fn register(registry: &mut Registry, indexers: &Arc<Indexers>) -> Result<(), RegistryError> {
    registry.register(IndexerTest {
        indexers: Arc::clone(indexers),
    })?;
    registry.register(IndexerResponse {
        indexers: Arc::clone(indexers),
    })?;
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IndexerTestInput {
    /// An Indexer from Config, searched live with `query`. Give this or `fixture`.
    #[serde(default)]
    pub indexer_id: Option<IndexerId>,
    /// A recorded Torznab response, parsed as it would be from an Indexer; `query` is
    /// ignored.
    #[serde(default)]
    pub fixture: Option<Fixture>,
    /// What to search `indexer_id` for; required with it.
    #[serde(default)]
    pub query: Option<SearchQuery>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct IndexerTestOutput {
    /// Only from a live Torznab Indexer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<Capabilities>,
    pub releases: Vec<Release>,
    /// Listings a script's pages gave that the contract check dropped, by reason.
    pub dropped: Dropped,
    /// A script's Listings in site order: the fields each gave, and for a dropped one the
    /// reason, field and value.
    pub listings: Vec<ListingReport>,
}

pub struct IndexerTest {
    indexers: Arc<Indexers>,
}

impl Operation for IndexerTest {
    const NAME: &'static str = "indexer_test";
    const DESCRIPTION: &'static str = "Run a search against an Indexer from Config, or parse a recorded response, and return the Releases found, with the Listings a script's pages gave that the contract check dropped. The Indexer's secrets show in links as markers, such as `⟦access:api_key⟧`.";
    const READ_ONLY: bool = true;
    type Input = IndexerTestInput;
    type Output = IndexerTestOutput;

    async fn call(
        &self,
        _: CallContext,
        input: IndexerTestInput,
    ) -> Result<IndexerTestOutput, OperationError> {
        match (input.indexer_id, input.fixture, input.query) {
            (None, Some(fixture), _) => {
                // The fixtures' links carry this made-up key, so they show its marker.
                let access = Access::default().with("api_key", "FIXTUREKEY");
                let releases = parse_releases(
                    fixture.body(),
                    &IndexerId::new(fixture.as_str()),
                    &BTreeMap::new(),
                    &access,
                )?;
                Ok(IndexerTestOutput {
                    capabilities: None,
                    releases,
                    dropped: Dropped::new(),
                    listings: Vec::new(),
                })
            }
            (Some(indexer_id), None, Some(query)) => {
                let indexer = self.indexers.get(&indexer_id).ok_or_else(|| {
                    OperationError::new(ErrorKind::NotFound, format!("no Indexer {indexer_id}"))
                        .with_hint("config_list with kind indexer shows them")
                })?;
                if indexer.protocol == Protocol::Script {
                    let script = self.indexers.script_indexer(&indexer_id, &indexer)?;
                    let searched = script.search_releases(&query).await?;
                    return Ok(IndexerTestOutput {
                        capabilities: None,
                        releases: searched.releases,
                        dropped: searched.dropped,
                        listings: searched.listings,
                    });
                }
                let torznab = Torznab::new(indexer_id, indexer, self.indexers.http().clone())?;
                let capabilities = torznab
                    .capabilities()
                    .await
                    .map_err(|e| torznab.redacted(e))?
                    .clone();
                let releases = torznab
                    .releases(&query)
                    .await
                    .map_err(|e| torznab.redacted(e))?;
                Ok(IndexerTestOutput {
                    capabilities: Some(capabilities),
                    releases,
                    dropped: Dropped::new(),
                    listings: Vec::new(),
                })
            }
            (Some(_), None, None) => Err(OperationError::new(
                ErrorKind::InvalidInput,
                "a live search needs a query",
            )),
            _ => Err(OperationError::new(
                ErrorKind::InvalidInput,
                "give exactly one of indexer_id and fixture",
            )),
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IndexerResponseInput {
    pub indexer_id: IndexerId,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct IndexerResponseOutput {
    /// Newest first: the last few since start, none for a Torznab Indexer.
    pub responses: Vec<RecentResponse>,
}

pub struct IndexerResponse {
    indexers: Arc<Indexers>,
}

impl Operation for IndexerResponse {
    const NAME: &'static str = "indexer_response";
    const DESCRIPTION: &'static str = "The last few Site requests a script Indexer sent and the Site responses it got, newest first, with secrets as markers and bodies cut at 256 KiB. Kept in memory since start, never stored. A response's `response` is what `parse` read: save it as a fixture to repair or test a script.";
    const READ_ONLY: bool = true;
    type Input = IndexerResponseInput;
    type Output = IndexerResponseOutput;

    async fn call(
        &self,
        _: CallContext,
        input: IndexerResponseInput,
    ) -> Result<IndexerResponseOutput, OperationError> {
        if self.indexers.get(&input.indexer_id).is_none() {
            return Err(OperationError::new(
                ErrorKind::NotFound,
                format!("no Indexer {}", input.indexer_id),
            )
            .with_hint("config_list with kind indexer shows them"));
        }
        Ok(IndexerResponseOutput {
            responses: self.indexers.responses().of(&input.indexer_id),
        })
    }
}
