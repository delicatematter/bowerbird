use std::sync::Arc;

use bowerbird_core::Scoring;
use bowerbird_rules::ScoringOf;
use bowerbird_settings::{Live, SettingsSection};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// [`Scoring`] as the settings section `scoring`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct ScoringSettings(pub Scoring);

impl SettingsSection for ScoringSettings {
    const KEY: &'static str = "scoring";
}

/// `scoring` as saved now, for `Profiles` to rank by.
pub fn scoring_of(settings: Live<ScoringSettings>) -> ScoringOf {
    Arc::new(move || settings.get().0)
}
