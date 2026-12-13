use std::collections::BTreeMap;

use bowerbird_core::id::{IndexerId, IndexerScriptId};
use bowerbird_core::{ConfigKind, ValidationError};
use bowerbird_http::RateLimit;
use bowerbird_secrets::SecretName;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use url::Url;

/// An Indexer, defined in `config/indexers/<id>.yaml`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Indexer {
    /// The site's address. Bowerbird may always reach this host, as well as the hosts its script
    /// lists.
    pub url: String,
    /// The script that talks to this site: a built-in one or one of your own.
    pub script: IndexerScriptId,
    /// The keys or passwords this site needs, by the name its script gives each, e.g. `api_key`.
    /// Each is kept as a Secret, and the script never sees its value.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub access: BTreeMap<String, SecretName>,
    /// How many pages of results Bowerbird reads at most for one search of this Indexer.
    #[serde(default = "default_max_pages")]
    pub max_pages: u32,
    /// How often Bowerbird may call this Indexer. If empty, it uses the limit its script sets, or
    /// else 10 requests a minute with at most 5 at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_limit: Option<RateLimit>,
    /// When on, Bowerbird regularly reads this Indexer's newest releases and takes any it wants.
    /// When off, the Missing search Schedule searches it for what is missing instead.
    // Page copy (served as the field's tooltip), so the Schedule's words, not `missing_search`.
    #[serde(default = "default_feed")]
    pub feed: bool,
    /// Breaks a tie: when two releases are equally good, seeders included, Bowerbird takes the one
    /// from the Indexer with the lower number. An Indexer without a number comes after every one
    /// that has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<u32>,
}

fn default_feed() -> bool {
    true
}

/// Also keeps `page * page_size` far from overflowing.
pub(crate) const MAX_PAGES: u32 = 100;

pub(crate) fn default_max_pages() -> u32 {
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
            Ok(_) => {}
            Err(error) => errors.push(ValidationError::new("url", error.to_string())),
        }
        if !(1..=MAX_PAGES).contains(&self.max_pages) {
            errors.push(ValidationError::new(
                "max_pages",
                format!("must be from 1 to {MAX_PAGES}"),
            ));
        }
        errors
    }
}
