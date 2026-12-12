use bowerbird_core::id::ProfileId;
use bowerbird_core::{CallContext, ErrorKind, Kind, Operation, OperationError, Profile, Quality};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::compiled_profile::{Evaluated, Explained};
use crate::profiles::Profiles;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProfileCheckInput {
    /// A Profile in Config or a built-in one. Give this or `draft`.
    #[serde(default)]
    pub profile: Option<ProfileId>,
    /// A Profile written out, to try before saving it.
    #[serde(default)]
    pub draft: Option<Profile>,
    /// A release or file name to read the quality from. Give this or `quality`.
    #[serde(default)]
    pub name: Option<String>,
    /// The quality to judge, as is; `name` and `bytes` are then ignored.
    #[serde(default)]
    pub quality: Option<Quality>,
    /// The release's size; with `parts`, the size per film or episode the Tiers see.
    #[serde(default)]
    pub bytes: Option<u64>,
    /// How many films or episodes the release holds; 1 when absent.
    #[serde(default)]
    pub parts: Option<u32>,
    /// How to read `name`; `film` when absent.
    #[serde(default)]
    pub kind: Option<Kind>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ProfileCheckOutput {
    /// What the Tiers were given.
    pub quality: Quality,
    /// The first Tier that matched; absent when the Profile would refuse it.
    pub tier: Option<String>,
    /// Every Tier, best first.
    pub tiers: Vec<Evaluated>,
    /// Whether a file of this quality on disk stops upgrades.
    pub cutoff: Option<Evaluated>,
    /// About the Profile, not this quality: each Tier that takes clearly different
    /// resolutions, among which the smaller file wins.
    pub warnings: Vec<String>,
}

pub struct ProfileCheck {
    profiles: Profiles,
}

impl ProfileCheck {
    pub(crate) fn new(profiles: Profiles) -> Self {
        Self { profiles }
    }
}

impl Operation for ProfileCheck {
    const NAME: &'static str = "profile_check";
    const DESCRIPTION: &'static str = "Judge a release name or a quality against a Profile, \
        stored or a draft: which Tier it falls in, and for every Tier that did not match, \
        which part of its expression was false. Says too whether the Cutoff is met, and warns \
        of a Tier that takes different resolutions, as the smaller file wins within a Tier.";
    const READ_ONLY: bool = true;
    type Input = ProfileCheckInput;
    type Output = ProfileCheckOutput;

    async fn call(
        &self,
        _: CallContext,
        input: ProfileCheckInput,
    ) -> Result<ProfileCheckOutput, OperationError> {
        let quality = match (input.quality, &input.name) {
            (Some(quality), _) => quality,
            (None, Some(name)) => {
                let parser = bowerbird_parser::for_kind(input.kind.unwrap_or(Kind::Film));
                let parts = u64::from(input.parts.unwrap_or(1).max(1));
                parser
                    .parse(name)
                    .quality
                    .with_size(input.bytes.map(|bytes| bytes / parts))
            }
            (None, None) => return Err(invalid("give `name` or `quality`")),
        };
        let profiles = self.profiles.clone();
        // Compiling trial-runs each expression, and they are CPU-bound up to their wall-time
        // limit.
        tokio::task::spawn_blocking(move || {
            let compiled = match (&input.profile, &input.draft) {
                (Some(id), None) => profiles.compiled(id)?,
                (None, Some(draft)) => profiles.compile(&ProfileId::new("draft"), draft)?,
                _ => return Err(invalid("give exactly one of `profile` and `draft`")),
            };
            let Explained { tiers, cutoff } = compiled.explain(&quality);
            let tier = tiers.iter().find(|t| t.matched).map(|t| t.name.clone());
            Ok(ProfileCheckOutput {
                quality,
                tier,
                tiers,
                cutoff,
                warnings: compiled.mixed_resolutions(),
            })
        })
        .await
        .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))?
    }
}

fn invalid(message: &str) -> OperationError {
    OperationError::new(ErrorKind::InvalidInput, message)
}
