use bowerbird_core::{Registry, RegistryError};

use crate::profile_check::ProfileCheck;
use crate::profiles::Profiles;
use crate::release_explain::{DecideOf, LanguagesOf, PlaceUncheckedOf, ReleaseExplain, TitleOf};

pub fn register(
    registry: &mut Registry,
    profiles: &Profiles,
    // What the Rule chain reads of `engine` settings.
    settings: (LanguagesOf, PlaceUncheckedOf),
    title_of: TitleOf,
    decide_of: DecideOf,
) -> Result<(), RegistryError> {
    registry
        .register(ReleaseExplain::new(
            profiles.clone(),
            settings.clone(),
            title_of.clone(),
            decide_of,
        ))?
        .register(ProfileCheck::new(profiles.clone(), settings, title_of))?;
    Ok(())
}
