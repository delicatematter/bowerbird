use std::sync::Arc;

use bowerbird_core::plugin::{Candidate, Decision, Rule, Verdict};
use bowerbird_core::{OperationError, Profile, ValidationError};
use bowerbird_script::ScriptHost;
use schemars::JsonSchema;
use serde::Serialize;

use crate::builtin;
use crate::quality_bounds::QualityBounds;
use crate::script_rule::ScriptRule;

/// A Profile's Rules, built once from its entries and run in the Profile's order.
pub struct RuleChain {
    links: Vec<Link>,
}

struct Link {
    name: String,
    rule: Box<dyn Rule>,
}

/// What the whole chain says about one Release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ChainDecision {
    pub verdict: Verdict,
    /// The sum of every Rule's score, rejecting ones included.
    pub score: i32,
    /// One per Rule, in chain order.
    pub rules: Vec<RuleDecision>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct RuleDecision {
    pub rule: String,
    #[serde(flatten)]
    pub decision: Decision,
}

impl ChainDecision {
    pub fn rejections(&self) -> impl Iterator<Item = &RuleDecision> {
        self.rules
            .iter()
            .filter(|rule| rule.decision.verdict == Verdict::Reject)
    }
}

/// For `Config::kind_validated`, so a bad Rule is refused at plan time rather than at the
/// first decision.
pub fn validate_profile(
    scripts: &Arc<ScriptHost>,
) -> impl Fn(&Profile) -> Vec<ValidationError> + Send + Sync + 'static {
    let scripts = Arc::clone(scripts);
    move |profile| RuleChain::new(profile, &scripts).err().unwrap_or_default()
}

impl RuleChain {
    /// Every entry is checked, so one pass reports all of a Profile's mistakes. Quality
    /// bounds run first, as the Rule `quality`.
    pub fn new(profile: &Profile, scripts: &Arc<ScriptHost>) -> Result<Self, Vec<ValidationError>> {
        let mut links = Vec::with_capacity(profile.rules.len() + 1);
        if profile.minimum.is_some() || profile.maximum.is_some() {
            links.push(Link {
                name: QualityBounds::NAME.to_owned(),
                rule: Box::new(QualityBounds),
            });
        }
        let mut errors = Vec::new();
        for (index, entry) in profile.rules.iter().enumerate() {
            let built = if entry.rule == ScriptRule::NAME {
                ScriptRule::new(&entry.arguments, scripts)
                    .map(|rule| Box::new(rule) as Box<dyn Rule>)
            } else {
                builtin::build(&entry.rule, &entry.arguments)
            };
            match built {
                Ok(rule) => links.push(Link {
                    name: entry.rule.clone(),
                    rule,
                }),
                Err(message) => errors.push(ValidationError::new(
                    format!("rules.{index}"),
                    format!("{}: {message}", entry.rule),
                )),
            }
        }
        if errors.is_empty() {
            Ok(Self { links })
        } else {
            Err(errors)
        }
    }

