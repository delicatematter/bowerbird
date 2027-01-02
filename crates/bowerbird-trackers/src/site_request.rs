use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

bowerbird_core::text_enum! {
    #[derive(Default)]
    pub enum SiteMethod ("method") {
        #[default]
        Get = "GET",
        Post = "POST",
    }
}

/// What an adapter asks Bowerbird to send. Secret markers stand wherever a value goes;
/// Bowerbird fills them as the request leaves.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SiteRequest {
    #[serde(default)]
    pub method: SiteMethod,
    pub url: String,
    /// Appended to `url`'s query, each value encoded.
    #[serde(default)]
    pub query: BTreeMap<String, String>,
    /// Not `host`, `content-length`, `transfer-encoding` or `connection`.
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// At most one of `body`, `json` and `form`.
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub json: Option<serde_json::Value>,
    #[serde(default)]
    pub form: Option<BTreeMap<String, String>>,
    /// Handed back on the site response, e.g. the offset `parse` pages from.
    #[serde(default)]
    pub state: Option<serde_json::Value>,
    /// `search_request`'s search terms, the words or filter the search sends. Never
    /// sent: a search that finds nothing shows them.
    #[serde(default)]
    pub terms: Option<String>,
}

/// Every secret value the tracker holds reads as its marker, but `username` in the one a
/// script gets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SiteResponse {
    pub status: u16,
    /// The one asked, as the adapter wrote it, `query` included.
    pub url: String,
    /// Names lowercased. A `set-cookie` reads `<set-cookie>`.
    pub headers: BTreeMap<String, String>,
    /// Empty for a 3xx.
    pub body: String,
    pub state: Option<serde_json::Value>,
    /// RFC 3339, UTC: what `ago` counts back from. `null` in one kept before Bowerbird noted it.
    #[serde(default)]
    #[schemars(with = "Option<bowerbird_core::Timestamp>")]
    pub received_at: Option<String>,
}
