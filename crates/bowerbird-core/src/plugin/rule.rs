use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::operation::OperationError;
use crate::parsed_release::ParsedRelease;
use crate::release::Release;
use crate::text_enum;
use crate::title::Title;

/// Accept, reject or score a Release. Sync: a Rule reads only the Candidate.
pub trait Rule: Send + Sync {
    /// An error is the Rule failing, not a rejection.
    fn decide(&self, candidate: &Candidate<'_>) -> Result<Decision, OperationError>;
}

/// Everything a Rule may read about one Release.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Candidate<'a> {
    pub release: &'a Release,
    pub parsed: &'a ParsedRelease,
    /// The Title the Release is wanted for.
    pub title: &'a Title,
}

/// One Rule's verdict on one Release, with a reason a person can read later.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Decision {
    pub verdict: Verdict,
    /// Added up across the chain; among accepted Releases in one Tier, the highest wins.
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
