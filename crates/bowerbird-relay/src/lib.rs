//! A cache relay in front of TMDB and TheTVDB. It passes answers through byte for byte.

pub mod about;
pub mod cache;
pub mod clock;
pub mod config;
pub mod connections;
pub mod encoding;
pub mod hosted;
pub mod limit;
pub mod log;
pub mod metrics;
pub mod names;
pub mod plaintext;
pub mod relay;
pub mod server;
pub mod tls;
pub mod unsent;
pub mod upstream;

pub use relay::{Deps, Handler, StartError};
