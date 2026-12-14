//! What the script protocol hands each function: typed, so `tracker_script_contract`
//! serves the schema of exactly what is sent.

use bowerbird_core::plugin::SearchQuery;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;

use crate::site_request::SiteResponse;

/// What `feed_request` gets, once per Feed page.
#[derive(Debug, Serialize, JsonSchema)]
pub struct FeedInput {
    /// The Indexer's `url`.
    pub url: String,
    /// `null` for the first page, else the last page's `next` unchanged.
    pub next: Option<Value>,
    /// Every category in the header.
    pub categories: Vec<String>,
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
}

/// What `login` gets, once per step of a form sign-in.
#[derive(Debug, Serialize, JsonSchema)]
pub struct LoginInput {
    /// The Indexer's `url`.
    pub url: String,
    /// The answer to the request `login` last returned; `null` on the first step.
    pub response: Option<SiteResponse>,
}
