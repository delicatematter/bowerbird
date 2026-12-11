use bowerbird_core::id::ProfileId;
use bowerbird_core::{CallContext, NoInput, Operation, OperationError, Quality, UpgradePolicy};
use schemars::JsonSchema;
use serde::Serialize;

use crate::profiles::{ProfileOrigin, Profiles};

#[derive(Debug, Serialize, JsonSchema)]
pub struct ProfileListOutput {
    /// By id.
    pub profiles: Vec<ProfileSummary>,
}

/// What a person choosing a Profile needs; `config_get` has the rule chain.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ProfileSummary {
    pub id: ProfileId,
    pub origin: ProfileOrigin,
    pub minimum: Option<Quality>,
    pub maximum: Option<Quality>,
    pub upgrade: UpgradePolicy,
}

pub struct ProfileList {
    profiles: Profiles,
}

impl ProfileList {
    pub(crate) fn new(profiles: Profiles) -> Self {
        Self { profiles }
    }
}

impl Operation for ProfileList {
    const NAME: &'static str = "profile_list";
    const DESCRIPTION: &'static str = "Every Profile a Want can use, built-in and from Config, \
        with its quality bounds and upgrade policy. A Config Profile replaces a built-in one \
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
                minimum: profile.minimum,
                maximum: profile.maximum,
                upgrade: profile.upgrade,
            })
            .collect();
        Ok(ProfileListOutput { profiles })
    }
}
