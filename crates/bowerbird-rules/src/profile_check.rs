use bowerbird_core::id::ProfileId;
use bowerbird_core::{CallContext, ErrorKind, Kind, Operation, OperationError, Profile, Quality};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::compiled_profile::LevelCheck;
use crate::profiles::Profiles;
use crate::running::{Measured, Running};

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
    /// The quality to judge, as is; `name` is then ignored. Its `size` is per Part.
    #[serde(default)]
    pub quality: Option<Quality>,
    /// The release's whole size.
    #[serde(default)]
    pub bytes: Option<u64>,
    /// How many films or episodes the release holds; 1 when absent.
    #[serde(default)]
    pub parts: Option<u32>,
    /// The running time of all it holds. Absent: 120 minutes a film, 45 an episode.
    #[serde(default)]
    pub running_minutes: Option<u32>,
    /// How to read `name`; `film` when absent.
    #[serde(default)]
    pub kind: Option<Kind>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ProfileCheckOutput {
    /// What the Levels were given, size per Part.
    pub quality: Quality,
    pub running: Running,
    /// `17.5 GB/h`; absent when the size is unknown.
    pub per_hour: Option<String>,
    /// The Level it meets, 1 being best; absent when the Profile would refuse it.
    pub level: Option<usize>,
    pub on_target: bool,
    /// When it meets no Level, why.
    pub lacked: Option<String>,
    /// Every Level, best first.
    pub levels: Vec<LevelCheck>,
    /// About the Profile, not this quality: a Level that a Level before it makes unreachable.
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
    const DESCRIPTION: &'static str = "Judge a release name, or a quality, and its size against \
        a Profile, stored or a draft: the Level it meets and whether it is on target, or what it \
        lacked, with every Level's answer in GB per hour and what that comes to for the running \
        time given (120 minutes a film, 45 an episode, when not given).";
    const READ_ONLY: bool = true;
    type Input = ProfileCheckInput;
    type Output = ProfileCheckOutput;

    async fn call(
        &self,
        _: CallContext,
        input: ProfileCheckInput,
    ) -> Result<ProfileCheckOutput, OperationError> {
        let kind = input.kind.unwrap_or(Kind::Film);
        let parts = input.parts.unwrap_or(1).max(1);
        let (quality, bytes) = match (input.quality, &input.name) {
            (Some(quality), _) => {
                let bytes = input
                    .bytes
                    .or(quality.size.map(|size| size * u64::from(parts)));
                (quality, bytes)
            }
            (None, Some(name)) => {
                let parser = bowerbird_parser::for_kind(kind);
                let quality = parser.parse(name).quality;
                (quality, input.bytes)
            }
            (None, None) => return Err(invalid("give `name` or `quality`")),
        };
        let quality = quality.with_size(bytes.map(|bytes| bytes / u64::from(parts)));
        let running = match input.running_minutes {
            Some(minutes) => Running::known(minutes),
            None => Running::assumed_for(kind, parts as usize),
        };
        let measured = Measured { bytes, running };
        let profiles = self.profiles.clone();
        // Compiling trial-runs `except`, CPU-bound up to its wall-time limit.
        tokio::task::spawn_blocking(move || {
            let compiled = match (&input.profile, &input.draft) {
                (Some(id), None) => profiles.compiled(id)?,
                (None, Some(draft)) => profiles.compile(&ProfileId::new("draft"), draft)?,
                _ => return Err(invalid("give exactly one of `profile` and `draft`")),
            };
            let fit = compiled.fit(&quality, measured);
            Ok(ProfileCheckOutput {
                quality,
                running,
                per_hour: measured
                    .bytes_per_hour()
                    .map(bowerbird_core::words::per_hour),
                level: fit.ok().map(|fit| fit.level + 1),
                on_target: fit.is_ok_and(|fit| fit.on_target),
                lacked: fit.err().map(|unmet| compiled.unmet_words(unmet, measured)),
                levels: compiled.explain(&quality, measured),
                warnings: compiled.unreachable(),
            })
        })
        .await
        .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))?
    }
}

fn invalid(message: &str) -> OperationError {
    OperationError::new(ErrorKind::InvalidInput, message)
}
