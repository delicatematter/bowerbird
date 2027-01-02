use bowerbird_core::Release;
use bowerbird_core::condition::{SeasonValues, TitleValues, gigabytes};
use schemars::JsonSchema;
use serde::Serialize;

use crate::automation_config::Trigger;

/// What `run` is given. `release` is there from `title.matched` on.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct AutomationEvent {
    #[serde(skip)]
    pub trigger: Trigger,
    pub title: TitleValues,
    /// The one `season.enumerated` is about.
    pub season: Option<SeasonValues>,
    pub release: Option<ReleaseValues>,
}

impl AutomationEvent {
    /// With no more of `title` than is known at `trigger`, so a test reads what a real run does.
    pub fn new(trigger: Trigger, title: TitleValues, release: Option<ReleaseValues>) -> Self {
        let title = if trigger == Trigger::TitleRequested {
            TitleValues {
                name: title.name,
                kind: title.kind,
                year: title.year,
                decade: title.decade,
                list: title.list,
                tags: title.tags,
                ..TitleValues::default()
            }
        } else {
            title
        };
        Self {
            trigger,
            title,
            season: None,
            release,
        }
    }

    pub fn of_season(self, season: SeasonValues) -> Self {
        Self {
            season: Some(season),
            ..self
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct ReleaseValues {
    pub name: String,
    /// 0 when the tracker does not say.
    pub size_gb: f64,
    pub tracker: String,
    /// Episodes it holds that are wanted; 1 for a film.
    pub episodes: usize,
}

impl ReleaseValues {
    pub fn new(release: &Release, episodes: usize) -> Self {
        Self {
            name: release.name.clone(),
            size_gb: gigabytes(release.bytes.unwrap_or(0)),
            tracker: release.indexer_id.as_str().to_owned(),
            episodes,
        }
    }
}
