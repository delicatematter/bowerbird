use bowerbird_core::id::ProfileId;
use bowerbird_core::{CallContext, Level, NoInput, Operation, OperationError};
use schemars::JsonSchema;
use serde::Serialize;

use crate::profiles::{ProfileOrigin, Profiles};

#[derive(Debug, Serialize, JsonSchema)]
pub struct ProfileListOutput {
    /// By id.
    pub profiles: Vec<ProfileSummary>,
    /// What want_add uses when given no Profile: the setting `wants.default_profile`.
    pub default_profile_id: ProfileId,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ProfileSummary {
    pub id: ProfileId,
    pub origin: ProfileOrigin,
    /// In words: what it takes first and when it stops replacing.
    pub description: Option<String>,
    /// Best first, as written, each with what it comes to for a two-hour film.
    pub levels: Vec<LevelSummary>,
    /// With the default filled in.
    pub choose_after_hours: f64,
    /// With the default filled in.
    pub tolerance_percent: f64,
    pub except: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct LevelSummary {
    /// As written, so it can be copied into a Profile.
    #[serde(flatten)]
    pub level: Level,
    pub two_hours: TwoHours,
}

/// What a Level's numbers mean to a person: for a two-hour film, in GB; absent for no
/// limit or no target.
#[derive(Debug, Serialize, JsonSchema)]
pub struct TwoHours {
    /// Its target is past its max, so it takes the largest on offer and nothing is on
    /// target: say that, not the target, which is then absent here.
    pub largest: bool,
    pub min_gb: Option<f64>,
    pub max_gb: Option<f64>,
    pub target_gb: Option<f64>,
    /// The on-target range around `target_gb`.
    pub on_target_min_gb: Option<f64>,
    pub on_target_max_gb: Option<f64>,
}

impl TwoHours {
    fn of(level: &Level, tolerance_percent: f64) -> Self {
        let (min, max) = level.range();
        let hours = |gb: f64| gb * 2.0;
        let target = level.target_gb_per_hour.filter(|_| !level.takes_largest());
        let off = |target: f64| target * tolerance_percent / 100.0;
        Self {
            largest: level.takes_largest(),
            min_gb: min.map(hours),
            max_gb: max.map(hours),
            target_gb: target.map(hours),
            on_target_min_gb: target.map(|t| hours(t - off(t))),
            on_target_max_gb: target.map(|t| hours(t + off(t))),
        }
    }
}

pub struct ProfileList {
    profiles: Profiles,
    default_profile: ProfileId,
}

impl ProfileList {
    pub(crate) fn new(profiles: Profiles, default_profile: ProfileId) -> Self {
        Self {
            profiles,
            default_profile,
        }
    }
}

impl Operation for ProfileList {
    const NAME: &'static str = "profile_list";
    const DESCRIPTION: &'static str = "Every Profile a Want can use, built-in and from Config, \
        with its Levels (best first) as written and what each comes to for a two-hour film, \
        and its choose_after_hours and tolerance_percent. A Config Profile replaces a built-in \
        one of the same id.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = ProfileListOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<ProfileListOutput, OperationError> {
        let profiles = self
            .profiles
            .list()
            .into_iter()
            .map(|(id, profile, origin)| {
                let tolerance = profile.tolerance_percent();
                ProfileSummary {
                    id,
                    origin,
                    choose_after_hours: profile.choose_after_hours(),
                    tolerance_percent: tolerance,
                    levels: (profile.levels.iter())
                        .map(|level| LevelSummary {
                            level: level.clone(),
                            two_hours: TwoHours::of(level, tolerance),
                        })
                        .collect(),
                    description: profile.description,
                    except: profile.except,
                }
            })
            .collect();
        Ok(ProfileListOutput {
            profiles,
            default_profile_id: self.default_profile.clone(),
        })
    }
}
