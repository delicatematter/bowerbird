//! The Decide stage: parse each Release, run the rule chain, pick the best.

use bowerbird_core::plugin::{Candidate, Parser, Verdict};
use bowerbird_core::{Release, Title};
use serde::Serialize;

use crate::job::StepOutcome;
use crate::plugins::RuleChain;

/// One Release after the rule chain.
#[derive(Debug, Clone)]
pub(crate) struct Judged {
    pub release: Release,
    /// `accepted`, `rejected`, or `failed` when a Rule errored.
    pub outcome: StepOutcome,
    pub score: i32,
    pub reason: String,
    /// Every Rule that ran, in order.
    pub decisions: Vec<RuleDecision>,
}

/// The stored form of a core `Decision`, with the Rule that made it.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct RuleDecision {
    pub rule: String,
    pub verdict: Option<Verdict>,
    pub score: i32,
    pub reason: String,
}

/// Judges every Release and returns the index of the winner: the highest score among the
/// accepted, the first found on a tie. The chain stops at the first reject or error,
/// since nothing after it can change the outcome.
pub(crate) fn decide(
    parser: &dyn Parser,
    chain: &RuleChain,
    title: &Title,
    releases: Vec<Release>,
) -> (Vec<Judged>, Option<usize>) {
    let mut judged = Vec::with_capacity(releases.len());
    for release in releases {
        judged.push(judge(parser, chain, title, release));
    }
    let mut best: Option<usize> = None;
    for (index, candidate) in judged.iter().enumerate() {
        if candidate.outcome != StepOutcome::Accepted {
            continue;
        }
        if best.is_none_or(|best| candidate.score > judged[best].score) {
            best = Some(index);
        }
    }
    (judged, best)
}

fn judge(parser: &dyn Parser, chain: &RuleChain, title: &Title, release: Release) -> Judged {
    let parsed = parser.parse(&release.name);
    let candidate = Candidate {
        release: &release,
        parsed: &parsed,
        title,
        profile: &chain.profile,
    };
    let mut decisions = Vec::new();
    let mut score = 0i32;
    let mut stopped = None;
    for rule in &chain.rules {
        match rule.plugin.decide(&candidate) {
            Ok(decision) => {
                score = score.saturating_add(decision.score);
                let verdict = decision.verdict;
                decisions.push(RuleDecision {
                    rule: rule.name.clone(),
                    verdict: Some(verdict),
                    score: decision.score,
                    reason: decision.reason.clone(),
                });
                if verdict == Verdict::Reject {
                    stopped = Some((
                        StepOutcome::Rejected,
                        format!("{}: {}", rule.name, decision.reason),
                    ));
                    break;
                }
            }
            Err(error) => {
                decisions.push(RuleDecision {
                    rule: rule.name.clone(),
                    verdict: None,
                    score: 0,
                    reason: error.to_string(),
                });
                stopped = Some((
                    StepOutcome::Failed,
                    format!("{} failed: {error}", rule.name),
                ));
                break;
            }
        }
    }
    let (outcome, reason) =
        stopped.unwrap_or_else(|| (StepOutcome::Accepted, format!("score {score}")));
    Judged {
        release,
        outcome,
        score,
        reason,
        decisions,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bowerbird_core::fake::{FakeParser, FakeRule};
    use bowerbird_core::id::{IndexerId, TitleId};
    use bowerbird_core::plugin::{Decision, Rule};
    use bowerbird_core::{DownloadLink, ErrorKind, ExternalIds, Kind, OperationError, Profile};

    use super::*;
    use crate::plugins::Named;

    fn release(name: &str) -> Release {
        Release {
            indexer_id: IndexerId::new("fake"),
            name: name.into(),
            link: DownloadLink::new("magnet:?"),
            bytes: None,
            seeders: None,
            peers: None,
            published_at: None,
            categories: Vec::new(),
            ids: ExternalIds::default(),
            info_url: None,
        }
    }

    fn title() -> Title {
        Title {
            id: TitleId::new(1),
            kind: Kind::Film,
            name: "Dune".into(),
            year: Some(2021),
            ids: ExternalIds::default(),
        }
    }

    fn chain(rules: Vec<(&str, Arc<dyn Rule>)>) -> RuleChain {
        RuleChain {
            profile: Profile { rules: Vec::new() },
            rules: rules
                .into_iter()
                .map(|(name, plugin)| Named {
                    name: name.into(),
                    plugin,
                })
                .collect(),
        }
    }

    /// Scores by the number in the name, rejects names with "CAM".
    fn by_name() -> Arc<dyn Rule> {
        Arc::new(FakeRule::new(|candidate| {
            let name = &candidate.release.name;
            if name.contains("CAM") {
                return Decision::reject("cam");
            }
            let score = name
                .chars()
                .filter(char::is_ascii_digit)
                .collect::<String>()
                .parse()
                .unwrap_or(0);
            Decision::accept(score, "by name")
        }))
    }

    struct Failing;

    impl Rule for Failing {
        fn decide(&self, _: &Candidate<'_>) -> Result<Decision, OperationError> {
            Err(OperationError::new(ErrorKind::Internal, "script threw"))
        }
    }

    #[test]
    fn highest_accepted_score_wins_and_ties_keep_the_first() {
        let releases = vec![
            release("a 1"),
            release("b 3"),
            release("c 3"),
            release("d 9 CAM"),
        ];
        let chain = chain(vec![("by name", by_name())]);
        let (judged, best) = decide(&FakeParser::default(), &chain, &title(), releases);
        assert_eq!(best, Some(1), "{judged:?}");
        assert_eq!(judged[3].outcome, StepOutcome::Rejected);
        assert_eq!(judged[3].reason, "by name: cam");
    }

    #[test]
    fn scores_add_up_and_a_reject_stops_the_chain() {
        let chain = chain(vec![
            ("plus two", Arc::new(FakeRule::accept_all(2))),
            ("by name", by_name()),
            ("never reached", Arc::new(Failing)),
        ]);
        let (judged, _) = decide(
            &FakeParser::default(),
            &chain,
            &title(),
            vec![release("x CAM")],
        );
        assert_eq!(judged[0].outcome, StepOutcome::Rejected);
        assert_eq!(judged[0].decisions.len(), 2, "{:?}", judged[0].decisions);

        let chain = chain_without_failing();
        let (judged, best) = decide(
            &FakeParser::default(),
            &chain,
            &title(),
            vec![release("x 5")],
        );
        assert_eq!(best, Some(0));
        assert_eq!(judged[0].score, 7);
    }

    fn chain_without_failing() -> RuleChain {
        chain(vec![
            ("plus two", Arc::new(FakeRule::accept_all(2))),
            ("by name", by_name()),
        ])
    }

    #[test]
    fn a_failing_rule_drops_the_release_with_its_error() {
        let chain = chain(vec![("script", Arc::new(Failing))]);
        let (judged, best) = decide(&FakeParser::default(), &chain, &title(), vec![release("x")]);
        assert_eq!(best, None);
        assert_eq!(judged[0].outcome, StepOutcome::Failed);
        assert!(
            judged[0].reason.contains("script threw"),
            "{}",
            judged[0].reason
        );
    }

    #[test]
    fn an_empty_chain_accepts_everything() {
        let (_, best) = decide(
            &FakeParser::default(),
            &chain(Vec::new()),
            &title(),
            vec![release("x")],
        );
        assert_eq!(best, Some(0));
    }
}
