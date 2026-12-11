use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::operation::OperationError;
use crate::parsed_release::ParsedRelease;
use crate::profile::Profile;
use crate::release::Release;
use crate::text_enum;
use crate::title::Title;

/// Accept, reject or score a Release. Sync: a Rule reads only the Candidate, and Scripts
/// run synchronously under their own limits.
pub trait Rule: Send + Sync {
    /// An error is the Rule failing (a Script that throws), not a rejection.
    fn decide(&self, candidate: &Candidate<'_>) -> Result<Decision, OperationError>;
}

/// Everything a Rule may read about one Release. Serializable, so a Script gets the same.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Candidate<'a> {
    pub release: &'a Release,
    pub parsed: &'a ParsedRelease,
    /// The Title the Release is wanted for.
    pub title: &'a Title,
    pub profile: &'a Profile,
    /// How many of the Title's Parts the Release holds: 1 for a film or a single episode,
    /// the episodes of a pack. Size is judged per Part.
    pub part_count: u32,
}

/// One Rule's verdict on one Release, with a reason a person can read later.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Decision {
    pub verdict: Verdict,
    /// Added up across the chain; the highest accepted Release wins.
    pub score: i32,
    pub reason: String,
}

impl Decision {
    pub fn accept(score: i32, reason: impl Into<String>) -> Self {
        Self {
            verdict: Verdict::Accept,
            score,
            reason: reason.into(),
        }
    }

    pub fn reject(reason: impl Into<String>) -> Self {
        Self {
            verdict: Verdict::Reject,
            score: 0,
            reason: reason.into(),
        }
    }
}

text_enum! {
    /// One `reject` drops the Release; a Rule that only ranks accepts with a score.
    pub enum Verdict ("verdict") {
        Accept = "accept",
        Reject = "reject",
    }
}
