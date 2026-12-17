use bowerbird_core::{Registry, RegistryError};

use crate::profile_check::ProfileCheck;
use crate::profiles::Profiles;
use crate::release_explain::{LanguagesOf, ReleaseExplain, TitleOf};

pub fn register(
    registry: &mut Registry,
    profiles: &Profiles,
    languages: LanguagesOf,
    title_of: TitleOf,
) -> Result<(), RegistryError> {
    registry
        .register(ReleaseExplain::new(
            profiles.clone(),
            languages.clone(),
            title_of.clone(),
        ))?
        .register(ProfileCheck::new(profiles.clone(), languages, title_of))?;
    Ok(())
}
