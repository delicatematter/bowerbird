use std::sync::Arc;

use bowerbird_auth::{CallerName, caller_names};
use bowerbird_core::id::{AdapterId, IndexerId};
use bowerbird_core::plugin::{Dropped, SearchQuery};
use bowerbird_core::store::event_log;
use bowerbird_core::{
    CallContext, ErrorKind, EventBus, Kind, NoInput, Operation, OperationError, Registry,
    RegistryError, Release, ValidationError, date,
};
use bowerbird_core::{ConfigKind, SeedingRule};
use bowerbird_http::{RateLimit, RateLimitKey};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::adapter::{Adapter, AdapterOrigin, BasedOn, SignIn};
use crate::adapter_check::{AdapterCheck, ListedCheck};
use crate::adapter_contract::AdapterContract;
use crate::adapter_fixture::{AdapterFixtureKeep, AdapterFixtureList, AdapterFixtureRemove};
use crate::indexers::Indexers;
use crate::listing::ListingReport;
use crate::recent_responses::RecentResponse;
use crate::sign_in::{Standing, StandingDetail};
use crate::sign_in_hold::SignInHold;
use crate::tracker::{Tracker, kinds_used_for};

/// `feed_pages`: the most Feed pages one poll reads, which the engine holds.
pub fn register(
    registry: &mut Registry,
    indexers: &Arc<Indexers>,
    bus: &EventBus,
    feed_pages: u32,
) -> Result<(), RegistryError> {
    registry.register(AdapterContract {
        indexers: Arc::clone(indexers),
        feed_pages,
    })?;
    registry.register(AdapterCheck {
        indexers: Arc::clone(indexers),
    })?;
    registry.register(IndexerTest {
        indexers: Arc::clone(indexers),
    })?;
    registry.register(IndexerResponse {
        indexers: Arc::clone(indexers),
    })?;
    registry.register(TrackerList {
        indexers: Arc::clone(indexers),
    })?;
    registry.register(AdapterList {
        indexers: Arc::clone(indexers),
    })?;
    registry.register(AdapterFixtureKeep {
        indexers: Arc::clone(indexers),
    })?;
    registry.register(AdapterFixtureRemove {
        indexers: Arc::clone(indexers),
    })?;
    registry.register(AdapterFixtureList {
        indexers: Arc::clone(indexers),
    })?;
    registry.register(SignInHoldClear {
        indexers: Arc::clone(indexers),
        bus: bus.clone(),
    })?;
    Ok(())
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TrackerListOutput {
    pub trackers: Vec<ListedTracker>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct AdapterListOutput {
    /// Built in or from Config, by id.
    pub adapters: Vec<ListedAdapter>,
}

/// What a new Tracker using the Adapter starts from.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ListedAdapter {
    pub id: AdapterId,
    pub name: Option<String>,
    pub url: Option<String>,
    /// What a new Tracker using it is held to: the Adapter's, else 10 a minute, 5 at once.
    pub rate_limit: RateLimit,
    pub sign_in: Vec<SignIn>,
    /// The Access names a Tracker using it gives.
    pub access: Vec<String>,
    /// What a Tracker using it is searched for while its `searching.search_for` is empty.
    pub used_for: Vec<Kind>,
    pub origin: AdapterOrigin,
    /// Who saved the Config item: the Caller of the newest `config_applied` that wrote it.
    /// Absent for a built-in Adapter, and once Retention pruned that Event.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<CallerName>,
    /// RFC 3339, UTC: when `by` saved it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved_at: Option<String>,
    /// The Trackers naming it, on or off.
    pub used_by: Vec<IndexerId>,
    /// `adapter_check` on its fixtures.
    pub check: ListedCheck,
    /// The built-in it is a copy of.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub based_on: Option<BasedOn>,
    /// A copy whose built-in now ships other YAML than `based_on.hash`.
    pub built_in_changed: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ListedTracker {
    pub id: IndexerId,
    /// What a page calls it: its Adapter's site `name`, else its id.
    pub name: String,
    /// Its own, else its Adapter's, else 10 a minute, 5 at once.
    pub rate_limit: RateLimit,
    /// Only with a `quota`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quota: Option<QuotaToday>,
    /// Made with its Access as it is now: a form sign-in's Site session or hold, else the
    /// site's last answer to its key.
    pub standing: Standing,
    /// No form sign-in is tried until `sign_in_hold_clear` or its Access changes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sign_in_hold: Option<SignInHold>,
    /// Its Rate limit refuses every call until then: a pause after a 429 or a 503's
    /// Retry-After, or the day's quota spent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refused_until: Option<String>,
    /// The rule Bowerbird follows: its own, else Unmanaged.
    pub seeding: SeedingRule,
}

/// A daily quota as it stands today.
#[derive(Debug, Serialize, JsonSchema)]
pub struct QuotaToday {
    /// Calls made today.
    pub used: u32,
    /// Calls charged ahead at the last write before a crash and not known to be made;
    /// they count against today's quota.
    pub reserved: u32,
    /// The Rate limit's `quota` less `used` and `reserved`.
    pub left: u32,
    /// Those of `left` that only its Feed's polls may still take today; searches wait.
    pub kept_for_feed: u32,
    /// The next 00:00 UTC.
    pub resets_at: String,
}

pub struct TrackerList {
    indexers: Arc<Indexers>,
}

impl Operation for TrackerList {
    const NAME: &'static str = "tracker_list";
    const DESCRIPTION: &'static str = "Every Tracker in Config with its name, Rate limit \
        and daily quota (calls used, lost to a crash, left and kept for its Feed's polls, reset at 00:00 UTC), its `standing` and Sign-in hold as Bowerbird holds them without \
        calling the site, and until when its Rate limit refuses calls. `adapter_list` lists what a new Tracker \
        can use.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = TrackerListOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<TrackerListOutput, OperationError> {
        let http = self.indexers.http();
        let mut trackers = Vec::new();
        for (id, item) in self.indexers.items().iter() {
            let key = RateLimitKey::Indexer(id.clone());
            let kept_for_feed = if item.searching.check_new_releases {
                http.kept_for_feed(&key).await
            } else {
                0
            };
            let quota = http.quota(&key).await.map(|quota| QuotaToday {
                kept_for_feed,
                used: quota.used,
                reserved: quota.reserved,
                left: quota.left(),
                resets_at: date::timestamp(quota.resets_at),
            });
            let detail = self.indexers.standing(id, item).await;
            let sign_in_hold = match &detail {
                StandingDetail::Held(hold) => Some(hold.served()),
                _ => None,
            };
            let name = (self.indexers.adapters().get(&item.adapter))
                .and_then(|adapter| adapter.name)
                .unwrap_or_else(|| id.to_string());
            trackers.push(ListedTracker {
                id: id.clone(),
                name,
                rate_limit: http.rate_limit(&key),
                refused_until: http.refused_until(&key).await.map(date::timestamp),
                quota,
                standing: Standing::from(&detail),
                sign_in_hold,
                seeding: item.seeding_rule(),
            });
        }
        Ok(TrackerListOutput { trackers })
    }
}

pub struct AdapterList {
    indexers: Arc<Indexers>,
}

impl Operation for AdapterList {
    const NAME: &'static str = "adapter_list";
    const DESCRIPTION: &'static str = "Every Adapter with its site, Sign-ins, Rate limit, \
        the Access names a new Tracker using it gives, its `origin` (built in or added), \
        who saved it, the Trackers using it, its `adapter_check` result, and for a copy its \
        built-in and whether that built-in changed since.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = AdapterListOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<AdapterListOutput, OperationError> {
        let (saved, callers) = (self.indexers.store())
            .call(|connection| {
                let saved = event_log::config_saved(connection, Adapter::KEY)?;
                let bys = saved.values().map(|saved| saved.by.as_str());
                let callers = caller_names(connection, date::now_seconds(), bys)?;
                Ok((saved, callers))
            })
            .await?;
        let mut adapters = Vec::new();
        for (id, (adapter, origin)) in self.indexers.adapters().all() {
            let saved = (origin != AdapterOrigin::Builtin)
                .then(|| saved.get(id.as_str()))
                .flatten();
            let check = match self.indexers.check_saved(&id).await? {
                Some((_, checked)) => ListedCheck::from(&checked),
                // Removed by a save since `all` read it.
                None => continue,
            };
            adapters.push(ListedAdapter {
                access: (adapter.access_names().into_iter())
                    .map(str::to_owned)
                    .collect(),
                used_for: kinds_used_for(&adapter.search).to_vec(),
                used_by: self.indexers.used_by(&id),
                check,
                built_in_changed: adapter.built_in_changed(),
                based_on: adapter.based_on,
                name: adapter.name,
                url: adapter.url,
                rate_limit: adapter.rate_limit.unwrap_or(RateLimit::INDEXER),
                sign_in: adapter.sign_in,
                origin,
                by: saved.and_then(|saved| callers.get(&saved.by).cloned()),
                saved_at: saved.map(|saved| saved.at.clone()),
                id,
            });
        }
        Ok(AdapterListOutput { adapters })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IndexerTestInput {
    /// Saved, or the unsaved `tracker`.
    pub indexer_id: IndexerId,
    /// What a live search looks for.
    #[serde(default)]
    pub query: Option<SearchQuery>,
    /// Read the first Feed page instead of searching.
    #[serde(default)]
    pub feed: bool,
    /// Hands the Adapter no categories in `query.categories`, not those it maps to the
    /// query's Kind: to find where a site files a Title its Kind's search misses.
    #[serde(default)]
    pub every_category: bool,
    /// An unsaved Adapter, as an `adapter` Config item holds it: the header
    /// and `source`.
    #[serde(default)]
    pub adapter: Option<Adapter>,
    /// An unsaved `tracker` Config item for `indexer_id`.
    #[serde(default)]
    pub tracker: Option<Tracker>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct IndexerTestOutput {
    pub releases: Vec<Release>,
    /// Listings the pages gave that the contract check dropped, by reason.
    pub dropped: Dropped,
    /// The Listings in site order: the fields each gave, and for a dropped one the reason,
    /// field and value.
    pub listings: Vec<ListingReport>,
    /// Why `adapter` or `tracker` would not save; when any, nothing ran.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<ValidationError>,
}

pub struct IndexerTest {
    indexers: Arc<Indexers>,
}

impl Operation for IndexerTest {
    const NAME: &'static str = "indexer_test";
    const DESCRIPTION: &'static str = "Call a Tracker's site live, under its Rate limit and \
        quota, saving nothing: with `indexer_id` and `query` (a search) or `feed: true` (the \
        first Feed page), answer the Releases found and each Listing, with why the contract \
        check dropped any; secrets show as markers. It counts against the Tracker's quota and \
        sign-ins; indexer_response then shows the request and response. To try one before \
        saving, give `adapter`, `tracker` or both in place of the saved ones; an unsaved \
        Tracker reads one page, reaches only its Adapter's `hosts` and its `site.url`, and \
        names only Secrets already set under `tracker.<indexer_id>.`. An unsaved `adapter` or \
        `tracker` is first checked as settings_save would; its `errors` come back and nothing \
        runs. adapter_check tries an Adapter with no network.";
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
            feed,
            every_category,
            adapter,
            tracker: unsaved,
        } = input;
        if feed == query.is_some() {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "a live call takes one of query (a search) and feed: true (the first Feed page)",
            ));
        }
        let built = if unsaved.is_some() || adapter.is_some() {
            match self.indexers.unsaved(&indexer_id, unsaved, adapter)? {
                Ok(built) => built,
                Err(errors) => {
                    return Ok(IndexerTestOutput {
                        releases: Vec::new(),
                        dropped: Dropped::new(),
                        listings: Vec::new(),
                        errors,
                    });
                }
            }
        } else {
            let saved = self.indexers.get(&indexer_id).ok_or_else(|| {
                OperationError::new(ErrorKind::NotFound, format!("no Tracker {indexer_id}"))
                    .with_hint("config_list with kind tracker shows them")
            })?;
            self.indexers.adapter_indexer(&indexer_id, &saved)?
        };
        let checked = match query {
            Some(query) => built.search_releases(&query, every_category).await?,
            None => built.feed_checked(None).await?.0,
        };
        Ok(IndexerTestOutput {
            releases: checked.releases,
            dropped: checked.dropped,
            listings: checked.listings,
            errors: Vec::new(),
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
    const DESCRIPTION: &'static str = "The last few Site requests a Tracker sent and the Site responses it got, newest first, also for an unsaved Tracker `indexer_test` called, with the Tracker's values as markers, any other secret-named parameter (`passkey=`) REDACTED and bodies cut at 256KB. Kept in memory since start, never stored. A response's `response` is what `parse` read, but for the redactions: save it as a fixture to repair or test an Adapter, after scrubbing any key under another name.";
    const READ_ONLY: bool = true;
    type Input = IndexerResponseInput;
    type Output = IndexerResponseOutput;

    async fn call(
        &self,
        _: CallContext,
        input: IndexerResponseInput,
    ) -> Result<IndexerResponseOutput, OperationError> {
        let responses = self.indexers.responses().of(&input.indexer_id);
        if responses.is_empty() && self.indexers.get(&input.indexer_id).is_none() {
            return Err(OperationError::new(
                ErrorKind::NotFound,
                format!("no Tracker {}", input.indexer_id),
            )
            .with_hint("config_list with kind tracker shows them"));
        }
        Ok(IndexerResponseOutput { responses })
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
    const DESCRIPTION: &'static str = "Clear a Tracker's Sign-in hold, after checking the account in a browser: its next Feed poll or search signs in once, under its Rate limit. Signs in nothing itself. Answers the hold it cleared; logs `sign_in_hold_cleared` naming the Caller.";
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
                format!("no Tracker {indexer_id}"),
            )
            .with_hint("config_list with kind tracker shows them"));
        }
        let (cleared, logged) = (self.indexers.sessions())
            .clear(&indexer_id, &context.caller)
            .await?;
        self.bus.publish(logged);
        Ok(cleared)
    }
}
