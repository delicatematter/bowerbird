//! What judges a Release: the Rules every Release passes, a Profile's Levels compiled, and
//! the shipped Profiles.

mod builtin;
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
mod shipped_profiles;
#[cfg(any(test, feature = "testing"))]
pub mod testing;

pub use builtin::{ALIAS_WITHOUT_YEAR, EXTRAS_REFUSED, NAME_NOT_THE_TITLES, name_words};
pub use compiled_profile::{
    AtTarget, CompiledProfile, Fit, HeldFile, LevelCheck, OfferedFit, Provenance, Unmet,
    pre_release,
};
pub use operations::register;
pub use profile_check::{ProfileCheck, ProfileCheckInput, ProfileCheckOutput};
pub use profile_summary::{LevelSummary, ProfileSummary, TwoHours};
pub use profiles::{Profiles, ScoringOf};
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
pub use shipped_profiles::{DEFAULT, PATCHES, SHIPPED, profiles_at_setup, shipped_profiles};
