use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_core::id::ProfileId;
use bowerbird_core::{
    ErrorKind, InSave, KindReceiver, OperationError, Profile, SaveItems, Scoring, ValidationError,
};

use crate::compiled_profile::CompiledProfile;
use crate::shipped_profiles::{DEFAULTS, older_profiles, shipped_profiles};

/// Every Profile by id. Read at every lookup, so an applied Profile change reaches the next
/// one. Cheap to clone.
#[derive(Clone)]
pub struct Profiles {
    config: KindReceiver<Profile>,
    scoring: ScoringOf,
}

/// `scoring` as saved now; a closure because the engine depends on this crate.
pub type ScoringOf = Arc<dyn Fn() -> Scoring + Send + Sync>;

impl Profiles {
    pub fn new(config: KindReceiver<Profile>) -> Self {
        Self {
            config,
            scoring: Arc::new(Scoring::default),
        }
    }

    /// Every Profile it compiles ranks by `scoring`, read at each compile.
    #[must_use]
    pub fn with_scoring(self, scoring: ScoringOf) -> Self {
        Self { scoring, ..self }
    }

    /// The Profiles setup saves, as a new install has them.
    pub fn shipped() -> Self {
        let (_, config) = tokio::sync::watch::channel(Arc::new(shipped_profiles()));
        Self::new(config)
    }

    /// Those of an install set up by an older build.
    pub fn older() -> Self {
        let (_, config) = tokio::sync::watch::channel(Arc::new(older_profiles()));
        Self::new(config)
    }

    /// `not_found` names the known ids in its hint.
    pub fn get(&self, id: &ProfileId) -> Result<Profile, OperationError> {
        if let Some(profile) = self.config.borrow().get(id) {
            return Ok(profile.clone());
        }
        let known: Vec<String> = (self.config.borrow().keys())
            .map(|id| id.to_string())
            .collect();
        Err(
            OperationError::new(ErrorKind::NotFound, format!("no Profile named {id}"))
                .with_hint(format!("known: {}", known.join(", "))),
        )
    }

    /// The first of [`DEFAULTS`] that exists, else the first by name.
    pub fn default_profile(&self) -> ProfileId {
        let config = self.config.borrow();
        let mut defaults = DEFAULTS.into_iter().map(ProfileId::new);
        (defaults.find(|id| config.contains_key(id)))
            .or_else(|| config.keys().next().cloned())
            .unwrap_or_else(|| ProfileId::new(DEFAULTS[0]))
    }

    /// The Profiles and the scoring as saved now: equal while every judging gives the same.
    pub fn saved(&self) -> (Arc<BTreeMap<ProfileId, Profile>>, Scoring) {
        (Arc::clone(&self.config.borrow()), (self.scoring)())
    }

    /// Every Profile by id.
    pub fn list(&self) -> Vec<(ProfileId, Profile)> {
        (self.config.borrow().iter())
            .map(|(id, profile)| (id.clone(), profile.clone()))
            .collect()
    }

    /// The Profile compiled; `invalid_input` when it is invalid.
    pub fn compiled(&self, id: &ProfileId) -> Result<CompiledProfile, OperationError> {
        self.compile(id, &self.get(id)?)
    }

    /// Compiles a Profile that need not be stored, as one being tried out.
    pub fn compile(
        &self,
        id: &ProfileId,
        profile: &Profile,
    ) -> Result<CompiledProfile, OperationError> {
        CompiledProfile::new(id, profile)
            .map(|compiled| compiled.with_scoring((self.scoring)()))
            .map_err(|errors| {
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

    /// For a Config item's check: the error when `field` names `id` and no Profile has that id
    /// once `save` applies. The id is not echoed: it may be a secret typed there (invariant 6).
    pub fn unknown(
        &self,
        field: &str,
        id: &ProfileId,
        save: &SaveItems,
    ) -> Option<ValidationError> {
        let exists = match save.get::<Profile>(id) {
            Some(InSave::Saved(_)) => true,
            // The Profiles page shows this message beside the Profile being removed.
            Some(InSave::Deleted) => {
                return Some(ValidationError::new(
                    field,
                    "the Library's profile_for_files_found_on_disk names it",
                ));
            }
            Some(InSave::Refused) => return None,
            None => self.get(id).is_ok(),
        };
        (!exists).then(|| ValidationError::new(field, "no such Profile"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_2160p_compressed_else_an_older_installs_4k_web_else_the_first_by_name() {
        let default = |ids: &[&str]| {
            let any = shipped_profiles()[&ProfileId::new("any")].clone();
            let saved = (ids.iter()).map(|id| (ProfileId::new(*id), any.clone()));
            let (_, config) = tokio::sync::watch::channel(Arc::new(saved.collect()));
            let default = Profiles::new(config).default_profile();
            default.as_str().to_owned()
        };
        assert_eq!(default(&["4k-web", "2160p-compressed"]), "2160p-compressed");
        assert_eq!(default(&["1080p-web", "4k-web", "any"]), "4k-web");
        assert_eq!(default(&["any", "big"]), "any");
    }
}
