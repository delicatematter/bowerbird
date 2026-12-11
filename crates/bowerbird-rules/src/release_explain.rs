use bowerbird_core::id::{IndexerId, ProfileId, ReleaseId, TitleId};
use bowerbird_core::plugin::{Candidate, Verdict};
use bowerbird_core::{
    CallContext, DownloadLink, ErrorKind, ExternalIds, Kind, Operation, OperationError,
    ParsedRelease, Profile, Release, Title,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::profiles::Profiles;
use crate::rule_chain::{ChainDecision, RuleChain};
use crate::upgrade::{self, OnDisk, Upgrade};

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReleaseExplainInput {
    /// A Profile in Config, or a built-in one: `4k-preferred`, `1080p`, `any`.
    pub profile: ProfileId,
    /// The film or show the releases are wanted for.
    pub title: String,
    #[serde(default)]
    pub year: Option<u16>,
    /// How to read the names; `film` when absent.
    #[serde(default)]
    pub kind: Option<Kind>,
    pub releases: Vec<ReleaseInput>,
    /// The name of the file already in the Library, e.g. `Alien (1979) [WEBDL-720p].mkv`.
    /// Given, each Release says whether it is an upgrade over it.
    #[serde(default)]
    pub on_disk_name: Option<String>,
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
    /// How many episodes it holds, which the size rule divides by. Absent: the episodes
    /// the name lists, or 1, so give it for a season pack.
    #[serde(default)]
    pub part_count: Option<u32>,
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
    /// Only with `on_disk_name`. A Release that is not an upgrade ranks with the rejected, as
    /// Decide would refuse it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upgrade: Option<Upgrade>,
    pub parsed: ParsedRelease,
}

pub struct ReleaseExplain {
    profiles: Profiles,
}

impl ReleaseExplain {
    pub(crate) fn new(profiles: Profiles) -> Self {
        Self { profiles }
    }
}

impl Operation for ReleaseExplain {
    const NAME: &'static str = "release_explain";
    const DESCRIPTION: &'static str = "Rank release names for a film or show against a Profile, with \
        every Rule's verdict, score and reason, and why each release lost. Given the name of \
        the file on disk, also whether each release is an upgrade over it.";
    const READ_ONLY: bool = true;
    type Input = ReleaseExplainInput;
    type Output = ReleaseExplainOutput;

    async fn call(
        &self,
        _: CallContext,
        input: ReleaseExplainInput,
    ) -> Result<ReleaseExplainOutput, OperationError> {
        let (profile, chain) = self.profiles.rule_chain(&input.profile)?;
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
    let kind = input.kind.unwrap_or(Kind::Film);
    let parser = bowerbird_parser::for_kind(kind);
    // Not stored: the Title exists only for this explanation.
    let title = Title {
        id: TitleId::generate(),
        kind,
        name: input.title.clone(),
        year: input.year,
        ids: ExternalIds::default(),
        poster: None,
        aliases: Vec::new(),
        profile_id: None,
        follow: false,
        removed: false,
        tags: Vec::new(),
    };
    let on_disk = input.on_disk_name.as_deref().map(|name| {
        let parsed = parser.parse(name);
        OnDisk {
            quality: parsed.quality,
            revision: parsed.revision,
        }
    });
    let mut explained = Vec::with_capacity(input.releases.len());
    for given in &input.releases {
        let release = Release {
            id: ReleaseId::of(&IndexerId::new("explain"), &given.name),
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
        let parsed = parser.parse(&release.name);
        // Decide counts the Parts it holds; explain has no stored Parts, so it trusts the name.
        let named = parsed.numbers.len().max(parsed.absolute_numbers.len());
        let part_count = given
            .part_count
            .unwrap_or_else(|| u32::try_from(named).unwrap_or(u32::MAX))
            .max(1);
        let decision = chain.decide(&Candidate {
            release: &release,
            parsed: &parsed,
            title: &title,
            profile,
            part_count,
        })?;
        let upgrade = on_disk
            .as_ref()
            .map(|on_disk| upgrade::upgrade(profile, on_disk, &parsed));
        explained.push(ExplainedRelease {
            rank: 0,
            name: release.name,
            why: String::new(),
            decision,
            upgrade,
            parsed,
        });
    }
    rank(&mut explained);
    Ok(explained)
}

impl ExplainedRelease {
    fn takeable(&self) -> bool {
        self.decision.verdict == Verdict::Accept
            && self.upgrade.as_ref().is_none_or(|u| u.is_upgrade)
    }

    fn refusal(&self) -> Option<String> {
        self.upgrade.as_ref().and_then(Upgrade::refusal)
    }
}

/// Takeable before the rest, then by score; ties keep the order given.
fn rank(releases: &mut [ExplainedRelease]) {
    releases.sort_by_key(|r| (!r.takeable(), std::cmp::Reverse(r.decision.score)));
    let best = releases
        .first()
        .filter(|r| r.takeable())
        .map(|r| r.decision.score);
    for (index, release) in releases.iter_mut().enumerate() {
        release.rank = index + 1;
        let score = release.decision.score;
        let refusal = release.refusal();
        release.why = match (release.decision.verdict, best) {
            (Verdict::Accept, _) if let Some(refusal) = refusal => refusal,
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
    use std::sync::Arc;

    use bowerbird_script::ScriptHost;

    use super::*;
    use crate::builtin_profiles::builtin_profiles;

    fn run(profile: &str, title: &str, year: u16, names: &[&str]) -> Vec<ExplainedRelease> {
        run_over(profile, title, year, names, None)
    }

    fn run_over(
        profile: &str,
        title: &str,
        year: u16,
        names: &[&str],
        on_disk: Option<&str>,
    ) -> Vec<ExplainedRelease> {
        let profile = builtin_profiles().remove(&ProfileId::new(profile)).unwrap();
        let scripts = Arc::new(ScriptHost::new(Default::default()));
        let chain = RuleChain::new(&profile, &scripts).unwrap();
        let input = ReleaseExplainInput {
            profile: ProfileId::new("test"),
            title: title.to_owned(),
            year: Some(year),
            kind: None,
            releases: names
                .iter()
                .map(|name| ReleaseInput {
                    name: (*name).to_owned(),
                    bytes: Some(20 * 1024 * 1024 * 1024),
                    seeders: Some(50),
                    part_count: None,
                })
                .collect(),
            on_disk_name: on_disk.map(str::to_owned),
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
                "quality",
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
            [
                "quality",
                "resolution",
                "reject_dub_only",
                "reject_hardcoded_subs"
            ],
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
    fn says_whether_each_release_is_an_upgrade_over_the_file_on_disk() {
        let ranked = run_over(
            "1080p",
            "Alien",
            1979,
            &[
                "Alien.1979.1080p.BluRay.x264-GRP",
                "Alien.1979.1080p.WEBRip.x264-GRP",
                "Alien.1979.720p.BluRay.x264-GRP",
            ],
            Some("Alien (1979) [WEBDL-1080p].mkv"),
        );
        let upgrades: Vec<(&str, bool)> = ranked
            .iter()
            .map(|r| (r.name.as_str(), r.upgrade.as_ref().unwrap().is_upgrade))
            .collect();
        assert_eq!(
            upgrades,
            [
                ("Alien.1979.1080p.BluRay.x264-GRP", true),
                ("Alien.1979.1080p.WEBRip.x264-GRP", false),
                ("Alien.1979.720p.BluRay.x264-GRP", false),
            ],
            "{ranked:#?}"
        );
        assert_eq!(
            ranked[1].why,
            "not an upgrade: web_rip 1080p is not better than web_dl 1080p on disk"
        );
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
