//! Indexers: Adapters that turn a site's answers into the contract (Listing,
//! Listing page).

mod adapter;
mod adapter_check;
mod adapter_config;
pub mod adapter_config_patches;
mod adapter_contract;
mod adapter_fixture;
mod capabilities;
mod client_download_id;
mod client_now;
mod client_paths;
mod client_sign_in;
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
mod tracker_config;
pub mod tracker_config_patches;
pub mod transmission;
mod variable;

pub use adapter::{Adapters, SHIPPED, check_source, shipped};
pub use adapter_check::{
    AdapterCheck, AdapterCheckInput, AdapterCheckOutput, AdapterProblem, AdapterProblemKind,
    ListedCheck, SaveChecked,
};
pub use adapter_config::{Adapter, SignIn, check_saved_adapter, validate_adapter};
pub use adapter_contract::{
    AdapterContract, AdapterContractAdapter, AdapterContractBody, AdapterContractFailure,
    AdapterContractFunction, AdapterContractHostFunction, AdapterContractInput,
    AdapterContractLimits, AdapterContractOutput, AdapterContractParts, ShippedAdapter,
};
pub use adapter_fixture::{
    AdapterFixture, AdapterFixtureInput, AdapterFixtureKeep, AdapterFixtureKeepInput,
    AdapterFixtureKept, AdapterFixtureList, AdapterFixtureListInput, AdapterFixtureListOutput,
    AdapterFixtureRemove, AdapterFixtureRemoved, FixtureExpect, FixtureName, FixtureSource,
    delete_fixtures, restore_fixtures,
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
pub use tracker_config::{CrossSeedMatch, Tracker, check_saved_tracker, validate_indexer};
pub use variable::Variable;
