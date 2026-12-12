use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::id::{IndexerId, JobId, PartId, ProfileId};
use crate::parsed_release::Quality;
use crate::text_enum;

text_enum! {
    /// Why Decide rejected a Release.
    pub enum RuledOut ("ruled out") {
        /// Holds none of the Job's Parts, names no episode, or holds a Part it must not.
        Parts = "parts",
        /// A Refusal for a Part it holds.
        Refused = "refused",
        /// A Rule rejected it; `rules` says which.
        Rules = "rules",
        /// It matches no Tier of the Profile.
        NoTier = "no_tier",
        /// It would not be better than a file already there.
        NotUpgrade = "not_upgrade",
        /// A Rule failed rather than decide.
        RuleFailed = "rule_failed",
        /// A season pack while only one episode of its season is missing: that episode's
        /// own Release is waited for.
        OneMissing = "one_missing",
    }
}

/// What a Decide that took nothing saw: the failed `choose` step's detail, and what
/// `want_get` and `want_list` answer for a Want's missing Parts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Missed {
    pub job_id: JobId,
    /// The Parts the Job looked for.
    pub part_ids: Vec<PartId>,
    pub profile_id: ProfileId,
    /// Distinct Releases judged: one two Indexers offered counts once. 0 is nothing on offer.
    pub releases: usize,
    /// Why none was taken, the cause of most Releases first.
    pub causes: Vec<MissCause>,
    /// The best Release that missed, absent when none held the Parts.
    pub best: Option<BestMissed>,
    /// Indexers that could not be searched, so `releases` may be short.
    pub unsearched: Vec<IndexerId>,
}

/// Distinct Releases ruled out for one reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MissCause {
    pub ruled_out: RuledOut,
    /// The Rule, when `ruled_out` is `rules`.
    pub rule: Option<String>,
    pub releases: usize,
}

/// The Release that came closest: the right film, in the best Tier, else of the highest
/// resolution, then the largest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BestMissed {
    pub release_name: String,
    /// Size per Part.
    pub quality: Quality,
    pub ruled_out: RuledOut,
    /// The Rule, when `ruled_out` is `rules`.
    pub rule: Option<String>,
    /// In words, as its `rule chain` step says it.
    pub reason: String,
    /// When it fell in no Tier: what the nearest Tier wanted that it lacked.
    #[serde(default)]
    pub lacked: Option<Lacked>,
}

/// The first false part of the nearest Tier's expression for a Release in no Tier: the
/// Tier whose expression had the fewest false parts, the better Tier on a tie.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Lacked {
    pub tier: String,
    /// As written in the Profile, e.g. `quality.size < 55GB`.
    pub false_part: String,
    /// For people, read after the Release's Quality: `over this Profile's 55 GB`. Absent
    /// when the part has no wording; the UI then shows `false_part`.
    pub words: Option<String>,
}
