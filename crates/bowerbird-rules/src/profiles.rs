use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_core::id::ProfileId;
use bowerbird_core::{ErrorKind, KindReceiver, OperationError, Profile, text_enum};
use bowerbird_script::ScriptHost;

use crate::builtin_profiles::builtin_profiles;
use crate::compiled_profile::{CompiledProfile, Logged};

text_enum! {
    pub enum ProfileOrigin ("profile origin") {
        Builtin = "builtin",
        Config = "config",
    }
}

/// Every Profile by id: Config's, then the built-in ones. Read at every lookup, so an
/// applied Profile change reaches the next one. Cheap to clone.
#[derive(Clone)]
pub struct Profiles {
    config: KindReceiver<Profile>,
    builtin: Arc<BTreeMap<ProfileId, Profile>>,
    scripts: Arc<ScriptHost>,
    logged: Logged,
}

impl Profiles {
    pub fn new(config: KindReceiver<Profile>, scripts: &Arc<ScriptHost>) -> Self {
        Self {
            config,
            builtin: Arc::new(builtin_profiles()),
            scripts: Arc::clone(scripts),
            logged: Logged::default(),
        }
    }

    /// The built-in Profiles alone, `1080p` among them.
    pub fn builtin() -> Self {
        let (_, config) = tokio::sync::watch::channel(Arc::new(BTreeMap::new()));
        Self::new(config, &Arc::new(ScriptHost::new(Default::default())))
    }

    /// `not_found` names the known ids in its hint.
    pub fn get(&self, id: &ProfileId) -> Result<Profile, OperationError> {
        if let Some(profile) = self.config.borrow().get(id) {
            return Ok(profile.clone());
        }
        if let Some(profile) = self.builtin.get(id) {
            return Ok(profile.clone());
        }
        let mut known: Vec<String> = self
            .config
            .borrow()
            .keys()
            .map(|id| id.to_string())
            .collect();
        known.extend(self.builtin.keys().map(|id| id.to_string()));
        known.sort();
        known.dedup();
        Err(
            OperationError::new(ErrorKind::NotFound, format!("no Profile named {id}"))
                .with_hint(format!("known: {}", known.join(", "))),
        )
    }

    /// Every Profile by id; a Config one replaces the built-in one of the same id.
    pub fn list(&self) -> Vec<(ProfileId, Profile, ProfileOrigin)> {
        let config = self.config.borrow();
        let mut all: BTreeMap<ProfileId, (Profile, ProfileOrigin)> = self
            .builtin
            .iter()
            .map(|(id, profile)| (id.clone(), (profile.clone(), ProfileOrigin::Builtin)))
            .collect();
        for (id, profile) in config.iter() {
            all.insert(id.clone(), (profile.clone(), ProfileOrigin::Config));
        }
        all.into_iter()
            .map(|(id, (profile, origin))| (id, profile, origin))
            .collect()
    }

    /// The Profile compiled; `invalid_input` when it is invalid or `except` does not compile.
    pub fn compiled(&self, id: &ProfileId) -> Result<CompiledProfile, OperationError> {
        self.compile(id, &self.get(id)?)
    }

    /// Compiles a Profile that need not be stored, as one being tried out.
    pub fn compile(
        &self,
        id: &ProfileId,
        profile: &Profile,
    ) -> Result<CompiledProfile, OperationError> {
        CompiledProfile::with_log(id, profile, &self.scripts, &self.logged).map_err(|errors| {
            let errors: Vec<String> = errors
                .iter()
                .map(|e| format!("{}: {}", e.field, e.message))
                .collect();
            OperationError::new(
                ErrorKind::InvalidInput,
                format!("Profile {id} is invalid: {}", errors.join("; ")),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_config_profile_replaces_the_builtin_one_of_its_id() {
        let id = ProfileId::new("1080p");
        let mut profile = builtin_profiles()[&id].clone();
        profile.choose_after_hours = Some(6.0);
        let (_, config) =
            tokio::sync::watch::channel(Arc::new(BTreeMap::from([(id.clone(), profile)])));
        let profiles = Profiles::new(config, &Arc::new(ScriptHost::new(Default::default())));

        let listed = profiles.list();
        let matching: Vec<_> = listed.iter().filter(|(each, ..)| *each == id).collect();
        assert_eq!(matching.len(), 1);
        let (_, profile, origin) = matching[0];
        assert_eq!(*origin, ProfileOrigin::Config);
        assert_eq!(profile.choose_after_hours, Some(6.0));
        assert!(listed.len() > 1, "the other built-in Profiles stay");
    }
}
