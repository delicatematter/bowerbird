//! `adapter_check`: what is wrong with an Adapter, in a shape a language model can act on.
//! A save of an `adapter`, or one turning a Tracker on over a saved Adapter, runs the same check.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::script::{ScriptError, ScriptErrorKind, ScriptHost};
use bowerbird_core::id::{AdapterId, IndexerId};
use bowerbird_core::plugin::Dropped;
use bowerbird_core::{
    CallContext, ConfigKind, ErrorKind, Operation, OperationError, ValidationError,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::adapter::{Adapter, missing_functions};
use crate::adapter_fixture::{AdapterFixture, FixtureExpect, FixtureName, fixtures, with_shipped};
use crate::indexers::Indexers;
use crate::listing::{ListingDrop, mostly_dropped};
use crate::recorded::{
    RecordedResponse, RequestAsked, RequestFunction, TestedResponse, Yield, run_recorded,
    run_request,
};
use crate::tracker::Tracker;

/// The most problems an answer lists; `total` counts them all.
const LISTED: usize = 20;

bowerbird_core::text_enum! {
    /// What a problem is: a header field's, the source's as Rhai reports it, or what a
    /// fixture or response yielded.
    pub enum AdapterProblemKind ("problem kind") {
        Header = "header",
        Syntax = "syntax",
        Runtime = "runtime",
        Limit = "limit",
        MissingFunction = "missing_function",
        Input = "input",
        Output = "output",
        /// It yielded other than it should.
        Expect = "expect",
    }
}

impl From<ScriptErrorKind> for AdapterProblemKind {
    fn from(kind: ScriptErrorKind) -> Self {
        match kind {
            ScriptErrorKind::Syntax => Self::Syntax,
            ScriptErrorKind::Runtime => Self::Runtime,
            ScriptErrorKind::Limit => Self::Limit,
            ScriptErrorKind::MissingFunction => Self::MissingFunction,
            ScriptErrorKind::Input => Self::Input,
            ScriptErrorKind::Output => Self::Output,
        }
    }
}

/// One thing wrong with an Adapter.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct AdapterProblem {
    /// `source:41:17`, `source`, `header.hosts.0`, `fixture feed`, `request 0` or
    /// `response 0`.
    pub at: String,
    pub kind: AdapterProblemKind,
    pub message: String,
    /// The likely fix.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// The source line `at` names, as written.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    /// What a fixture or response should yield.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected: Option<String>,
    /// What it yielded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub got: Option<String>,
    /// The fixture whose run found it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fixture: Option<FixtureName>,
    /// Its Listings the Contract check dropped, by reason.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub dropped: Dropped,
    /// The first of them: its field, and why.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_dropped: Option<ListingDrop>,
}

impl AdapterProblem {
    fn new(at: impl Into<String>, kind: AdapterProblemKind, message: impl Into<String>) -> Self {
        Self {
            at: at.into(),
            kind,
            message: message.into(),
            hint: None,
            line: None,
            expected: None,
            got: None,
            fixture: None,
            dropped: Dropped::new(),
            first_dropped: None,
        }
    }

    fn header(error: ValidationError) -> Self {
        Self::new(
            format!("header.{}", error.field),
            AdapterProblemKind::Header,
            error.message,
        )
    }

    /// Located in `source` where Rhai knows the spot, else at `fallback`.
    fn script(source: &str, error: &ScriptError, fallback: &str) -> Self {
        let at = match (error.line, error.column) {
            (Some(line), Some(column)) => format!("source:{line}:{column}"),
            (Some(line), None) => format!("source:{line}"),
            _ => fallback.to_owned(),
        };
        let message = match error.line {
            Some(_) if fallback != "source" => format!("{fallback}: {}", error.message),
            _ => error.message.clone(),
        };
        Self {
            hint: error.hint.clone(),
            line: (error.line)
                .and_then(|line| source.lines().nth(line.checked_sub(1)?))
                .map(str::to_owned),
            ..Self::new(at, error.kind.into(), message)
        }
    }
}

/// Everything wrong with `adapter`, in the order found: header, source, each fixture, each
/// request, each response. A header or source problem runs nothing.
pub(crate) struct Found {
    pub problems: Vec<AdapterProblem>,
    /// Whether the fixtures and responses ran.
    pub ran: bool,
    /// How many fixtures ran.
    pub fixtures: usize,
    pub requests: Vec<TestedResponse>,
    pub responses: Vec<TestedResponse>,
}

/// What a check runs an Adapter on.
#[derive(Default)]
pub(crate) struct RunOn {
    pub fixtures: Vec<AdapterFixture>,
    pub requests: Vec<RequestAsked>,
    pub responses: Vec<RecordedResponse>,
}

