use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::id::{PartId, TitleId};
use crate::plugin::ReleaseDates;
use crate::text_enum;

text_enum! {
    pub enum PartState ("part state") {
        Unreleased = "unreleased",
        Missing = "missing",
        Searching = "searching",
        Downloading = "downloading",
        Processing = "processing",
        Available = "available",
        NeedsHelp = "needs_help",
        Skipped = "skipped",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Part {
    pub id: PartId,
    pub title_id: TitleId,
    pub state: PartState,
    /// Shows numbered by season; `None` for a film.
    pub season: Option<u32>,
    pub number: Option<u32>,
    #[serde(default)]
    pub release_dates: ReleaseDates,
}
