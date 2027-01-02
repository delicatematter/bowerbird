use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::id::{IndexerId, MediaPathId, ReleaseId, WantId, WarningId};
use crate::part::Part;
use crate::plugin::{ClientState, MetadataSourceName};
use crate::text_enum;
use crate::title::Title;
use crate::want::Want;

/// Something a person should look at and decide on. Not a state of a want: it stays open
/// until answered, while everything else carries on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Warning {
    pub id: WarningId,
    pub kind: WarningKind,
    /// The title it asks about; absent for a warning about a media path, a metadata source, an
    /// indexer or the download client.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<Title>,
    /// The media path a `scan_refused`, `read_only`, `save_path_overlap` or `media_path_full` is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_path_id: Option<MediaPathId>,
    /// The metadata source a `metadata_unavailable` is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata_source: Option<MetadataSourceName>,
    /// The tracker an `indexer_failing` or `tracker_unavailable` is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indexer_id: Option<IndexerId>,
    /// The config item an `update_conflict` or `item_off` is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<WarningItem>,
    /// Where the download client stands, for a `client_unavailable`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<ClientState>,
    /// The want it asks about, if any; answering may change it.
    pub want_id: Option<WantId>,
    /// The parts it is about; empty for the whole title.
    pub parts: Vec<Part>,
    /// The files it is about, relative to their media path: a `file_gone`'s gone ones, a
    /// `videos_beside`'s other videos, a `file_incomplete`'s file, in its download when
    /// `release_name` is set, a `file_longer`'s file, a `not_imported`'s films and shows, a
    /// `parts_unlisted`'s files on disk now.
    pub paths: Vec<String>,
    /// Why, for a `scan_refused`, `metadata_unavailable`, `indexer_failing`,
    /// `tracker_unavailable`, `client_unavailable` or `not_merged`; a `file_incomplete`'s
    /// or `file_longer`'s expected and found; a `no_match`'s ids tried; a `media_path_full`'s file;
    /// an `update_conflict`'s release and its note; what an `item_off` fails.
    pub reason: Option<String>,
    /// The release a `file_incomplete` refused; absent for a file a scan found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_id: Option<ReleaseId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_name: Option<String>,
    /// The whole warning in one phrase of values, for agents and logs; pages show the
    /// fields. Never an instruction.
    pub message: String,
    /// What `warning_answer` takes for this kind.
    pub answers: Vec<WarningAnswer>,
    /// RFC 3339, UTC.
    pub raised_at: String,
    /// Left out of the warnings count, still open; raising it again clears this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dismissed: Option<Dismissal>,
    /// The titles a `no_media_path` holds back; the other title
    /// a `not_merged` names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub titles: Vec<Title>,
    /// A `not_merged`'s reason constant; `reason` holds its words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept_apart: Option<KeptApart>,
    /// What a `scan_refused` or a `file_incomplete` found, where the kind says too little;
    /// `reason` holds its words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<WarningCause>,
    /// The Bowerbird a `newer_file` is from, where that is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub written_by: Option<String>,
}

impl Warning {
    /// A `client_unavailable` saying the client does not answer. One in Client state `error`
    /// answers: it stopped one Download, which only that Download's Want reads.
    pub fn client_down(&self) -> bool {
        self.kind == WarningKind::ClientUnavailable && self.client != Some(ClientState::Error)
    }
}

/// The config item a warning is about.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
pub struct WarningItem {
    pub kind: String,
    pub id: String,
    /// Its `name`, or its id.
    pub name: String,
    /// The one an `update_conflict` is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
}

/// A warning as `warning_list` and `warning_get` answer it; events carry the warning alone.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct WarningDetail {
    #[serde(flatten)]
    pub warning: Warning,
    /// A `file_gone`'s or `file_incomplete`'s title's open want: answering `want` on a
    /// `file_gone` puts the gone parts back under it instead of adding one.
    pub title_want: Option<Want>,
    /// An `update_conflict`'s field as your file has it; null where it is not set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yours: Option<serde_json::Value>,
    /// And as this Bowerbird ships it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ours: Option<serde_json::Value>,
}

