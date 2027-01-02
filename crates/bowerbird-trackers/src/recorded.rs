//! An Adapter run on Site responses it is handed, with no network: what `adapter_check`
//! runs each fixture and response through, and what `tests/fixtures.rs` holds each fixture
//! to.

use std::collections::BTreeMap;

use crate::script::{Script, ScriptError, ScriptErrorKind, ScriptHost};
use bowerbird_core::id::TrackerId;
use bowerbird_core::plugin::{Dropped, SearchQuery};
use bowerbird_core::{Access, ErrorKind, OperationError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

use crate::adapter_config::Adapter;
use crate::host_functions::FAILURES;
use crate::listing::{Contract, Hosts, Listing, ListingPage, ListingReport};
use crate::protocol_input::{FeedInput, ParseInput, SearchInput};
use crate::script_protocol::{
    challenged_page, check_request, request_url, signed_out, thrown, thrown_message, well_formed,
    wrong_field,
};
use crate::site_request::{SiteRequest, SiteResponse};
use crate::variable;

bowerbird_core::text_enum! {
    /// The adapter function whose site request it answered.
    pub enum RequestFunction ("function") {
        FeedRequest = "feed_request",
        SearchRequest = "search_request",
        CapabilitiesRequest = "capabilities_request",
        Login = "login",
    }
}

/// As `tracker_response` serves one or a fixture holds one.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct RecordedResponse {
    pub function: RequestFunction,
    pub response: SiteResponse,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RequestAsked {
    /// What `search_request` is to look for; leave out for `feed_request`.
    #[serde(default)]
    pub query: Option<SearchQuery>,
    /// The `next` that `parse` gave, for a page after the first.
    #[serde(default)]
    pub next: Option<Value>,
}

/// What the adapter made of one site response.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum Yield {
    /// `parse`'s listing page as the adapter gave it, and what the contract check dropped.
    Page {
        listings: Vec<Listing>,
        next: Option<Value>,
        dropped: Dropped,
        /// What the site told of its `found` variables.
        #[serde(skip_serializing_if = "BTreeMap::is_empty")]
        found: BTreeMap<String, String>,
    },
    /// The typed failure a call reads: `signed_out`, `site_said`, `call_limit`, `changed` or
    /// `challenge`. A 401 or 403 reads as `signed_out`, as it does live.
    Failure { failure: String },
    /// `login`'s next site request, `null` once signed in; or the one asked for.
    Request { request: Value },
    /// The adapter's own error, with its line where Rhai knows it: a Rhai error, a limit
    /// hit, a page or request of the wrong shape, or a request to a host not its own.
    Error { error: ScriptError },
}

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct TestedResponse {
    pub function: RequestFunction,
    pub yields: Yield,
    /// What the adapter said as it threw the failure.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<bowerbird_core::FreeText>")]
    pub message: Option<String>,
    /// The contract check's word on each listing of the page: the fields read, and for a
    /// dropped one the reason, field and value.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub listings: Vec<ListingReport>,
}

/// Runs `parse`, or `login` for a sign-in step, on `recorded` under `host`'s limits. The
/// Hosts are the header's plus the response's own, which the recording was made against.
/// The `url` handed to `login` is the Adapter's own, else the response URL's folder.
pub fn run_recorded(
    host: &ScriptHost,
    compiled: &Script,
    adapter: &Adapter,
    recorded: &RecordedResponse,
) -> TestedResponse {
    let response = &recorded.response;
    let access = recorded_access(adapter);
    let hosts = Hosts::new(adapter.hosts.iter().cloned());
    let hosts = match Url::parse(&response.url) {
        Ok(url) => hosts.with_own(url),
        Err(_) => hosts,
    };
    let tested = |yields| TestedResponse {
        function: recorded.function,
        yields,
        message: None,
        listings: Vec::new(),
    };
    let login = recorded.function == RequestFunction::Login;
    let variables = variable::recorded(&adapter.variables);
    let (function, input) = if login {
        let folder = &response.url[..response.url.rfind('/').map_or(0, |end| end + 1)];
        let url = adapter.url.as_deref().unwrap_or(folder);
        (
            "login",
            json!({ "url": url, "response": response, "variables": variables }),
        )
    } else {
        let input = ParseInput {
            response: response.clone(),
            variables,
        };
        ("parse", json!(input))
    };
    let parsed = host.call::<Value, Value>(compiled, function, &input);
    // The status decides here as it does live, so a fixture says what a tracker will read.
    let refused = signed_out(response.status, challenged_page(response), &parsed);
    if refused && (parsed.is_err() || !login) {
        let message = parsed.as_ref().err().and_then(thrown_message);
        return TestedResponse {
            message: message.map(str::to_owned),
            ..tested(Yield::Failure {
                failure: "signed_out".to_owned(),
            })
        };
    }
    let parsed = match parsed {
        Ok(parsed) => parsed,
        Err(error) => return threw(recorded.function, error),
    };
    if login {
        let refused = match serde_json::from_value::<Option<SiteRequest>>(parsed.clone()) {
            Ok(Some(request)) => request_url(&request.url, &access, &hosts)
                .and_then(|_| well_formed(&request))
                .err(),
            Ok(None) => None,
            Err(error) => Some(OperationError::new(
                ErrorKind::InvalidInput,
                format!("login: not a site request: {error}"),
            )),
        };
        return tested(match refused {
            Some(refused) => Yield::Error {
                error: output_error(refused.message, refused.hint),
            },
            None => Yield::Request { request: parsed },
        });
    }
    let page = match serde_json::from_value::<ListingPage>(parsed.clone()) {
        Ok(page) => page,
        Err(error) => {
            let why = wrong_field(&parsed).unwrap_or_else(|| error.to_string());
            return tested(Yield::Error {
                error: output_error(format!("parse: {}", access.mark(&why)), None),
            });
        }
    };
    // Never served: it only joins the Release ids the check makes.
    let tracker_id = TrackerId::new("recorded");
    let contract = Contract {
        tracker_id: &tracker_id,
        access: &access,
        hosts: &hosts,
        plain_params: &adapter.plain_params,
        added_dub: adapter.added_dub,
        feed: recorded.function == RequestFunction::FeedRequest,
        counted: false,
    };
    let checked = contract.check(page.listings.clone());
    TestedResponse {
        function: recorded.function,
        yields: Yield::Page {
            listings: page.listings,
            next: page.next,
            dropped: checked.dropped,
            found: page.found,
        },
        message: None,
        listings: checked.listings,
    }
}

