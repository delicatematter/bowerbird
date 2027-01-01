use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::DecidedBy;
use crate::Word;
use crate::config::ConfigChange;
use crate::id::{
    ConfigItemId, IndexerId, JobId, MediaPathId, ReleaseId, ScheduleId, ScheduleRunId, TokenId,
    UserId, WantId,
};
use crate::library::LibraryPath;
use crate::parsed_release::Quality;
use crate::part::Part;
use crate::plugin::ClientDownloadId;
use crate::refusal_cause::RefusalCause;
use crate::schedule::{RunCause, ScheduleName};
use crate::span::Span;
use crate::text_enum;
use crate::title::Title;
use crate::token_scope::TokenScope;
use crate::want::{PartChange, Want};
use crate::warning::{Warning, WarningAnswer};

text_enum! {
    /// Why Bowerbird deleted something approved for cleanup.
    pub enum CleanupReason ("cleanup reason") {
        /// Less is free than `cleanup.free_space_below`.
        LowSpace = "low_space",
        /// A Release waits: its download has no room.
        NoRoomForDownload = "no_room_for_download",
        /// A downloaded file did not fit on its Media path.
        NoRoomToPlace = "no_room_to_place",
    }
}

/// A library file a placement replaced, as it was before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReplacedFile {
    /// None: recorded by an older build, when a replaced file did not name its media path.
    pub media_path_id: Option<MediaPathId>,
    pub path: LibraryPath,
    pub quality: Quality,
    pub bytes: u64,
}

/// The constant that decided a choice and how many releases were acceptable (BEHAVIORS 4.54).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChosenWhy {
    pub decided_by: Word<DecidedBy>,
    /// Distinct names among the accepted, the chosen included.
    pub acceptable: usize,
}

/// The file a `title.file_matched` names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MatchedFile {
    pub media_path_id: MediaPathId,
    /// Relative to the media path.
    pub path: String,
}

/// A save that ended an automation's failed webhook.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WebhookSave {
    pub change: WebhookSaveChange,
    /// Its waiting webhooks the save dropped.
    pub not_sent: usize,
}

text_enum! {
    pub enum WebhookSaveChange ("webhook save") {
        /// Those that wait are sent to the URL it has now.
        Saved = "saved",
        TurnedOff = "turned_off",
        UrlRemoved = "url_removed",
        Deleted = "deleted",
    }
}

