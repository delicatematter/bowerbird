use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_config::KindReceiver;
use bowerbird_core::id::{IndexerId, ProfileId, TitleId};
use bowerbird_core::plugin::{Candidate, Parser, Verdict};
use bowerbird_core::{
    CallContext, DownloadLink, ErrorKind, ExternalIds, Kind, Operation, OperationError,
    ParsedRelease, Profile, Registry, RegistryError, Release, Title,
};
use bowerbird_parser::FilmParser;
use bowerbird_script::ScriptHost;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::builtin_profiles::builtin_profiles;
use crate::rule_chain::{ChainDecision, RuleChain};

pub fn register(
    registry: &mut Registry,
    scripts: &Arc<ScriptHost>,
    profiles: KindReceiver<Profile>,
) -> Result<(), RegistryError> {
    registry.register(ReleaseExplain {
        scripts: Arc::clone(scripts),
        profiles,
        builtin: builtin_profiles(),
    })?;
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReleaseExplainInput {
    /// A Profile in Config, or a built-in one: `4k-preferred`, `1080p`, `any`.
    pub profile: ProfileId,
    /// The film the releases are wanted for.
    pub title: String,
    #[serde(default)]
    pub year: Option<u16>,
    pub releases: Vec<ReleaseInput>,
}

/// What an Indexer would report; size and seeders are optional so a bare name can be tried.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReleaseInput {
    pub name: String,
    #[serde(default)]
    pub bytes: Option<u64>,
    #[serde(default)]
    pub seeders: Option<u32>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ReleaseExplainOutput {
    pub profile: ProfileId,
    /// Best first: accepted by score, then rejected by score.
    pub releases: Vec<ExplainedRelease>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ExplainedRelease {
    /// 1-based.
    pub rank: usize,
    pub name: String,
    /// Why it won, or why it lost.
    pub why: String,
    #[serde(flatten)]
    pub decision: ChainDecision,
    pub parsed: ParsedRelease,
}

pub struct ReleaseExplain {
    scripts: Arc<ScriptHost>,
    profiles: KindReceiver<Profile>,
    builtin: BTreeMap<ProfileId, Profile>,
}

impl ReleaseExplain {
    fn profile(&self, id: &ProfileId) -> Result<Profile, OperationError> {
        if let Some(profile) = self.profiles.borrow().get(id) {
            return Ok(profile.clone());
        }
        if let Some(profile) = self.builtin.get(id) {
            return Ok(profile.clone());
        }
        let mut known: Vec<String> = self
            .profiles
            .borrow()
            .keys()
            .map(|id| id.to_string())
            .collect();
        known.extend(self.builtin.keys().map(|id| id.to_string()));
        known.sort();
        known.dedup();
        Err(
            OperationError::new(ErrorKind::NotFound, format!("no Profile named {id}"))
                .with_hint(format!("known: {}", known.join(", "))),
        )
    }
}

impl Operation for ReleaseExplain {
    const NAME: &'static str = "release_explain";
    const DESCRIPTION: &'static str = "Rank release names for a film against a Profile, with \
        every Rule's verdict, score and reason, and why each release lost.";
    const READ_ONLY: bool = true;
    type Input = ReleaseExplainInput;
    type Output = ReleaseExplainOutput;

    async fn call(
        &self,
        _: CallContext,
        input: ReleaseExplainInput,
    ) -> Result<ReleaseExplainOutput, OperationError> {
        let profile = self.profile(&input.profile)?;
        let chain = RuleChain::new(&profile, &self.scripts).map_err(|errors| {
            let errors: Vec<String> = errors
                .iter()
                .map(|e| format!("{}: {}", e.field, e.message))
                .collect();
            OperationError::new(
                ErrorKind::InvalidInput,
                format!(
                    "Profile {} is invalid: {}",
                    input.profile,
                    errors.join("; ")
                ),
            )
        })?;
        // Script Rules are CPU-bound up to their wall-time limit.
        tokio::task::spawn_blocking(move || {
            let releases = explain(&chain, &profile, &input)?;
            Ok(ReleaseExplainOutput {
                profile: input.profile,
                releases,
            })
        })
        .await
        .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))?
    }
}

fn explain(
    chain: &RuleChain,
    profile: &Profile,
    input: &ReleaseExplainInput,
) -> Result<Vec<ExplainedRelease>, OperationError> {
    // Not stored: the Title exists only for this explanation.
    let title = Title {
        id: TitleId::new(0),
        kind: Kind::Film,
        name: input.title.clone(),
        year: input.year,
        ids: ExternalIds::default(),
    };
    let mut explained = Vec::with_capacity(input.releases.len());
    for given in &input.releases {
        let release = Release {
            indexer_id: IndexerId::new("explain"),
            name: given.name.clone(),
            link: DownloadLink::new(""),
            bytes: given.bytes,
            seeders: given.seeders,
            peers: None,
            published_at: None,
            categories: Vec::new(),
            ids: ExternalIds::default(),
            info_url: None,
        };
        let parsed = FilmParser.parse(&release.name);
        let decision = chain.decide(&Candidate {
            release: &release,
            parsed: &parsed,
            title: &title,
            profile,
        })?;
        explained.push(ExplainedRelease {
            rank: 0,
            name: release.name,
            why: String::new(),
            decision,
            parsed,
        });
    }
    rank(&mut explained);
    Ok(explained)
}

