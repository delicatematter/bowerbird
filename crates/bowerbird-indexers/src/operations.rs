use std::sync::Arc;

use bowerbird_core::id::{IndexerId, IndexerScriptId};
use bowerbird_core::plugin::{Dropped, SearchQuery};
use bowerbird_core::{
    CallContext, ErrorKind, NoInput, Operation, OperationError, Registry, RegistryError, Release,
    date,
};
use bowerbird_http::{RateLimit, RateLimitKey};
use bowerbird_torznab::{Capabilities, Protocol, Torznab};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::indexer_script::SignIn;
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
    registry.register(IndexerList {
        indexers: Arc::clone(indexers),
    })?;
    Ok(())
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct IndexerListOutput {
    pub indexers: Vec<ListedIndexer>,
    /// Every Indexer script, built in or from Config, by id.
    pub scripts: Vec<ListedScript>,
}

/// What a new Indexer using the script starts from.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ListedScript {
    pub id: IndexerScriptId,
    pub name: Option<String>,
    pub url: Option<String>,
    /// What a new Indexer using it is held to: the script's, else `http.indexer_rate_limit`.
    pub rate_limit: RateLimit,
    pub sign_in: Vec<SignIn>,
    /// The Access names it gives with the first Sign-in.
    pub access: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ListedIndexer {
    pub id: IndexerId,
    pub protocol: Protocol,
    /// Its own, its script's, or `http.indexer_rate_limit`.
    pub rate_limit: RateLimit,
    /// Only with a `per_day`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quota: Option<QuotaToday>,
}

/// A daily quota as it stands today.
#[derive(Debug, Serialize, JsonSchema)]
pub struct QuotaToday {
    pub per_day: u32,
    pub used: u32,
    pub left: u32,
    /// The next 00:00 UTC.
    pub resets_at: String,
}

pub struct IndexerList {
    indexers: Arc<Indexers>,
}

impl Operation for IndexerList {
    const NAME: &'static str = "indexer_list";
    const DESCRIPTION: &'static str = "Every Indexer in Config with its protocol, its Rate limit and, with a `per_day`, its daily quota: calls used and left today and when it resets (00:00 UTC). A restart keeps both. Also every Indexer script, built in or from Config, with its site's name and address, its Sign-ins, its Rate limit and the Access names a new Indexer gives.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = IndexerListOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<IndexerListOutput, OperationError> {
        let http = self.indexers.http();
        let mut indexers = Vec::new();
        for (id, indexer) in self.indexers.items().iter() {
            let key = RateLimitKey::Indexer(id.clone());
            let quota = http.quota(&key).await.map(|quota| QuotaToday {
                per_day: quota.per_day,
                used: quota.used,
                left: quota.left(),
                resets_at: date::timestamp(quota.resets_at),
            });
            indexers.push(ListedIndexer {
                id: id.clone(),
                protocol: indexer.protocol,
                rate_limit: http.rate_limit(&key),
                quota,
            });
        }
        let scripts = (self.indexers.scripts().all().into_iter())
            .map(|(id, script)| ListedScript {
                access: script.first_access(),
                id,
                name: script.name,
                url: script.url,
                rate_limit: script
                    .rate_limit
                    .unwrap_or_else(|| http.default_rate_limit()),
                sign_in: script.sign_in,
            })
            .collect();
        Ok(IndexerListOutput { indexers, scripts })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IndexerTestInput {
    /// An Indexer from Config, searched live.
    pub indexer_id: IndexerId,
    pub query: SearchQuery,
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
    const DESCRIPTION: &'static str = "Run a search against an Indexer from Config and return the Releases found, with the Listings a script's pages gave that the contract check dropped. The Indexer's secrets show in links as markers, such as `⟦access:api_key⟧`.";
    const READ_ONLY: bool = true;
    type Input = IndexerTestInput;
    type Output = IndexerTestOutput;

    async fn call(
        &self,
        _: CallContext,
        input: IndexerTestInput,
    ) -> Result<IndexerTestOutput, OperationError> {
        let IndexerTestInput { indexer_id, query } = input;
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
