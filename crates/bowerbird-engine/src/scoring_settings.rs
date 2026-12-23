use std::sync::Arc;

use bowerbird_core::{Scoring, Span};
use bowerbird_profiles::ScoringOf;
use bowerbird_settings::{Live, SettingsSection};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The settings section `scoring`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
#[schemars(extend("x-order" = ["wait_for_better", "level", "on_target", "full_season", "hdr", "dolby_vision", "hdr10_plus", "recorded_from_tv", "upscaled", "films_upgrade_threshold", "shows_upgrade_threshold"]))]
pub struct ScoringSettings {
    /// How long a Feed's Release waits for better before choosing.
    ///
    /// Counted from the first better release's publish time. A search never waits: it chooses
    /// at once. 0s takes the first release that meets a Level.
    pub wait_for_better: Span,
    #[serde(flatten)]
    pub points: Scoring,
}

impl Default for ScoringSettings {
    fn default() -> Self {
        Self {
            wait_for_better: Span::hours(1),
            points: Scoring::default(),
        }
    }
}

impl SettingsSection for ScoringSettings {
    const KEY: &'static str = "scoring";
}

/// `scoring` as saved now, for `Profiles` to rank by.
pub fn scoring_of(settings: Live<ScoringSettings>) -> ScoringOf {
    Arc::new(move || settings.get().points)
}
