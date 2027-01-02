//! The operations over a Metadata source: search, lookup, match and refresh, for any
//! source behind `bowerbird_core::plugin::MetadataSource`, and which source serves films
//! and which shows.

mod adopted;
mod attempt;
mod by_id;
mod by_name;
mod completed;
mod local;
mod metadata_settings;
mod operations;
mod pick;
mod relay;
mod relay_format;
mod sources;
mod specials;
pub mod tmdb;
pub mod tvdb;

pub use adopted::find_for_adopted;
pub use attempt::{
    MatchAttemptRecord, clear_attempt, leave_adopted_unmatched, record_attempt, source_answered,
};
pub use completed::completed;
pub use metadata_settings::{
    FilmSource, MetadataSettings, PROJECT_RELAY, RelaySettings, ShowSource,
};
pub use operations::{
    Found, Known, MetadataLookup, MetadataLookupInput, MetadataLookupOutput, MetadataSearch,
    MetadataSearchInput, MetadataSearchOutput, RefreshedTitle, RegisterError, TitleRefresh,
    TitleRefreshInput, TitleRefreshOutput, refresh, refresh_cached, register,
};
pub use pick::{Matched, NoMatch, Pick, find, find_for_want, pick, with_namesakes};
pub use relay::{Relay, RelayAbout, RelayAboutInput, Through};
pub use relay_format::RelayFormat;
pub use sources::{Routing, Sources, Watched};
