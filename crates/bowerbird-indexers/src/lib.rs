//! Indexers: Adapters that turn a site's answers into the contract (Listing,
//! Listing page).

mod adapter;
mod adapter_check;
mod adapter_contract;
mod adapter_fixture;
mod capabilities;
mod client_download_id;
mod client_now;
mod client_paths;
mod client_text;
mod days_sign_ins;
pub mod deluge;
mod direct_site;
mod gauges;
mod host_functions;
mod html;
mod indexers;
mod link_access;
mod listing;
mod operations;
mod protocol_input;
pub mod prowlarr;
pub mod qbittorrent;
mod recent_responses;
mod recorded;
pub mod rtorrent;
mod same_site;
pub mod script;
mod script_protocol;
mod sign_in;
mod sign_in_hold;
mod site_request;
mod stored_rate_limits;
mod tracker;
pub mod transmission;
mod variable;

pub use adapter::{
    Adapter, Adapters, SHIPPED, SignIn, check_saved_adapter, check_source, rewrite_older, shipped,
    validate_adapter,
};
pub use adapter_check::{
    AdapterCheck, AdapterCheckInput, AdapterCheckOutput, AdapterProblem, AdapterProblemKind,
    ListedCheck, SaveChecked,
};
pub use adapter_contract::{
    AdapterContract, AdapterContractAdapter, AdapterContractBody, AdapterContractFailure,
    AdapterContractFunction, AdapterContractHostFunction, AdapterContractInput,
    AdapterContractLimits, AdapterContractOutput, AdapterContractParts, ShippedAdapter,
};
pub use adapter_fixture::{
    AdapterFixture, AdapterFixtureInput, AdapterFixtureKeep, AdapterFixtureKeepInput,
    AdapterFixtureKept, AdapterFixtureList, AdapterFixtureListInput, AdapterFixtureListOutput,
    AdapterFixtureRemove, AdapterFixtureRemoved, FixtureExpect, FixtureName, FixtureSource,
    delete_fixtures, place_fixtures, place_fixtures_with,
};
pub use client_now::{REFUSED_FOR, following};
pub use client_paths::{NOT_MAPPED, PathMapping, theirs};
pub use client_text::client_address;
pub use direct_site::{DirectSite, NamedDirectSite};
pub use host_functions::register_host_functions;
pub use html::HtmlNode;
pub use indexers::{CalledWith, Indexers, TrackersOnDisk};
pub use listing::{
    Checked, Contract, Hosts, Listing, ListingDrop, ListingIds, ListingPage, ListingReport,
    SiteText,
};
pub use operations::{
    AdapterList, AdapterListOutput, IndexerResponse, IndexerResponseInput, IndexerResponseOutput,
    IndexerTest, IndexerTestInput, IndexerTestOutput, ListedAdapter, ListedTracker, QuotaToday,
    SignInHoldClear, SignInHoldClearInput, TrackerList, TrackerListOutput, TrackerWorkedOf,
    register,
};
pub use recent_responses::{RecentResponse, RecentResponses};
pub use recorded::{
    RecordedResponse, RequestAsked, RequestFunction, TestedResponse, Yield, run_recorded,
};
pub use same_site::{Site, read_by};
pub use script_protocol::AdapterIndexer;
pub use sign_in::{SIGN_INS_PER_DAY, SiteSessions, Standing, UNANSWERED_SIGN_INS_PER_HOUR};
pub use sign_in_hold::{HoldWhy, SignInHold};
pub use site_request::{SiteMethod, SiteRequest, SiteResponse};
pub use stored_rate_limits::{StoredRateLimits, TABLES};
pub use tracker::{CrossSeedMatch, Tracker, check_saved_tracker};
pub use variable::Variable;

use bowerbird_core::{InSave, SaveItems, ValidationError};

/// For `Config::kind_validated`: a Tracker names an Adapter that exists, saved or in the same
/// save, and gives the variables it needs.
pub fn validate_indexer(
    adapters: Adapters,
) -> impl Fn(&Tracker, &SaveItems) -> Vec<ValidationError> + Send + Sync + 'static {
    move |indexer, save_items| {
        let adapter_id = &indexer.adapter;
        let adapter = match save_items.get::<Adapter>(adapter_id) {
            Some(InSave::Saved(adapter)) => Some(adapter),
            Some(InSave::Deleted) => {
                let message = format!("uses {adapter_id}, which this save removes");
                return vec![ValidationError::new("adapter", message)];
            }
            Some(InSave::Refused) => return Vec::new(),
            None => adapters.get(adapter_id),
        };
        let Some(adapter) = adapter else {
            // Not the id: what was typed may be a secret (invariant 6).
            return vec![ValidationError::new("adapter", "no such adapter")];
        };
        adapter.tracker_errors(indexer)
    }
}
