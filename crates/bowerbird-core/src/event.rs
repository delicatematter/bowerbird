use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::DecidedBy;
use crate::Word;
use crate::config::ConfigChange;
use crate::id::{
    ConfigItemId, IndexerId, JobId, MediaPathId, ReleaseId, ScheduleId, ScheduleRunId, TitleId,
    TokenId, UserId, WantId,
};
use crate::library::LibraryPath;
use crate::parsed_release::Quality;
use crate::part::Part;
use crate::plugin::ClientDownloadId;
use crate::refusal_cause::RefusalCause;
use crate::schedule::{RunCause, ScheduleName};
use crate::span::Span;
use crate::tag::Tag;
use crate::title::Title;
use crate::want::{PartChange, Want};
use crate::warning::{Warning, WarningAnswer};

/// A Library file a placement replaced, as it was before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReplacedFile {
    /// None: recorded by an older build, when a replaced file did not name its Media path.
    pub media_path_id: Option<MediaPathId>,
    pub path: LibraryPath,
    pub quality: Quality,
    pub bytes: u64,
}

/// The constant that decided a choice and how many Releases were acceptable (BEHAVIORS 4.54).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChosenWhy {
    pub decided_by: Word<DecidedBy>,
    /// Distinct names among the accepted, the chosen included.
    pub acceptable: usize,
}

