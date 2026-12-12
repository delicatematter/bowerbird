//! The Torznab Indexer protocol, which Prowlarr and Jackett speak: a query in, Releases out.

mod capabilities;
mod document;
mod fixture;
mod indexer;
mod response;
mod torznab;
mod torznab_error;

pub use capabilities::{Capabilities, Category, parse_capabilities};
pub use fixture::Fixture;
pub use indexer::{Indexer, Protocol};
pub use response::parse_releases;
pub use torznab::Torznab;
pub use torznab_error::TorznabError;
