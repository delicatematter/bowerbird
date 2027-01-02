use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_auth::{CallerName, caller_names};
use bowerbird_core::id::{AdapterId, IndexerId};
use bowerbird_core::plugin::{Dropped, SearchQuery};
use bowerbird_core::store::event_log;
use bowerbird_core::{
    CallContext, ErrorKind, EventBus, Kind, NoInput, Operation, OperationError, Percent, Registry,
    RegistryError, Release, ToolClass, ValidationError, date,
};
use bowerbird_core::{ConfigKind, SeedingRule};
use bowerbird_http::{RateLimit, RateLimitKey};
use bowerbird_secrets::SecretName;
use bowerbird_settings::config::{GivenSecret, NO_KEY_THERE, SecretSource, read_given};
use futures::future::BoxFuture;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::adapter::shipped;
use crate::adapter_check::{AdapterCheck, ListedCheck};
use crate::adapter_config::{Adapter, SignIn};
use crate::adapter_contract::{AdapterContract, ShippedAdapter, shipped_adapters};
use crate::adapter_fixture::{
    AdapterFixtureKeep, AdapterFixtureList, AdapterFixtureRemove, shipped_fixtures,
};
use crate::direct_site::{self, DirectSite};
use crate::indexers::Indexers;
use crate::listing::{Checked, ListingReport};
use crate::prowlarr::{self, SiteNotUsed};
use crate::recent_responses::RecentResponse;
use crate::sign_in::{Standing, StandingDetail};
use crate::sign_in_hold::SignInHold;
use crate::tracker_config::{Tracker, kinds_used_for};
use crate::variable::Variable;

/// Records that the saved Tracker's site answered a feed read or search, as the engine does for
/// its own.
pub type TrackerWorkedOf = Arc<dyn Fn(IndexerId) -> BoxFuture<'static, ()> + Send + Sync>;