/// Something that happened. Variants carry a snapshot, so a Sink or a reader of the event
/// log never has to look the row up again (it may have changed since).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "name", rename_all = "snake_case")]
pub enum Event {
    WantAdded {
        /// The Caller, as `Caller` displays; none when Bowerbird did it.
        by: Option<String>,
        want: Want,
    },
    /// A metadata source filled in the Title and its Parts; the Want left `pending`.
    WantMatched {
        /// The Caller, as `Caller` displays; none when Bowerbird did it.
        by: Option<String>,
        want: Want,
    },
    /// The Want's Scope changed and Parts moved into or out of `skipped`.
    WantRescoped {
        /// The Caller, as `Caller` displays; none when Bowerbird did it.
        by: Option<String>,
        want: Want,
        unskipped: Vec<PartChange>,
        skipped: Vec<PartChange>,
    },
    /// The Want changed: its Profile (and with it its Title's), or needs a match.
    WantChanged {
        /// The Caller, as `Caller` displays; none when Bowerbird did it.
        by: Option<String>,
        want: Want,
        /// What changed and what it did, e.g. `profile hd → 4k · searching 1 for better`.
        change: String,
    },
    /// The Want became done: nothing more can come into its Scope and every Part it counts
    /// is in the Library. Logged once each time. `parts` are what it got, as they are now.
    WantFulfilled {
        want: Want,
        parts: Vec<Part>,
    },
    /// The Want is gone; what is in the Library stays.
    WantCanceled {
        /// The Caller, as `Caller` displays.
        by: String,
        want: Want,
    },
    /// A Title changed: its Profile, a match of one a scan adopted,
    /// several it could be, or a refresh that changed its name, Tags or poster.
    TitleChanged {
        /// The Caller, as `Caller` displays; none when Bowerbird did it.
        by: Option<String>,
        title: Title,
        /// What changed, in words: a new Profile and what it did, as `want_changed` says it
        /// (`profile hd → 4k · searching 1 for better`), `locked on`, `matched`,
        /// `renamed from <old> · tagged <new> · untagged <gone> · new poster`.
        change: String,
    },
    /// A person or agent gave the Title the Tag; `title` is after the change.
    TagAdded {
        /// The Caller, as `Caller` displays.
        by: String,
        title: Title,
        tag: Tag,
    },
    /// A person or agent took the Tag away; no Tag rule brings it back.
    TagRemoved {
        /// The Caller, as `Caller` displays.
        by: String,
        title: Title,
        tag: Tag,
    },
    /// Taken out of the Library; any Want for it is gone.
    TitleRemoved {
        /// The Caller, as `Caller` displays.
        by: String,
        title: Title,
        /// Its files were deleted from disk, as `storage.delete_files_of_removed_titles` permits.
        files_deleted: bool,
        /// The files deleted, absolute; empty when none were.
        files: Vec<PathBuf>,
        /// Files the Guard refused to delete, each with why; they stay on disk.
        kept: Vec<String>,
        /// The Tidy rule that deleted it, by name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rule: Option<String>,
    },
    /// One of two files for one film or episode kept, the others taken out of the Library.
    FileKept {
        /// The Caller, as `Caller` displays.
        by: String,
        /// The kept file's Title.
        title: Title,
        media_path_id: MediaPathId,
        /// The kept file, relative to its Media path.
        path: String,
        /// The files taken out, relative to their Media paths.
        dropped: Vec<String>,
        /// They were deleted from disk; otherwise they stay and are ignored.
        files_deleted: bool,
        /// The files deleted, absolute; empty when none were, or when logged by an older build.
        #[serde(default)]
        files: Vec<PathBuf>,
    },
    /// Seasons no longer wanted, their files deleted from disk by a person.
    SeasonsDeleted {
        /// The Caller, as `Caller` displays.
        by: String,
        title: Title,
        seasons: Vec<u32>,
        /// The files deleted, absolute.
        files: Vec<PathBuf>,
        /// Files the Guard refused to delete, each with why; they stay on disk.
        kept: Vec<String>,
    },
    /// Moved to another Media path by Move to.
    TitleMoved {
        /// The Caller, as `Caller` displays.
        by: String,
        title: Title,
        from: MediaPathId,
        to: MediaPathId,
        /// The Title's folder before and after the move, absolute; the Media path's own when it
        /// had no file.
        from_folder: PathBuf,
        to_folder: PathBuf,
        /// 0 when it had none: only its Media path changed.
        files: u32,
        /// Copied to another file system, then the old files deleted; else one rename.
        copied: bool,
    },
    WarningRaised {
        warning: Warning,
    },
    WarningAnswered {
        /// The Caller, as `Caller` displays.
        by: String,
        warning: Warning,
        answer: WarningAnswer,
    },
    /// Closed without an answer: what it asked about settled itself, as a file that came back.
    WarningClosed {
        warning: Warning,
    },
    /// Left out of the Warnings count; still open and answerable.
    WarningDismissed {
        /// The Caller, as `Caller` displays.
        by: String,
        warning: Warning,
    },
    /// A dismissed Warning a person brought back.
    WarningRestored {
        /// The Caller, as `Caller` displays.
        by: String,
        warning: Warning,
    },
    ConfigApplied {
        /// The Caller who saved it, as `Caller` displays.
        by: String,
        changes: Vec<ConfigChange>,
    },
    /// `settings_save` saved these settings; one that changes a running value restarts `serve`.
    SettingsSaved {
        /// The Caller, as `Caller` displays.
        by: String,
        /// Dotted keys as the save named them.
        keys: Vec<String>,
        /// Each setting under `keys` with its value before and after. Empty in Events logged
        /// by an older build.
        #[serde(default)]
        values: Vec<crate::config::ChangedValue>,
    },
    /// A Secret was set by `settings_save`; the Event never holds its value.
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
    /// MCP login or `token_add` made a Token; the Event never holds its value.
    TokenAdded {
        /// The User who allowed or made it, as `Caller` displays.
        by: String,
        token_id: TokenId,
        /// The Token's name: the agent's, or as typed.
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
    /// `user_remove` removed a User with their Sessions and Tokens. Activity names the
    /// User's earlier Events from it.
    UserRemoved {
        /// The Caller, as `Caller` displays.
        by: String,
        user_id: UserId,
        /// What Activity called them: their display name, else their email.
        user_name: String,
    },
    /// `user_add` added a User, or OIDC did at their first sign-in: then `by` is that User.
    UserAdded {
        /// The Caller, as `Caller` displays.
        by: String,
        user_id: UserId,
        /// The User's email.
        user: String,
        /// What Activity called them when added, as `user_removed`'s. None: logged before
        #[serde(default, skip_serializing_if = "Option::is_none")]
        user_name: Option<String>,
    },
    /// `user_set` changed a User; the Event never holds a password.
    UserChanged {
        /// The Caller, as `Caller` displays.
        by: String,
        user_id: UserId,
        /// The User's email.
        user: String,
        /// What Activity called them before the change, as `user_removed`'s. None: logged
        /// by an older build.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        user_name: Option<String>,
        /// The new display name, when it changed.
        display_name: Option<String>,
        /// The password changed.
        password: bool,
    },
    /// Decide chose the Release a Job grabs, or a person picked it.
    ReleaseChosen {
        /// The Caller who picked it, as `Caller` displays; none when Decide chose it.
        by: Option<String>,
        job_id: JobId,
        title: Title,
        /// The Want the Job is for; none for an upgrade of a Title with no Want.
        want_id: Option<WantId>,
        /// Every Part the Release holds that the Job takes.
        parts: Vec<Part>,
        release_id: ReleaseId,
        release_name: String,
        /// Why Decide chose it, from the Job's `chosen` step. None: a person's pick, or
        /// logged by an older build.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<ChosenWhy>,
    },
    /// In Shadow, the Release a Job would fetch: nothing was fetched or added (invariant 7).
    /// Why the others lost is in the Job's steps.
    ReleaseShadowed {
        job_id: JobId,
        title: Title,
        /// The Want the Job is for; none for an upgrade of a Title with no Want.
        want_id: Option<WantId>,
        parts: Vec<Part>,
        release_id: ReleaseId,
        release_name: String,
        indexer_id: IndexerId,
        /// `Level 1, 2160p`, from Decide's step; none when no step of the Job judged it.
        level_name: Option<String>,
        /// Read from the name; `size` is bytes per Part.
        quality: Quality,
        /// The Release's bytes, when the Tracker said.
        size: Option<u64>,
        /// The name of the same Job's earlier Shadow choice, which this better one replaces.
        replaces: Option<String>,
    },
    /// Fetch handed the Release to the download client.
    ReleaseGrabbed {
        job_id: JobId,
        title: Title,
        /// The Want the Job is for; none for an upgrade of a Title with no Want.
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
        /// The Want the Job is for; none for an upgrade of a Title with no Want.
        want_id: Option<WantId>,
        parts: Vec<Part>,
        release_id: ReleaseId,
        release_name: String,
        /// The files placed, absolute, as Bowerbird sees them.
        files: Vec<PathBuf>,
        /// The Library files an upgrade's placement replaced. None: logged by an older build,
        /// when a placement did not name them.
        replaced: Option<Vec<ReplacedFile>>,
    },
    /// The Release is refused for these Parts: its Download failed, stalled or vanished,
    /// or held no video for them. Decide skips it for them from now on.
    ReleaseRefused {
        /// The Caller who canceled its Download, as `Caller` displays; none when Bowerbird
        /// refused it.
        by: Option<String>,
        job_id: JobId,
        title: Title,
        /// The Want the Job is for; none for an upgrade of a Title with no Want.
        want_id: Option<WantId>,
        parts: Vec<Part>,
        release_id: ReleaseId,
        release_name: String,
        reason: String,
        cause: RefusalCause,
    },
    /// A running Download was removed for another Release found for its Parts, and `replacement`
    /// downloads instead. `release_name` is refused for them, but for cause `bettered`.
    DownloadReplaced {
        job_id: JobId,
        title: Title,
        /// The Want the Job is for; none for an upgrade of a Title with no Want.
        want_id: Option<WantId>,
        parts: Vec<Part>,
        release_id: ReleaseId,
        release_name: String,
        reason: String,
        cause: RefusalCause,
        replacement: String,
    },
    /// Logged by an older build, when too many Releases refused in a row stopped a Part's
    /// search; no longer logged.
    PartNeedsHelp {
        job_id: JobId,
        title: Title,
        /// The Want the Job is for; none for an upgrade of a Title with no Want.
        want_id: Option<WantId>,
        part: Part,
        reason: String,
        /// The Releases refused in a row, newest first.
        release_names: Vec<String>,
    },
    /// A person or agent cleared the Part's Refusals. With none cleared, an earlier build took it
    /// out of `needs_help`.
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
    /// A scan of one Media path finished. One per Media path, never one per file: a first scan
    /// adopts hundreds of films at once.
    LibraryScanned {
        /// The Caller of `library_scan`; `None` when Bowerbird scanned on its own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        by: Option<String>,
        media_path_id: MediaPathId,
        /// Titles that got a newly adopted media file.
        titles: u32,
        adopted: u32,
        /// Files already recorded by an earlier scan or placement.
        known: u32,
        unmatched: u32,
        /// Media files found missing from disk and marked gone.
        gone: u32,
        /// Titles an earlier version's scan gave a Profile; 0 since.
        profiled: u32,
        /// Files found replaced at their own path, as they were recorded; what is there now
        /// counts in `adopted`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        replaced: Vec<ReplacedFile>,
    },
    /// A person said what a file the scan left alone is: it is a media file of `title` now.
    LibraryAdopted {
        /// The Caller, as `Caller` displays.
        by: String,
        media_path_id: MediaPathId,
        /// Relative to the Media path.
        path: String,
        title: Title,
    },
    /// A person said a path is not media: no scan lists or adopts it again.
    LibraryIgnored {
        /// The Caller, as `Caller` displays.
        by: String,
        media_path_id: MediaPathId,
        path: String,
    },
    /// A person took an ignore back: the next scan lists the path again.
    LibraryUnignored {
        /// The Caller, as `Caller` displays.
        by: String,
        media_path_id: MediaPathId,
        path: String,
    },
    /// An Indexer's Feed moved past what one poll reads, by 2 hours or more: Releases since
    /// `since` may have been missed.
    FeedGap {
        indexer_id: IndexerId,
        /// RFC 3339, UTC: the last poll that read the Feed up to its Cursor.
        since: Option<String>,
        /// Pages read without reaching the Cursor.
        pages: u32,
    },
    /// A person or agent ran `indexer_test` with secret values, which it may send to `hosts`.
    IndexerTested {
        /// The Caller, as `Caller` displays.
        by: String,
        indexer_id: IndexerId,
        hosts: Vec<String>,
        /// The Tracker or its Adapter as given in the call, not as saved.
        unsaved: bool,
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
        /// Not `id`, which is the Event's own beside it in a [`crate::LoggedEvent`].
        #[serde(alias = "id")]
        sink_id: ConfigItemId,
        reason: String,
    },
    /// Retention deleted Events and finished Jobs older than `pruning.keep_activity` and
    /// `pruning.keep_jobs`.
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
        /// What started it, when neither its time nor a Caller did.
        cause: Option<RunCause>,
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
        #[serde(alias = "on")]
        enabled: bool,
        #[serde(deserialize_with = "crate::schedule::read_when")]
        when: Span,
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
        /// The Caller, as `Caller` displays; none when Bowerbird did it.
        by: Option<String>,
        films: u32,
        shows: u32,
        titles_added: u32,
        wants_added: u32,
        /// Set Locked.
        titles_set: u32,
        files_adopted: u32,
        files_outside: u32,
        tags_added: u32,
    },
    /// A `title_refresh` of every show ended. Only stored rows hold it: nothing logs it.
    ShowsRefreshed {
        /// The Caller, as `Caller` displays.
        by: String,
        refreshed: u32,
        /// Parts added to them.
        added: u32,
        /// Parts whose release dates changed.
        redated: u32,
        failed: Vec<RefreshFailure>,
    },
}

