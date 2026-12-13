use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::ConfigChange;
use crate::id::{
    ConfigItemId, IndexerId, JobId, ReleaseId, RootId, ScheduleId, ScheduleRunId, TokenId, WantId,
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
        /// The Caller, as `Caller` displays; none when Bowerbird did it, or logged before #653.
        by: Option<String>,
        want: Want,
    },
    /// A metadata source filled in the Title and its Parts; the Want left `pending`.
    WantMatched {
        /// The Caller, as `Caller` displays; none when Bowerbird did it, or logged before #653.
        by: Option<String>,
        want: Want,
    },
    /// The Want's Scope changed and Parts moved into or out of `skipped`.
    WantRescoped {
        /// The Caller, as `Caller` displays; none when logged before #653.
        by: Option<String>,
        want: Want,
        unskipped: Vec<PartChange>,
        skipped: Vec<PartChange>,
    },
    /// The Want changed: its Profile (and with it its Title's), or needs a pick.
    WantChanged {
        /// The Caller, as `Caller` displays; none when Bowerbird did it, or logged before #653.
        by: Option<String>,
        want: Want,
        /// What changed and what it did, e.g. `profile 4k → hd · choosing`.
        change: String,
        /// When a Job the change judged again chooses, the earliest if several; `change`
        /// then ends in `choosing`.
        choose_at: Option<String>,
    },
    /// The last Part the Want asked for is in the Library and the Want is gone. `parts`
    /// are what it got, as they are now.
    WantFulfilled {
        want: Want,
        parts: Vec<Part>,
    },
    /// The Want is gone; what is in the Library stays.
    WantCancelled {
        /// The Caller, as `Caller` displays; none when logged before #653.
        by: Option<String>,
        want: Want,
    },
    /// A Title changed outside a Want: its Profile or follow choice, or the metadata
    /// source matched one a scan adopted, or found several it could be.
    TitleChanged {
        /// The Caller, as `Caller` displays; none when Bowerbird did it, or logged before #653.
        by: Option<String>,
        title: Title,
        /// What changed, in words: a new Profile and what it did, as `want_changed` says it
        /// (`profile hd → 4k · searching 1 for better`), `follow on`, `matched`. Absent or
        /// null when logged before #668.
        change: Option<String>,
        /// As `want_changed`'s.
        choose_at: Option<String>,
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
        /// The Caller, as `Caller` displays; none when logged before #653.
        by: Option<String>,
        title: Title,
        /// Its files were deleted from disk, as `engine.delete_removed_files` permits.
        files_deleted: bool,
        /// The files deleted, absolute; empty when none were.
        files: Vec<PathBuf>,
        /// Files the Guard refused to delete, each with why; they stay on disk.
        kept: Vec<String>,
    },
    WarningRaised {
        warning: Warning,
    },
    WarningAnswered {
        /// The Caller, as `Caller` displays; none when logged before #653.
        by: Option<String>,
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
        /// The Caller who applied it, as `Caller` displays.
        by: String,
        changes: Vec<ConfigChange>,
    },
    /// `settings_save` saved these settings; one that changes a running value restarts `serve`.
    SettingsSaved {
        /// The Caller, as `Caller` displays.
        by: String,
        /// Dotted keys, without their values.
        keys: Vec<String>,
    },
    /// A Secret was set, by `secret_set` or `settings_save`; the Event never holds its value.
    SecretSaved {
        /// The Caller, as `Caller` displays.
        by: String,
        secret: String,
    },
    /// `secret_remove` deleted a Secret.
    SecretRemoved {
        /// The Caller, as `Caller` displays.
        by: String,
        secret: String,
    },
    /// MCP login made a Token; the Event never holds its value.
    TokenAdded {
        /// The User who allowed it, as `Caller` displays.
        by: String,
        token_id: TokenId,
        /// The Token's name: the agent's.
        token: String,
        /// The email of the User it signs in as.
        user: String,
    },
    /// `token_remove` revoked a Token.
    TokenRevoked {
        /// The Caller, as `Caller` displays.
        by: String,
        token_id: TokenId,
        /// The Token's name: the agent's.
        token: String,
        /// The email of the User it signed in as.
        user: String,
    },
    /// Decide chose the Release a Job grabs.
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
        release_id: ReleaseId,
        release_name: String,
        /// The files placed, absolute, as Bowerbird sees them.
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
        cause: RefusalCause,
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
        /// The Releases refused in a row, newest first.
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
    /// A Job placed the Part in the Library.
    PartAvailable {
        title: Title,
        part: Part,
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
        gone: u32,
        /// Titles given the Library's `adopted_profile`, from any Root.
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
    /// A person or agent cleared the Indexer's Sign-in hold: its next Feed poll or search
    /// signs in once.
    SignInHoldCleared {
        /// The Caller, as `Caller` displays.
        by: String,
        indexer_id: IndexerId,
    },
    /// A Sink cannot send: logged once per reason until it sends again. `sink_list` shows
    /// its state.
    SinkFailing {
        /// The Sink's Config kind, e.g. `jellyfin_sink`.
        kind: String,
        id: ConfigItemId,
        reason: String,
    },
    /// Retention deleted Events and finished Jobs older than `retention.events_days` and
    /// `retention.jobs_days`.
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
    /// An import from Radarr or Sonarr ended having changed something: one Event per run,
    /// with counts.
    ImportFinished {
        /// The Caller, as `Caller` displays.
        by: String,
        films: u32,
        shows: u32,
        titles_added: u32,
        wants_added: u32,
        /// Given the Profile, or set never to upgrade.
        titles_set: u32,
        files_adopted: u32,
        files_outside: u32,
        tags_added: u32,
    },
    /// A logged Event this build cannot decode, read in its place so one bad row does not
    /// fail the whole read. Never logged.
    Unreadable {
        /// The `name` it was logged under.
        stored_name: String,
        /// Why it did not decode.
        error: String,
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
            Self::LibraryScanned { .. } => "library_scanned",
            Self::LibraryAdopted { .. } => "library_adopted",
            Self::LibraryIgnored { .. } => "library_ignored",
            Self::FeedGap { .. } => "feed_gap",
            Self::SignInHoldCleared { .. } => "sign_in_hold_cleared",
            Self::SinkFailing { .. } => "sink_failing",
            Self::HistoryPruned { .. } => "history_pruned",
            Self::ImportFinished { .. } => "import_finished",
            Self::ScheduleRan { .. } => "schedule_ran",
            Self::ScheduleChanged { .. } => "schedule_changed",
            Self::OnboardingSkipped { .. } => "onboarding_skipped",
            Self::SettingsSaved { .. } => "settings_saved",
            Self::SecretSaved { .. } => "secret_saved",
            Self::SecretRemoved { .. } => "secret_removed",
            Self::TokenAdded { .. } => "token_added",
            Self::TokenRevoked { .. } => "token_revoked",
            Self::Unreadable { .. } => "unreadable",
        }
    }

    /// The Caller who caused it, as `Caller` displays; `None` when Bowerbird did it itself.
    pub fn by(&self) -> Option<&str> {
        match self {
            Self::TagAdded { by, .. }
            | Self::TagRemoved { by, .. }
            | Self::WarningDismissed { by, .. }
            | Self::ConfigApplied { by, .. }
            | Self::SettingsSaved { by, .. }
            | Self::SecretSaved { by, .. }
            | Self::SecretRemoved { by, .. }
            | Self::TokenAdded { by, .. }
            | Self::TokenRevoked { by, .. }
            | Self::RefusalCleared { by, .. }
            | Self::SignInHoldCleared { by, .. }
            | Self::LibraryAdopted { by, .. }
            | Self::LibraryIgnored { by, .. }
            | Self::ScheduleChanged { by, .. }
            | Self::OnboardingSkipped { by }
            | Self::ImportFinished { by, .. } => Some(by),
            Self::ScheduleRan { by, .. }
            | Self::WantAdded { by, .. }
            | Self::WantMatched { by, .. }
            | Self::WantRescoped { by, .. }
            | Self::WantChanged { by, .. }
            | Self::WantCancelled { by, .. }
            | Self::TitleChanged { by, .. }
            | Self::TitleRemoved { by, .. }
            | Self::WarningAnswered { by, .. } => by.as_deref(),
            Self::WantFulfilled { .. }
            | Self::WarningRaised { .. }
            | Self::WarningClosed { .. }
            | Self::ReleaseChosen { .. }
            | Self::ReleaseGrabbed { .. }
            | Self::ReleasePlaced { .. }
            | Self::ReleaseRefused { .. }
            | Self::PartNeedsHelp { .. }
            | Self::PartAvailable { .. }
            | Self::LibraryScanned { .. }
            | Self::FeedGap { .. }
            | Self::SinkFailing { .. }
            | Self::HistoryPruned { .. }
            | Self::Unreadable { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::TitleId;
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

    fn want() -> Want {
        Want {
            id: WantId::generate(),
            title: dune(),
            scope: Scope::default(),
            matched: false,
            progress: WantProgress::default(),
            state: crate::want::WantState::Missing,
            added_at: "2026-12-11T00:00:00Z".into(),
        }
    }

    #[test]
    fn name_is_the_serde_tag() {
        let event = Event::WantAdded {
            by: Some("user_a".into()),
            want: want(),
        };
        assert_eq!(serde_json::json!(event)["name"], event.name());
    }

    #[test]
    fn an_event_logged_before_its_caller_was_kept_names_no_one() {
        let mut stored = serde_json::json!(Event::WantAdded {
            by: Some("user_a".into()),
            want: want(),
        });
        stored.as_object_mut().unwrap().remove("by");
        let event: Event = serde_json::from_value(stored).unwrap();
        assert_eq!(event.by(), None);
    }

    /// #711: `change` came with #668; `title_changed` Events logged before it lack the key.
    #[test]
    fn a_title_changed_logged_before_its_change_reads() {
        let mut stored = serde_json::json!(Event::TitleChanged {
            by: None,
            title: dune(),
            change: Some("matched".into()),
            choose_at: None,
        });
        stored.as_object_mut().unwrap().remove("change");
        let event: Event = serde_json::from_value(stored).unwrap();
        let Event::TitleChanged { change, .. } = event else {
            panic!("{event:?}");
        };
        assert_eq!(change, None);
    }
}
