use std::collections::BTreeMap;

use bowerbird_core::id::IndexerId;
use bowerbird_core::plugin::SearchQuery;
use bowerbird_core::{
    Access, CallContext, ErrorKind, KindReceiver, Operation, OperationError, Registry,
    RegistryError, Release,
};
use bowerbird_http::HttpClient;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::capabilities::Capabilities;
use crate::fixture::Fixture;
use crate::indexer::Indexer;
use crate::response::parse_releases;
use crate::torznab::Torznab;

pub fn register(
    registry: &mut Registry,
    indexers: KindReceiver<Indexer>,
    http: HttpClient,
) -> Result<(), RegistryError> {
    registry.register(IndexerTest { indexers, http })?;
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IndexerTestInput {
    /// An Indexer from Config, searched live with `query`. Give this or `fixture`.
    #[serde(default)]
    pub indexer_id: Option<IndexerId>,
    /// A recorded response, parsed as it would be from an Indexer; `query` is ignored.
    #[serde(default)]
    pub fixture: Option<Fixture>,
    /// What to search `indexer_id` for; required with it.
    #[serde(default)]
    pub query: Option<SearchQuery>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct IndexerTestOutput {
    /// Only from a live Indexer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<Capabilities>,
    pub releases: Vec<Release>,
}

pub struct IndexerTest {
    indexers: KindReceiver<Indexer>,
    http: HttpClient,
}

impl Operation for IndexerTest {
    const NAME: &'static str = "indexer_test";
    const DESCRIPTION: &'static str = "Run a search against an Indexer from Config, or parse a recorded response, and return the Releases found. The Indexer's key shows in download links as a marker, `⟦access:api_key⟧`.";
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
                })
            }
            (Some(indexer_id), None, Some(query)) => {
                let indexer = self.indexers.borrow().get(&indexer_id).cloned();
                let indexer = indexer.ok_or_else(|| {
                    OperationError::new(ErrorKind::NotFound, format!("no Indexer {indexer_id}"))
                        .with_hint("config_list with kind indexer shows them")
                })?;
                let torznab = Torznab::new(indexer_id, indexer, self.http.clone())?;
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
