use bowerbird_core::{Registry, RegistryError};

use crate::profile_check::ProfileCheck;
use crate::profile_list::ProfileList;
use crate::profiles::Profiles;
use crate::release_explain::ReleaseExplain;

pub fn register(registry: &mut Registry, profiles: &Profiles) -> Result<(), RegistryError> {
    registry
        .register(ReleaseExplain::new(profiles.clone()))?
        .register(ProfileList::new(profiles.clone()))?
        .register(ProfileCheck::new(profiles.clone()))?;
    Ok(())
}
