use std::collections::BTreeMap;

use bowerbird_core::id::{IndexerId, IndexerScriptId};
use bowerbird_core::{ConfigKind, ValidationError};
use bowerbird_http::RateLimit;
use bowerbird_secrets::SecretName;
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
    /// How Bowerbird talks to this Indexer: `torznab` for Prowlarr, Jackett or any Torznab or
    /// Newznab server, `script` for a site an Indexer script handles.
    #[serde(default)]
    pub protocol: Protocol,
    /// Torznab: the endpoint without the final `api`, e.g. Prowlarr's `http://prowlarr:9696/1/`.
    /// Script: the site's address, handed to the script; Bowerbird may reach its host besides the
    /// script's `hosts`.
    pub url: String,
    /// The Indexer script that talks to the site, built in or from Config.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<IndexerScriptId>,
    /// The Secrets the script asks for, by Access name, e.g. `api_key`. The script sees only
    /// Secret markers, never the values.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub access: BTreeMap<String, SecretName>,
    /// The Secret holding the server's API key; Prowlarr's is under Settings > General. Unset
    /// for an Indexer that needs none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<SecretName>,
    /// This Indexer's own category numbers mapped to standard Newznab ones, e.g. `100001: 2040`,
    /// for every Release it returns.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub categories: BTreeMap<u32, u32>,
    /// The most result pages Bowerbird reads for one search of this Indexer.
    #[serde(default = "default_max_pages")]
    pub max_pages: u32,
    /// How often Bowerbird may call this Indexer. Unset: its Indexer script's Rate limit, else
    /// `http.indexer_rate_limit`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_limit: Option<RateLimit>,
    /// Whether Bowerbird polls this Indexer's Feed of newest Releases and judges each new one. Off,
    /// for one whose Feed is no use, the `missing_search` Schedule searches it instead.
    #[serde(default = "default_feed")]
    pub feed: bool,
    /// The least time between two polls of this Indexer's Feed; the `feed_poll` Schedule decides
    /// when. Unset: every run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feed_interval_minutes: Option<f64>,
    /// Among Releases equal on everything else down to seeders, Bowerbird takes the one from the
    /// Indexer with the lower number. Unset ranks after every Indexer that sets one.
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
