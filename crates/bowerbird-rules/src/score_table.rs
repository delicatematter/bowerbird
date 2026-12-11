use std::collections::HashMap;
use std::fmt::Display;
use std::hash::Hash;

use bowerbird_core::plugin::{Candidate, Decision, Rule};
use bowerbird_core::{Codec, OperationError, Resolution, Source};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// Resolution, source and codec share one shape: a listed value is accepted with its score,
/// an unlisted one is rejected, and one the name does not give takes `unknown` if set.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Arguments<T: Eq + Hash> {
    scores: HashMap<T, i32>,
    #[serde(default)]
    unknown: Option<i32>,
}

pub(crate) struct ScoreTable<T> {
    what: &'static str,
    read: fn(&Candidate<'_>) -> Option<T>,
    /// Best first, for readable reasons.
    scores: Vec<(T, i32)>,
    unknown: Option<i32>,
}

impl<T> ScoreTable<T>
where
    T: DeserializeOwned + Eq + Hash + Display + Copy,
{
    fn new(
        what: &'static str,
        read: fn(&Candidate<'_>) -> Option<T>,
        arguments: &Value,
    ) -> Result<Self, String> {
        let arguments: Arguments<T> =
            serde_json::from_value(arguments.clone()).map_err(|error| error.to_string())?;
        if arguments.scores.is_empty() {
            return Err("scores must list at least one value".to_owned());
        }
        let mut scores: Vec<(T, i32)> = arguments.scores.into_iter().collect();
        scores.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| a.0.to_string().cmp(&b.0.to_string()))
        });
        Ok(Self {
            what,
            read,
            scores,
            unknown: arguments.unknown,
        })
    }
}

impl<T: Display> ScoreTable<T> {
    fn allowed(&self) -> String {
        let names: Vec<String> = self.scores.iter().map(|(v, _)| v.to_string()).collect();
        names.join(", ")
    }
}

impl<T> Rule for ScoreTable<T>
where
    T: Eq + Display + Copy + Send + Sync,
{
    fn decide(&self, candidate: &Candidate<'_>) -> Result<Decision, OperationError> {
        let what = self.what;
        let Some(value) = (self.read)(candidate) else {
            return Ok(match self.unknown {
                Some(score) => Decision::accept(score, format!("{what} unknown, scores {score}")),
                None => Decision::reject(format!("{what} unknown")),
            });
        };
        Ok(match self.scores.iter().find(|(v, _)| *v == value) {
            Some((_, score)) => Decision::accept(*score, format!("{what} {value} scores {score}")),
            None => Decision::reject(format!(
                "{what} {value} not allowed (allowed: {})",
                self.allowed()
            )),
        })
    }
}

pub(crate) fn resolution(arguments: &Value) -> Result<ScoreTable<Resolution>, String> {
    ScoreTable::new("resolution", |c| c.parsed.quality.resolution, arguments)
}

pub(crate) fn source(arguments: &Value) -> Result<ScoreTable<Source>, String> {
    ScoreTable::new("source", |c| c.parsed.quality.source, arguments)
}

pub(crate) fn codec(arguments: &Value) -> Result<ScoreTable<Codec>, String> {
    ScoreTable::new("codec", |c| c.parsed.codec, arguments)
}
