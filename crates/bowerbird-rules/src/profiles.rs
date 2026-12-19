use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_core::config::{ItemOrigin, with_origins};
use bowerbird_core::id::ProfileId;
use bowerbird_core::{
    ErrorKind, InSave, KindReceiver, MinIncrease, OperationError, Points, Profile, SaveItems,
    ValidationError,
};

use crate::builtin_profiles::builtin_profiles;
use crate::compiled_profile::CompiledProfile;

/// Every Profile by id: Config's, then the built-in ones. Read at every lookup, so an
/// applied Profile change reaches the next one. Cheap to clone.
#[derive(Clone)]
pub struct Profiles {
    config: KindReceiver<Profile>,
    builtin: Arc<BTreeMap<ProfileId, Profile>>,
    points: PointsOf,
    min_increase: MinIncreaseOf,
}

/// `engine.points` as saved now; a closure because the engine depends on this crate.
pub type PointsOf = Arc<dyn Fn() -> Points + Send + Sync>;

/// `engine.min_increase` as saved now, as [`PointsOf`].
pub type MinIncreaseOf = Arc<dyn Fn() -> MinIncrease + Send + Sync>;

impl Profiles {
    pub fn new(config: KindReceiver<Profile>) -> Self {
        Self {
            config,
            builtin: Arc::new(builtin_profiles()),
            points: Arc::new(Points::default),
            min_increase: Arc::new(MinIncrease::default),
        }
    }

    /// Every Profile it compiles scores by `points`, read at each compile.
    #[must_use]
    pub fn with_points(self, points: PointsOf) -> Self {
        Self { points, ..self }
    }

    /// Every Profile it compiles replaces by `min_increase`, read at each compile.
    #[must_use]
    pub fn with_min_increase(self, min_increase: MinIncreaseOf) -> Self {
        Self {
            min_increase,
            ..self
        }
    }

    /// Config's Profiles as saved, to wait for a save on.
    pub fn saved(&self) -> KindReceiver<Profile> {
        self.config.clone()
    }

    /// The built-in Profile `id`, which a Config one of the same id replaces.
    pub fn builtin_of(&self, id: &ProfileId) -> Option<&Profile> {
        self.builtin.get(id)
    }

    /// The built-in Profiles alone, `1080p` among them.
    pub fn builtin() -> Self {
        let (_, config) = tokio::sync::watch::channel(Arc::new(BTreeMap::new()));
        Self::new(config)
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
    pub fn list(&self) -> Vec<(ProfileId, Profile, ItemOrigin)> {
        with_origins(&self.builtin, &self.config.borrow())
            .into_iter()
            .map(|(id, (profile, origin))| (id, profile, origin))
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
            .map(|compiled| {
                (compiled.with_points((self.points)())).with_min_increase((self.min_increase)())
            })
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
            Some(InSave::Deleted) if !self.builtin.contains_key(id) => {
                return Some(ValidationError::new(
                    field,
                    "the Library's adopted_profile names it",
                ));
            }
            Some(InSave::Deleted) => true,
            Some(InSave::Refused) => return None,
            None => self.get(id).is_ok(),
        };
        (!exists).then(|| ValidationError::new(field, "no such Profile"))
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::Span;

    use super::*;

    #[test]
    fn a_config_profile_replaces_the_builtin_one_of_its_id() {
        let id = ProfileId::new("1080p");
        let mut profile = builtin_profiles()[&id].clone();
        profile.choose_after = Some(Span::hours(6));
        let added = ProfileId::new("made-up");
        let (_, config) = tokio::sync::watch::channel(Arc::new(BTreeMap::from([
            (id.clone(), profile.clone()),
            (added.clone(), profile),
        ])));
        let profiles = Profiles::new(config);

        let listed = profiles.list();
        let matching: Vec<_> = listed.iter().filter(|(each, ..)| *each == id).collect();
        assert_eq!(matching.len(), 1);
        let (_, profile, origin) = matching[0];
        assert_eq!(*origin, ItemOrigin::ReplacesBuiltin);
        assert_eq!(profile.choose_after, Some(Span::hours(6)));
        assert!(listed.len() > 2, "the other built-in Profiles stay");
        let origin_of = |id: &ProfileId| listed.iter().find(|(each, ..)| each == id).map(|e| e.2);
        assert_eq!(origin_of(&added), Some(ItemOrigin::Added));
        assert_eq!(origin_of(&ProfileId::new("4k")), Some(ItemOrigin::Builtin));
    }
}