/// Who set a warning aside, and when. Not an answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Dismissal {
    /// The caller, as `Caller` displays.
    pub by: String,
    /// RFC 3339, UTC.
    pub at: String,
}

text_enum! {
    /// What was found in a media path or a file.
    pub enum WarningCause ("warning cause") {
        /// The media path's disk may not be mounted.
        NotLoaded = "not_loaded",
        /// A film under half its listed time.
        Shorter = "shorter",
        /// The container says more bytes should be there.
        CutShort = "cut_short",
        Empty = "empty",
        UnpackFailed = "unpack_failed",
        /// Its headers do not read as video.
        Unreadable = "unreadable",
        CannotOpen = "cannot_open",
    }
}

text_enum! {
    /// Why two titles for one film or show stay two (BEHAVIORS.md 8.17).
    pub enum KeptApart ("kept apart reason") {
        /// Their ids other than the shared one differ.
        IdsDiffer = "ids_differ",
        /// The other has a Profile a person chose.
        HasProfile = "has_profile",
        /// The other is Locked.
        Locked = "locked",
        /// The other has a Media path a person picked.
        PickedMediaPath = "picked_media_path",
        /// The other was removed.
        Removed = "removed",
        /// The other has a Want.
        HasWant = "has_want",
        /// The other has a Download.
        HasDownload = "has_download",
        /// The other has a Warning.
        HasWarning = "has_warning",
        /// Both hold or fetch a file for the same film or episode.
        BothHold = "both_hold",
        /// The other holds two files for one episode.
        HeldTwice = "held_twice",
    }
}

