use bowerbird_core::plugin::{Candidate, Decision, Rule, Verdict};
use bowerbird_core::{Language, OperationError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::builtin::{MinSeeders, RejectDubOnly, RejectHardcodedSubs, TitleMatch};

/// The Rules every Release passes, whatever its Profile.
pub struct RuleChain {
    links: Vec<Link>,
}

struct Link {
    name: &'static str,
    rule: Box<dyn Rule>,
}

/// What the whole chain says about one Release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ChainDecision {
    pub verdict: Verdict,
    /// One per Rule, in chain order.
    pub rules: Vec<RuleDecision>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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

impl Default for RuleChain {
    fn default() -> Self {
        Self::new()
    }
}

impl RuleChain {
    pub fn new() -> Self {
        let link = |name, rule: Box<dyn Rule>| Link { name, rule };
        Self {
            links: vec![
                link("title_match", Box::new(TitleMatch { year_tolerance: 0 })),
                // No seeders never finishes; a slow one is the stall limit's call.
                link("min_seeders", Box::new(MinSeeders { min: 1 })),
                link(
                    "reject_dub_only",
                    Box::new(RejectDubOnly {
                        keep: vec![Language::Original, Language::English],
                    }),
                ),
                link("reject_hardcoded_subs", Box::new(RejectHardcodedSubs)),
            ],
        }
    }

    /// Runs every Rule even after a reject, so an explanation shows every verdict.
    pub fn decide(&self, candidate: &Candidate<'_>) -> Result<ChainDecision, OperationError> {
        let mut rules = Vec::with_capacity(self.links.len());
        for link in &self.links {
            rules.push(RuleDecision {
                rule: link.name.to_owned(),
                decision: link.rule.decide(candidate)?,
            });
        }
        let verdict = if rules.iter().any(|r| r.decision.verdict == Verdict::Reject) {
            Verdict::Reject
        } else {
            Verdict::Accept
        };
        Ok(ChainDecision { verdict, rules })
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::{IndexerId, ReleaseId, TitleId};
    use bowerbird_core::plugin::Parser;
    use bowerbird_core::{DownloadLink, ExternalIds, Kind, Release, Title};
    use bowerbird_parser::FilmParser;

    use super::*;

    fn decide(name: &str) -> ChainDecision {
        let release = Release {
            id: ReleaseId::of(&IndexerId::new("test"), name),
            indexer_id: IndexerId::new("test"),
            name: name.to_owned(),
            link: DownloadLink::marked("", &bowerbird_core::Access::default()),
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
            never_upgrade: false,
            follow: false,
            removed: false,
            needs_pick: false,
            tags: Vec::new(),
            show_type: None,
        };
        let parsed = FilmParser.parse(name);
        RuleChain::new()
            .decide(&Candidate {
                release: &release,
                parsed: &parsed,
                title: &title,
            })
            .unwrap()
    }

    #[test]
    fn one_reject_rejects_and_every_rule_runs() {
        let accepted = decide("Alien.1979.REPACK.1080p.BluRay.x264-GRP");
        assert_eq!(accepted.verdict, Verdict::Accept, "{accepted:#?}");

        let rejected = decide("Alien.1979.REPACK.1080p.HC.WEBRip.x264-GRP");
        assert_eq!(rejected.verdict, Verdict::Reject, "{rejected:#?}");
        assert_eq!(rejected.rules.len(), 4, "every Rule runs after a reject");
    }
}
