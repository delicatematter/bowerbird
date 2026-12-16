//! Indexers: Indexer scripts that turn a site's answers into the contract (Listing,
//! Listing page).

mod gauges;
mod host_functions;
mod html;
mod indexers;
mod kept_session;
mod link_access;
mod listing;
mod operations;
mod protocol_input;
mod recent_responses;
mod recorded;
mod script_protocol;
mod sign_in;
mod sign_in_hold;
mod site_request;
mod stored_rate_limits;
mod tracker;
mod tracker_script;
mod tracker_script_contract;

pub use host_functions::register_host_functions;
pub use html::HtmlNode;
pub use indexers::{Indexers, TrackersOnDisk};
pub use listing::{
    Checked, Contract, Hosts, Listing, ListingDrop, ListingIds, ListingPage, ListingReport,
    SiteText,
};
pub use operations::{
    IndexerResponse, IndexerResponseInput, IndexerResponseOutput, IndexerTest, IndexerTestInput,
    IndexerTestOutput, ListedScript, ListedTracker, QuotaToday, SignInHoldClear,
    SignInHoldClearInput, TrackerList, TrackerListOutput, register,
};
pub use recent_responses::{RecentResponse, RecentResponses};
pub use recorded::{RecordedResponse, RequestFunction, TestedResponse, Yield, run_recorded};
pub use script_protocol::ScriptIndexer;
pub use sign_in::{SIGN_INS_PER_DAY, SiteSessions, Standing};
pub use sign_in_hold::{HoldWhy, SignInHold};
pub use site_request::{SiteMethod, SiteRequest, SiteResponse};
pub use stored_rate_limits::{StoredRateLimits, TABLES};
pub use tracker::{Searching, Site, Tracker};
pub use tracker_script::{
    IndexerScripts, ScriptOrigin, SignIn, TrackerScript, built_in, check_source,
    validate_indexer_script,
};
pub use tracker_script_contract::{
    ScriptContractBuiltIn, ScriptContractFailure, ScriptContractFunction,
    ScriptContractHostFunction, ScriptContractLimits, TrackerScriptContract,
    TrackerScriptContractInput, TrackerScriptContractOutput,
};

use bowerbird_core::{InSave, SaveItems, ValidationError};

/// For `Config::kind_validated`: an Indexer names a script that exists, saved or in the same
/// save, and gives the Access of the script and of one of its Sign-ins.
pub fn validate_indexer(
    scripts: IndexerScripts,
) -> impl Fn(&Tracker, &SaveItems) -> Vec<ValidationError> + Send + Sync + 'static {
    move |indexer, save_items| {
        let script_id = &indexer.script;
        let script = match save_items.get::<TrackerScript>(script_id) {
            Some(InSave::Saved(script)) => Some(script),
            Some(InSave::Deleted) => scripts.built_in(script_id),
            Some(InSave::Refused) => return Vec::new(),
            None => scripts.get(script_id),
        };
        let Some(script) = script else {
            // Not the id: what was typed may be a secret (invariant 6).
            return vec![ValidationError::new("script", "no such Tracker script")];
        };
        script
            .missing_access(|name| indexer.site.access.contains_key(name))
            .into_iter()
            .map(|name| {
                ValidationError::new(
                    format!("site.access.{name}"),
                    format!("the script {script_id} needs it: name a Secret"),
                )
            })
            .collect()
    }
}
