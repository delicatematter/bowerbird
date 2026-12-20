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
    /// The `matching` switches a Release's name is judged by, as saved now.
    pub names: NameChecks,
}

/// The `matching` switches a Release's name is judged by (#2916, #2917). All on by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct NameChecks {
    /// `matching.alias_language`: an Alias or translation counts only in some languages,
    /// and a film matched by one alone with no id needs its year.
    pub alias_language: bool,
    /// `matching.name_with_id`: a Release whose id agrees is still refused when its name
    /// is none of the Title's.
    pub name_with_id: bool,
    /// `matching.extras`: a Release named as extras holds no episode and is not the film.
    pub extras: bool,
}

impl Default for NameChecks {
    fn default() -> Self {
        Self {
            alias_language: true,
            name_with_id: true,
            extras: true,
        }
    }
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
