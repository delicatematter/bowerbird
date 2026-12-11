use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_core::id::ProfileId;
use bowerbird_core::{ErrorKind, KindReceiver, OperationError, Profile};
use bowerbird_script::ScriptHost;

use crate::builtin_profiles::builtin_profiles;
use crate::rule_chain::RuleChain;

/// Every Profile by id: Config's, then the built-in ones. Read at every lookup, so an
/// applied Profile change reaches the next one. Cheap to clone.
#[derive(Clone)]
pub struct Profiles {
    config: KindReceiver<Profile>,
    builtin: Arc<BTreeMap<ProfileId, Profile>>,
    scripts: Arc<ScriptHost>,
}

impl Profiles {
    pub fn new(config: KindReceiver<Profile>, scripts: &Arc<ScriptHost>) -> Self {
        Self {
            config,
            builtin: Arc::new(builtin_profiles()),
            scripts: Arc::clone(scripts),
        }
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

    /// The Profile and its built chain; `invalid_input` when an entry cannot be built.
    pub fn rule_chain(&self, id: &ProfileId) -> Result<(Profile, RuleChain), OperationError> {
        let profile = self.get(id)?;
        let chain = RuleChain::new(&profile, &self.scripts).map_err(|errors| {
            let errors: Vec<String> = errors
                .iter()
                .map(|e| format!("{}: {}", e.field, e.message))
                .collect();
            OperationError::new(
                ErrorKind::InvalidInput,
                format!("Profile {id} is invalid: {}", errors.join("; ")),
            )
        })?;
        Ok((profile, chain))
    }
}
