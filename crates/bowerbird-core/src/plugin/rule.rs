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
    /// `storage.take_files_it_cannot_check`, as placement reads it.
    pub take_files_it_cannot_check: bool,
    /// The `matching` switches a Release's name is judged by, as saved now.
    pub names: NameChecks,
}

/// The `matching` switches a Release's name is judged by (#2916, #2917). All on by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct NameChecks {
    /// `matching.skip_names_in_other_languages`: an Alias or translation counts only in some languages,
    /// and a film matched by one alone with no id needs its year.
    pub skip_names_in_other_languages: bool,
    /// `matching.refuse_unrelated_name`: a Release whose id agrees is still refused when its name
    /// is none of the Title's.
    pub refuse_unrelated_name: bool,
    /// `matching.refuse_extras`: a Release named as extras holds no episode and is not the film.
    pub refuse_extras: bool,
}

impl Default for NameChecks {
    fn default() -> Self {
        Self {
            skip_names_in_other_languages: true,
            refuse_unrelated_name: true,
            refuse_extras: true,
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
