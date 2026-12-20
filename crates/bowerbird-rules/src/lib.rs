//! What judges a Release: the Rules every Release passes, a Profile's Levels compiled, and
//! the built-in Profiles.

mod builtin;
mod builtin_profiles;
mod compiled_profile;
mod operations;
pub mod parser;
mod profile_check;
mod profile_summary;
mod profiles;
mod rank;
mod release_explain;
mod rule_chain;
mod running;

pub use builtin::{ALIAS_WITHOUT_YEAR, EXTRAS_REFUSED, NAME_NOT_THE_TITLES};
pub use builtin_profiles::{builtin_profiles, default_profile};
pub use compiled_profile::{
    CompiledProfile, Fit, HeldFile, LevelCheck, OfferedFit, Provenance, Unmet, WhenDone,
    pre_release,
};
pub use operations::register;
pub use profile_check::{ProfileCheck, ProfileCheckInput, ProfileCheckOutput};
pub use profile_summary::{LevelSummary, ProfileSummary, TwoHours};
pub use profiles::{MinIncreaseOf, PointsOf, Profiles};
pub use rank::{Listed, Rank, Scored, TrackerOrder, capture};
pub use release_explain::{
    ChainSettings, ChainSettingsOf, DecideOf, Decided, ExplainedRelease, HeldFiles, LanguagesOf,
    OnDisk, ReleaseExplain, ReleaseExplainInput, ReleaseExplainOutput, ReleaseInput, TitleOf,
    judge,
};
pub use rule_chain::{
    ChainDecision, LANGUAGES, MIN_SEEDERS, NAME_RULES, REJECT_3D, REJECT_DISC, REJECT_EXTRAS,
    REJECT_HARDCODED_SUBS, RULE_CHAIN, RuleDecision, SAME_NAMED, TITLE_MATCH,
};
pub use running::{Measured, Running};
