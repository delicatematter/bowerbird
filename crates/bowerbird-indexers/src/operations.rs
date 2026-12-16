use std::sync::Arc;

use bowerbird_auth::{CallerName, caller_names};
use bowerbird_core::config::ItemOrigin;
use bowerbird_core::id::{IndexerId, TrackerScriptId};
use bowerbird_core::plugin::{Dropped, SearchQuery};
use bowerbird_core::{
    CallContext, ErrorKind, EventBus, NoInput, Operation, OperationError, Registry, RegistryError,
    Release, ValidationError, date,
};
use bowerbird_core::{ConfigKind, SeedingRule};
use bowerbird_http::{RateLimit, RateLimitKey};
use bowerbird_store::event_log;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::indexers::Indexers;
use crate::listing::ListingReport;
use crate::recent_responses::RecentResponse;
use crate::recorded::{RecordedResponse, TestedResponse, run_recorded};
use crate::sign_in::{Standing, StandingDetail};
use crate::sign_in_hold::SignInHold;
use crate::tracker::Tracker;
use crate::tracker_script::{SignIn, TrackerScript, check_source};
use crate::tracker_script_contract::TrackerScriptContract;

/// `feed_pages`: the most Feed pages one poll reads, which the engine holds.
pub fn register(
    registry: &mut Registry,
    indexers: &Arc<Indexers>,
    bus: &EventBus,
    feed_pages: u32,
) -> Result<(), RegistryError> {
    registry.register(TrackerScriptContract {
        script_limits: indexers.script_limits().clone(),
        feed_pages,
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
    registry.register(SignInHoldClear {
        indexers: Arc::clone(indexers),
        bus: bus.clone(),
    })?;
    Ok(())
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TrackerListOutput {
    pub trackers: Vec<ListedTracker>,
    /// Every Tracker script, built in or from Config, by id.
    pub scripts: Vec<ListedScript>,
}

/// What a new Tracker using the script starts from.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ListedScript {
    pub id: TrackerScriptId,
    pub name: Option<String>,
    pub url: Option<String>,
    /// What a new Tracker using it is held to: the script's, else 10 a minute, 5 at once.
    pub rate_limit: RateLimit,
    pub sign_in: Vec<SignIn>,
    /// The Access names a Tracker using it gives.
    pub access: Vec<String>,
    pub origin: ItemOrigin,
    /// Who saved the Config item: the Caller of the newest `config_applied` that wrote it.
    /// Absent for a built-in script, and once Retention pruned that Event.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<CallerName>,
    /// RFC 3339, UTC: when `by` saved it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved_at: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ListedTracker {
    pub id: IndexerId,
    /// What a page calls it: its script's site `name`, else its id.
    pub name: String,
    /// Its own, else its script's, else 10 a minute, 5 at once.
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
    /// Calls charged ahead at the last write before a restart and not known to be made;
    /// they count against today's quota.
    pub reserved: u32,
    /// The Rate limit's `quota` less `used` and `reserved`.
    pub left: u32,
    /// The next 00:00 UTC.
    pub resets_at: String,
}

pub struct TrackerList {
    indexers: Arc<Indexers>,
}

impl Operation for TrackerList {
    const NAME: &'static str = "tracker_list";
    const DESCRIPTION: &'static str = "Every Tracker in Config with its `name` (its script's site name, else its id), its Rate limit and, with a `quota`, its daily quota: calls made today (`used`), calls `reserved` (charged ahead of a restart without knowing they were made: at most one burst per restart, and they count until the reset), calls `left` and when it resets (00:00 UTC). A restart never grants a call. Each also says, from what Bowerbird holds without calling the site, its `standing` (`none`, no Site session, hold or key answer held; `signed_in`, a form sign-in's session held; `working` or `refused`, the site's last answer to a Tracker with no form sign-in; `sign_in_held`, with `sign_in_hold` beside it), its Sign-in hold (since when, why, and the error calls fail with), and until when its Rate limit refuses calls. Also every Tracker script with its site's name and address, its Sign-ins, its Rate limit, the Access names a new Tracker gives, and its `origin`: `builtin` (shipped in Bowerbird), `added` (a Config item, `config_list` kind `tracker_script`, with an id no built-in has) or `replaces_builtin` (a Config item run in place of the built-in of its id; deleting the item brings the built-in back); for the last two, who saved it (`by`, a name) and when (`saved_at`).";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = TrackerListOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<TrackerListOutput, OperationError> {
        let http = self.indexers.http();
        let mut trackers = Vec::new();
        for (id, item) in self.indexers.items().iter() {
            let key = RateLimitKey::Indexer(id.clone());
            let quota = http.quota(&key).await.map(|quota| QuotaToday {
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
            let name = (self.indexers.scripts().get(&item.script))
                .and_then(|script| script.name)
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
        let (saved, callers) = (self.indexers.store())
            .call(|connection| {
                let saved = event_log::config_saved(connection, TrackerScript::KEY)?;
                let bys = saved.values().map(|saved| saved.by.as_str());
                let callers = caller_names(connection, date::now_seconds(), bys)?;
                Ok((saved, callers))
            })
            .await?;
        let scripts = (self.indexers.scripts().all().into_iter())
            .map(|(id, (script, origin))| {
                let saved = (origin != ItemOrigin::Builtin)
                    .then(|| saved.get(id.as_str()))
                    .flatten();
                ListedScript {
                    access: (script.access_names().into_iter())
                        .map(str::to_owned)
                        .collect(),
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
        Ok(TrackerListOutput { trackers, scripts })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IndexerTestInput {
    /// Saved, or the unsaved `tracker`. With `responses`, a saved one's script runs unless
    /// `script` is given, and `login` is handed its `url`.
    #[serde(default)]
    pub indexer_id: Option<IndexerId>,
    /// What a live search looks for.
    #[serde(default)]
    pub query: Option<SearchQuery>,
    /// Read the first Feed page instead of searching.
    #[serde(default)]
    pub feed: bool,
    /// Hands the script no categories in `query.categories`, not those it maps to the
    /// query's Kind: to find where a site files a Title its Kind's search misses.
    #[serde(default)]
    pub every_category: bool,
    /// An unsaved Tracker script, as a `tracker_script` Config item holds it: the header
    /// and `source`.
    #[serde(default)]
    pub script: Option<TrackerScript>,
    /// An unsaved `tracker` Config item for `indexer_id`, called live; not with `responses`.
    #[serde(default)]
    pub tracker: Option<Tracker>,
    /// Site responses to run the script on instead of calling the site: entries of
    /// `indexer_response`, or fixtures, each a `function` and its `response`.
    #[serde(default)]
    pub responses: Option<Vec<RecordedResponse>>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct IndexerTestOutput {
    /// Empty with `responses`.
    pub releases: Vec<Release>,
    /// Listings a live call's pages gave that the contract check dropped, by reason.
    pub dropped: Dropped,
    /// A live call's Listings in site order: the fields each gave, and for a dropped
    /// one the reason, field and value.
    pub listings: Vec<ListingReport>,
    /// Why `script` or `tracker` would not save; when any, nothing ran.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<ValidationError>,
    /// What the script made of each of `responses`, in order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub responses: Vec<TestedResponse>,
}

pub struct IndexerTest {
    indexers: Arc<Indexers>,
}

impl Operation for IndexerTest {
    const NAME: &'static str = "indexer_test";
    const DESCRIPTION: &'static str = "Test a Tracker script, under the same limits as a saved one, saving nothing. Live: with `indexer_id` and `query` (a search) or `feed: true` (the first Feed page), call its site and answer the Releases found and each Listing the pages gave, with why the contract check dropped any; secrets show as markers, such as `⟦access:api_key⟧`. To try one before saving, give `script` (header and `source`, as a `tracker_script` Config item holds it), `tracker` (a `tracker` Config item for `indexer_id`), or both, in place of the saved one, which need not exist. An unsaved Tracker reads one page, reaches only its script's `hosts` and its `site.url`, and names only Secrets already set under `tracker.<indexer_id>.` (`settings_save`'s `secrets`). A live call waits under `indexer_id`'s Rate limit and counts against its quota and sign-ins: the saved Tracker's, else the unsaved one's `rate_limit`, else the script's. `indexer_response` then shows the request and response, to save as `responses`. Recorded, with no network: with `responses` (each a `function` and the Site `response` it got, as `indexer_response` serves them), run `parse` on each, or `login` for a `login` one, and answer per response what it `yields`: the Listing page (`listings`, `next`, `dropped`) with each Listing's report; the typed failure thrown (`failure`); `login`'s next Site `request`, null once signed in; or the script's own `error`, with its line where known. A request to a host outside the script's `hosts` and the response's host is an `error`. The script is `script`, else that of `indexer_id`; each response's `function` says which request it answered. An unsaved `script` or `tracker` is first checked as `settings_save` would; its `errors` come back and nothing runs.";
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
            script,
            tracker: unsaved,
            responses,
        } = input;
        let saved = |id: &IndexerId| {
            self.indexers.get(id).ok_or_else(|| {
                OperationError::new(ErrorKind::NotFound, format!("no Tracker {id}"))
                    .with_hint("config_list with kind tracker shows them")
            })
        };
        if let Some(responses) = responses {
            if unsaved.is_some() || feed {
                return Err(OperationError::new(
                    ErrorKind::InvalidInput,
                    "tracker and feed are for a live call, not with responses",
                )
                .with_hint("each response's function says which request it answered"));
            }
            let indexer = indexer_id.as_ref().map(saved).transpose()?;
            let script = match (script, &indexer) {
                (Some(script), _) => {
                    let mut errors = script.validate();
                    errors.extend(check_source(self.indexers.host(), &script));
                    if !errors.is_empty() {
                        return Ok(IndexerTestOutput::recorded(errors, Vec::new()));
                    }
                    script
                }
                (None, Some(indexer)) => {
                    self.indexers
                        .scripts()
                        .get(&indexer.script)
                        .ok_or_else(|| {
                            OperationError::new(
                                ErrorKind::NotFound,
                                format!("no Tracker script {}", indexer.script),
                            )
                        })?
                }
                (None, None) => {
                    return Err(OperationError::new(
                        ErrorKind::InvalidInput,
                        "responses need a script: give script or indexer_id",
                    ));
                }
            };
            let url = indexer.map(|indexer| indexer.site.url);
            let host = Arc::clone(self.indexers.host());
            let tested = tokio::task::spawn_blocking(move || {
                let compiled = host.compile(&script.source).map_err(|error| {
                    OperationError::new(ErrorKind::InvalidInput, format!("its script: {error}"))
                })?;
                Ok::<_, OperationError>(
                    (responses.iter())
                        .map(|recorded| {
                            run_recorded(&host, &compiled, &script, url.as_deref(), recorded)
                        })
                        .collect(),
                )
            })
            .await
            .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))??;
            return Ok(IndexerTestOutput::recorded(Vec::new(), tested));
        }
        let Some(indexer_id) = indexer_id else {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "a live call needs indexer_id; without it, give responses",
            ));
        };
        if feed == query.is_some() {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "a live call takes one of query (a search) and feed: true (the first Feed page)",
            ));
        }
        let built = if unsaved.is_some() || script.is_some() {
            match self.indexers.unsaved(&indexer_id, unsaved, script)? {
                Ok(built) => built,
                Err(errors) => return Ok(IndexerTestOutput::recorded(errors, Vec::new())),
            }
        } else {
            self.indexers
                .script_indexer(&indexer_id, &saved(&indexer_id)?)?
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
            responses: Vec::new(),
        })
    }
}

impl IndexerTestOutput {
    fn recorded(errors: Vec<ValidationError>, responses: Vec<TestedResponse>) -> Self {
        Self {
            releases: Vec::new(),
            dropped: Dropped::new(),
            listings: Vec::new(),
            errors,
            responses,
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
    /// Newest first: the last few since start.
    pub responses: Vec<RecentResponse>,
}

pub struct IndexerResponse {
    indexers: Arc<Indexers>,
}

impl Operation for IndexerResponse {
    const NAME: &'static str = "indexer_response";
    const DESCRIPTION: &'static str = "The last few Site requests a Tracker sent and the Site responses it got, newest first, also for an unsaved Tracker `indexer_test` called, with the Tracker's values as markers, any other secret-named parameter (`passkey=`) REDACTED and bodies cut at 256 KiB. Kept in memory since start, never stored. A response's `response` is what `parse` read, but for the redactions: save it as a fixture to repair or test a script, after scrubbing any key under another name.";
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
