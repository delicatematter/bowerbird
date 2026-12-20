use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::language::Languages;
use crate::parsed_release::ParsedRelease;
use crate::release::Release;
use crate::text_enum;
use crate::title::Title;

/// Everything a Rule may read about one Release.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Candidate<'a> {
    pub release: &'a Release,
    pub parsed: &'a ParsedRelease,
    /// The Title the Release is wanted for.
    pub title: &'a Title,
    /// The other known Titles of its Kind that share one of its names.
    pub same_named: &'a [Title],
    pub languages: &'a Languages,
    /// `engine.place_unchecked`, as placement reads it.
    pub place_unchecked: bool,
}

/// One Rule's verdict on one Release, with a reason a person can read later.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Decision {
    pub verdict: Verdict,
    pub reason: String,
}

impl Decision {
    pub fn accept(reason: impl Into<String>) -> Self {
        Self {
            verdict: Verdict::Accept,
            reason: reason.into(),
        }
    }

    pub fn reject(reason: impl Into<String>) -> Self {
        Self {
            verdict: Verdict::Reject,
            reason: reason.into(),
        }
    }
}

text_enum! {
    /// One `reject` drops the Release.
    pub enum Verdict ("verdict") {
        Accept = "accept",
        Reject = "reject",
    }
}