/// Something that happened, named `entity.actioned`. Variants carry a snapshot, so a sink or a reader of the event
/// log never has to look the row up again (it may have changed since).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "name")]
pub enum Event {
    #[serde(rename = "title.requested")]
    TitleRequested {
        /// The caller, as `Caller` displays; none when Bowerbird did it.
        by: Option<String>,
        want: Want,
    },
    /// A person or agent picked the want's match, and the metadata source filled in the title
    /// and its parts. A match nobody picked logs nothing.
    #[serde(rename = "title.identified")]
    TitleIdentified {
        /// The caller, as `Caller` displays.
        by: String,
        want: Want,
    },
    /// The want's scope changed and parts moved into or out of `skipped`.
    #[serde(rename = "title.scope_updated")]
    TitleScopeUpdated {
        /// The caller, as `Caller` displays; none when Bowerbird did it.
        by: Option<String>,
        /// The name of the automation, when one did it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        automation: Option<String>,
        want: Want,
        unskipped: Vec<PartChange>,
        skipped: Vec<PartChange>,
    },
    /// The title got another profile, and with it its want.
    #[serde(rename = "title.profile_updated")]
    TitleProfileUpdated {
        /// The caller, as `Caller` displays; none when Bowerbird did it.
        by: Option<String>,
        title: Title,
        /// The profiles and what the change did, e.g. `profile hd → 4k · searching 1 for better`.
        change: String,
    },
    /// Tags came or went: by a person, by a list or by an automation.
    #[serde(rename = "title.tags_updated")]
    TitleTagsUpdated {
        /// The caller, as `Caller` displays; none when Bowerbird did it.
        by: Option<String>,
        /// The names of the automations that did it, e.g. `Daily, Anime`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        automation: Option<String>,
        title: Title,
        /// `tagged <new> · untagged <gone> · not added <too long>: at most 40 characters`, each
        /// only when some are.
        change: String,
    },
    /// A refresh changed what a person sees of the title.
    #[serde(rename = "title.metadata_refreshed")]
    TitleMetadataRefreshed {
        /// The caller, as `Caller` displays; none when Bowerbird did it.
        by: Option<String>,
        title: Title,
        /// `renamed from <old> · new poster`, only what changed. Tags have `title.tags_updated`.
        change: String,
    },
    /// The title's match changed: one a scan found was matched, it needs a match, its kind or ids
    /// changed, or another title was merged into it.
    #[serde(rename = "title.match_updated")]
    TitleMatchUpdated {
        /// The caller, as `Caller` displays; none when Bowerbird did it.
        by: Option<String>,
        title: Title,
        /// In words, e.g. `matched`, `needs a match`, `merged Dune (2021)`.
        change: String,
    },
    /// The title gets another media path at its next file; `title.moved` is one whose files moved.
    #[serde(rename = "title.media_path_updated")]
    TitleMediaPathUpdated {
        /// The caller, as `Caller` displays; none when Bowerbird did it.
        by: Option<String>,
        title: Title,
        /// `media path <old> → <new>`.
        change: String,
    },
    /// Locked was turned on: only missing files are searched for.
    #[serde(rename = "title.locked")]
    TitleLocked {
        /// The caller, as `Caller` displays; none when Bowerbird did it.
        by: Option<String>,
        title: Title,
    },
    /// Locked was turned off.
    #[serde(rename = "title.unlocked")]
    TitleUnlocked {
        /// The caller, as `Caller` displays; none when Bowerbird did it.
        by: Option<String>,
        title: Title,
        /// What it did besides, e.g. `searching 4 for better`.
        change: Option<String>,
    },
    /// Asked for again, back in the library, or a completed title missing something again.
    #[serde(rename = "title.reopened")]
    TitleReopened {
        /// The caller, as `Caller` displays; none when Bowerbird did it.
        by: Option<String>,
        title: Title,
        /// Which: `asked again`, `back in the library` or `reopened`.
        change: String,
    },
    /// The want became done: nothing more can come into its scope and every part it counts
    /// is in the library. Logged once each time. `parts` are what it got, as they are now.
    #[serde(rename = "title.completed")]
    TitleCompleted { want: Want, parts: Vec<Part> },
    /// The want is gone; what is in the library stays.
    #[serde(rename = "title.request_canceled")]
    TitleRequestCanceled {
        /// The caller, as `Caller` displays.
        by: String,
        /// The name of the automation, when one did it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        automation: Option<String>,
        want: Want,
    },
    /// Taken out of the library; any want for it is gone.
    #[serde(rename = "title.removed")]
    TitleRemoved {
        /// The caller, as `Caller` displays.
        by: String,
        title: Title,
        /// Its files were deleted from disk, as `storage.delete_files_of_removed_titles` permits.
        files_deleted: bool,
        /// The files deleted, absolute; empty when none were.
        files: Vec<PathBuf>,
        /// Files the guard refused to delete, each with why; they stay on disk.
        kept: Vec<String>,
    },
    /// One of two files for one film or episode kept, the others taken out of the library.
    #[serde(rename = "title.deduplicated")]
    TitleDeduplicated {
        /// The caller, as `Caller` displays.
        by: String,
        /// The kept file's title.
        title: Title,
        media_path_id: MediaPathId,
        /// The kept file, relative to its media path.
        path: String,
        /// The files taken out, relative to their media paths.
        dropped: Vec<String>,
        /// They were deleted from disk; otherwise they stay and are ignored.
        files_deleted: bool,
        /// The files deleted, absolute; empty when none were.
        files: Vec<PathBuf>,
    },
    /// Seasons no longer wanted, their files deleted from disk by a person.
    #[serde(rename = "season.deleted")]
    SeasonDeleted {
        /// The caller, as `Caller` displays.
        by: String,
        title: Title,
        seasons: Vec<u32>,
        /// The files deleted, absolute.
        files: Vec<PathBuf>,
        /// Files the guard refused to delete, each with why; they stay on disk.
        kept: Vec<String>,
    },
    /// An automation marked a film or a whole show for cleanup.
    #[serde(rename = "title.cleanup_marked")]
    TitleCleanupMarked {
        /// `automation`.
        by: String,
        title: Title,
        /// The name of the automation.
        automation: String,
    },
    /// An automation marked a season for cleanup.
    #[serde(rename = "season.cleanup_marked")]
    SeasonCleanupMarked {
        /// `automation`.
        by: String,
        title: Title,
        season: u32,
        /// The name of the automation.
        automation: String,
    },
    /// A marked film or show was approved for cleanup.
    #[serde(rename = "title.cleanup_approved")]
    TitleCleanupApproved {
        /// The caller, as `Caller` displays; none when Bowerbird did it.
        by: Option<String>,
        title: Title,
    },
    /// A marked season was approved for cleanup.
    #[serde(rename = "season.cleanup_approved")]
    SeasonCleanupApproved {
        /// The caller, as `Caller` displays; none when Bowerbird did it.
        by: Option<String>,
        title: Title,
        season: u32,
    },
    /// A person kept a marked film or whole show.
    #[serde(rename = "title.kept")]
    TitleKept {
        /// The caller, as `Caller` displays.
        by: String,
        title: Title,
    },
    /// A person kept a marked season.
    #[serde(rename = "season.kept")]
    SeasonKept {
        /// The caller, as `Caller` displays.
        by: String,
        title: Title,
        season: u32,
    },
    /// Bowerbird deleted the files of a film approved for cleanup, or a show's episodes of no
    /// season, for room.
    #[serde(rename = "title.cleaned_up")]
    TitleCleanedUp {
        title: Title,
        /// The files deleted, absolute.
        files: Vec<PathBuf>,
        bytes: u64,
        /// Files that stay on disk, each with why.
        kept: Vec<String>,
        reason: Word<CleanupReason>,
    },
    /// Bowerbird deleted the files of a season approved for cleanup, for room.
    #[serde(rename = "season.cleaned_up")]
    SeasonCleanedUp {
        title: Title,
        season: u32,
        /// The files deleted, absolute.
        files: Vec<PathBuf>,
        bytes: u64,
        /// Files that stay on disk, each with why.
        kept: Vec<String>,
        reason: Word<CleanupReason>,
    },
    /// Moved to another media path by Move to.
    #[serde(rename = "title.moved")]
    TitleMoved {
        /// The caller, as `Caller` displays.
        by: String,
        title: Title,
        from: MediaPathId,
        to: MediaPathId,
        /// The title's folder before and after the move, absolute; the media path's own when it
        /// had no file.
        from_folder: PathBuf,
        to_folder: PathBuf,
        /// 0 when it had none: only its media path changed.
        files: u32,
        /// Copied to another file system, then the old files deleted; else one rename.
        copied: bool,
    },
    #[serde(rename = "warning.raised")]
    WarningRaised { warning: Warning },
    #[serde(rename = "warning.answered")]
    WarningAnswered {
        /// The caller, as `Caller` displays.
        by: String,
        warning: Warning,
        answer: WarningAnswer,
    },
    /// Closed without an answer: what it asked about settled itself, as a file that came back.
    #[serde(rename = "warning.closed")]
    WarningClosed {
        warning: Warning,
        /// The save that closed a `webhook_failed`; absent when a webhook was sent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        saved: Option<WebhookSave>,
    },
    /// Left out of the warnings count; still open and answerable.
    #[serde(rename = "warning.dismissed")]
    WarningDismissed {
        /// The caller, as `Caller` displays.
        by: String,
        warning: Warning,
    },
    /// A dismissed warning a person brought back.
    #[serde(rename = "warning.restored")]
    WarningRestored {
        /// The caller, as `Caller` displays.
        by: String,
        warning: Warning,
    },
    /// `settings_save` or an operation changed config items (`changes`) or single settings
    /// (`keys`, `values`). A setting that changes a running value restarts `serve`.
    #[serde(rename = "config.updated")]
    ConfigUpdated {
        /// The caller, as `Caller` displays.
        by: String,
        changes: Vec<ConfigChange>,
        /// Dotted keys as the save named them.
        keys: Vec<String>,
        /// Each setting under `keys` with its value before and after.
        values: Vec<crate::config::ChangedValue>,
        /// Set when a start of a newer Bowerbird brought its changes to a config file.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        update: Option<crate::config::ConfigUpdate>,
    },
    /// A secret was set by `settings_save`; the event never holds its value.
    #[serde(rename = "secret.saved")]
    SecretSaved {
        /// The caller, as `Caller` displays.
        by: String,
        secret: String,
    },
    /// `secret_remove` deleted a secret.
    #[serde(rename = "secret.removed")]
    SecretRemoved {
        /// The caller, as `Caller` displays.
        by: String,
        secret: String,
    },
    /// MCP login or `token_add` made a token; the event never holds its value.
    #[serde(rename = "token.added")]
    TokenAdded {
        /// The user who allowed or made it, as `Caller` displays.
        by: String,
        token_id: TokenId,
        /// The token's name: the agent's, or as typed.
        token: String,
        /// The email of the user it signs in as.
        user: String,
        /// What it may do; absent when an older build logged it.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        scopes: Vec<TokenScope>,
    },
    /// `token_remove` revoked a token.
    #[serde(rename = "token.removed")]
    TokenRemoved {
        /// The caller, as `Caller` displays.
        by: String,
        token_id: TokenId,
        /// The token's name: the agent's.
        token: String,
        /// The email of the user it signed in as.
        user: String,
    },
    /// `token_set` changed what a token may do.
    #[serde(rename = "token.changed")]
    TokenChanged {
        /// The person, as `Caller` displays.
        by: String,
        token_id: TokenId,
        /// The token's name: the agent's, or as typed.
        token: String,
        /// The email of the user it signs in as.
        user: String,
        /// The scopes turned on.
        added: Vec<TokenScope>,
        /// The scopes turned off.
        removed: Vec<TokenScope>,
    },
    /// A token called an operation without a scope it needs, and was refused.
    #[serde(rename = "token.refused")]
    TokenRefused {
        /// The token, as `Caller` displays.
        by: String,
        /// The operation it called.
        operation: String,
        /// Every scope it lacks.
        scopes: Vec<TokenScope>,
    },
    /// `user_remove` removed a user with their sessions and tokens. Activity names the
    /// user's earlier events from it.
    #[serde(rename = "user.removed")]
    UserRemoved {
        /// The caller, as `Caller` displays.
        by: String,
        user_id: UserId,
        /// What Activity called them: their display name, else their email.
        user_name: String,
    },
    /// `user_add` added a user, or the sign-in provider did at their first sign-in: then `by` is that user.
    #[serde(rename = "user.added")]
    UserAdded {
        /// The caller, as `Caller` displays.
        by: String,
        user_id: UserId,
        /// The user's email.
        user: String,
        /// What Activity called them when added, as `user.removed`'s.
        user_name: String,
    },
    /// `user_set` changed a user; the event never holds a password.
    #[serde(rename = "user.changed")]
    UserChanged {
        /// The caller, as `Caller` displays.
        by: String,
        user_id: UserId,
        /// The user's email.
        user: String,
        /// What Activity called them before the change, as `user.removed`'s.
        user_name: String,
        /// The new display name, when it changed.
        display_name: Option<String>,
        /// The password changed.
        password: bool,
    },
    /// Decide chose the release a job grabs, or a person picked it.
    #[serde(rename = "title.matched")]
    TitleMatched {
        /// The caller who picked it, as `Caller` displays; none when `decide` chose it.
        by: Option<String>,
        job_id: JobId,
        title: Title,
        /// The want the job is for; none for an upgrade of a title with no want.
        want_id: Option<WantId>,
        /// Every part the release holds that the job takes.
        parts: Vec<Part>,
        release_id: ReleaseId,
        release_name: String,
        /// Why `decide` chose it, from the job's `chosen` step. None: a person's pick.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<ChosenWhy>,
    },
    /// In shadow, the release a job would fetch: nothing was fetched or added (invariant 7).
    /// Why the others lost is in the job's steps.
    #[serde(rename = "title.shadow_matched")]
    TitleShadowMatched {
        job_id: JobId,
        title: Title,
        /// The want the job is for; none for an upgrade of a title with no want.
        want_id: Option<WantId>,
        parts: Vec<Part>,
        release_id: ReleaseId,
        release_name: String,
        indexer_id: IndexerId,
        /// `Level 1, 2160p`, from `decide`'s step; none when no step of the job judged it.
        level_name: Option<String>,
        /// Read from the name; `size` is bytes per part.
        quality: Quality,
        /// The release's bytes, when the tracker said.
        size: Option<u64>,
        /// The name of the same job's earlier shadow choice, which this better one replaces.
        replaces: Option<String>,
    },
    /// Fetch handed the release to the download client.
    #[serde(rename = "title.download_started")]
    TitleDownloadStarted {
        job_id: JobId,
        title: Title,
        /// The want the job is for; none for an upgrade of a title with no want.
        want_id: Option<WantId>,
        parts: Vec<Part>,
        release_id: ReleaseId,
        release_name: String,
        client_download_id: ClientDownloadId,
    },
    /// Place put files in the library: one per job, with the parts it placed.
    #[serde(rename = "title.placed")]
    TitlePlaced {
        job_id: JobId,
        title: Title,
        /// The want the job is for; none for an upgrade of a title with no want.
        want_id: Option<WantId>,
        parts: Vec<Part>,
        release_id: ReleaseId,
        release_name: String,
        /// The files placed, absolute, as Bowerbird sees them.
        files: Vec<PathBuf>,
        /// The library files an upgrade's placement replaced.
        replaced: Vec<ReplacedFile>,
    },
    /// The release is refused for these parts: its download failed, stalled or vanished,
    /// or held no video for them. Decide skips it for them from now on.
    #[serde(rename = "title.refused")]
    TitleRefused {
        /// The caller who canceled its download, as `Caller` displays; none when Bowerbird
        /// refused it.
        by: Option<String>,
        job_id: JobId,
        title: Title,
        /// The want the job is for; none for an upgrade of a title with no want.
        want_id: Option<WantId>,
        parts: Vec<Part>,
        release_id: ReleaseId,
        release_name: String,
        reason: String,
        cause: RefusalCause,
    },
    /// A running download was removed for another release found for its parts, and `replacement`
    /// downloads instead. `release_name` is refused for them, but for cause `bettered`.
    #[serde(rename = "title.download_replaced")]
    TitleDownloadReplaced {
        job_id: JobId,
        title: Title,
        /// The want the job is for; none for an upgrade of a title with no want.
        want_id: Option<WantId>,
        parts: Vec<Part>,
        release_id: ReleaseId,
        release_name: String,
        reason: String,
        cause: RefusalCause,
        replacement: String,
    },
    /// A person or agent cleared the part's refusals.
    #[serde(rename = "title.refusal_cleared")]
    TitleRefusalCleared {
        /// The caller, as `Caller` displays.
        by: String,
        title: Title,
        part: Part,
        cleared: u32,
    },
    /// A scan of one media path finished. One per media path, never one per file: a first scan
    /// adopts hundreds of films at once.
    #[serde(rename = "media_path.scanned")]
    MediaPathScanned {
        /// The caller of `library_scan`; `None` when Bowerbird scanned on its own.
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
        /// Files found replaced at their own path, as they were recorded; what is there now
        /// counts in `adopted`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        replaced: Vec<ReplacedFile>,
    },
    /// A person said what a file the scan left alone is, or an import moved files to the title
    /// or the episode its source names: they are media files of `title` now.
    #[serde(rename = "title.file_matched")]
    TitleFileMatched {
        /// The caller, as `Caller` displays; none when Bowerbird did it.
        by: Option<String>,
        title: Title,
        /// The one file a person matched; none for an import's.
        file: Option<MatchedFile>,
        /// What an import moved, e.g. `2 files moved here from Dune (1984)`.
        change: Option<String>,
    },
    /// A person said a path is not media: no scan lists or adopts it again.
    #[serde(rename = "library.ignored")]
    LibraryIgnored {
        /// The caller, as `Caller` displays.
        by: String,
        media_path_id: MediaPathId,
        path: String,
    },
    /// A person took an ignore back: the next scan lists the path again.
    #[serde(rename = "library.unignored")]
    LibraryUnignored {
        /// The caller, as `Caller` displays.
        by: String,
        media_path_id: MediaPathId,
        path: String,
    },
    /// A person or agent cleared the indexer's sign-in hold: its next feed poll or search
    /// signs in once.
    #[serde(rename = "tracker.auth_hold_cleared")]
    TrackerAuthHoldCleared {
        /// The caller, as `Caller` displays.
        by: String,
        indexer_id: IndexerId,
    },
    /// A sink cannot send: logged once per reason until it sends again. `sink_list` shows
    /// its state.
    #[serde(rename = "sink.failed")]
    SinkFailed {
        /// The sink's config kind, e.g. `jellyfin_sink`.
        kind: String,
        /// Not `id`, which is the event's own beside it in a [`crate::LoggedEvent`].
        sink_id: ConfigItemId,
        reason: String,
    },
    /// Retention deleted events and finished jobs older than `pruning.keep_activity` and
    /// `pruning.keep_jobs`.
    #[serde(rename = "history.pruned")]
    HistoryPruned { events: u64, jobs: u64 },
    /// A schedule's run ended.
    #[serde(rename = "schedule.ran")]
    ScheduleRan {
        schedule_id: ScheduleId,
        /// The schedule's name, e.g. `library_scan`.
        schedule: ScheduleName,
        run_id: ScheduleRunId,
        /// The caller of `schedule_run`; none when it ran on time.
        by: Option<String>,
        /// What started it, when neither its time nor a caller did.
        cause: Option<RunCause>,
        /// RFC 3339, UTC.
        started_at: String,
        failed: bool,
        /// What the run did, or why it failed, in a few words.
        outcome: String,
    },
    /// `schedule_set` switched a schedule on or off or retimed it.
    #[serde(rename = "schedule.changed")]
    ScheduleChanged {
        schedule_id: ScheduleId,
        schedule: ScheduleName,
        by: String,
        enabled: bool,
        #[serde(deserialize_with = "crate::schedule::read_when")]
        when: Span,
        /// RFC 3339, UTC; absent while off.
        next_run_at: Option<String>,
        /// What changed in settings.yaml. Empty in events logged by an older build.
        #[serde(default)]
        values: Vec<crate::config::ChangedValue>,
    },
    /// Onboarding was skipped.
    #[serde(rename = "onboarding.skipped")]
    OnboardingSkipped { by: String },
    /// An import from Radarr or Sonarr ended having changed something: one event per run,
    /// with counts.
    #[serde(rename = "import.finished")]
    ImportFinished {
        /// The caller, as `Caller` displays; none when Bowerbird did it.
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
}

impl Event {
    /// The serde tag, also the event log's `name` column, so the log can be filtered
    /// without parsing the payload.
    pub fn name(&self) -> &'static str {
        match self {
            Self::TitleRequested { .. } => "title.requested",
            Self::TitleIdentified { .. } => "title.identified",
            Self::TitleScopeUpdated { .. } => "title.scope_updated",
            Self::TitleProfileUpdated { .. } => "title.profile_updated",
            Self::TitleTagsUpdated { .. } => "title.tags_updated",
            Self::TitleMetadataRefreshed { .. } => "title.metadata_refreshed",
            Self::TitleMatchUpdated { .. } => "title.match_updated",
            Self::TitleMediaPathUpdated { .. } => "title.media_path_updated",
            Self::TitleLocked { .. } => "title.locked",
            Self::TitleUnlocked { .. } => "title.unlocked",
            Self::TitleReopened { .. } => "title.reopened",
            Self::TitleCompleted { .. } => "title.completed",
            Self::TitleRequestCanceled { .. } => "title.request_canceled",
            Self::TitleRemoved { .. } => "title.removed",
            Self::TitleDeduplicated { .. } => "title.deduplicated",
            Self::SeasonDeleted { .. } => "season.deleted",
            Self::TitleCleanupMarked { .. } => "title.cleanup_marked",
            Self::SeasonCleanupMarked { .. } => "season.cleanup_marked",
            Self::TitleCleanupApproved { .. } => "title.cleanup_approved",
            Self::SeasonCleanupApproved { .. } => "season.cleanup_approved",
            Self::TitleKept { .. } => "title.kept",
            Self::SeasonKept { .. } => "season.kept",
            Self::TitleCleanedUp { .. } => "title.cleaned_up",
            Self::SeasonCleanedUp { .. } => "season.cleaned_up",
            Self::TitleMoved { .. } => "title.moved",
            Self::WarningRaised { .. } => "warning.raised",
            Self::WarningAnswered { .. } => "warning.answered",
            Self::WarningClosed { .. } => "warning.closed",
            Self::WarningDismissed { .. } => "warning.dismissed",
            Self::WarningRestored { .. } => "warning.restored",
            Self::ConfigUpdated { .. } => "config.updated",
            Self::SecretSaved { .. } => "secret.saved",
            Self::SecretRemoved { .. } => "secret.removed",
            Self::TokenAdded { .. } => "token.added",
            Self::TokenRemoved { .. } => "token.removed",
            Self::TokenChanged { .. } => "token.changed",
            Self::TokenRefused { .. } => "token.refused",
            Self::UserRemoved { .. } => "user.removed",
            Self::UserAdded { .. } => "user.added",
            Self::UserChanged { .. } => "user.changed",
            Self::TitleMatched { .. } => "title.matched",
            Self::TitleShadowMatched { .. } => "title.shadow_matched",
            Self::TitleDownloadStarted { .. } => "title.download_started",
            Self::TitlePlaced { .. } => "title.placed",
            Self::TitleRefused { .. } => "title.refused",
            Self::TitleDownloadReplaced { .. } => "title.download_replaced",
            Self::TitleRefusalCleared { .. } => "title.refusal_cleared",
            Self::MediaPathScanned { .. } => "media_path.scanned",
            Self::TitleFileMatched { .. } => "title.file_matched",
            Self::LibraryIgnored { .. } => "library.ignored",
            Self::LibraryUnignored { .. } => "library.unignored",
            Self::TrackerAuthHoldCleared { .. } => "tracker.auth_hold_cleared",
            Self::SinkFailed { .. } => "sink.failed",
            Self::HistoryPruned { .. } => "history.pruned",
            Self::ScheduleRan { .. } => "schedule.ran",
            Self::ScheduleChanged { .. } => "schedule.changed",
            Self::OnboardingSkipped { .. } => "onboarding.skipped",
            Self::ImportFinished { .. } => "import.finished",
        }
    }