/// Calls no site: everything runs on `host` under its limits.
pub(crate) fn check(host: &ScriptHost, adapter: &Adapter, on: &RunOn) -> Found {
    let RunOn {
        fixtures,
        requests,
        responses,
    } = on;
    let mut problems: Vec<AdapterProblem> = (adapter.validate().into_iter())
        .map(AdapterProblem::header)
        .collect();
    let not_run = |problems| Found {
        problems,
        ran: false,
        fixtures: 0,
        requests: Vec::new(),
        responses: Vec::new(),
    };
    let script = match host.compile(&adapter.source) {
        Ok(script) => script,
        Err(error) => {
            problems.push(AdapterProblem::script(&adapter.source, &error, "source"));
            return not_run(problems);
        }
    };
    let missing = missing_functions(&script.functions(), adapter).into_iter();
    problems.extend(missing.map(|message| {
        AdapterProblem::new("source", AdapterProblemKind::MissingFunction, message)
    }));
    if !problems.is_empty() {
        return not_run(problems);
    }
    let mut fixtures: Vec<&AdapterFixture> = fixtures.iter().collect();
    fixtures.sort_by(|a, b| a.name.cmp(&b.name));
    for fixture in &fixtures {
        let recorded = RecordedResponse {
            function: fixture.function,
            response: fixture.response.clone(),
        };
        let tested = run_recorded(host, &script, adapter, None, &recorded);
        let at = format!("fixture {}", fixture.name);
        let problem = judge(
            &adapter.source,
            &at,
            fixture.expect.as_ref(),
            page_or_step(&tested),
            &tested,
        );
        problems.extend(problem.map(|problem| AdapterProblem {
            fixture: Some(fixture.name.clone()),
            ..problem
        }));
    }
    let mut built = Vec::with_capacity(requests.len());
    for (index, asked) in requests.iter().enumerate() {
        let tested = run_request(host, &script, adapter, asked);
        let at = format!("request {index}");
        problems.extend(judge(&adapter.source, &at, None, "a Site request", &tested));
        built.push(tested);
    }
    let mut tested_responses = Vec::with_capacity(responses.len());
    for (index, recorded) in responses.iter().enumerate() {
        let tested = run_recorded(host, &script, adapter, None, recorded);
        problems.extend(judge(
            &adapter.source,
            &format!("response {index}"),
            None,
            page_or_step(&tested),
            &tested,
        ));
        tested_responses.push(tested);
    }
    Found {
        problems,
        ran: true,
        fixtures: fixtures.len(),
        requests: built,
        responses: tested_responses,
    }
}

/// What a run on a Site response should yield with no `expect`.
fn page_or_step(tested: &TestedResponse) -> &'static str {
    match tested.function {
        RequestFunction::Login => "no failure",
        _ => "a Listing page, at most half its Listings dropped",
    }
}

/// What `tested` yielded against what it should: `expect`, else no error, no failure and
/// at most half a page's Listings dropped, which `otherwise` says.
fn judge(
    source: &str,
    at: &str,
    expect: Option<&FixtureExpect>,
    otherwise: &str,
    tested: &TestedResponse,
) -> Option<AdapterProblem> {
    let (got, dropped) = match &tested.yields {
        Yield::Error { error } => return Some(AdapterProblem::script(source, error, at)),
        Yield::Failure { failure } => {
            if expect == Some(&FixtureExpect::Failure(failure.clone())) {
                return None;
            }
            let got = match &tested.message {
                Some(message) => format!("failure {failure}: {message}"),
                None => format!("failure {failure}"),
            };
            (got, None)
        }
        Yield::Request { request } => {
            // With no `expect` any Request passes.
            expect?;
            let got = if request.is_null() {
                "signed in"
            } else {
                "a Site request"
            };
            (got.to_owned(), None)
        }
        Yield::Page {
            listings, dropped, ..
        } => {
            let total = u32::try_from(listings.len()).unwrap_or(u32::MAX);
            let lost: u32 = dropped.values().sum();
            let kept = total.saturating_sub(lost);
            let enough = match expect {
                None => true,
                Some(FixtureExpect::AtLeast(least)) => kept >= *least,
                Some(FixtureExpect::Failure(_)) => false,
            };
            if enough && !mostly_dropped(lost, kept) {
                return None;
            }
            let got = match lost {
                0 => listings_words(kept),
                lost => format!("{}, {lost} of {total} dropped", listings_words(kept)),
            };
            (got, Some(dropped))
        }
    };
    let expected = match expect {
        Some(FixtureExpect::Failure(failure)) => format!("failure {failure}"),
        Some(FixtureExpect::AtLeast(least)) => {
            format!("at least {}", listings_words(*least))
        }
        None => otherwise.to_owned(),
    };
    let first_dropped = (tested.listings.iter()).find_map(|listing| listing.dropped.clone());
    Some(AdapterProblem {
        dropped: dropped.cloned().unwrap_or_default(),
        first_dropped,
        expected: Some(expected.clone()),
        got: Some(got.clone()),
        ..AdapterProblem::new(
            at,
            AdapterProblemKind::Expect,
            format!("{got}, expected {expected}"),
        )
    })
}