/// `feed_pages`: the most Feed pages one poll reads, which the engine holds.
pub fn register(
    registry: &mut Registry,
    indexers: &Arc<Indexers>,
    bus: &EventBus,
    feed_pages: u32,
    worked: TrackerWorkedOf,
    source: SecretSource,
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
        worked,
        source,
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
    /// The sites switched on in the connected Prowlarr that are no trackers, and why.
    pub left_out: Vec<SiteNotUsed>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct AdapterListOutput {
    /// By id.
    pub adapters: Vec<ListedAdapter>,
    /// Those Bowerbird ships that config has none of, because a person removed them.
    /// `adapter_contract` with `shipped` gives one to save again.
    pub not_in_config: Vec<ShippedAdapter>,
}

/// What a new tracker using the adapter starts from.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ListedAdapter {
    pub id: AdapterId,
    pub name: Option<String>,
    pub url: Option<String>,
    /// What a new tracker using it is held to: the adapter's, else 10 a minute, 5 at once.
    pub rate_limit: RateLimit,
    pub hit_and_run_threshold: Option<Percent>,
    pub sign_in: Vec<SignIn>,
    /// What a tracker using it fills in: a secret one as `<name>`, any other as
    /// `variables.<name>`.
    pub variables: Vec<Variable>,
    /// What a tracker using it is searched for while its `search_for` is empty.
    pub used_for: Vec<Kind>,
    /// What its sites can be searched for. Empty: they have no search, and only their newest
    /// releases are read.
    pub search: Vec<Kind>,
    /// Who saved the config item: the caller of the newest `config.updated` that wrote it.
    /// Absent for one placed at setup and not saved since, and once retention pruned that event.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<CallerName>,
    /// RFC 3339, UTC: when `by` saved it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved_at: Option<String>,
    /// The trackers naming it, on or off.
    pub used_by: Vec<IndexerId>,
    /// `adapter_check` on its fixtures.
    pub check: ListedCheck,
    /// Bowerbird ships an adapter of this id, and this one is not the same: a person edited
    /// it or removed a fixture it came with, or a later version changed what it ships.
    pub differs_from_shipped: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ListedTracker {
    pub id: IndexerId,
    /// What a page calls it: its own `name`, else its adapter's, else its id.
    pub name: String,
    /// Its own, else its adapter's, else 10 a minute, 5 at once.
    pub rate_limit: RateLimit,
    /// Only with a `rate_limit.daily`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quota: Option<QuotaToday>,
    /// Made with its access as it is now: a form sign-in's site session or hold, else the
    /// site's last answer to its key.
    pub standing: Standing,
    /// No form sign-in is tried until `sign_in_hold_clear` or its access changes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sign_in_hold: Option<SignInHold>,
    /// Its rate limit refuses every call until then: a pause after a 429 or a 503's
    /// Retry-After, or the day's quota spent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refused_until: Option<String>,
    /// The rule Bowerbird follows: its own, else unmanaged.
    pub remove_seeded: SeedingRule,
    /// Only for one reached through Prowlarr that an adapter can read without it. To do so, save
    /// the tracker with these, its keys and no `prowlarr`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direct: Option<DirectSite>,
}

/// A daily quota as it stands today.
#[derive(Debug, Serialize, JsonSchema)]
pub struct QuotaToday {
    /// Calls made today.
    pub used: u32,
    /// Calls charged ahead at the last write before a crash and not known to be made;
    /// they count against today's quota.
    pub reserved: u32,
    /// The rate limit's `daily` less `used` and `reserved`.
    pub left: u32,
    /// Those of `left` that only its feed's polls may still take today; searches wait.
    pub kept_for_feed: u32,
    /// The next 00:00 UTC.
    pub resets_at: String,
}

pub struct TrackerList {
    indexers: Arc<Indexers>,
}

impl Operation for TrackerList {
    const NAME: &'static str = "tracker_list";
    const DESCRIPTION: &'static str = "Every tracker in config with its rate limit and daily \
        quota (calls used, lost to a crash, left and kept for its feed's polls, reset at 00:00 \
        UTC), its `standing` and sign-in hold, and until when its rate limit refuses calls. \
        Calls no site. `adapter_list` lists what a new tracker can use.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = TrackerListOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<TrackerListOutput, OperationError> {
        let http = self.indexers.http();
        let store = self.indexers.store();
        let items = self.indexers.items();
        let mut direct = direct_site::kept(store).await?;
        let name = |id: &IndexerId, item: &Tracker| self.indexers.name(id, item);
        let left_out = prowlarr::left_out(store, &direct, &items, name).await?;
        let mut trackers = Vec::new();
        for (id, item) in items.iter() {
            let key = RateLimitKey::Indexer(id.clone());
            let kept_for_feed = if item.check_new_releases {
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
            trackers.push(ListedTracker {
                id: id.clone(),
                name: self.indexers.name(id, item),
                rate_limit: http.rate_limit(&key),
                refused_until: http.refused_until(&key).await.map(date::timestamp),
                quota,
                standing: Standing::from(&detail),
                sign_in_hold,
                remove_seeded: item.seeding_rule(),
                direct: (item.prowlarr)
                    .and_then(|site| direct.remove(&site))
                    // With a tracker of its own beside this one, the site has nothing to move.
                    .filter(|site| site.tracker.as_str() == id.as_str())
                    .map(|site| site.direct),
            });
        }
        Ok(TrackerListOutput { trackers, left_out })
    }
}

pub struct AdapterList {
    indexers: Arc<Indexers>,
}

impl Operation for AdapterList {
    const NAME: &'static str = "adapter_list";
    const DESCRIPTION: &'static str = "Every adapter with its site, sign-ins, rate limit, \
        `variables`, who saved it, the trackers using it, its `adapter_check` result, and whether \
        it differs from the one Bowerbird ships. `not_in_config` lists shipped ones removed.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = AdapterListOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<AdapterListOutput, OperationError> {
        let (saved, callers) = (self.indexers.store())
            .read(|connection| {
                let saved = event_log::config_saved(connection, Adapter::KEY)?;
                let bys = saved.values().map(|saved| saved.by.as_str());
                let callers = caller_names(connection, date::now_seconds(), bys)?;
                Ok((saved, callers))
            })
            .await?;
        let mut adapters = Vec::new();
        let all = self.indexers.adapters().all();
        for (id, adapter) in all.iter() {
            let (id, adapter) = (id.clone(), adapter.clone());
            let saved = saved.get(id.as_str());
            // `None`: removed by a save since `all` read it.
            let Some((fixtures, checked)) = self.indexers.check_saved(&id).await? else {
                continue;
            };
            let lacks_one = shipped_fixtures(&id).any(|one| !fixtures.contains(&one.name));
            adapters.push(ListedAdapter {
                used_for: kinds_used_for(&adapter.search).to_vec(),
                search: adapter.search.clone(),
                used_by: self.indexers.used_by(&id),
                check: ListedCheck::from(&checked),
                differs_from_shipped: shipped().contains_key(&id)
                    && (!adapter.is_shipped(&id) || lacks_one),
                variables: adapter.variables,
                name: adapter.name,
                url: adapter.url,
                rate_limit: adapter.rate_limit.unwrap_or(RateLimit::INDEXER),
                hit_and_run_threshold: adapter.hit_and_run_threshold,
                sign_in: adapter.sign_in,
                by: saved.and_then(|saved| callers.get(&saved.by).cloned()),
                saved_at: saved.map(|saved| saved.at.clone()),
                id,
            });
        }
        let not_in_config = shipped_adapters().filter(|shipped| !all.contains_key(&shipped.id));
        Ok(AdapterListOutput {
            adapters,
            not_in_config: not_in_config.collect(),
        })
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
    /// Read the first feed page instead of searching.
    #[serde(default)]
    pub feed: bool,
    /// Get this page instead, a path below the tracker's `url` (`""` the front page), for
    /// indexer_response to show. Nothing parses it. A `tracker` whose `adapter` does not exist
    /// is asked as a stranger.
    #[serde(default)]
    pub look: Option<String>,
    /// Hands the adapter no categories, not those of the query's kind: finds where a
    /// site files a title its kind's search misses.
    #[serde(default)]
    pub every_category: bool,
    /// Unsaved: the header and `source`.
    #[serde(default)]
    pub adapter: Option<Adapter>,
    /// Unsaved, for `indexer_id`.
    #[serde(default)]
    pub tracker: Option<Tracker>,
    /// For this call alone, by the secret's name in `tracker`.
    #[serde(default)]
    pub secrets: BTreeMap<SecretName, GivenSecret>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct IndexerTestOutput {
    pub releases: Vec<Release>,
    /// Listings the pages gave that the contract check dropped, by reason.
    pub dropped: Dropped,
    /// The listings in site order: the fields each gave, and for a dropped one the reason,
    /// field and value.
    pub listings: Vec<ListingReport>,
    /// Why `adapter` or `tracker` would not save, or which saved secret was not sent; when
    /// any, nothing ran.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<ValidationError>,
}

pub struct IndexerTest {
    indexers: Arc<Indexers>,
    worked: TrackerWorkedOf,
    source: SecretSource,
}

impl Operation for IndexerTest {
    const NAME: &'static str = "indexer_test";
    const DESCRIPTION: &'static str = "Call a tracker's site live, saving nothing: with \
        `indexer_id` and `query` (a search) or `feed: true`, answer the releases found and each \
        listing, with why the contract check dropped any; with `look`, only get a page. It \
        counts against the tracker's rate limit, quota and sign-ins; indexer_response then shows \
        the request and response. To try one before saving, give `adapter`, `tracker` or both; \
        an unsaved tracker reads one page, reaches only its adapter's `hosts` and its `url`, and \
        names only secrets under `tracker.<indexer_id>.`. A saved secret goes only where its \
        saved tracker does: for a new tracker or another host, give the values in `secrets`. An \
        unsaved one is first checked as settings_save would: any `errors` come back and nothing \
        runs. adapter_check tries an adapter with no network.";
    const CLASS: ToolClass = ToolClass::Settings;
    const OPEN_WORLD: bool = true;
    type Input = IndexerTestInput;
    type Output = IndexerTestOutput;

    async fn call(
        &self,
        context: CallContext,
        input: IndexerTestInput,
    ) -> Result<IndexerTestOutput, OperationError> {
        let IndexerTestInput {
            indexer_id,
            query,
            feed,
            look,
            every_category,
            mut adapter,
            tracker: unsaved,
            secrets,
        } = input;
        if [feed, query.is_some(), look.is_some()]
            .map(usize::from)
            .iter()
            .sum::<usize>()
            != 1
        {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "a live call takes one of query (a search), feed: true (the first feed page) and look (a page to read)",
            ));
        }
        let refused = |errors| IndexerTestOutput {
            releases: Vec::new(),
            dropped: Dropped::new(),
            listings: Vec::new(),
            errors,
        };
        let (secrets, without) = read_given(&self.source, &context.caller, secrets).await?;
        if !without.is_empty() {
            let errors = (without.iter())
                .map(|name| ValidationError::new(format!("secrets.{name}"), NO_KEY_THERE));
            return Ok(refused(errors.collect()));
        }
        if look.is_some()
            && adapter.is_none()
            && let Some(tracker) = &unsaved
            && self.indexers.adapters().get(&tracker.adapter).is_none()
        {
            adapter = Some(Adapter::for_a_look());
        }
        let is_unsaved = unsaved.is_some() || adapter.is_some();
        // A look is parsed by nothing, so it proves nothing of the Tracker.
        let proves =
            (!is_unsaved && secrets.is_empty() && look.is_none()).then(|| indexer_id.clone());
        let built = if is_unsaved || !secrets.is_empty() {
            match (self.indexers).unsaved(&indexer_id, unsaved, adapter, secrets)? {
                Ok(built) => built,
                Err(errors) => return Ok(refused(errors)),
            }
        } else {
            let saved = self.indexers.get(&indexer_id).ok_or_else(|| {
                OperationError::new(ErrorKind::NotFound, format!("no tracker {indexer_id}"))
                    .with_hint("config_list with kind tracker shows them")
            })?;
            self.indexers.adapter_indexer(&indexer_id, &saved)?
        };
        if let Some(query) = &query {
            built.searches(query.kind)?;
        }
        let checked = match (query, look) {
            (Some(query), _) => built.search_releases(&query, every_category).await,
            (None, Some(path)) => built.look(&path).await.map(|()| Checked::default()),
            (None, None) => built.feed_checked(None).await.map(|(checked, _)| checked),
        };
        // An unsaved Tracker's values are known only here.
        built.mark_recent();
        let checked = checked?;
        if let Some(id) = proves {
            (self.worked)(id).await;
        }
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
    /// Only this answer, 0 the newest.
    #[serde(default)]
    pub index: Option<usize>,
    /// Leave out this many characters at the start of each body.
    #[serde(default)]
    pub offset: usize,
    /// At most this many characters of each body; 0 for the status and headers alone.
    #[serde(default)]
    pub length: Option<usize>,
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
    const DESCRIPTION: &'static str = "The last few site requests a tracker sent and the \
        responses it got, newest first, an unsaved tracker `indexer_test` called included. Its \
        values show as markers, other secret-named parameters (`passkey=`) as REDACTED; bodies \
        are cut at 256KB. Together they are long: take one with `index`, or a part of each body with \
        `offset` and `length`. In memory since start, never stored. Save a `response` as a fixture to \
        repair or test an adapter, after scrubbing any key under another name.";
    const READ_ONLY: bool = true;
    type Input = IndexerResponseInput;
    type Output = IndexerResponseOutput;

    async fn call(
        &self,
        _: CallContext,
        input: IndexerResponseInput,
    ) -> Result<IndexerResponseOutput, OperationError> {
        let responses = self.indexers.recent(&input.indexer_id);
        if responses.is_empty() && self.indexers.get(&input.indexer_id).is_none() {
            return Err(OperationError::new(
                ErrorKind::NotFound,
                format!("no tracker {}", input.indexer_id),
            )
            .with_hint("config_list with kind tracker shows them"));
        }
        let mut responses = match input.index {
            Some(index) => vec![self.indexers.recent_at(&input.indexer_id, index)?],
            None => responses,
        };
        if input.offset > 0 || input.length.is_some() {
            let length = input.length.unwrap_or(usize::MAX);
            for RecentResponse { response, .. } in &mut responses {
                response.body = (response.body.chars().skip(input.offset).take(length)).collect();
            }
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
    const DESCRIPTION: &'static str = "Clear a tracker's sign-in hold, after checking the \
        account in a browser: its next feed poll or search signs in once. Signs in nothing \
        itself.";
    const CLASS: ToolClass = ToolClass::Download;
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
                format!("no tracker {indexer_id}"),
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
