//! A cache relay in front of TMDB and TheTVDB. Every answer is in one format of its own, and
//! those answers are what it stores.

pub mod about;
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
pub mod store;
pub mod tls;
pub mod unsent;
pub mod upstream;

pub use relay::{Deps, Handler, StartError};