/// A show a refresh of every show could not refresh: the source did not answer for it, or
/// the store refused its answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RefreshFailure {
    pub title_id: TitleId,
    pub name: String,
    pub error: String,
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
            Self::WantCanceled { .. } => "want_canceled",
            Self::TitleChanged { .. } => "title_changed",
            Self::TagAdded { .. } => "tag_added",
            Self::TagRemoved { .. } => "tag_removed",
            Self::TitleRemoved { .. } => "title_removed",
            Self::FileKept { .. } => "file_kept",
            Self::SeasonsDeleted { .. } => "seasons_deleted",
            Self::TitleMoved { .. } => "title_moved",
            Self::WarningRaised { .. } => "warning_raised",
            Self::WarningAnswered { .. } => "warning_answered",
            Self::WarningClosed { .. } => "warning_closed",
            Self::WarningDismissed { .. } => "warning_dismissed",
            Self::WarningRestored { .. } => "warning_restored",
            Self::ConfigApplied { .. } => "config_applied",
            Self::ReleaseChosen { .. } => "release_chosen",
            Self::ReleaseShadowed { .. } => "release_shadowed",
            Self::ReleaseGrabbed { .. } => "release_grabbed",
            Self::ReleasePlaced { .. } => "release_placed",
            Self::ReleaseRefused { .. } => "release_refused",
            Self::DownloadReplaced { .. } => "download_replaced",
            Self::PartNeedsHelp { .. } => "part_needs_help",
            Self::RefusalCleared { .. } => "refusal_cleared",
            Self::PartAvailable { .. } => "part_available",
            Self::LibraryScanned { .. } => "library_scanned",
            Self::LibraryAdopted { .. } => "library_adopted",
            Self::LibraryIgnored { .. } => "library_ignored",
            Self::LibraryUnignored { .. } => "library_unignored",
            Self::FeedGap { .. } => "feed_gap",
            Self::IndexerTested { .. } => "indexer_tested",
            Self::SignInHoldCleared { .. } => "sign_in_hold_cleared",
            Self::SinkFailing { .. } => "sink_failing",
            Self::HistoryPruned { .. } => "history_pruned",
            Self::ImportFinished { .. } => "import_finished",
            Self::ShowsRefreshed { .. } => "shows_refreshed",
            Self::ScheduleRan { .. } => "schedule_ran",
            Self::ScheduleChanged { .. } => "schedule_changed",
            Self::OnboardingSkipped { .. } => "onboarding_skipped",
            Self::SettingsSaved { .. } => "settings_saved",
            Self::SecretSaved { .. } => "secret_saved",
            Self::SecretRemoved { .. } => "secret_removed",
            Self::TokenAdded { .. } => "token_added",
            Self::TokenRevoked { .. } => "token_revoked",
            Self::UserRemoved { .. } => "user_removed",
            Self::UserAdded { .. } => "user_added",
            Self::UserChanged { .. } => "user_changed",
        }
    }

    /// The Caller who caused it, as `Caller` displays; `None` when Bowerbird did it itself.
    pub fn by(&self) -> Option<&str> {
        match self {
            Self::TagAdded { by, .. }
            | Self::TagRemoved { by, .. }
            | Self::WarningDismissed { by, .. }
            | Self::WarningRestored { by, .. }
            | Self::ConfigApplied { by, .. }
            | Self::SettingsSaved { by, .. }
            | Self::SecretSaved { by, .. }
            | Self::SecretRemoved { by, .. }
            | Self::TokenAdded { by, .. }
            | Self::TokenRevoked { by, .. }
            | Self::UserRemoved { by, .. }
            | Self::UserAdded { by, .. }
            | Self::UserChanged { by, .. }
            | Self::RefusalCleared { by, .. }
            | Self::IndexerTested { by, .. }
            | Self::SignInHoldCleared { by, .. }
            | Self::LibraryAdopted { by, .. }
            | Self::LibraryIgnored { by, .. }
            | Self::LibraryUnignored { by, .. }
            | Self::ScheduleChanged { by, .. }
            | Self::OnboardingSkipped { by }
            | Self::WantCanceled { by, .. }
            | Self::TitleRemoved { by, .. }
            | Self::FileKept { by, .. }
            | Self::SeasonsDeleted { by, .. }
            | Self::TitleMoved { by, .. }
            | Self::ShowsRefreshed { by, .. }
            | Self::WarningAnswered { by, .. } => Some(by),
            Self::ScheduleRan { by, .. }
            | Self::WantAdded { by, .. }
            | Self::WantMatched { by, .. }
            | Self::WantChanged { by, .. }
            | Self::WantRescoped { by, .. }
            | Self::ImportFinished { by, .. }
            | Self::ReleaseChosen { by, .. }
            | Self::ReleaseRefused { by, .. }
            | Self::TitleChanged { by, .. }
            | Self::LibraryScanned { by, .. } => by.as_deref(),
            Self::WantFulfilled { .. }
            | Self::WarningRaised { .. }
            | Self::WarningClosed { .. }
            | Self::ReleaseShadowed { .. }
            | Self::ReleaseGrabbed { .. }
            | Self::ReleasePlaced { .. }
            | Self::DownloadReplaced { .. }
            | Self::PartNeedsHelp { .. }
            | Self::PartAvailable { .. }
            | Self::FeedGap { .. }
            | Self::SinkFailing { .. }
            | Self::HistoryPruned { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::title::{Kind, Title};
    use crate::want::{Scope, WantProgress};

    /// A `release_chosen` the fixture's first build stored: no `why`.
    const STORED_CHOSEN: &str = r#"{"name":"release_chosen","job_id":"job_0VdiYHxQU2XywSZjz","title":{"id":"title_0VdiXxYJJoSKKTmfK","kind":"film","name":"Salt Meridian","year":2021,"ids":{"tmdb_id":900001,"imdb_id":"tt9000001","tvdb_id":null},"profile_id":"1080p","never_upgrade":false,"follow":false,"removed":false,"needs_pick":false,"tags":["2020s","film"]},"want_id":"want_0VdiXxYJJoSKKTmfL","parts":[],"release_id":"release_kGSUDO0QiTpoja3P0","release_name":"Salt.Meridian.2021.1080p.WEB-DL-GRP"}"#;

    /// An event stored before `why` reads without it, and a new one keeps it.
    #[test]
    fn a_release_chosen_stored_without_why_still_reads() {
        let old: Event = serde_json::from_str(STORED_CHOSEN).expect("a stored event reads");
        let Event::ReleaseChosen { why, .. } = &old else {
            panic!("{old:?}");
        };
        assert_eq!(*why, None);
        assert!(!serde_json::to_string(&old).unwrap().contains("why"));
        let with = STORED_CHOSEN.replace(
            r#""parts":[]"#,
            r#""parts":[],"why":{"decided_by":"level","acceptable":2}"#,
        );
        let Event::ReleaseChosen { why, .. } = serde_json::from_str(&with).unwrap() else {
            panic!("not a release_chosen");
        };
        let why = why.expect("why");
        assert_eq!(why.decided_by, crate::DecidedBy::Level);
        assert_eq!(why.acceptable, 2);
    }

    fn dune() -> Title {
        Title {
            id: TitleId::generate(),
            ..Title::new(Kind::Film, "Dune", None)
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

    /// A `release_placed` logged by an older build has no `replaced` key and still decodes.
    #[test]
    fn an_older_release_placed_decodes() {
        let event = Event::ReleasePlaced {
            job_id: JobId::generate(),
            title: dune(),
            want_id: None,
            parts: Vec::new(),
            release_id: ReleaseId::of(&IndexerId::new("test"), "Dune.2021.1080p.WEB-DL"),
            release_name: "Dune.2021.1080p.WEB-DL".into(),
            files: Vec::new(),
            replaced: Some(Vec::new()),
        };
        let mut body = serde_json::json!(event);
        body.as_object_mut().unwrap().remove("replaced");
        let Event::ReleasePlaced { replaced, .. } = serde_json::from_value(body).unwrap() else {
            panic!("not a release_placed");
        };
        assert_eq!(replaced, None);
    }

    /// A replaced file stored by an older build has no `media_path_id`; its `path` keeps its bytes.
    #[test]
    fn an_older_replaced_file_decodes() {
        let stored = serde_json::json!({
            "path": "Dune (2021)/Dune.mkv",
            "quality": Quality::default(),
            "bytes": 7,
        });
        let file: ReplacedFile = serde_json::from_value(stored.clone()).unwrap();
        assert_eq!(file.media_path_id, None);
        assert_eq!(file.path, LibraryPath::new("Dune (2021)/Dune.mkv"));
        let mut written = serde_json::json!(file);
        written.as_object_mut().unwrap().remove("media_path_id");
        assert_eq!(written, stored);
    }

    /// A `schedule_changed` logged while the switch was `on` still decodes.
    #[test]
    fn an_older_schedule_changed_decodes() {
        let stored = serde_json::json!({
            "name": "schedule_changed",
            "schedule_id": ScheduleId::generate(),
            "schedule": "library_scan",
            "by": "user_a",
            "on": false,
            "when": "7h",
            "next_run_at": null,
        });
        let Event::ScheduleChanged { enabled, .. } = serde_json::from_value(stored).unwrap() else {
            panic!("another Event");
        };
        assert!(!enabled);
    }

    /// A `library_scanned` stored by an older build has no `replaced`: the store is frozen at
    /// 9e687df6.
    #[test]
    fn an_older_library_scanned_decodes() {
        let stored = serde_json::json!({
            "name": "library_scanned",
            "media_path_id": "films",
            "titles": 1,
            "adopted": 1,
            "known": 0,
            "unmatched": 0,
            "gone": 0,
            "profiled": 0,
        });
        let event: Event = serde_json::from_value(stored.clone()).unwrap();
        let Event::LibraryScanned { replaced, .. } = &event else {
            panic!("not a library_scanned");
        };
        assert!(replaced.is_empty());
        assert_eq!(serde_json::json!(event), stored);
    }

    /// User Events stored by an older build have no `user_name` and decode without a rewrite.
    #[test]
    fn older_user_events_decode() {
        for stored in [
            serde_json::json!({"name": "user_added", "by": "user_a", "user_id": "user_0VdmV2s9Qk3RtYbZa",
                "user": "bob@example.com"}),
            serde_json::json!({"name": "user_changed", "by": "user_a", "user_id": "user_0VdmV2s9Qk3RtYbZa",
                "user": "bob@example.com", "display_name": "Bob", "password": false}),
        ] {
            let event: Event = serde_json::from_value(stored.clone()).unwrap();
            let (Event::UserAdded { user_name, .. } | Event::UserChanged { user_name, .. }) =
                &event
            else {
                panic!("not a user Event");
            };
            assert_eq!(user_name, &None);
            assert_eq!(serde_json::json!(event), stored);
        }
    }
}