/// Markers stand for values; any value fills them for the checks of a request.
fn recorded_access(adapter: &Adapter) -> Access {
    let secrets = adapter.variables.iter().filter(|variable| variable.secret);
    (secrets
        .map(|variable| &variable.name)
        .chain(&adapter.link_access))
    .fold(Access::default(), |access, name| {
        access.with(name, &format!("recorded-{name}"))
    })
}

/// A typed failure with its message, or the Adapter's own error.
fn threw(function: RequestFunction, error: ScriptError) -> TestedResponse {
    let failure = thrown(&error)
        .filter(|failure| FAILURES.iter().any(|known| known.name == *failure))
        .map(str::to_owned);
    let (yields, message) = match failure {
        Some(failure) => {
            let message = thrown_message(&error).map(str::to_owned);
            (Yield::Failure { failure }, message)
        }
        None => (Yield::Error { error }, None),
    };
    TestedResponse {
        function,
        yields,
        message,
        listings: Vec::new(),
    }
}

/// Runs `feed_request` or `search_request` as a live call would, up to the sending. The address
/// is the Adapter's own, else a made-up one.
pub(crate) fn run_request(
    host: &ScriptHost,
    compiled: &Script,
    adapter: &Adapter,
    asked: &RequestAsked,
) -> TestedResponse {
    let url = (adapter.url.clone()).unwrap_or_else(|| "https://tracker.example/".to_owned());
    let hosts = Hosts::new(adapter.hosts.iter().cloned());
    let hosts = match Url::parse(&url) {
        Ok(own) => hosts.with_own(own),
        Err(_) => hosts,
    };
    let variables = variable::recorded(&adapter.variables);
    let next = asked.next.clone();
    let (function, input) = match &asked.query {
        Some(query) => {
            let input = SearchInput {
                query: query.clone(),
                url,
                categories: adapter.kind_categories(query.kind),
                site_categories: adapter.site_categories(),
                next,
                variables,
            };
            (RequestFunction::SearchRequest, json!(input))
        }
        None => {
            let input = FeedInput {
                url,
                next,
                categories: adapter.site_categories(),
                variables,
            };
            (RequestFunction::FeedRequest, json!(input))
        }
    };
    let built = |yields| TestedResponse {
        function,
        yields,
        message: None,
        listings: Vec::new(),
    };
    let refused = |error: OperationError| {
        built(Yield::Error {
            error: output_error(error.message, error.hint),
        })
    };
    if let Some(query) = &asked.query
        && let Err(error) = adapter.searches(query.kind)
    {
        return refused(error);
    }
    let request = match host.call::<Value, Value>(compiled, function.as_str(), &input) {
        Ok(request) => request,
        Err(error) => return threw(function, error),
    };
    let checked = serde_json::from_value::<SiteRequest>(request.clone())
        .map_err(|error| {
            OperationError::new(
                ErrorKind::InvalidInput,
                format!("{function}: not a site request: {error}"),
            )
        })
        .and_then(|request| check_request(&request, &recorded_access(adapter), &hosts));
    match checked {
        Ok(()) => built(Yield::Request { request }),
        Err(error) => refused(error),
    }
}

fn output_error(message: String, hint: Option<String>) -> ScriptError {
    ScriptError {
        kind: ScriptErrorKind::Output,
        message,
        line: None,
        column: None,
        hint,
        thrown: None,
    }
}
