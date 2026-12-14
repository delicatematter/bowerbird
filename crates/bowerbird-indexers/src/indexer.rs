use std::collections::BTreeMap;

use bowerbird_core::id::{IndexerId, IndexerScriptId};
use bowerbird_core::{ConfigKind, ValidationError, url_field};
use bowerbird_http::RateLimit;
use bowerbird_secrets::SecretName;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// An Indexer, defined in `config/indexers/<id>.yaml`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Indexer {
    /// The site's address.
    ///
    /// Bowerbird may always reach this host, as well as the hosts its script lists.
    pub url: String,
    /// The script that talks to this site.
    ///
    /// A built-in one or one of your own.
    pub script: IndexerScriptId,
    /// The keys or passwords this site needs.
    ///
    /// Each under the name its script gives it, like `api_key`. Each is kept as a Secret, and the
    /// script never sees its value.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub access: BTreeMap<String, SecretName>,
    /// The most pages of results to read per search.
    #[serde(default = "default_max_pages")]
    pub max_pages: u32,
    /// How often to call this site.
    ///
    /// If empty, the limit its script sets, or else 10 requests a minute with at most 5 at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_limit: Option<RateLimit>,
    /// Check this site's newest releases regularly.
    ///
    /// It takes any that are wanted. When off, Missing search searches it for what is missing
    /// instead.
    // Page copy (served as the field's tooltip), so the Schedule's words, not `missing_search`.
    #[serde(default = "default_feed")]
    pub feed: bool,
    /// Breaks ties: the lower number wins.
    ///
    /// When two releases are equally good, seeders included, the one from the Indexer with the
    /// lower number is taken. An Indexer without a number comes after every one that has one.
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
        errors.extend(url_field::check("url", &self.url, Some("access")));
        if !(1..=MAX_PAGES).contains(&self.max_pages) {
            errors.push(ValidationError::new(
                "max_pages",
                format!("must be from 1 to {MAX_PAGES}"),
            ));
        }
        errors
    }
}