text_enum! {
    pub enum WarningKind ("warning kind") {
        /// A Want has found nothing long after its Parts came out.
        StillWanted = "still_wanted",
        /// A media file that was in the Library is gone from disk. Nothing is fetched until
        /// a person answers; the file coming back closes it.
        FileGone = "file_gone",
        /// An upgrade left videos beside the new file that may be other films: only a
        /// person deletes them.
        VideosBeside = "videos_beside",
        /// A Media path is not loaded (its folder missing or unreadable, or none of its files
        /// there), or its scan was refused because it overlaps another folder or failed. Nothing
        /// in it changed. It takes no answer: the Media path loaded again, or a later scan of it
        /// that succeeds, closes it.
        ScanRefused = "scan_refused",
        /// A Metadata source refused Bowerbird or did not answer. It takes no answer: the
        /// next call it answers closes it, and so do settings that send no call there.
        MetadataUnavailable = "metadata_unavailable",
        /// A match or refresh found episodes held on disk that the Metadata source does not
        /// list: a scan numbered them as the source never did, or the source dropped them,
        /// as after switching sources. Their files stay with them. `keep` stops refreshes
        /// asking about them again. The source listing them all closes it.
        PartsUnlisted = "parts_unlisted",
        /// An Indexer refused a Feed poll or search, turned down a link, or its Adapter is
        /// out of step with its site: one per Indexer, since it first failed. It takes no
        /// answer: what clears the cause closes it (trackers.md).
        IndexerFailing = "indexer_failing",
        /// The probe found a Media path read-only, so no Job starts for a Title placed there: one
        /// per Media path, raised when a probe first finds it so. `keep` closes it; a probe that
        /// can write there closes it too.
        ReadOnly = "read_only",
        /// The download client is off (none configured, said at start) or a call to it
        /// found it unavailable (`reason`), as `client` says: one at a time. It takes no
        /// answer: the client's next answer closes it.
        ClientUnavailable = "client_unavailable",
        /// No Media path takes some films (or shows) with a matched Want, so nothing is fetched
        /// for them: one for films and one for shows, naming the Titles. It takes no answer: a
        /// rule, Tag or pick that places them, or their Wants ending, closes it.
        NoMediaPath = "no_media_path",
        /// A video too short, empty or unreadable (`Incomplete`): a Release refused for it, or a
        /// file a scan found in the Library. A file placed for its Parts closes it, or for a
        /// scan's, the file gone or no longer incomplete. A scan's takes `want` while one of its
        /// Parts is held unwanted; it stays open, under that Want, until the new file is placed.
        FileIncomplete = "file_incomplete",
        /// A match or refresh found another Title holding one of this Title's ids, and the two
        /// could not merge without losing something (`reason`). The other keeps the id and is
        /// named in `titles`. Raised once per pair. It takes no answer: it closes when a later
        /// match or refresh no longer finds the two apart, or either Title is removed.
        NotMerged = "not_merged",
        /// A Tracker's Feed polls and searches have gone unanswered for an hour (a timeout,
        /// a reset connection, a 5xx), or it has asked every call to wait for a day: one per
        /// Tracker. It takes no answer: its next answer
        /// closes it, or the Tracker leaving Config.
        TrackerUnavailable = "tracker_unavailable",
        /// In Shadow, a read of Sonarr's or Radarr's history failed: one per source, named in
        /// `reason`, the cause in `message`. It takes no answer: the source's next read closes it.
        HistoryUnreadable = "history_unreadable",
        /// Every relay address refuses this Bowerbird as too old, by its 426 or its served
        /// `min_version`: one at a time, about the relay. It takes no answer: a call once an
        /// address no longer refuses closes it, and so do settings that send no call to the
        /// relay.
        RelayTooOld = "relay_too_old",
        /// A Media path holds a folder downloads are saved in or lies inside it (`reason`):
        /// one per Media path, checked at start, after a save and after a scan. It takes no
        /// answer: a check that no longer finds it closes it.
        SavePathOverlap = "save_path_overlap",
        /// `auth.provider` runs and a password still signs in (`auth.password.enabled`): one at a time.
        /// It takes no answer and stays dismissed once dismissed: password sign-in off, or no
        /// provider, closes it.
        PasswordSignIn = "password_sign_in",
        /// `auth.provider` runs with `allowed_emails` and `allowed_domains` both empty, so nobody
        /// signs in through it: one at a time. It takes no answer: one of them filled in, or no
        /// provider, closes it.
        ProviderAllowsNoOne = "provider_allows_no_one",
        /// A setting a feature needs is not set, so the feature is off (`reason`: the setting's
        /// key): one per setting, checked at start and after a save. It takes no answer: the
        /// setting filled in, or the feature turned off, closes it.
        SettingNeeded = "setting_needed",
        /// The custom certificate's files cannot be used (`reason`), so the last good one stays in
        /// use: one at a time. It takes no answer: files that can be used, or another
        /// `server.certificate`, close it.
        CertificateFailed = "certificate_failed",
        /// The custom certificate has a tenth of its lifetime left (`reason`): one
        /// at a time. It takes no answer: a renewed one, or another `server.certificate`, closes
        /// it.
        CertificateEnding = "certificate_ending",
        /// An Automation's script failed (`message`), so it did nothing: one per Automation,
        /// `reason` its id. It takes no answer: saving or deleting it closes it.
        AutomationFailed = "automation_failed",
        /// An Automation's webhook was not taken (`message`), and is tried again: one per
        /// Automation, `reason` its id. It takes no answer: a later one that is taken closes it,
        /// and so does saving or deleting the Automation.
        WebhookFailed = "webhook_failed",
        /// A Want's ids found nothing at the Metadata source three tries in a row: one per Want,
        /// `reason` naming the ids tried. It takes no answer: a match closes it.
        NoMatch = "no_match",
        /// A held film runs half again its listed time or more (`Longer`), as a scan or a
        /// placement read it: one per file. The file stays and nothing is searched. It takes
        /// no answer: Change match fixes a wrong match. It closes when the file is gone,
        /// replaced or no longer that long.
        FileLonger = "file_longer",
        /// A Media path had no room for a file: one per Media path, `reason` naming the largest
        /// that did not fit. It takes no answer: room for that file closes it, and so does the
        /// Media path leaving the Library.
        MediaPathFull = "media_path_full",
        /// Scans found films or shows no Title has (`not_imported`): one for all of them, naming
        /// them in `paths`. It takes no answer: each one imported or ignored leaves it, and the
        /// last closes it.
        NotImported = "not_imported",
        /// Files placed in the Media paths `paths` names are copied from their download folder, so
        /// each takes its space twice: one for all of them, raised by the copy check of a start.
        /// It takes no answer. Files no longer copied anywhere close it, but one a person
        /// dismissed stays dismissed for good.
        FilesCopied = "files_copied",
        /// A person and a new version both changed one field of a Config item (`item`): one per
        /// field. The person's stays until an answer. It closes once the field is what this
        /// Bowerbird ships, or the item is gone.
        UpdateConflict = "update_conflict",
        /// A Config item (`item`) fails its own check (`reason`), so Bowerbird runs without it.
        /// It takes no answer: the item fixed or deleted closes it.
        ItemOff = "item_off",
        /// A config file (`reason`) was written by a newer Bowerbird, and is used as it is: one
        /// per file. It takes no answer: a start of a Bowerbird as new closes it.
        NewerFile = "newer_file",
    }
}

