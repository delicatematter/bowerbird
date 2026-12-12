//! The operations over a Metadata source: search, lookup, match and refresh, for any
//! source behind `bowerbird_core::plugin::MetadataSource`.

mod attempt;
mod local;
mod operations;
mod pick;

pub use attempt::{leave_adopted_unmatched, record_attempt};
pub use operations::{
    Found, Known, RefreshFailure, RefreshedTitle, RegisterError, TitleLookup, TitleLookupInput,
    TitleLookupOutput, TitleRefresh, TitleRefreshInput, TitleRefreshOutput, TitleSearch,
    TitleSearchInput, TitleSearchOutput, WantMatch, WantMatchInput, WantMatchOutput, refresh,
    register,
};
pub use pick::{NoMatch, Pick, calls, find, pick};
