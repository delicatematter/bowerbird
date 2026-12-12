//! The operations over a Metadata source: search, lookup, match and refresh, for any
//! source behind `bowerbird_core::plugin::MetadataSource`.

mod operations;
mod pick;

pub use operations::{
    Found, Known, RefreshFailure, RefreshedTitle, TitleLookup, TitleLookupInput, TitleLookupOutput,
    TitleRefresh, TitleRefreshInput, TitleRefreshOutput, TitleSearch, TitleSearchInput,
    TitleSearchOutput, WantMatch, WantMatchInput, WantMatchOutput, refresh, register,
};
pub use pick::{NoMatch, Pick, calls, find, pick};
