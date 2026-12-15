//! Test tooling for the crates that call an outside service.

mod proxy;
mod replay;
mod scrub;

pub use proxy::StandInProxy;
pub use replay::{Answer, Call, replay};
pub use scrub::{SCRUB_RULES, ScrubRules, rules_for, scrub};
