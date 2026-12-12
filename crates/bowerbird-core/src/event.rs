use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::ConfigChange;
use crate::id::{
    ConfigItemId, IndexerId, JobId, ReleaseId, RootId, ScheduleId, ScheduleRunId, TitleId, WantId,
};
use crate::part::Part;
use crate::plugin::ClientDownloadId;
use crate::refusal_cause::RefusalCause;
use crate::schedule::{ScheduleName, When};
use crate::tag::Tag;
use crate::title::Title;
use crate::want::{PartChange, Want};
use crate::warning::{Warning, WarningAnswer};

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
    /// The Want changed: its Profile (and with it its Title's), live, or needs a pick.
    WantChanged {
        want: Want,
        /// What changed and what it did, e.g. `profile 4k → hd · choosing at …`.
        #[serde(default)]
        change: String,
    },
    /// The last Part the Want asked for is in the Library and the Want is gone. `parts`
    /// are what it got, as they are now.
    WantFulfilled {
        want: Want,
        parts: Vec<Part>,
    },
    /// The Want is gone; what is in the Library stays.
    WantCancelled {
        want: Want,
    },
    /// A Title changed outside a Want: its Profile or follow choice, or the metadata
    /// source matched one a scan adopted, or found several it could be.
    TitleChanged {
        title: Title,
    },
    /// A person or agent gave the Title the Tag; `title` is after the change.
    TagAdded {
        /// The Caller, as `Caller` displays.
        by: String,
        title: Title,
        tag: Tag,
    },
    /// A person or agent took the Tag away; the Classifier does not bring it back.
    TagRemoved {
        /// The Caller, as `Caller` displays.
        by: String,
        title: Title,
        tag: Tag,
    },
    /// Taken out of the Library; any Want for it is gone.
    TitleRemoved {
        title: Title,
        /// Its files were deleted from disk, as `engine.delete_removed_files` permits.
        files_deleted: bool,
        /// The files deleted, absolute; empty when none were.
        #[serde(default)]
        files: Vec<PathBuf>,
        /// Files the Guard refused to delete, each with why; they stay on disk.
        #[serde(default)]
        kept: Vec<String>,
    },
    WarningRaised {
        warning: Warning,
    },
    WarningAnswered {
        warning: Warning,
        answer: WarningAnswer,
    },
    /// Closed without an answer: what it asked about settled itself, as a file that came back.
    WarningClosed {
        warning: Warning,
    },
    /// Hidden from the top of the Library; still open and answerable.
    WarningDismissed {
        /// The Caller, as `Caller` displays.
        by: String,
        warning: Warning,
    },
    ConfigApplied {
        /// The Caller who applied it, as `Caller` displays; empty on rows logged before it.
        #[serde(default)]
        by: String,
        changes: Vec<ConfigChange>,
    },
    /// Decide chose the Release a Job grabs; not in shadow mode.
    ReleaseChosen {
        job_id: JobId,
        title: Title,
        /// The Want the Job is for; none for an upgrade.
        want_id: Option<WantId>,
        /// Every Part the Release holds that the Job takes.
        parts: Vec<Part>,
        release_id: ReleaseId,
        release_name: String,
    },
    /// Fetch handed the Release to the download client.
    ReleaseGrabbed {
        job_id: JobId,
        title: Title,
        /// The Want the Job is for; none for an upgrade.
        want_id: Option<WantId>,
        parts: Vec<Part>,
        release_id: ReleaseId,
        release_name: String,
        client_download_id: ClientDownloadId,
    },
    /// Place put files in the Library: one per Job, with the Parts it placed. Each also
    /// gets a `part_available`.
    ReleasePlaced {
        job_id: JobId,
        title: Title,
        /// The Want the Job is for; none for an upgrade.
        want_id: Option<WantId>,
        parts: Vec<Part>,
        release_id: Option<ReleaseId>,
        release_name: Option<String>,
        /// The files placed, absolute, as Bowerbird sees them.
        #[serde(default)]
        files: Vec<PathBuf>,
    },
    /// The Release is refused for these Parts: its Download failed, stalled or vanished,
    /// or held no video for them. Decide skips it for them from now on.
    ReleaseRefused {
        job_id: JobId,
        title: Title,
        /// The Want the Job is for; none for an upgrade.
        want_id: Option<WantId>,
        parts: Vec<Part>,
        release_id: ReleaseId,
        release_name: String,
        reason: String,
        /// None on rows logged before it.
        #[serde(default)]
        cause: Option<RefusalCause>,
    },
    /// Too many Releases in a row were refused for the Part; nothing searches it until
    /// someone clears its Refusals. `reason` says how many and why, once.
    PartNeedsHelp {
        job_id: JobId,
        title: Title,
        /// The Want the Job is for; none for an upgrade.
        want_id: Option<WantId>,
        part: Part,
        reason: String,
        /// The Releases given up on in a row, newest first.
        #[serde(default)]
        release_names: Vec<String>,
    },
    /// A person or agent cleared the Part's Refusals, taking it out of `needs_help`.
    RefusalCleared {
        /// The Caller, as `Caller` displays.
        by: String,
        title: Title,
        part: Part,
        cleared: u32,
    },
    /// A Job placed the Part in the Library: the Announce stage.
    PartAvailable {
        title: Title,
        part: Part,
    },
    /// The Placement script named no known Root for the Title, so it went to the default.
    PlacementDefaulted {
        title: Title,
        root_id: RootId,
        reason: String,
    },
    /// A scan of one Root finished. One per Root, never one per file: a first scan adopts
    /// hundreds of films at once.
    LibraryScanned {
        root_id: RootId,
        /// Titles that got a newly adopted media file.
        titles: u32,
        adopted: u32,
        /// Files already recorded by an earlier scan or placement.
        known: u32,
        unmatched: u32,
        /// Media files found missing from disk and marked gone.
        #[serde(default)]
        gone: u32,
        /// Titles given the Library's `adopted_profile`, from any Root.
        #[serde(default)]
        profiled: u32,
    },
    /// A person said what a file the scan left alone is: it is a media file of `title` now.
    LibraryAdopted {
        /// The Caller, as `Caller` displays.
        by: String,
        root_id: RootId,
        /// Relative to the Root.
        path: String,
        title: Title,
    },
    /// A person said a path is not media: no scan lists or adopts it again.
    LibraryIgnored {
        /// The Caller, as `Caller` displays.
        by: String,
        root_id: RootId,
        path: String,
    },
    /// An Indexer's Feed moved past what one poll reads: Releases since `since` may have
    /// been missed, so the comb runs faster for a while.
    FeedGap {
        indexer_id: IndexerId,
        /// RFC 3339, UTC: the last poll that read the Feed up to its Cursor.
        since: Option<String>,
        /// Pages read without reaching the Cursor.
        pages: u32,
    },
    /// The Indexer turned down a Release link (401 or 403), usually a wrong or expired
    /// key. Its Jobs wait rather than refuse; logged once per reason, until a grab from it
    /// works.
    IndexerFailing {
        indexer_id: IndexerId,
        reason: String,
    },
    /// A Sink cannot send: logged once per reason until it sends again. `sink_list` shows
    /// its state.
    SinkFailing {
        /// The Sink's Config kind, e.g. `jellyfin_sink`.
        kind: String,
        id: ConfigItemId,
        reason: String,
    },
    /// A copy of the database and the Config directory was written under `backups.dir`.
    BackupCreated {
        /// The Caller, as `Caller` displays; none when the `backup` Schedule made it.
        by: Option<String>,
        /// The Backup's folder name, as `backup_list` shows it.
        backup: String,
        size_bytes: u64,
    },
    /// The `backup` Schedule's run failed; it tries again at its next run.
    BackupFailed {
        reason: String,
    },
    BackupRemoved {
        /// The Caller; none when `backups.keep` let it go.
        by: Option<String>,
        /// The Backup's folder name, as `backup_list` shows it.
        backup: String,
    },
    /// Retention deleted Events and finished Jobs older than `events.keep_days` and
    /// `jobs.keep_days`.
    HistoryPruned {
        events: u64,
        jobs: u64,
    },
    /// A Schedule's run ended.
    ScheduleRan {
        schedule_id: ScheduleId,
        /// The Schedule's name, e.g. `library_scan`.
        schedule: ScheduleName,
        run_id: ScheduleRunId,
        /// The Caller of `schedule_run`; none when it ran on time.
        by: Option<String>,
        /// RFC 3339, UTC.
        started_at: String,
        failed: bool,
        /// What the run did, or why it failed, in a few words.
        outcome: String,
    },
    /// `schedule_set` switched a Schedule on or off or retimed it.
    ScheduleChanged {
        schedule_id: ScheduleId,
        schedule: ScheduleName,
        by: String,
        on: bool,
        when: When,
        /// RFC 3339, UTC; absent while off.
        next_run_at: Option<String>,
    },
    /// Onboarding was skipped.
    OnboardingSkipped {
        by: String,
    },
    /// `takeover` applied what Radarr or Sonarr monitor: one Event per run, with counts.
    TakeoverApplied {
        /// The Caller, as `Caller` displays.
        by: String,
        /// Titles in the Library that got a Profile or follow choice.
        titles_set: u32,
        /// Unmonitored Titles in the Library set to never upgrade.
        #[serde(default)]
        never_upgrade: u32,
        wants_added: u32,
        wants_changed: u32,
        unchanged: u32,
        /// Unmonitored, or removed from the Library.
        skipped: u32,
        /// Every Title and Want it changed, so open pages can tell.
        title_ids: Vec<TitleId>,
        want_ids: Vec<WantId>,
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
            Self::WantChanged { .. } => "want_changed",
            Self::WantFulfilled { .. } => "want_fulfilled",
            Self::WantCancelled { .. } => "want_cancelled",
            Self::TitleChanged { .. } => "title_changed",
            Self::TagAdded { .. } => "tag_added",
            Self::TagRemoved { .. } => "tag_removed",
            Self::TitleRemoved { .. } => "title_removed",
            Self::WarningRaised { .. } => "warning_raised",
            Self::WarningAnswered { .. } => "warning_answered",
            Self::WarningClosed { .. } => "warning_closed",
            Self::WarningDismissed { .. } => "warning_dismissed",
            Self::ConfigApplied { .. } => "config_applied",
            Self::ReleaseChosen { .. } => "release_chosen",
            Self::ReleaseGrabbed { .. } => "release_grabbed",
            Self::ReleasePlaced { .. } => "release_placed",
            Self::ReleaseRefused { .. } => "release_refused",
            Self::PartNeedsHelp { .. } => "part_needs_help",
            Self::RefusalCleared { .. } => "refusal_cleared",
            Self::PartAvailable { .. } => "part_available",
            Self::PlacementDefaulted { .. } => "placement_defaulted",
            Self::LibraryScanned { .. } => "library_scanned",
            Self::LibraryAdopted { .. } => "library_adopted",
            Self::LibraryIgnored { .. } => "library_ignored",
            Self::FeedGap { .. } => "feed_gap",
            Self::IndexerFailing { .. } => "indexer_failing",
            Self::SinkFailing { .. } => "sink_failing",
            Self::BackupCreated { .. } => "backup_created",
            Self::BackupFailed { .. } => "backup_failed",
            Self::BackupRemoved { .. } => "backup_removed",
            Self::HistoryPruned { .. } => "history_pruned",
            Self::TakeoverApplied { .. } => "takeover_applied",
            Self::ScheduleRan { .. } => "schedule_ran",
            Self::ScheduleChanged { .. } => "schedule_changed",
            Self::OnboardingSkipped { .. } => "onboarding_skipped",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::{ProfileId, TitleId};
    use crate::title::{Kind, Title};
    use crate::want::{Scope, WantProgress};

    fn dune() -> Title {
        Title {
            id: TitleId::generate(),
            kind: Kind::Film,
            name: "Dune".into(),
            year: None,
            ids: Default::default(),
            poster: None,
            aliases: Vec::new(),
            profile_id: None,
            never_upgrade: false,
            follow: false,
            removed: false,
            needs_pick: false,
            tags: Vec::new(),
            show_type: None,
        }
    }

    #[test]
    fn name_is_the_serde_tag() {
        let event = Event::WantAdded {
            want: Want {
                id: WantId::generate(),
                title: dune(),
                scope: Scope::default(),
                profile_id: ProfileId::new("hd"),
                matched: false,
                progress: WantProgress::default(),
                state: crate::want::WantState::Missing,
                live: false,
                would_take: Vec::new(),
                added_at: "2026-12-11T00:00:00Z".into(),
                searched_at: None,
                comb_due_at: None,
                missed: Vec::new(),
                collecting: Vec::new(),
            },
        };
        assert_eq!(serde_json::json!(event)["name"], event.name());
    }

    #[test]
    fn config_applied_logged_without_by_still_reads() {
        let event: Event =
            serde_json::from_str(r#"{"name":"config_applied","changes":[]}"#).unwrap();
        assert!(matches!(event, Event::ConfigApplied { by, .. } if by.is_empty()));
    }

    #[test]
    fn release_refused_logged_without_cause_still_reads() {
        let payload = serde_json::json!({
            "name": "release_refused",
            "job_id": JobId::generate(),
            "title": dune(),
            "want_id": null,
            "parts": [],
            "release_id": ReleaseId::of(&IndexerId::new("tracker"), "Dune.2021.1080p"),
            "release_name": "Dune.2021.1080p",
            "reason": "stalled",
        });
        let event: Event = serde_json::from_value(payload).unwrap();
        assert!(matches!(event, Event::ReleaseRefused { cause: None, .. }));
    }
}
