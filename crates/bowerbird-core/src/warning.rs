use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::id::{WantId, WarningId};
use crate::part::Part;
use crate::text_enum;
use crate::title::Title;

/// Something a person should look at and decide on. Not a state of a Want: it stays open
/// until answered, while everything else carries on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Warning {
    pub id: WarningId,
    pub kind: WarningKind,
    pub title: Title,
    /// The Want it asks about, if any; answering may change it.
    pub want_id: Option<WantId>,
    /// The Parts it is about; empty for the whole Title.
    pub parts: Vec<Part>,
    pub message: String,
    /// What `warning_answer` takes for this kind.
    pub answers: Vec<WarningAnswer>,
    /// RFC 3339, UTC.
    pub raised_at: String,
}

text_enum! {
    pub enum WarningKind ("warning kind") {
        /// A Want has found nothing long after its Parts came out.
        StillWanted = "still_wanted",
    }
}

text_enum! {
    pub enum WarningAnswer ("warning answer") {
        /// Leave things as they are; a `still_wanted` asks again after the same wait.
        Keep = "keep",
        /// Cancel the Want.
        Cancel = "cancel",
    }
}

impl WarningKind {
    pub fn answers(self) -> &'static [WarningAnswer] {
        match self {
            Self::StillWanted => &[WarningAnswer::Keep, WarningAnswer::Cancel],
        }
    }
}