    /// Runs every Rule even after a reject, so an explanation shows every verdict. A Rule
    /// that fails (a Script that throws) fails the whole decision.
    pub fn decide(&self, candidate: &Candidate<'_>) -> Result<ChainDecision, OperationError> {
        let mut rules = Vec::with_capacity(self.links.len());
        for link in &self.links {
            rules.push(RuleDecision {
                rule: link.name.clone(),
                decision: link.rule.decide(candidate)?,
            });
        }
        let verdict = if rules.iter().any(|r| r.decision.verdict == Verdict::Reject) {
            Verdict::Reject
        } else {
            Verdict::Accept
        };
        let score = rules
            .iter()
            .fold(0i32, |sum, r| sum.saturating_add(r.decision.score));
        Ok(ChainDecision {
            verdict,
            score,
            rules,
        })
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::{IndexerId, ReleaseId, TitleId};
    use bowerbird_core::plugin::Parser;
    use bowerbird_core::{ConfigKind, DownloadLink, ExternalIds, Kind, Release, Title};
    use bowerbird_parser::FilmParser;
    use serde_json::json;

    use super::*;
    use crate::builtin_profiles;

    fn host() -> Arc<ScriptHost> {
        Arc::new(ScriptHost::new(Default::default()))
    }

    fn profile(rules: serde_json::Value) -> Profile {
        serde_json::from_value(json!({ "rules": rules })).unwrap()
    }

    fn decide(profile: &Profile, name: &str) -> Result<ChainDecision, OperationError> {
        let chain = RuleChain::new(profile, &host()).unwrap();
        let release = Release {
            id: ReleaseId::of(&IndexerId::new("test"), name),
            indexer_id: IndexerId::new("test"),
            name: name.to_owned(),
            link: DownloadLink::new(""),
            bytes: None,
            seeders: None,
            peers: None,
            published_at: None,
            categories: Vec::new(),
            ids: ExternalIds::default(),
            info_url: None,
        };
        let title = Title {
            id: TitleId::generate(),
            kind: Kind::Film,
            name: "Alien".to_owned(),
            year: Some(1979),
            ids: ExternalIds::default(),
            poster: None,
            aliases: Vec::new(),
            profile_id: None,
            follow: false,
            removed: false,
            tags: Vec::new(),
        };
        let parsed = FilmParser.parse(name);
        chain.decide(&Candidate {
            release: &release,
            parsed: &parsed,
            title: &title,
            profile,
            part_count: 1,
        })
    }

    #[test]
    fn builtin_profiles_build() {
        let profiles = builtin_profiles();
        assert_eq!(profiles.len(), 3, "4k-preferred, 1080p, any");
        for (id, profile) in &profiles {
            assert!(RuleChain::new(profile, &host()).is_ok(), "{id}");
            assert_eq!(profile.validate(), [], "{id}");
        }
    }

    #[test]
    fn reports_every_bad_entry_by_index() {
        let profile = profile(json!([
            { "rule": "title_match" },
            { "rule": "resolution", "arguments": { "scores": { "999p": 1 } } },
            { "rule": "nope" },
            { "rule": "size", "arguments": { "film": { "min_gib": 5, "max_gib": 1 } } },
        ]));
        let Err(errors) = RuleChain::new(&profile, &host()) else {
            panic!("the profile is invalid");
        };
        let fields: Vec<&str> = errors.iter().map(|e| e.field.as_str()).collect();
        assert_eq!(fields, ["rules.1", "rules.2", "rules.3"], "{errors:#?}");
    }

    #[test]
    fn scores_add_up_and_one_reject_rejects() {
        let profile = profile(json!([
            { "rule": "resolution", "arguments": { "scores": { "1080p": 100 } } },
            { "rule": "revision", "arguments": { "per_revision": 7 } },
            { "rule": "reject_hardcoded_subs" },
        ]));
        let accepted = decide(&profile, "Alien.1979.REPACK.1080p.BluRay.x264-GRP").unwrap();
        assert_eq!(accepted.verdict, Verdict::Accept, "{accepted:#?}");
        assert_eq!(accepted.score, 107, "{accepted:#?}");

        let rejected = decide(&profile, "Alien.1979.REPACK.1080p.HC.WEBRip.x264-GRP").unwrap();
        assert_eq!(rejected.verdict, Verdict::Reject, "{rejected:#?}");
        assert_eq!(
            rejected.score, 107,
            "a reject scores 0 and the rest still count"
        );
    }

    #[test]
    fn a_script_decides() {
        let source = r#"
            fn decide(candidate) {
                if candidate.parsed.group == "BAD" {
                    #{ verdict: "reject", score: 0, reason: "group BAD" }
                } else {
                    #{ verdict: "accept", score: 5, reason: `group ${candidate.parsed.group}` }
                }
            }
        "#;
        let profile = profile(json!([{ "rule": "script", "arguments": { "source": source } }]));
        let good = decide(&profile, "Alien.1979.1080p.BluRay.x264-GOOD").unwrap();
        assert_eq!(good.rules[0].decision, Decision::accept(5, "group GOOD"));
        let bad = decide(&profile, "Alien.1979.1080p.BluRay.x264-BAD").unwrap();
        assert_eq!(bad.verdict, Verdict::Reject, "{bad:#?}");
    }

    #[test]
    fn a_script_without_the_entry_function_is_refused() {
        let profile = profile(json!([
            { "rule": "script", "arguments": { "source": "fn other(x) { x }" } },
        ]));
        assert!(
            RuleChain::new(&profile, &host()).is_err(),
            "no decide(candidate)"
        );
    }

    #[test]
    fn a_script_that_throws_fails_the_decision() {
        let profile = profile(json!([
            { "rule": "script", "arguments": { "source": "fn decide(c) { throw \"boom\" }" } },
        ]));
        assert!(
            decide(&profile, "Alien.1979.1080p").is_err(),
            "an error is not a reject"
        );
    }
}
