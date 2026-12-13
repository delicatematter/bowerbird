use std::sync::Arc;

use bowerbird_auth::{CallerName, caller_names};
use bowerbird_core::ConfigKind;
use bowerbird_core::id::{IndexerId, IndexerScriptId};
use bowerbird_core::plugin::{Dropped, SearchQuery};
use bowerbird_core::{
    CallContext, ErrorKind, EventBus, NoInput, Operation, OperationError, Registry, RegistryError,
    Release, date,
};
use bowerbird_http::{RateLimit, RateLimitKey};
use bowerbird_store::event_log;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::indexer_script::{IndexerScript, ScriptOrigin, SignIn};
use crate::indexer_script_contract::IndexerScriptContract;
use crate::indexers::Indexers;
use crate::listing::ListingReport;
use crate::recent_responses::RecentResponse;
use crate::sign_in::Standing;
use crate::sign_in_hold::SignInHold;

/// `feed_pages`: the most Feed pages one poll reads, which the engine holds.
pub fn register(
    registry: &mut Registry,
    indexers: &Arc<Indexers>,
    bus: &EventBus,
    feed_pages: u32,
) -> Result<(), RegistryError> {
    registry.register(IndexerScriptContract {
        script_limits: indexers.script_limits().clone(),
        feed_pages,
    })?;
    registry.register(IndexerTest {
        indexers: Arc::clone(indexers),
    })?;
    registry.register(IndexerResponse {
        indexers: Arc::clone(indexers),
    })?;
    registry.register(IndexerList {
        indexers: Arc::clone(indexers),
    })?;
    registry.register(SignInHoldClear {
        indexers: Arc::clone(indexers),
        bus: bus.clone(),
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
    /// What a new Indexer using it is held to: the script's, else 10 a minute, 5 at once.
    pub rate_limit: RateLimit,
    pub sign_in: Vec<SignIn>,
    /// The Access names it gives with the first Sign-in.
    pub access: Vec<String>,
    pub origin: ScriptOrigin,
    /// Who saved the Config item: the Caller of the newest `config_applied` that wrote it.
    /// Absent for a built-in script, and once Retention pruned that Event.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<CallerName>,
    /// RFC 3339, UTC: when `by` saved it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved_at: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ListedIndexer {
    pub id: IndexerId,
    /// Its own, else its script's, else 10 a minute, 5 at once.
    pub rate_limit: RateLimit,
    /// Only with a `per_day`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quota: Option<QuotaToday>,
    /// A form sign-in's Site session is held, made with its Access as it is now.
    pub signed_in: bool,
    /// No form sign-in is tried until `sign_in_hold_clear` or its Access changes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sign_in_hold: Option<SignInHold>,
    /// Its Rate limit refuses every call until then: a pause after a 429 or a 503's
    /// Retry-After, or the day's quota spent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refused_until: Option<String>,
}

/// A daily quota as it stands today.
#[derive(Debug, Serialize, JsonSchema)]
pub struct QuotaToday {
    pub per_day: u32,
    /// Calls made today.
    pub used: u32,
    /// Calls charged ahead at the last write before a restart and not known to be made;
    /// they count against today's quota.
    pub reserved: u32,
    /// `per_day` less `used` and `reserved`.
    pub left: u32,
    /// The next 00:00 UTC.
    pub resets_at: String,
}

pub struct IndexerList {
    indexers: Arc<Indexers>,
}

impl Operation for IndexerList {
    const NAME: &'static str = "indexer_list";
    const DESCRIPTION: &'static str = "Every Indexer in Config with its Rate limit and, with a `per_day`, its daily quota: calls made today (`used`), calls `reserved` (charged ahead of a restart without knowing they were made: at most one burst per restart, and they count until the reset), calls `left` and when it resets (00:00 UTC). A restart never grants a call. Each also says, from what Bowerbird holds without calling the site, whether a form sign-in's session is held, its Sign-in hold (since when, why, and the error calls fail with), and until when its Rate limit refuses calls. Also every Indexer script with its site's name and address, its Sign-ins, its Rate limit, the Access names a new Indexer gives, and its `origin`: `builtin` (shipped in Bowerbird), `added` (a Config item, `config_list` kind `indexer_script`, with an id no built-in has) or `replaces_builtin` (a Config item run in place of the built-in of its id; deleting the item brings the built-in back); for the last two, who saved it (`by`, a name) and when (`saved_at`).";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = IndexerListOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<IndexerListOutput, OperationError> {
        let http = self.indexers.http();
        let mut indexers = Vec::new();
        for (id, item) in self.indexers.items().iter() {
            let key = RateLimitKey::Indexer(id.clone());
            let quota = http.quota(&key).await.map(|quota| QuotaToday {
                per_day: quota.per_day,
                used: quota.used,
                reserved: quota.reserved,
                left: quota.left(),
                resets_at: date::timestamp(quota.resets_at),
            });
            let (signed_in, sign_in_hold) = match self.indexers.standing(id, item).await {
                Standing::NoSession => (false, None),
                Standing::SignedIn => (true, None),
                Standing::Held(hold) => (false, Some(hold.served())),
            };
            indexers.push(ListedIndexer {
                id: id.clone(),
                rate_limit: http.rate_limit(&key),
                refused_until: http.refused_until(&key).await.map(date::timestamp),
                quota,
                signed_in,
                sign_in_hold,
            });
        }
        let (saved, callers) = (self.indexers.store())
            .call(|connection| {
                let saved = event_log::config_saved(connection, IndexerScript::KEY)?;
                let bys = saved.values().map(|saved| saved.by.as_str());
                let callers = caller_names(connection, date::now_seconds(), bys)?;
                Ok((saved, callers))
            })
            .await?;
        let scripts = (self.indexers.scripts().all().into_iter())
            .map(|(id, (script, origin))| {
                let saved = (origin != ScriptOrigin::Builtin)
                    .then(|| saved.get(id.as_str()))
                    .flatten();
                ListedScript {
                    access: script.first_access(),
                    name: script.name,
                    url: script.url,
                    rate_limit: script.rate_limit.unwrap_or(RateLimit::INDEXER),
                    sign_in: script.sign_in,
                    origin,
                    by: saved.and_then(|saved| callers.get(&saved.by).cloned()),
                    saved_at: saved.map(|saved| saved.at.clone()),
                    id,
                }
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
    /// Hands the script no categories in `query.categories`, not those it maps to the
    /// query's Kind: to find where a site files a Title its Kind's search misses.
    #[serde(default)]
    pub every_category: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct IndexerTestOutput {
    pub releases: Vec<Release>,
    /// Listings the script's pages gave that the contract check dropped, by reason.
    pub dropped: Dropped,
    /// The script's Listings in site order: the fields each gave, and for a dropped one
    /// the reason, field and value.
    pub listings: Vec<ListingReport>,
}

pub struct IndexerTest {
    indexers: Arc<Indexers>,
}

impl Operation for IndexerTest {
    const NAME: &'static str = "indexer_test";
    const DESCRIPTION: &'static str = "Run a search against an Indexer from Config and return the Releases found, with the Listings its script's pages gave that the contract check dropped. The Indexer's secrets show in links as markers, such as `⟦access:api_key⟧`.";
    const READ_ONLY: bool = true;
    type Input = IndexerTestInput;
    type Output = IndexerTestOutput;

    async fn call(
        &self,
        _: CallContext,
        input: IndexerTestInput,
    ) -> Result<IndexerTestOutput, OperationError> {
        let IndexerTestInput {
            indexer_id,
            query,
            every_category,
        } = input;
        let indexer = self.indexers.get(&indexer_id).ok_or_else(|| {
            OperationError::new(ErrorKind::NotFound, format!("no Indexer {indexer_id}"))
                .with_hint("config_list with kind indexer shows them")
        })?;
        let script = self.indexers.script_indexer(&indexer_id, &indexer)?;
        let searched = script.search_releases(&query, every_category).await?;
        Ok(IndexerTestOutput {
            releases: searched.releases,
            dropped: searched.dropped,
            listings: searched.listings,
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
    /// Newest first: the last few since start.
    pub responses: Vec<RecentResponse>,
}

pub struct IndexerResponse {
    indexers: Arc<Indexers>,
}

impl Operation for IndexerResponse {
    const NAME: &'static str = "indexer_response";
    const DESCRIPTION: &'static str = "The last few Site requests an Indexer sent and the Site responses it got, newest first, with the Indexer's values as markers, any other secret-named parameter (`passkey=`) REDACTED and bodies cut at 256 KiB. Kept in memory since start, never stored. A response's `response` is what `parse` read, but for the redactions: save it as a fixture to repair or test a script, after scrubbing any key under another name.";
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

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SignInHoldClearInput {
    pub indexer_id: IndexerId,
}

pub struct SignInHoldClear {
    indexers: Arc<Indexers>,
    bus: EventBus,
}

impl Operation for SignInHoldClear {
    const NAME: &'static str = "sign_in_hold_clear";
    const DESCRIPTION: &'static str = "Clear an Indexer's Sign-in hold, after checking the account in a browser: its next Feed poll or search signs in once, under its Rate limit. Signs in nothing itself. Answers the hold it cleared; logs `sign_in_hold_cleared` naming the Caller.";
    type Input = SignInHoldClearInput;
    type Output = SignInHold;

    async fn call(
        &self,
        context: CallContext,
        input: SignInHoldClearInput,
    ) -> Result<SignInHold, OperationError> {
        let indexer_id = input.indexer_id;
        if self.indexers.get(&indexer_id).is_none() {
            return Err(OperationError::new(
                ErrorKind::NotFound,
                format!("no Indexer {indexer_id}"),
            )
            .with_hint("config_list with kind indexer shows them"));
        }
        let (cleared, logged) = (self.indexers.sessions())
            .clear(&indexer_id, &context.caller)
            .await?;
        self.bus.publish(logged);
        Ok(cleared)
    }
}
