//! The Decide stage: parse each Release, run the Profile's rule chain, pick the best. With
//! a media file on disk, only an upgrade over it is accepted.

use bowerbird_core::plugin::{Candidate, Parser, Verdict};
use bowerbird_core::{Profile, Release, Title};
use bowerbird_rules::{ChainDecision, OnDisk, RuleChain};

use crate::job::StepOutcome;

/// One Release after the rule chain.
#[derive(Debug, Clone)]
pub(crate) struct Judged {
    pub release: Release,
    /// `accepted`, `rejected`, or `failed` when a Rule errored.
    pub outcome: StepOutcome,
    pub reason: String,
    /// `None` when a Rule failed.
    pub decision: Option<ChainDecision>,
}

impl Judged {
    pub fn score(&self) -> i32 {
        self.decision.as_ref().map_or(0, |d| d.score)
    }
}

/// Judges every Release and returns the index of the winner: the highest score among the
/// accepted, the first found on a tie.
pub(crate) fn decide(
    parser: &dyn Parser,
    profile: &Profile,
    chain: &RuleChain,
    title: &Title,
    on_disk: Option<&OnDisk>,
    releases: Vec<Release>,
) -> (Vec<Judged>, Option<usize>) {
    let mut judged = Vec::with_capacity(releases.len());
    for release in releases {
        judged.push(judge(parser, profile, chain, title, on_disk, release));
    }
    let mut best: Option<usize> = None;
    for (index, candidate) in judged.iter().enumerate() {
        if candidate.outcome != StepOutcome::Accepted {
            continue;
        }
        if best.is_none_or(|best| candidate.score() > judged[best].score()) {
            best = Some(index);
        }
    }
    (judged, best)
}

fn judge(
    parser: &dyn Parser,
    profile: &Profile,
    chain: &RuleChain,
    title: &Title,
    on_disk: Option<&OnDisk>,
    release: Release,
) -> Judged {
    let parsed = parser.parse(&release.name);
    let candidate = Candidate {
        release: &release,
        parsed: &parsed,
        title,
        profile,
    };
    let upgrade = on_disk.map(|on_disk| bowerbird_rules::upgrade(profile, on_disk, &parsed));
    let (outcome, reason, decision) = match chain.decide(&candidate) {
        Ok(decision) if decision.verdict == Verdict::Accept => match upgrade {
            Some(upgrade) if let Some(refusal) = upgrade.refusal() => {
                (StepOutcome::Rejected, refusal, Some(decision))
            }
            Some(upgrade) => (
                StepOutcome::Accepted,
                format!("score {}, upgrade: {}", decision.score, upgrade.reason),
                Some(decision),
            ),
            None => (
                StepOutcome::Accepted,
                format!("score {}", decision.score),
                Some(decision),
            ),
        },
        Ok(decision) => {
            let reasons: Vec<String> = decision
                .rejections()
                .map(|r| format!("{}: {}", r.rule, r.decision.reason))
                .collect();
            (StepOutcome::Rejected, reasons.join("; "), Some(decision))
        }
        Err(error) => (StepOutcome::Failed, format!("a Rule failed: {error}"), None),
    };
    Judged {
        release,
        outcome,
        reason,
        decision,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bowerbird_core::id::{IndexerId, TitleId};
    use bowerbird_core::{DownloadLink, ExternalIds, Kind};
    use bowerbird_parser::FilmParser;
    use bowerbird_script::ScriptHost;
    use serde_json::json;

    use super::*;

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

    fn run(rules: serde_json::Value, names: &[&str]) -> (Vec<Judged>, Option<usize>) {
        let profile: Profile = serde_json::from_value(json!({ "rules": rules })).unwrap();
        let scripts = Arc::new(ScriptHost::new(Default::default()));
        let chain = RuleChain::new(&profile, &scripts).unwrap();
        let releases = names.iter().map(|name| release(name)).collect();
        decide(&FilmParser, &profile, &chain, &title(), None, releases)
    }

    #[test]
    fn highest_accepted_score_wins_and_ties_keep_the_first() {
        let rules = json!([
            { "rule": "title_match" },
            { "rule": "resolution", "arguments": { "scores": { "1080p": 100, "720p": 50 } } },
        ]);
        let (judged, best) = run(
            rules,
            &[
                "Dune.2021.720p.WEB-DL-A",
                "Dune.2021.1080p.WEB-DL-B",
                "Dune.2021.1080p.BluRay-C",
                "Dune.2021.2160p.WEB-DL-D",
                "Arrival.2016.1080p.WEB-DL-E",
            ],
        );
        assert_eq!(best, Some(1), "{judged:?}");
        assert_eq!(judged[3].outcome, StepOutcome::Rejected);
        assert!(
            judged[3].reason.starts_with("resolution: "),
            "{}",
            judged[3].reason
        );
        assert_eq!(judged[4].outcome, StepOutcome::Rejected);
        assert_eq!(
            judged[4].decision.as_ref().map(|d| d.rules.len()),
            Some(2),
            "every Rule runs after a reject"
        );
    }

    #[test]
    fn a_failing_rule_drops_the_release_with_its_error() {
        let rules = json!([{ "rule": "script", "arguments": {
            "source": "fn decide(c) { throw \"script threw\" }"
        } }]);
        let (judged, best) = run(rules, &["Dune.2021.1080p"]);
        assert_eq!(best, None);
        assert_eq!(judged[0].outcome, StepOutcome::Failed);
        assert!(
            judged[0].reason.contains("script threw"),
            "{}",
            judged[0].reason
        );
    }
}
