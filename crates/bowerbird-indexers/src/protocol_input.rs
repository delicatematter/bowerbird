//! What the Adapter protocol hands each function: typed, so `adapter_contract`
//! serves the schema of exactly what is sent.

use bowerbird_core::plugin::SearchQuery;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;

use crate::site_request::SiteResponse;
use crate::variable::Variables;

/// What `feed_request` gets, once per Feed page.
#[derive(Debug, Serialize, JsonSchema)]
pub struct FeedInput {
    /// The Indexer's `url`.
    pub url: String,
    /// `null` for the first page, else the last page's `next` unchanged.
    pub next: Option<Value>,
    /// Every category in the header.
    pub categories: Vec<String>,
    /// The Tracker's value of each of the header's `variables`, by name: its own, else the
    /// default. A secret one is its marker, as `access(name)` gives. `null` for an optional one
    /// left out.
    pub variables: Variables,
}

/// What `search_request` gets, once per search page: the query and the page.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SearchInput {
    #[serde(flatten)]
    pub query: SearchQuery,
    /// The Indexer's `url`.
    pub url: String,
    /// The header's categories mapped to the query's `kind`; empty when `indexer_test`
    /// asks with `every_category`.
    pub categories: Vec<String>,
    /// Every category in the header.
    pub site_categories: Vec<String>,
    /// `null` for the first page, else the last page's `next` unchanged.
    pub next: Option<Value>,
    /// As `feed_request` gets it, with what the site told of each `found` one.
    pub variables: Variables,
}

/// What `parse` gets: the Site response.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ParseInput {
    #[serde(flatten)]
    pub response: SiteResponse,
    /// As `feed_request` gets it.
    pub variables: Variables,
}

/// What `login` gets, once per step of a form sign-in.
#[derive(Debug, Serialize, JsonSchema)]
pub struct LoginInput {
    /// The Indexer's `url`.
    pub url: String,
    /// The answer to the request `login` last returned; `null` on the first step.
    pub response: Option<SiteResponse>,
    /// As `feed_request` gets it.
    pub variables: Variables,
}
