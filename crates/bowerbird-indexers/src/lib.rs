//! Indexers by protocol: Torznab, and Indexer scripts that turn a site's answers into the
//! contract (Listing, Listing page).

mod host_functions;
mod html;
mod indexer_script;
mod indexers;
mod link_access;
mod listing;
mod operations;
mod recent_responses;
mod script_protocol;
mod sign_in;
mod site_request;
mod stored_rate_limits;

pub use host_functions::{XmlNode, register_host_functions};
pub use html::HtmlNode;
pub use indexer_script::{
    COOKIE, FeedOrder, IndexerScript, IndexerScripts, SignIn, built_in, check_source,
    validate_indexer_script,
};
pub use indexers::Indexers;
pub use listing::{
    Checked, Contract, Flag, Hosts, Listing, ListingDrop, ListingIds, ListingPage, ListingReport,
    SeedRule, SiteText,
};
pub use operations::{
    IndexerList, IndexerListOutput, IndexerResponse, IndexerResponseInput, IndexerResponseOutput,
    IndexerTest, IndexerTestInput, IndexerTestOutput, ListedIndexer, ListedScript, QuotaToday,
    register,
};
pub use recent_responses::{RecentResponse, RecentResponses};
pub use script_protocol::ScriptIndexer;
pub use sign_in::{SIGN_INS_PER_DAY, SiteSessions};
pub use site_request::{SiteMethod, SiteRequest, SiteResponse};
pub use stored_rate_limits::{MIGRATIONS, StoredRateLimits};

use bowerbird_core::ValidationError;
use bowerbird_torznab::{Indexer, Protocol};

/// For `Config::kind_validated`: a script Indexer names a script that exists and gives
/// the Access of the script and of one of its Sign-ins. A script added in the same plan
/// is not seen yet: apply it first.
pub fn validate_indexer(
    scripts: IndexerScripts,
) -> impl Fn(&Indexer) -> Vec<ValidationError> + Send + Sync + 'static {
    move |indexer| {
        let (Protocol::Script, Some(script_id)) = (indexer.protocol, &indexer.script) else {
            return Vec::new();
        };
        let Some(script) = scripts.get(script_id) else {
            return vec![ValidationError::new(
                "script",
                format!("no Indexer script {script_id}: apply it before the Indexer that uses it"),
            )];
        };
        script
            .missing_access(|name| indexer.access.contains_key(name))
            .into_iter()
            .map(|name| {
                ValidationError::new(
                    format!("access.{name}"),
                    format!(
                        "the script {script_id} needs it, e.g. {{file: /secrets/{script_id}.{name}}}"
                    ),
                )
            })
            .collect()
    }
}