text_enum! {
    pub enum WarningAnswer ("warning answer") {
        /// Leave things as they are; a `still_wanted` asks again after the same
        /// wait.
        Keep = "keep",
        /// Stop the search for its Parts ([`WarningKind::StillWanted`]). The Want is canceled when
        /// it asks for nothing else, and a film's always.
        Cancel = "cancel",
        /// Want its Parts again and search now. On a `file_incomplete`, the file
        /// stays until the new one is placed, Locked or not.
        Want = "want",
        /// Remove the Title from the Library, or for a show with other files on disk, leave
        /// these Parts unwanted.
        Remove = "remove",
        /// Of an `update_conflict`: your value.
        Yours = "yours",
        /// The shipped one.
        Ours = "ours",
    }
}

impl WarningKind {
    /// Served with its Title's open Want, whose state says what is done about the file.
    pub fn links_title_want(self) -> bool {
        matches!(self, Self::FileGone | Self::FileIncomplete)
    }

    /// What one of this kind may take; a `file_incomplete` takes it only as `warning::get` says.
    pub fn answers(self) -> &'static [WarningAnswer] {
        match self {
            Self::StillWanted => &[WarningAnswer::Keep, WarningAnswer::Cancel],
            Self::FileGone => &[WarningAnswer::Want, WarningAnswer::Remove],
            Self::FileIncomplete => &[WarningAnswer::Want],
            Self::VideosBeside | Self::PartsUnlisted | Self::ReadOnly => &[WarningAnswer::Keep],
            Self::UpdateConflict => &[WarningAnswer::Yours, WarningAnswer::Ours],
            Self::ScanRefused
            | Self::MetadataUnavailable
            | Self::IndexerFailing
            | Self::ClientUnavailable
            | Self::NoMediaPath
            | Self::NotMerged
            | Self::TrackerUnavailable
            | Self::HistoryUnreadable
            | Self::RelayTooOld
            | Self::SavePathOverlap
            | Self::PasswordSignIn
            | Self::ProviderAllowsNoOne
            | Self::SettingNeeded
            | Self::CertificateFailed
            | Self::CertificateEnding
            | Self::AutomationFailed
            | Self::WebhookFailed
            | Self::NoMatch
            | Self::FileLonger
            | Self::MediaPathFull
            | Self::NotImported
            | Self::FilesCopied
            | Self::ItemOff
            | Self::NewerFile => &[],
        }
    }
}
