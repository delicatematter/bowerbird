//! Indexers: Adapters that turn a site's answers into the contract (Listing,
//! Listing page).

mod adapter;
mod adapter_check;
mod adapter_contract;
mod adapter_fixture;
mod days_sign_ins;
mod gauges;
mod host_functions;
mod html;
mod indexers;
mod link_access;
mod listing;
mod operations;
mod protocol_input;
pub mod qbittorrent;
mod recent_responses;
mod recorded;
pub mod script;
mod script_protocol;
mod sign_in;
mod sign_in_hold;
mod site_request;
mod stored_rate_limits;
mod tracker;

pub use adapter::{
    Adapter, AdapterOrigin, Adapters, BasedOn, SignIn, built_in, check_source, validate_adapter,
};
pub use adapter_check::{
    AdapterCheck, AdapterCheckInput, AdapterCheckOutput, AdapterProblem, AdapterProblemKind,
    ListedCheck, SaveChecked,
};
pub use adapter_contract::{
    AdapterContract, AdapterContractAdapter, AdapterContractBody, AdapterContractBuiltIn,
    AdapterContractFailure, AdapterContractFunction, AdapterContractHostFunction,
    AdapterContractInput, AdapterContractLimits, AdapterContractOutput, AdapterContractParts,
};
pub use adapter_fixture::{
    AdapterFixture, AdapterFixtureInput, AdapterFixtureKeep, AdapterFixtureKeepInput,
    AdapterFixtureKept, AdapterFixtureList, AdapterFixtureListInput, AdapterFixtureListOutput,
    AdapterFixtureRemove, AdapterFixtureRemoved, FixtureExpect, FixtureName, FixtureSource,
    delete_fixtures,
};
pub use host_functions::register_host_functions;
pub use html::HtmlNode;
pub use indexers::{Indexers, TrackersOnDisk};
pub use listing::{
    Checked, Contract, Hosts, Listing, ListingDrop, ListingIds, ListingPage, ListingReport,
    SiteText,
};
pub use operations::{
    AdapterList, AdapterListOutput, IndexerResponse, IndexerResponseInput, IndexerResponseOutput,
    IndexerTest, IndexerTestInput, IndexerTestOutput, ListedAdapter, ListedTracker, QuotaToday,
    SignInHoldClear, SignInHoldClearInput, TrackerList, TrackerListOutput, register,
};
pub use recent_responses::{RecentResponse, RecentResponses};
pub use recorded::{RecordedResponse, RequestFunction, TestedResponse, Yield, run_recorded};
pub use script_protocol::AdapterIndexer;
pub use sign_in::{SIGN_INS_PER_DAY, SiteSessions, Standing, UNANSWERED_SIGN_INS_PER_HOUR};
pub use sign_in_hold::{HoldWhy, SignInHold};
pub use site_request::{SiteMethod, SiteRequest, SiteResponse};
pub use stored_rate_limits::{StoredRateLimits, TABLES};
pub use tracker::{Searching, Site, Tracker};

use bowerbird_core::{InSave, SaveItems, ValidationError};

/// For `Config::kind_validated`: a Tracker names an Adapter that exists, saved or in the same
/// save, and gives the Access of the Adapter and of one of its Sign-ins.
pub fn validate_indexer(
    adapters: Adapters,
) -> impl Fn(&Tracker, &SaveItems) -> Vec<ValidationError> + Send + Sync + 'static {
    move |indexer, save_items| {
        let adapter_id = &indexer.adapter;
        let adapter = match save_items.get::<Adapter>(adapter_id) {
            Some(InSave::Saved(adapter)) => Some(adapter),
            // #1815: only a refused file holds a built-in's id, and deleting it changes nothing.
            Some(InSave::Deleted) => match adapters.built_in(adapter_id) {
                Some(built_in) => Some(built_in),
                None => {
                    let message = format!("uses {adapter_id}, which this save removes");
                    return vec![ValidationError::new("adapter", message)];
                }
            },
            Some(InSave::Refused) => return Vec::new(),
            None => adapters.get(adapter_id),
        };
        let Some(adapter) = adapter else {
            // Not the id: what was typed may be a secret (invariant 6).
            return vec![ValidationError::new("adapter", "no such Adapter")];
        };
        adapter
            .missing_access(|name| indexer.site.access.contains_key(name))
            .into_iter()
            .map(|name| {
                ValidationError::new(
                    format!("site.access.{name}"),
                    format!("the Adapter {adapter_id} needs it: name a Secret"),
                )
            })
            .collect()
    }
}
