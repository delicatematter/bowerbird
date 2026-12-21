//! An Adapter run on Site responses it is handed, with no network: what `adapter_check`
//! runs each fixture and response through, and what `tests/fixtures.rs` holds each fixture
//! to.

use crate::script::{Script, ScriptError, ScriptErrorKind, ScriptHost};
use bowerbird_core::id::IndexerId;
use bowerbird_core::plugin::Dropped;
use bowerbird_core::{Access, ErrorKind, OperationError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

use crate::adapter::Adapter;
use crate::listing::{Contract, Hosts, Listing, ListingPage, ListingReport};
use crate::script_protocol::{request_url, wrong_field};
use crate::site_request::{SiteRequest, SiteResponse};

bowerbird_core::text_enum! {
    /// The Adapter function whose Site request a response answered.
    pub enum RequestFunction ("function") {
        FeedRequest = "feed_request",
        SearchRequest = "search_request",
        Login = "login",
    }
}

/// A Site response and the function whose request it answered, as `indexer_response`
/// serves one and a fixture holds one. Their other fields are ignored.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct RecordedResponse {
    pub function: RequestFunction,
    pub response: SiteResponse,
}

/// What the Adapter made of one Site response.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum Yield {
    /// `parse`'s Listing page as the Adapter gave it, and what the Contract check dropped.
    Page {
        listings: Vec<Listing>,
        next: Option<Value>,
        dropped: Dropped,
    },
    /// The typed failure thrown: `signed_out`, `site_said`, `changed` or `challenge`.
    Failure { failure: String },
    /// `login`'s next Site request, `null` once signed in.
    Request { request: Value },
    /// The Adapter's own error, with its line where Rhai knows it: a Rhai error, a limit
    /// hit, a page or request of the wrong shape, or a request to a host not its own.
    Error { error: ScriptError },
}

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct TestedResponse {
    pub function: RequestFunction,
    pub yields: Yield,
    /// The Contract check's word on each Listing of the page: the fields read, and for a
    /// dropped one the reason, field and value.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub listings: Vec<ListingReport>,
}

/// Runs `parse`, or `login` for a sign-in step, on `recorded` under `host`'s limits. The
/// Hosts are the header's plus the response's own, which the recording was made against.
/// `url`, handed to `login`, is the Indexer's, else the Adapter's own, else the response URL's folder.
pub fn run_recorded(
    host: &ScriptHost,
    compiled: &Script,
    adapter: &Adapter,
    url: Option<&str>,
    recorded: &RecordedResponse,
) -> TestedResponse {
    let response = &recorded.response;
    // Markers stand for values; any value fills them for the host checks.
    let access = (adapter.access.iter().chain(&adapter.link_access))
        .fold(Access::default(), |access, name| {
            access.with(name, &format!("recorded-{name}"))
        });
    let response_host = Url::parse(&response.url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned));
    let hosts = Hosts::new(adapter.hosts.iter().cloned().chain(response_host));
    let tested = |yields| TestedResponse {
        function: recorded.function,
        yields,
        listings: Vec::new(),
    };
    let login = recorded.function == RequestFunction::Login;
    let (function, input) = if login {
        let folder = &response.url[..response.url.rfind('/').map_or(0, |end| end + 1)];
        let url = url.or(adapter.url.as_deref()).unwrap_or(folder);
        ("login", json!({ "url": url, "response": response }))
    } else {
        ("parse", json!(response))
    };
    let parsed = match host.call::<Value, Value>(compiled, function, &input) {
        Ok(parsed) => parsed,
        Err(error) => {
            let failure = (error.thrown.as_ref())
                .and_then(|thrown| thrown.get("failure")?.as_str())
                .filter(|failure| {
                    matches!(
                        *failure,
                        "signed_out" | "site_said" | "changed" | "challenge"
                    )
                })
                .map(str::to_owned);
            return tested(match failure {
                Some(failure) => Yield::Failure { failure },
                None => Yield::Error { error },
            });
        }
    };
    if login {
        let refused = match serde_json::from_value::<Option<SiteRequest>>(parsed.clone()) {
            Ok(Some(request)) => request_url(&request.url, &access, &hosts).err(),
            Ok(None) => None,
            Err(error) => Some(OperationError::new(
                ErrorKind::InvalidInput,
                format!("login: not a Site request: {error}"),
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
    let indexer_id = IndexerId::new("recorded");
    let contract = Contract {
        indexer_id: &indexer_id,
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
        },
        listings: checked.listings,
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
