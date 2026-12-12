use bowerbird_core::id::{IndexerId, ProfileId, ReleaseId, TitleId};
use bowerbird_core::plugin::{Candidate, Verdict};
use bowerbird_core::{
    CallContext, DownloadLink, ErrorKind, ExternalIds, Kind, Operation, OperationError,
    ParsedRelease, Quality, Release, Title,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::compiled_profile::{CompiledProfile, Upgrade};
use crate::profiles::Profiles;
use crate::rank::{DecidedBy, Rank};
use crate::rule_chain::{ChainDecision, RuleChain};

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReleaseExplainInput {
    /// A Profile in Config, or a built-in one: `4k-preferred`, `4k-bluray`, `1080p`, `any`.
    pub profile: ProfileId,
    /// The film or show the releases are wanted for.
    pub title: String,
    /// The film's year, which a Release name must match.
    #[serde(default)]
    pub year: Option<u16>,
    /// How to read the names; `film` when absent.
    #[serde(default)]
    pub kind: Option<Kind>,
    /// The Releases to judge and rank.
    pub releases: Vec<ReleaseInput>,
    /// The name of the file already in the Library, e.g. `Alien (1979) [WEBDL-720p].mkv`.
    /// Given, each Release says whether it is an upgrade over it.
    #[serde(default)]
    pub on_disk_name: Option<String>,
    /// The size of the file on disk, which a Tier or the Cutoff may judge.
    #[serde(default)]
    pub on_disk_bytes: Option<u64>,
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
    /// How many episodes it holds, which its size is divided by. Absent: the episodes the
    /// name lists, or 1, so give it for a season pack.
    #[serde(default)]
    pub part_count: Option<u32>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ReleaseExplainOutput {
    pub profile: ProfileId,
    /// Best first: the takeable as Decide ranks them, less the Indexer rung (no Indexer here),
    /// then the rest.
    pub releases: Vec<ExplainedRelease>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ExplainedRelease {
    /// 1-based.
    pub rank: usize,
    pub name: String,
    /// Why it won, or why it lost.
    pub why: String,
    /// The first Tier it matches; absent when the Profile refuses it.
    pub tier: Option<String>,
    /// What the Tiers saw, size per Part included.
    pub quality: Quality,
    #[serde(flatten)]
    pub decision: ChainDecision,
    /// Only with `on_disk_name`. A Release that is not an upgrade ranks with the refused, as
    /// Decide would refuse it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upgrade: Option<Upgrade>,
    pub parsed: ParsedRelease,
    #[serde(skip)]
    tier_index: Option<usize>,
    #[serde(skip)]
    ranked: Rank,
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
    const DESCRIPTION: &'static str = "Rank release names for a film or show against a Profile: \
        the Tier each falls in, every Rule's verdict and reason, and why each release lost. \
        Given the name of the file on disk, also whether each release is an upgrade over it.";
    const READ_ONLY: bool = true;
    type Input = ReleaseExplainInput;
    type Output = ReleaseExplainOutput;

    async fn call(
        &self,
        _: CallContext,
        input: ReleaseExplainInput,
    ) -> Result<ReleaseExplainOutput, OperationError> {
        let compiled = self.profiles.compiled(&input.profile)?;
        // Expressions are CPU-bound up to their wall-time limit.
        tokio::task::spawn_blocking(move || {
            let releases = explain(&compiled, &input)?;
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
    profile: &CompiledProfile,
    input: &ReleaseExplainInput,
) -> Result<Vec<ExplainedRelease>, OperationError> {
    let kind = input.kind.unwrap_or(Kind::Film);
    let parser = bowerbird_parser::for_kind(kind);
    let chain = RuleChain::new();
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
        never_upgrade: false,
        follow: false,
        removed: false,
        needs_pick: false,
        tags: Vec::new(),
        show_type: None,
    };
    let on_disk = input
        .on_disk_name
        .as_deref()
        .map(|name| parser.parse(name).quality.with_size(input.on_disk_bytes));
    let mut explained = Vec::with_capacity(input.releases.len());
    for given in &input.releases {
        let release = Release {
            id: ReleaseId::of(&IndexerId::new("explain"), &given.name),
            indexer_id: IndexerId::new("explain"),
            name: given.name.clone(),
            link: DownloadLink::marked("", &bowerbird_core::Access::default()),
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
            .map_or(named, |count| count as usize)
            .max(1) as u64;
        let quality = parsed
            .quality
            .with_size(release.bytes.map(|bytes| bytes / part_count));
        let tier_index = profile.tier(&quality);
        let ranked = Rank {
            parts: part_count as usize,
            tier: tier_index,
            revision: parsed.revision.version,
            seeders: release.seeders,
            indexer_priority: None,
            size: quality.size,
            release_id: release.id.clone(),
        };
        let decision = chain.decide(&Candidate {
            release: &release,
            parsed: &parsed,
            title: &title,
        })?;
        let upgrade = on_disk
            .as_ref()
            .map(|on_disk| profile.upgrade(on_disk, &quality));
        explained.push(ExplainedRelease {
            rank: 0,
            name: release.name,
            why: String::new(),
            tier: tier_index.map(|index| profile.tier_name(index).to_owned()),
            quality,
            decision,
            upgrade,
            parsed,
            tier_index,
            ranked,
        });
    }
    rank(&mut explained);
    Ok(explained)
}

impl ExplainedRelease {
    fn takeable(&self) -> bool {
        self.tier_index.is_some()
            && self.decision.verdict == Verdict::Accept
            && self.upgrade.as_ref().is_none_or(|u| u.is_upgrade)
    }
}

/// Takeable first, each part best first.
fn rank(releases: &mut [ExplainedRelease]) {
    releases.sort_by(|a, b| {
        b.takeable()
            .cmp(&a.takeable())
            .then_with(|| b.ranked.cmp(&a.ranked))
    });
    // Tier and revision are already in `why`.
    let won_on = match releases {
        [best, next, ..] if best.takeable() && next.takeable() => {
            match best.ranked.decided_by(&next.ranked) {
                DecidedBy::Parts => ", holds more Parts",
                DecidedBy::Seeders => ", more seeders",
                DecidedBy::Indexer => ", from the Indexer with the lower priority",
                DecidedBy::Size => ", the smaller file",
                DecidedBy::Tie => ", equal on every count: the lower Release id",
                DecidedBy::Only | DecidedBy::Tier | DecidedBy::Revision => "",
            }
        }
        _ => "",
    };
    for (index, release) in releases.iter_mut().enumerate() {
        release.rank = index + 1;
        let revision = match release.parsed.revision.version {
            0 | 1 => String::new(),
            version => format!(", revision {version}"),
        };
        let tier = release.tier.as_deref().unwrap_or_default();
        let refusal = release.upgrade.as_ref().and_then(Upgrade::refusal);
        release.why = if release.tier_index.is_none() {
            format!("in no Tier: {}", release.quality)
        } else if release.decision.verdict == Verdict::Reject {
            let reasons: Vec<String> = release
                .decision
                .rejections()
                .map(|r| r.decision.reason.clone())
                .collect();
            format!("turned down: {}", reasons.join("; "))
        } else if let Some(refusal) = refusal {
            refusal
        } else if index == 0 {
            format!("best: {tier}{revision}{won_on}")
        } else {
            format!("{tier}{revision}")
        };
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bowerbird_script::ScriptHost;

    use super::*;
    use crate::builtin_profiles::builtin_profiles;

    const GB: u64 = 1_000_000_000;

    fn run_over(
        profile: &str,
        names: &[(&str, u64)],
        on_disk: Option<(&str, u64)>,
    ) -> Vec<ExplainedRelease> {
        let id = ProfileId::new(profile);
        let profile = builtin_profiles().remove(&id).unwrap();
        let scripts = Arc::new(ScriptHost::new(Default::default()));
        let compiled = CompiledProfile::new(&id, &profile, &scripts).unwrap();
        let input = ReleaseExplainInput {
            profile: id,
            title: "Alien".to_owned(),
            year: Some(1979),
            kind: None,
            releases: names
                .iter()
                .map(|(name, bytes)| ReleaseInput {
                    name: (*name).to_owned(),
                    bytes: Some(*bytes),
                    seeders: Some(50),
                    part_count: None,
                })
                .collect(),
            on_disk_name: on_disk.map(|(name, _)| name.to_owned()),
            on_disk_bytes: on_disk.map(|(_, bytes)| bytes),
        };
        explain(&compiled, &input).unwrap()
    }

    fn run(profile: &str, names: &[&str]) -> Vec<ExplainedRelease> {
        let names: Vec<(&str, u64)> = names.iter().map(|name| (*name, 20 * GB)).collect();
        run_over(profile, &names, None)
    }

    #[test]
    fn ranks_by_tier_and_says_why_each_lost() {
        let ranked = run(
            "4k-preferred",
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
        assert_eq!(ranked[0].why, "best: 4K Blu-ray");
        assert_eq!(ranked[1].why, "1080p Blu-ray");
        assert!(
            ranked[2].why.starts_with("turned down: names "),
            "{}",
            ranked[2].why
        );
        assert!(
            ranked[3].why.starts_with("in no Tier: WEB-DL 720p"),
            "{}",
            ranked[3].why
        );
    }

    #[test]
    fn within_a_tier_a_proper_outranks_the_first_release() {
        let ranked = run(
            "1080p",
            &[
                "Alien.1979.1080p.BluRay.x264-GRP",
                "Alien.1979.PROPER.1080p.BluRay.x264-GRP",
            ],
        );
        assert_eq!(
            ranked[0].name, "Alien.1979.PROPER.1080p.BluRay.x264-GRP",
            "{ranked:#?}"
        );
        assert_eq!(ranked[1].why, "1080p Blu-ray");
    }

    #[test]
    fn says_whether_each_release_is_an_upgrade_over_the_file_on_disk() {
        let ranked = run_over(
            "1080p",
            &[
                ("Alien.1979.1080p.BluRay.x264-GRP", 12 * GB),
                ("Alien.1979.1080p.WEBRip.x264-GRP", 8 * GB),
                ("Alien.1979.720p.BluRay.x264-GRP", 6 * GB),
            ],
            Some(("Alien (1979) [WEBDL-1080p].mkv", 7 * GB)),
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
            "not an upgrade: 1080p web, the same Tier as on disk: near-identical"
        );
    }

    #[test]
    fn among_equals_more_seeders_then_the_smaller_file_then_the_release_id() {
        let names = [
            "Alien.1979.1080p.BluRay.x264-AAA",
            "Alien.1979.1080p.BluRay.x264-BBB",
        ];
        let with = |seeders: [u32; 2], gb: [u64; 2]| {
            let id = ProfileId::new("1080p");
            let profile = builtin_profiles().remove(&id).unwrap();
            let scripts = Arc::new(ScriptHost::new(Default::default()));
            let compiled = CompiledProfile::new(&id, &profile, &scripts).unwrap();
            let releases = (0..2)
                .map(|i| ReleaseInput {
                    name: names[i].to_owned(),
                    bytes: Some(gb[i] * GB),
                    seeders: Some(seeders[i]),
                    part_count: None,
                })
                .collect();
            let input = ReleaseExplainInput {
                profile: id,
                title: "Alien".to_owned(),
                year: Some(1979),
                kind: None,
                releases,
                on_disk_name: None,
                on_disk_bytes: None,
            };
            explain(&compiled, &input).unwrap()
        };
        let ranked = with([40, 400], [10, 12]);
        assert_eq!(ranked[0].name, names[1], "{ranked:#?}");
        assert_eq!(ranked[0].why, "best: 1080p Blu-ray, more seeders");
        let ranked = with([400, 410], [10, 12]);
        assert_eq!(ranked[0].name, names[0], "400 against 410 decides nothing");
        assert_eq!(ranked[0].why, "best: 1080p Blu-ray, the smaller file");
        let first = with([50, 50], [10, 10]);
        assert!(first[0].why.ends_with("the lower Release id"), "{first:#?}");
        let reversed = {
            let mut ranked = with([50, 50], [10, 10]);
            ranked.reverse();
            rank(&mut ranked);
            ranked
        };
        assert_eq!(
            first[0].name, reversed[0].name,
            "the order given does not matter"
        );
    }
}
