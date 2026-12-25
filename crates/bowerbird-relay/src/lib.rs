//! A cache relay in front of TMDB and TheTVDB. It answers in one format of its own and stores
//! those answers; the older pass-through paths go byte for byte.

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
