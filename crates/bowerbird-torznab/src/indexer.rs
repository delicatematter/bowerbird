use std::collections::BTreeMap;

use bowerbird_core::id::{IndexerId, IndexerScriptId};
use bowerbird_core::{ConfigKind, ValidationError};
use bowerbird_http::RateLimit;
use bowerbird_settings::Secret;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use url::Url;

bowerbird_core::text_enum! {
    /// How Bowerbird speaks to an Indexer.
    #[derive(Default)]
    pub enum Protocol ("indexer protocol") {
        /// Prowlarr, Jackett or any Torznab or Newznab server, parsed in Rust.
        #[default]
        Torznab = "torznab",
        /// An Indexer script (`script`) describes each request and reads each response.
        Script = "script",
    }
}

/// An Indexer, defined in `config/indexers/<id>.yaml`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Indexer {
    #[serde(default)]
    pub protocol: Protocol,
    /// Torznab: the endpoint without the final `api`: Prowlarr's `http://prowlarr:9696/1/`,
    /// Jackett's `http://jackett:9117/api/v2.0/indexers/<name>/results/torznab/`. Script:
    /// the site's address, handed to the script; its host may be reached besides the
    /// script's `hosts`.
    pub url: String,
    /// The Indexer script, built in or from Config; with `protocol: script` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<IndexerScriptId>,
    /// The Secrets the script names, by Access name, e.g. `api_key: {env: SITE_API_KEY}`.
    /// The script sees only markers for them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub access: BTreeMap<String, Secret>,
    /// Torznab: Prowlarr's API key (Settings > General), e.g. `{env: PROWLARR_API_KEY}`.
    /// Unset for an Indexer that needs none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<Secret>,
    /// Torznab: the Indexer's own category numbers to Newznab ones, e.g. `100001: 2040`.
    /// Applied to every Release it returns.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub categories: BTreeMap<u32, u32>,
    /// At most this many pages per search.
    #[serde(default = "default_max_pages")]
    pub max_pages: u32,
    /// Unset is its Indexer script's `rate_limit`, else the settings'
    /// `http.indexer_rate_limit`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_limit: Option<RateLimit>,
    /// Follow the Indexer's Feed of newest Releases. Off for one whose empty query
    /// returns nothing useful; it is then searched about daily instead.
    #[serde(default = "default_feed")]
    pub feed: bool,
    /// The least time between Feed polls; the `feed_poll` Schedule decides when.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feed_interval_minutes: Option<f64>,
    /// Among Releases equal on everything else down to seeders, one from the Indexer with
    /// the lower number is taken. Unset ranks after every Indexer that sets one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<u32>,
}

fn default_feed() -> bool {
    true
}

/// Also keeps `page * page_size` far from overflowing.
const MAX_PAGES: u32 = 100;

fn default_max_pages() -> u32 {
    3
}

impl ConfigKind for Indexer {
    const KEY: &'static str = "indexer";
    const FOLDER: &'static str = "indexers";
    type Id = IndexerId;

    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        match Url::parse(&self.url) {
            Ok(url) if !matches!(url.scheme(), "http" | "https") => {
                errors.push(ValidationError::new("url", "must be http or https"));
            }
            // Building the api URL drops the query, and a pasted `?apikey=` belongs in api_key.
            Ok(url) if url.query().is_some() => errors.push(ValidationError::new(
                "url",
                "must not have a query; put the key in api_key",
            )),
            Ok(_) => {}
            Err(error) => errors.push(ValidationError::new("url", error.to_string())),
        }
        match self.protocol {
            Protocol::Torznab => {
                if self.script.is_some() {
                    errors.push(ValidationError::new("script", "needs protocol: script"));
                }
                if !self.access.is_empty() {
                    errors.push(ValidationError::new(
                        "access",
                        "needs protocol: script; a Torznab key goes in api_key",
                    ));
                }
            }
            Protocol::Script => {
                if self.script.is_none() {
                    errors.push(ValidationError::new(
                        "script",
                        "protocol: script needs the Indexer script's id",
                    ));
                }
                if self.api_key.is_some() {
                    errors.push(ValidationError::new(
                        "api_key",
                        "a script's key goes in access, under the name the script uses",
                    ));
                }
                if !self.categories.is_empty() {
                    errors.push(ValidationError::new(
                        "categories",
                        "needs protocol: torznab; a script maps its site's categories itself",
                    ));
                }
            }
        }
        if !(1..=MAX_PAGES).contains(&self.max_pages) {
            errors.push(ValidationError::new(
                "max_pages",
                format!("must be from 1 to {MAX_PAGES}"),
            ));
        }
        if self
            .feed_interval_minutes
            .is_some_and(|minutes| !(minutes.is_finite() && minutes > 0.0))
        {
            errors.push(ValidationError::new(
                "feed_interval_minutes",
                "must be a number above 0",
            ));
        }
        errors
    }
}
