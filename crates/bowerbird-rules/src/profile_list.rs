use bowerbird_core::id::ProfileId;
use bowerbird_core::{CallContext, NoInput, Operation, OperationError, Tier};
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
    /// In words: what it takes first and when it stops upgrading.
    pub description: Option<String>,
    /// Best first, each with its expression as written.
    pub tiers: Vec<Tier>,
    pub cutoff: Option<String>,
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
        with its Tiers (best first) and Cutoff as written. A Config Profile replaces a built-in one \
        of the same id.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = ProfileListOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<ProfileListOutput, OperationError> {
        let profiles = self
            .profiles
            .list()
            .into_iter()
            .map(|(id, profile, origin)| ProfileSummary {
                id,
                origin,
                description: profile.description,
                tiers: profile.tiers,
                cutoff: profile.cutoff,
            })
            .collect();
        Ok(ProfileListOutput {
            profiles,
            default_profile_id: self.default_profile.clone(),
        })
    }
}
