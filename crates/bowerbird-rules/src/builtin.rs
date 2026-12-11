//! The built-in Rules other than the score tables. Each reads its arguments once, when the
//! chain is built, and refuses fields it does not know.

use bowerbird_core::plugin::{Candidate, Decision, Rule};
use bowerbird_core::{Language, OperationError};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::score_table;

pub(crate) const NAMES: &[&str] = &[
    "title_match",
    "resolution",
    "source",
    "codec",
    "size",
    "min_seeders",
    "reject_dub_only",
    "reject_hardcoded_subs",
    "revision",
];

pub(crate) fn build(name: &str, arguments: &Value) -> Result<Box<dyn Rule>, String> {
    Ok(match name {
        "title_match" => Box::new(arguments_of::<TitleMatch>(arguments)?),
        "resolution" => Box::new(score_table::resolution(arguments)?),
        "source" => Box::new(score_table::source(arguments)?),
        "codec" => Box::new(score_table::codec(arguments)?),
        "size" => Box::new(Size::new(arguments_of(arguments)?)?),
        "min_seeders" => Box::new(arguments_of::<MinSeeders>(arguments)?),
        "reject_dub_only" => Box::new(arguments_of::<RejectDubOnly>(arguments)?),
        "reject_hardcoded_subs" => Box::new(arguments_of::<RejectHardcodedSubs>(arguments)?),
        "revision" => Box::new(arguments_of::<RevisionBonus>(arguments)?),
        _ => {
            return Err(format!(
                "unknown Rule; built in: {}, or script",
                NAMES.join(", ")
            ));
        }
    })
}

/// A Rule with no arguments may leave them out, which arrives as `null`.
fn arguments_of<T: DeserializeOwned>(arguments: &Value) -> Result<T, String> {
    let arguments = match arguments {
        Value::Null => Value::Object(serde_json::Map::new()),
        other => other.clone(),
    };
    serde_json::from_value(arguments).map_err(|error| error.to_string())
}

/// The name must be the Title's, and the year the Title's within `year_tolerance`. A name
/// without a year passes: some Indexers strip it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TitleMatch {
    #[serde(default)]
    year_tolerance: u16,
}

/// Lowercase letters and digits only, so `Alien: Covenant` and `Alien.Covenant` match.
fn normalize(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

impl Rule for TitleMatch {
    fn decide(&self, candidate: &Candidate<'_>) -> Result<Decision, OperationError> {
        let wanted = &candidate.title.name;
        let wanted_normal = normalize(wanted);
        let Some(found) = candidate
            .parsed
            .titles
            .iter()
            .find(|title| normalize(title) == wanted_normal)
        else {
            let named = candidate.parsed.title().unwrap_or("nothing");
            return Ok(Decision::reject(format!("names {named:?}, not {wanted:?}")));
        };
        Ok(match (candidate.parsed.year, candidate.title.year) {
            (Some(named), Some(year)) if named.abs_diff(year) > self.year_tolerance => {
                Decision::reject(format!("year {named}, not {year}"))
            }
            (None, _) => Decision::accept(0, format!("title {found:?}, no year in name")),
            (Some(_), None) => Decision::accept(0, format!("title {found:?}, no year wanted")),
            _ => Decision::accept(0, format!("title {found:?} and year match")),
        })
    }
}

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

/// Bounds in GiB. An unknown size passes: not every Indexer reports one.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SizeArguments {
    #[serde(default)]
    min_gib: Option<f64>,
    #[serde(default)]
    max_gib: Option<f64>,
}

struct Size {
    min_gib: Option<f64>,
    max_gib: Option<f64>,
}

impl Size {
    fn new(arguments: SizeArguments) -> Result<Self, String> {
        for (field, value) in [
            ("min_gib", arguments.min_gib),
            ("max_gib", arguments.max_gib),
        ] {
            if let Some(value) = value
                && (!value.is_finite() || value < 0.0)
            {
                return Err(format!("{field} {value} is not a size"));
            }
        }
        if let (Some(min), Some(max)) = (arguments.min_gib, arguments.max_gib)
            && min > max
        {
            return Err(format!("min_gib {min} is above max_gib {max}"));
        }
        Ok(Self {
            min_gib: arguments.min_gib,
            max_gib: arguments.max_gib,
        })
    }
}

impl Rule for Size {
    fn decide(&self, candidate: &Candidate<'_>) -> Result<Decision, OperationError> {
        let Some(bytes) = candidate.release.bytes else {
            return Ok(Decision::accept(0, "size unknown"));
        };
        #[allow(
            clippy::cast_precision_loss,
            reason = "sizes are compared in GiB to two decimals"
        )]
        let gib = bytes as f64 / GIB;
        Ok(match (self.min_gib, self.max_gib) {
            (Some(min), _) if gib < min => {
                Decision::reject(format!("{gib:.2} GiB is below {min} GiB"))
            }
            (_, Some(max)) if gib > max => {
                Decision::reject(format!("{gib:.2} GiB is above {max} GiB"))
            }
            _ => Decision::accept(0, format!("{gib:.2} GiB is within bounds")),
        })
    }
}

/// Unknown seeders pass: Usenet has none.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MinSeeders {
    min: u32,
}

impl Rule for MinSeeders {
    fn decide(&self, candidate: &Candidate<'_>) -> Result<Decision, OperationError> {
        let min = self.min;
        Ok(match candidate.release.seeders {
            None => Decision::accept(0, "seeders unknown"),
            Some(seeders) if seeders < min => {
                Decision::reject(format!("{seeders} seeders, fewer than {min}"))
            }
            Some(seeders) => Decision::accept(0, format!("{seeders} seeders")),
        })
    }
}

/// A name that tags languages but none of `keep` is a dub. A name with no language tag is
/// taken to carry the original audio, as release naming assumes.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RejectDubOnly {
    #[serde(default = "default_keep")]
    keep: Vec<Language>,
}

fn default_keep() -> Vec<Language> {
    vec![Language::Original, Language::English]
}

impl Rule for RejectDubOnly {
    fn decide(&self, candidate: &Candidate<'_>) -> Result<Decision, OperationError> {
        let languages = &candidate.parsed.languages;
        if languages.is_empty() {
            return Ok(Decision::accept(0, "no language tagged"));
        }
        let names: Vec<&str> = languages.iter().map(|l| l.as_str()).collect();
        let names = names.join(", ");
        Ok(if languages.iter().any(|l| self.keep.contains(l)) {
            Decision::accept(0, format!("audio: {names}"))
        } else {
            Decision::reject(format!("dubbed only: {names}"))
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RejectHardcodedSubs {}

impl Rule for RejectHardcodedSubs {
    fn decide(&self, candidate: &Candidate<'_>) -> Result<Decision, OperationError> {
        Ok(match &candidate.parsed.hardcoded_subs {
            Some(subs) => Decision::reject(format!("hardcoded subs: {subs}")),
            None => Decision::accept(0, "no hardcoded subs"),
        })
    }
}

/// Prefers a PROPER or REPACK: `per_revision` for each revision past the first.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RevisionBonus {
    #[serde(default = "default_per_revision")]
    per_revision: i32,
}

fn default_per_revision() -> i32 {
    10
}

impl Rule for RevisionBonus {
    fn decide(&self, candidate: &Candidate<'_>) -> Result<Decision, OperationError> {
        let version = candidate.parsed.revision.version;
        if version <= 1 {
            return Ok(Decision::accept(0, "first release"));
        }
        let score = self.per_revision.saturating_mul(i32::from(version - 1));
        Ok(Decision::accept(
            score,
            format!("revision {version} scores {score}"),
        ))
    }
}
