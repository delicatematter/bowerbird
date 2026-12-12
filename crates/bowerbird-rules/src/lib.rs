//! What judges a Release: the Rules every Release passes, a Profile's Tiers and Cutoff
//! compiled, and the built-in Profiles.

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

pub use builtin_profiles::builtin_profiles;
pub use compiled_profile::{CompiledProfile, Evaluated, Explained, Upgrade, validate_profile};
pub use operations::register;
pub use profile_check::{ProfileCheck, ProfileCheckInput, ProfileCheckOutput};
pub use profile_list::{ProfileList, ProfileListOutput, ProfileSummary};
pub use profiles::{ProfileOrigin, Profiles};
pub use rank::{DecidedBy, Rank};
pub use release_explain::{
    ExplainedRelease, ReleaseExplain, ReleaseExplainInput, ReleaseExplainOutput, ReleaseInput,
};
pub use rule_chain::{ChainDecision, RuleChain, RuleDecision};