    /// The Caller who caused it, as `Caller` displays; `None` when Bowerbird did it itself.
    pub fn by(&self) -> Option<&str> {
        match self {
            Self::TitleIdentified { by, .. }
            | Self::TitleRequestCanceled { by, .. }
            | Self::TitleRemoved { by, .. }
            | Self::TitleDeduplicated { by, .. }
            | Self::SeasonDeleted { by, .. }
            | Self::TitleCleanupMarked { by, .. }
            | Self::SeasonCleanupMarked { by, .. }
            | Self::TitleKept { by, .. }
            | Self::SeasonKept { by, .. }
            | Self::TitleMoved { by, .. }
            | Self::WarningAnswered { by, .. }
            | Self::WarningDismissed { by, .. }
            | Self::WarningRestored { by, .. }
            | Self::ConfigUpdated { by, .. }
            | Self::SecretSaved { by, .. }
            | Self::SecretRemoved { by, .. }
            | Self::TokenAdded { by, .. }
            | Self::TokenRemoved { by, .. }
            | Self::TokenChanged { by, .. }
            | Self::TokenRefused { by, .. }
            | Self::UserRemoved { by, .. }
            | Self::UserAdded { by, .. }
            | Self::UserChanged { by, .. }
            | Self::TitleRefusalCleared { by, .. }
            | Self::LibraryIgnored { by, .. }
            | Self::LibraryUnignored { by, .. }
            | Self::TrackerAuthHoldCleared { by, .. }
            | Self::ScheduleChanged { by, .. }
            | Self::OnboardingSkipped { by, .. } => Some(by),
            Self::TitleRequested { by, .. }
            | Self::TitleScopeUpdated { by, .. }
            | Self::TitleProfileUpdated { by, .. }
            | Self::TitleTagsUpdated { by, .. }
            | Self::TitleCleanupApproved { by, .. }
            | Self::SeasonCleanupApproved { by, .. }
            | Self::TitleMetadataRefreshed { by, .. }
            | Self::TitleMatchUpdated { by, .. }
            | Self::TitleMediaPathUpdated { by, .. }
            | Self::TitleLocked { by, .. }
            | Self::TitleUnlocked { by, .. }
            | Self::TitleReopened { by, .. }
            | Self::TitleMatched { by, .. }
            | Self::TitleRefused { by, .. }
            | Self::MediaPathScanned { by, .. }
            | Self::TitleFileMatched { by, .. }
            | Self::ScheduleRan { by, .. }
            | Self::ImportFinished { by, .. } => by.as_deref(),
            Self::TitleCompleted { .. }
            | Self::TitleCleanedUp { .. }
            | Self::SeasonCleanedUp { .. }
            | Self::WarningRaised { .. }
            | Self::WarningClosed { .. }
            | Self::TitleShadowMatched { .. }
            | Self::TitleDownloadStarted { .. }
            | Self::TitlePlaced { .. }
            | Self::TitleDownloadReplaced { .. }
            | Self::SinkFailed { .. }
            | Self::HistoryPruned { .. } => None,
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
        let event = Event::TitleRequested {
            by: Some("user_a".into()),
            want: want(),
        };
        assert_eq!(serde_json::json!(event)["name"], event.name());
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
}
