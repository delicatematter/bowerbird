use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::ConfigChange;
use crate::id::{JobId, LibraryId, ReleaseId};
use crate::part::Part;
use crate::plugin::ClientDownloadId;
use crate::title::Title;
use crate::want::{PartChange, Want};

/// Something that happened. Variants carry a snapshot, so a Sink or a reader of the event
/// log never has to look the row up again (it may have changed since).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "name", rename_all = "snake_case")]
pub enum Event {
    WantAdded {
        want: Want,
    },
    /// A metadata source filled in the Title and its Parts; the Want left `pending`.
    WantMatched {
        want: Want,
    },
    /// The Want's Scope changed and Parts moved into or out of `skipped`.
    WantRescoped {
        want: Want,
        unskipped: Vec<PartChange>,
        skipped: Vec<PartChange>,
    },
    WantPaused {
        want: Want,
    },
    WantResumed {
        want: Want,
    },
    /// Final: a cancelled Want is never resumed.
    WantCancelled {
        want: Want,
    },
    ConfigApplied {
        changes: Vec<ConfigChange>,
    },
    /// Decide chose the Release a Job grabs; not in shadow mode.
    ReleaseChosen {
        job_id: JobId,
        want: Want,
        /// Every Part the Release holds that the Job takes.
        parts: Vec<Part>,
        release_id: ReleaseId,
        release_name: String,
    },
    /// Fetch handed the Release to the download client.
    ReleaseGrabbed {
        job_id: JobId,
        want: Want,
        parts: Vec<Part>,
        release_id: ReleaseId,
        release_name: String,
        client_download_id: ClientDownloadId,
    },
    /// Place put files in the Library: one per Job, with the Parts it placed. Each also
    /// gets a `part_available`.
    ReleasePlaced {
        job_id: JobId,
        want: Want,
        parts: Vec<Part>,
        release_id: Option<ReleaseId>,
        release_name: Option<String>,
    },
    /// The Release is refused for these Parts: its Download failed, stalled or vanished,
    /// or held no video for them. Decide skips it for them from now on.
    ReleaseRefused {
        job_id: JobId,
        want: Want,
        parts: Vec<Part>,
        release_id: ReleaseId,
        release_name: String,
        reason: String,
    },
    /// Too many Releases in a row were refused for the Part; nothing searches it until
    /// someone clears its Refusals. `reason` names the last ones.
    PartNeedsHelp {
        job_id: JobId,
        want: Want,
        part: Part,
        reason: String,
    },
    /// A Job placed the Part in the Library: the Announce stage.
    PartAvailable {
        title: Title,
        part: Part,
    },
    /// A Library scan finished. One per scan, never one per file: a first scan adopts
    /// hundreds of films at once.
    LibraryScanned {
        library_id: LibraryId,
        /// Titles that got a newly adopted media file.
        titles: u32,
        adopted: u32,
        /// Files already recorded by an earlier scan or placement.
        known: u32,
        unmatched: u32,
        /// Media files found missing from disk and marked gone.
        #[serde(default)]
        gone: u32,
    },
}

impl Event {
    /// The serde tag, also the event log's `name` column, so the log can be filtered
    /// without parsing the payload.
    pub fn name(&self) -> &'static str {
        match self {
            Self::WantAdded { .. } => "want_added",
            Self::WantMatched { .. } => "want_matched",
            Self::WantRescoped { .. } => "want_rescoped",
            Self::WantPaused { .. } => "want_paused",
            Self::WantResumed { .. } => "want_resumed",
            Self::WantCancelled { .. } => "want_cancelled",
            Self::ConfigApplied { .. } => "config_applied",
            Self::ReleaseChosen { .. } => "release_chosen",
            Self::ReleaseGrabbed { .. } => "release_grabbed",
            Self::ReleasePlaced { .. } => "release_placed",
            Self::ReleaseRefused { .. } => "release_refused",
            Self::PartNeedsHelp { .. } => "part_needs_help",
            Self::PartAvailable { .. } => "part_available",
            Self::LibraryScanned { .. } => "library_scanned",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::{ProfileId, TitleId, WantId};
    use crate::title::{Kind, Title};
    use crate::want::{Scope, WantState};

    #[test]
    fn name_is_the_serde_tag() {
        let event = Event::WantAdded {
            want: Want {
                id: WantId::generate(),
                title: Title {
                    id: TitleId::generate(),
                    kind: Kind::Film,
                    name: "Dune".into(),
                    year: None,
                    ids: Default::default(),
                    poster: None,
                    aliases: Vec::new(),
                },
                scope: Scope::default(),
                profile_id: ProfileId::new("hd"),
                library_id: LibraryId::new("films"),
                state: WantState::Pending,
                added_at: "2026-12-11T00:00:00Z".into(),
            },
        };
        assert_eq!(serde_json::json!(event)["name"], event.name());
    }
}
