//! Rules: the built-in ones, the Script-backed one, the rule chain a Profile runs, and the
//! built-in Profiles.

mod builtin;
mod builtin_profiles;
mod profiles;
mod release_explain;
mod rule_chain;
mod score_table;
mod script_rule;

pub use builtin_profiles::builtin_profiles;
pub use profiles::Profiles;
pub use release_explain::{
    ExplainedRelease, ReleaseExplain, ReleaseExplainInput, ReleaseExplainOutput, ReleaseInput,
    register,
};
pub use rule_chain::{ChainDecision, RuleChain, RuleDecision, validate_profile};
