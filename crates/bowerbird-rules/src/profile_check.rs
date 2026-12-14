use bowerbird_core::id::ProfileId;
use bowerbird_core::{CallContext, ErrorKind, Kind, Operation, OperationError, Profile, Quality};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::compiled_profile::{LevelCheck, Unmet};
use crate::profiles::Profiles;
use crate::running::{Measured, Running};

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProfileCheckInput {
    /// A Profile in Config or a built-in one. Give this or `draft`.
    #[serde(default)]
    pub profile_id: Option<ProfileId>,
    /// A Profile written out, to try before saving it.
    #[serde(default)]
    pub draft: Option<Profile>,
    /// A release or file name to read the quality from. Give this or `quality`.
    #[serde(default)]
    pub release_name: Option<String>,
    /// The quality to judge, as is; `release_name` is then ignored. Its `size` is per Part.
    #[serde(default)]
    pub quality: Option<Quality>,
    /// The release's whole size.
    #[serde(default)]
    pub bytes: Option<u64>,
    /// How many films or episodes the release holds; 1 when absent.
    #[serde(default)]
    pub part_count: Option<u32>,
    /// The running time of all it holds. Absent: 120 minutes a film, 45 an episode.
    #[serde(default)]
    pub running_minutes: Option<u32>,
    /// How to read `release_name`; `film` when absent.
    #[serde(default)]
    pub kind: Option<Kind>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ProfileCheckOutput {
    /// What the Levels were given, size per Part.
    pub quality: Quality,
    pub running: Running,
    /// `17.5 GB/h`, to the decimals its Level's range is saved with; absent when the size is
    /// unknown.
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
        let parts = input.part_count.unwrap_or(1).max(1);
        let (quality, bytes) = match (input.quality, &input.release_name) {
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
            (None, None) => return Err(invalid("give `release_name` or `quality`")),
        };
        let quality = quality.with_size(bytes.map(|bytes| bytes / u64::from(parts)));
        let running = match input.running_minutes {
            Some(minutes) => Running::known(minutes),
            None => Running::assumed_for(kind, parts as usize),
        };
        let measured = Measured { bytes, running };
        let compiled = match (&input.profile_id, &input.draft) {
            (Some(id), None) => self.profiles.compiled(id)?,
            (None, Some(draft)) => self.profiles.compile(&ProfileId::new("draft"), draft)?,
            _ => return Err(invalid("give exactly one of `profile_id` and `draft`")),
        };
        let fit = compiled.fit(&quality, measured);
        Ok(ProfileCheckOutput {
            quality,
            running,
            per_hour: measured.bytes_per_hour().map(|bytes| {
                let level = fit.map_or_else(Unmet::level, |fit| Some(fit.level));
                compiled.per_hour(level, bytes)
            }),
            level: fit.ok().map(|fit| fit.level + 1),
            on_target: fit.is_ok_and(|fit| fit.on_target),
            lacked: fit.err().map(|unmet| compiled.unmet_words(unmet, measured)),
            levels: compiled.explain(&quality, measured),
            warnings: compiled.unreachable(),
        })
    }
}

fn invalid(message: &str) -> OperationError {
    OperationError::new(ErrorKind::InvalidInput, message)
}

#[cfg(test)]
mod tests {
    use bowerbird_core::Caller;
    use bowerbird_core::id::UserId;

    use super::*;

    /// The Level a one-hour 1080p WEB-DL episode of `bytes` meets.
    async fn level_of(profile: &str, bytes: u64) -> Option<usize> {
        level_at(profile, "1080p", bytes).await
    }

    /// The Level a one-hour WEB-DL episode at `resolution` of `bytes` meets.
    async fn level_at(profile: &str, resolution: &str, bytes: u64) -> Option<usize> {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        let input = ProfileCheckInput {
            profile_id: Some(ProfileId::new(profile)),
            draft: None,
            release_name: Some(format!("Show.S01E02.{resolution}.WEB-DL.DDP5.1.H.264-A")),
            quality: None,
            bytes: Some(bytes),
            part_count: None,
            running_minutes: Some(60),
            kind: Some(Kind::Show),
        };
        let check = ProfileCheck::new(Profiles::builtin());
        check.call(context, input).await.unwrap().level
    }

    /// 1080p web episodes run 1.8 to 6 GB/h (#951).
    #[tokio::test]
    async fn the_builtin_1080p_level_takes_a_small_web_episode() {
        assert_eq!(level_of("1080p", 2_000_000_000).await, Some(1));
        assert_eq!(level_of("4k-preferred", 2_000_000_000).await, Some(2));
        assert_eq!(level_of("1080p", 1_500_000_000).await, None);
        assert_eq!(level_of("4k-preferred", 1_500_000_000).await, None);
    }

    #[tokio::test]
    async fn the_builtin_4k_takes_only_4k() {
        assert_eq!(level_at("4k", "2160p", 9_000_000_000).await, Some(1));
        assert_eq!(level_at("4k", "1080p", 5_000_000_000).await, None);
        assert_eq!(
            level_at("4k-preferred", "1080p", 5_000_000_000).await,
            Some(2)
        );
        let builtin = crate::builtin_profiles::builtin_profiles();
        let level = |id: &str| builtin[&ProfileId::new(id)].levels[0].clone();
        assert_eq!(level("4k"), level("4k-preferred"));
    }
}
