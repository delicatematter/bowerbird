//! What judges a Release: the Rules every Release passes, a Profile's Levels compiled, and
//! the built-in Profiles.

mod builtin;
mod builtin_profiles;
mod compiled_profile;
mod expression;
#[cfg(feature = "fake")]
pub mod fake;
mod operations;
mod profile_check;
mod profile_list;
mod profiles;
mod rank;
mod release_explain;
mod rule_chain;
mod running;

pub use builtin_profiles::builtin_profiles;
pub use compiled_profile::{
    CompiledProfile, Fit, LevelCheck, Unmet, Upgrade, pre_release, validate_profile,
};
pub use operations::register;
pub use profile_check::{ProfileCheck, ProfileCheckInput, ProfileCheckOutput};
pub use profile_list::{LevelSummary, ProfileList, ProfileListOutput, ProfileSummary, TwoHours};
pub use profiles::{ProfileOrigin, Profiles};
pub use rank::{DecidedBy, Rank};
pub use release_explain::{
    ExplainedRelease, ReleaseExplain, ReleaseExplainInput, ReleaseExplainOutput, ReleaseInput,
};
pub use rule_chain::{ChainDecision, RuleChain, RuleDecision};
pub use running::{Measured, Running};