fn listings_words(count: u32) -> String {
    match count {
        1 => "1 Listing".to_owned(),
        count => format!("{count} Listings"),
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AdapterCheckInput {
    /// A saved Adapter.
    #[serde(default)]
    pub id: Option<AdapterId>,
    /// An unsaved Adapter, header and `source`. With `id`, it runs on that Adapter's
    /// fixtures.
    #[serde(default)]
    pub adapter: Option<Adapter>,
    /// Site requests to build and check, sending none: at the Adapter's `url`, each variable at
    /// its default or example.
    #[serde(default)]
    pub requests: Vec<RequestAsked>,
    /// More Site responses to run it on: entries of `indexer_response`, or fixtures.
    /// Each should yield as a fixture with no `expect`.
    #[serde(default)]
    pub responses: Vec<RecordedResponse>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct AdapterCheckOutput {
    pub passes: bool,
    /// The first 20, in the order found: header, source, each fixture by name, each
    /// request, each response.
    pub problems: Vec<AdapterProblem>,
    /// Problems found.
    pub total: usize,
    /// The fixtures it ran on: none for an unsaved Adapter without `id`, or once a header or
    /// source problem kept them from running.
    pub fixtures_run: usize,
    /// What the Adapter built for each of `requests`, in order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub requests: Vec<TestedResponse>,
    /// What the Adapter made of each of `responses`, in order: a Listing page with each
    /// Listing's report, the typed failure, login's next Site request, or the Adapter's
    /// `error`. Empty when a header or source problem kept them from running.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub responses: Vec<TestedResponse>,
}

impl AdapterCheckOutput {
    fn new(found: Found) -> Self {
        let Found {
            mut problems,
            fixtures,
            requests,
            responses,
            ..
        } = found;
        let total = problems.len();
        problems.truncate(LISTED);
        Self {
            passes: total == 0,
            problems,
            total,
            fixtures_run: fixtures,
            requests,
            responses,
        }
    }
}

/// An Adapter's check, counted.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ListedCheck {
    pub passes: bool,
    /// Problems found.
    pub total: usize,
}

impl From<&AdapterCheckOutput> for ListedCheck {
    fn from(checked: &AdapterCheckOutput) -> Self {
        Self {
            passes: checked.passes,
            total: checked.total,
        }
    }
}

pub struct AdapterCheck {
    pub(crate) indexers: Arc<Indexers>,
}

impl Operation for AdapterCheck {
    const NAME: &'static str = "adapter_check";
    const DESCRIPTION: &'static str = "Checks an Adapter, saved (`id`) or not (`adapter`), \
        calling no site: its header, that its source compiles and defines the functions the \
        header calls for, then each fixture, each of `requests` and each of `responses`. Each \
        problem says where \
        (`source:41:17`, `header.hosts.0`, `fixture feed`), what was expected and what came \
        back. settings_save of an `adapter` runs the same check.";
    const READ_ONLY: bool = true;
    type Input = AdapterCheckInput;
    type Output = AdapterCheckOutput;

    async fn call(
        &self,
        _: CallContext,
        input: AdapterCheckInput,
    ) -> Result<AdapterCheckOutput, OperationError> {
        let AdapterCheckInput {
            id,
            adapter,
            requests,
            responses,
        } = input;
        let not_found = |id: &AdapterId| {
            OperationError::new(ErrorKind::NotFound, format!("no Adapter {id}"))
                .with_hint("adapter_list shows them")
        };
        let (adapter, fixtures) = match (id, adapter) {
            (None, None) => {
                return Err(OperationError::new(
                    ErrorKind::InvalidInput,
                    "give adapter, id or both",
                ));
            }
            (None, Some(adapter)) => (adapter, Vec::new()),
            (Some(id), adapter) => {
                let kept = fixtures(&self.indexers, &id).await?;
                let adapter = adapter.or_else(|| self.indexers.adapters().get(&id));
                let adapter = adapter.ok_or_else(|| not_found(&id))?;
                (adapter, kept.unwrap_or_default())
            }
        };
        let on = RunOn {
            fixtures,
            requests,
            responses,
        };
        let found = self.indexers.run_check(adapter, on).await?;
        Ok(AdapterCheckOutput::new(found))
    }
}

fn on_fixtures(fixtures: Vec<AdapterFixture>) -> RunOn {
    RunOn {
        fixtures,
        ..RunOn::default()
    }
}

/// What a save is told of one Adapter's check: whether that refuses it, and the hosts it adds.
#[derive(Debug)]
pub struct SaveChecked {
    pub id: AdapterId,
    /// The Tracker the save turns on over the saved Adapter `id`, or switches to it while on;
    /// the refusal is that Tracker's. `None` for a save of the Adapter itself.
    pub tracker: Option<IndexerId>,
    /// At most 20, as `adapter_check` lists them.
    pub problems: Vec<AdapterProblem>,
    pub total: usize,
    /// A header or source problem, or a fixture failing while a Tracker that is on uses it.
    pub refused: bool,
    pub hosts_added: Vec<String>,
}

impl Indexers {
    /// `adapter_check` of a saved Adapter on its fixtures, with their names; `None` for an id
    /// no Adapter has.
    pub(crate) async fn check_saved(
        &self,
        id: &AdapterId,
    ) -> Result<Option<(Vec<FixtureName>, AdapterCheckOutput)>, OperationError> {
        let (Some(adapter), Some(kept)) = (self.adapters().get(id), fixtures(self, id).await?)
        else {
            return Ok(None);
        };
        let mut names: Vec<FixtureName> = kept.iter().map(|fixture| fixture.name.clone()).collect();
        names.sort();
        let found = self.run_check(adapter, on_fixtures(kept)).await?;
        Ok(Some((names, AdapterCheckOutput::new(found))))
    }

    /// Checks each of `adapters` a save writes, against the Trackers as the same save leaves
    /// them: `trackers` are its Tracker changes, `None` a delete. Each Tracker the save turns
    /// on, or switches while on, has the saved Adapter it ends on checked too, unless the save
    /// writes that Adapter; only a refusal is answered for it.
    pub async fn check_save(
        &self,
        adapters: Vec<(AdapterId, Adapter)>,
        trackers: BTreeMap<IndexerId, Option<Tracker>>,
    ) -> Result<Vec<SaveChecked>, OperationError> {
        let before = self.items();
        let mut after = (*before).clone();
        let written: BTreeSet<AdapterId> = adapters.iter().map(|(id, _)| id.clone()).collect();
        let mut to_check: BTreeMap<AdapterId, Vec<IndexerId>> = BTreeMap::new();
        for (id, tracker) in trackers {
            let Some(tracker) = tracker else {
                after.remove(&id);
                continue;
            };
            let was_on =
                (before.get(&id)).is_some_and(|old| old.enabled && old.adapter == tracker.adapter);
            if tracker.enabled && !was_on && !written.contains(&tracker.adapter) {
                (to_check.entry(tracker.adapter.clone()).or_default()).push(id.clone());
            }
            after.insert(id, tracker);
        }
        let mut checked = Vec::with_capacity(adapters.len());
        for (id, adapter) in adapters {
            let before = self.adapters().get(&id).map(|adapter| adapter.hosts);
            let hosts_added = (adapter.hosts.iter())
                .filter(|host| !before.as_ref().is_some_and(|hosts| hosts.contains(host)))
                .cloned()
                .collect();
            let found = self.check_kept(&id, adapter).await?;
            let used_on = (after.values()).any(|tracker| tracker.adapter == id && tracker.enabled);
            let refused = !found.problems.is_empty() && (!found.ran || used_on);
            let AdapterCheckOutput {
                problems, total, ..
            } = AdapterCheckOutput::new(found);
            checked.push(SaveChecked {
                id,
                tracker: None,
                problems,
                total,
                refused,
                hosts_added,
            });
        }
        for (id, trackers) in to_check {
            // An id no Adapter has is refused by the Tracker's own check. One this save deletes
            // is still found here; the save is refused either way.
            let Some(adapter) = self.adapters().get(&id) else {
                continue;
            };
            let found = self.check_kept(&id, adapter).await?;
            if found.problems.is_empty() {
                continue;
            }
            let AdapterCheckOutput {
                problems, total, ..
            } = AdapterCheckOutput::new(found);
            checked.extend(trackers.into_iter().map(|tracker| SaveChecked {
                id: id.clone(),
                tracker: Some(tracker),
                problems: problems.clone(),
                total,
                refused: true,
                hosts_added: Vec::new(),
            }));
        }
        Ok(checked)
    }

    /// `adapter` run on the fixtures its save leaves `id` with.
    async fn check_kept(&self, id: &AdapterId, adapter: Adapter) -> Result<Found, OperationError> {
        let mut kept = fixtures(self, id).await?.unwrap_or_default();
        if adapter.is_shipped(id) {
            kept = with_shipped(id, kept);
        }
        self.run_check(adapter, on_fixtures(kept)).await
    }

    /// `check` off the async runtime: a script runs under a wall-time limit.
    async fn run_check(&self, adapter: Adapter, on: RunOn) -> Result<Found, OperationError> {
        let host = Arc::clone(self.host());
        tokio::task::spawn_blocking(move || check(&host, &adapter, &on))
            .await
            .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))
    }
}
