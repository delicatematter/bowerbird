use bowerbird_core::{Registry, RegistryError};

use crate::profile_check::ProfileCheck;
use crate::profiles::Profiles;
use crate::release_explain::{LanguagesOf, ReleaseExplain};

pub fn register(
    registry: &mut Registry,
    profiles: &Profiles,
    languages: LanguagesOf,
) -> Result<(), RegistryError> {
    registry
        .register(ReleaseExplain::new(profiles.clone(), languages.clone()))?
        .register(ProfileCheck::new(profiles.clone(), languages))?;
    Ok(())
}
