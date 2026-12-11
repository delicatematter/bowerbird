//! Rules: the built-in ones, the Script-backed one, the rule chain a Profile runs, the
//! built-in Profiles, and whether a Release is an upgrade.

mod builtin;
mod builtin_profiles;
#[cfg(feature = "fake")]
pub mod fake;
mod profiles;
mod quality_bounds;
mod release_explain;
mod rule_chain;
mod score_table;
mod script_rule;
mod upgrade;

pub use builtin_profiles::builtin_profiles;
pub use profiles::Profiles;
pub use release_explain::{
    ExplainedRelease, ReleaseExplain, ReleaseExplainInput, ReleaseExplainOutput, ReleaseInput,
    register,
};
pub use rule_chain::{ChainDecision, RuleChain, RuleDecision, validate_profile};
pub use upgrade::{OnDisk, Upgrade, below_cutoff, upgrade};