/// Accepted before rejected, then by score; ties keep the order given.
fn rank(releases: &mut [ExplainedRelease]) {
    releases.sort_by_key(|r| {
        (
            r.decision.verdict == Verdict::Reject,
            std::cmp::Reverse(r.decision.score),
        )
    });
    let best = releases
        .first()
        .filter(|r| r.decision.verdict == Verdict::Accept)
        .map(|r| r.decision.score);
    for (index, release) in releases.iter_mut().enumerate() {
        release.rank = index + 1;
        let score = release.decision.score;
        release.why = match (release.decision.verdict, best) {
            (Verdict::Reject, _) => {
                let reasons: Vec<String> = release
                    .decision
                    .rejections()
                    .map(|r| format!("{}: {}", r.rule, r.decision.reason))
                    .collect();
                format!("rejected by {}", reasons.join("; "))
            }
            (Verdict::Accept, _) if index == 0 => format!("best, scores {score}"),
            (Verdict::Accept, Some(best)) => {
                format!(
                    "scores {score}, {} below the best",
                    best.saturating_sub(score)
                )
            }
            (Verdict::Accept, None) => format!("scores {score}"),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(profile: &str, title: &str, year: u16, names: &[&str]) -> Vec<ExplainedRelease> {
        let profile = builtin_profiles().remove(&ProfileId::new(profile)).unwrap();
        let scripts = Arc::new(ScriptHost::new(Default::default()));
        let chain = RuleChain::new(&profile, &scripts).unwrap();
        let input = ReleaseExplainInput {
            profile: ProfileId::new("test"),
            title: title.to_owned(),
            year: Some(year),
            releases: names
                .iter()
                .map(|name| ReleaseInput {
                    name: (*name).to_owned(),
                    bytes: Some(20 * 1024 * 1024 * 1024),
                    seeders: Some(50),
                })
                .collect(),
        };
        explain(&chain, &profile, &input).unwrap()
    }

    #[test]
    fn ranks_4k_first_and_says_why_each_lost() {
        let ranked = run(
            "4k-preferred",
            "Alien",
            1979,
            &[
                "Alien.1979.1080p.BluRay.x264-GRP",
                "Alien.1979.720p.WEB-DL.x264-GRP",
                "Alien.1979.2160p.UHD.BluRay.x265-GRP",
                "Aliens.1986.2160p.UHD.BluRay.x265-GRP",
            ],
        );
        let names: Vec<&str> = ranked.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Alien.1979.2160p.UHD.BluRay.x265-GRP",
                "Alien.1979.1080p.BluRay.x264-GRP",
                "Aliens.1986.2160p.UHD.BluRay.x265-GRP",
                "Alien.1979.720p.WEB-DL.x264-GRP",
            ],
            "{ranked:#?}"
        );
        assert_eq!(ranked[0].why, "best, scores 140");
        assert_eq!(ranked[1].why, "scores 85, 55 below the best");
        assert!(
            ranked[2].why.starts_with("rejected by title_match"),
            "{}",
            ranked[2].why
        );
        assert!(
            ranked[3].why.contains("resolution 720p not allowed"),
            "{}",
            ranked[3].why
        );
    }

    #[test]
    fn every_rule_gives_a_verdict_in_profile_order() {
        let ranked = run(
            "1080p",
            "Alien",
            1979,
            &["Alien.1979.2160p.GERMAN.HC.WEB-DL.x265-GRP"],
        );
        let rules: Vec<&str> = ranked[0]
            .decision
            .rules
            .iter()
            .map(|r| r.rule.as_str())
            .collect();
        assert_eq!(
            rules,
            [
                "title_match",
                "resolution",
                "source",
                "codec",
                "size",
                "min_seeders",
                "reject_dub_only",
                "reject_hardcoded_subs",
                "revision",
            ],
            "the chain runs past the first reject"
        );
        let rejected: Vec<&str> = ranked[0]
            .decision
            .rejections()
            .map(|r| r.rule.as_str())
            .collect();
        assert_eq!(
            rejected,
            ["resolution", "reject_dub_only", "reject_hardcoded_subs"],
            "{:#?}",
            ranked[0].decision
        );
    }

    #[test]
    fn a_proper_outranks_the_first_release() {
        let ranked = run(
            "1080p",
            "Alien",
            1979,
            &[
                "Alien.1979.1080p.BluRay.x264-GRP",
                "Alien.1979.PROPER.1080p.BluRay.x264-GRP",
            ],
        );
        assert_eq!(
            ranked[0].name, "Alien.1979.PROPER.1080p.BluRay.x264-GRP",
            "{ranked:#?}"
        );
        assert_eq!(ranked[1].why, "scores 140, 10 below the best");
    }

    #[test]
    fn ties_keep_the_order_given() {
        let names = [
            "Alien.1979.1080p.BluRay.x264-AAA",
            "Alien.1979.1080p.BluRay.x264-BBB",
        ];
        let ranked = run("1080p", "Alien", 1979, &names);
        assert_eq!(ranked[0].name, names[0], "stable sort");
        assert_eq!(ranked[1].name, names[1], "stable sort");
    }
}
