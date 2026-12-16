//! Test tooling for the crates that call an outside service.

mod proxy;
mod replay;
mod scrub;

pub use proxy::StandInProxy;
pub use replay::{Answer, Call, replay};
pub use scrub::{SCRUB_RULES, ScrubRules, rules_for, scrub};

/// A loopback address that refuses every connection. No system hands out port 1 for a bind to
/// port 0, so no other test can take it, as one can a port just freed (#2145). A held socket
/// cannot stand in: macOS drops a connection to a bound port that does not listen.
pub const REFUSING: &str = "127.0.0.1:1";
