use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError};
use std::time::{Duration, Instant};

use bowerbird_automations::Trigger;
use bowerbird_core::confined;
use bowerbird_core::id::{
    IndexerId, JobId, MediaFileId, MediaPathId, PartId, ProfileId, ReleaseId, TaskId, TitleId,
    WantId,
};
use bowerbird_core::plugin::{
    Blame, CHECKING, Candidate, ClientDownload, ClientDownloadId, ClientState, Container,
    DestinationPath, DownloadClient, DownloadClientKind, DownloadFigures, DownloadFile,
    DownloadFiles, DownloadProgress, DownloadState, EpisodeOrder, EpisodeOrderName, FailingCause,
    FetchedLink, IndexerProtocol, NameChecks, Picture, Placed, PlacedAs, PlacementMethod,
    Processed, Retire, SearchQuery, SourcePath, StorageProbe, Stuck, StuckKind, Tracks, Unchecked,
    Unread, cannot_read, past_the_cache, unchecked,
};
use bowerbird_core::reading::{Evidence, Orders, PackRead, Read};
use bowerbird_core::start::{self, START_WAITS};
use bowerbird_core::store::{Store, StoreError, event_log};
use bowerbird_core::title::clean_name;
use bowerbird_core::want::{SearchWait, Seeks};
use bowerbird_core::{
    ChosenWhy, DiskFault, ErrorKind, Event, EventBus, ExternalIds, FileComparison, FileFact,
    FileFacts, INDEXER_STEP, Incomplete, JobStep, Kind, LanguagePoints, Languages, Library,
    LibraryPath, LoggedEvent, MediaPath, Mode, NotSearched, Nudge, Numbering, OperationError, Part,
    PartNumber, PartState, Percent, Profile, Quality, RefusalCause, Release, SearchFailure,
    SearchTerms, SeedingRule, Size, Spoken, StepName, Title, TitleFlag, Want, Warning, WarningKind,
    date,
};
use bowerbird_library::copy_checks::CopyCheck;
use bowerbird_library::guard::{self, Clearance, Cleared, Guard, JudgedFiles, Overwrite};
use bowerbird_library::media_file::{Header, PartOnDisk};
use bowerbird_library::{
    FEATURE_LENGTH, FileMatch, LibraryConfig, LibraryScan, LibraryScanInput, MediaFile,
    MediaPathChoice, NewMediaFile, Overruled, STANDS, TitleMediaPaths, gauges, in_flight,
    media_file, media_path_storage, missing_from_disk, naming, onboarding,
};
use bowerbird_metadata::{Matched, NoMatch};
use bowerbird_profiles::{
    ChainDecision, CompiledProfile, Measured, OnDisk, Profiles, Provenance, REJECT_EXTRAS, Running,
    TITLE_MATCH, TrackerOrder,
};
use bowerbird_settings::Live;
use bowerbird_wants::cleanup;
use bowerbird_wants::want::{self, TitleChange, WantedPart};
use bowerbird_wants::warning::{self, NewWarning, Subject};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{Mutex, Notify, watch};
use tokio::task::AbortHandle;
use tokio::time::Instant as TokioInstant;

use crate::automated;
use crate::beside::Beside;
use crate::cleanup_settings::CleanupSettings;
use crate::client_switch::has_nothing;
use crate::cross_seed::CrossSeed;
use crate::decide::{self, Held, Holder, Judged, Wanted};
use crate::download_settings::DownloadSettings;
use crate::engine_settings::EngineSettings;
use crate::feed::{self, Worked};
use crate::first_lookup::Again;
use crate::job::{
    self, Alternatives, DownloadCancel, Job, JobRow, JobState, LinkTries, NewSeedingOut,
    NewStepResult, OtherTitleHolds, Ranking, Stage, Starts, StepDetail, StepOutcome, Transition,
};
use crate::judged_library::JudgedLibrary;
use crate::last_search;
use crate::links::Linked;
use crate::live_progress::{self, Fetching};
use crate::matching_settings::MatchingSettings;
use crate::own_folder;
use crate::pacing::{self, Asks, Pacer, SearchClock};
use crate::partial::Leaving;
use crate::placing;
use crate::plugins::{Plugins, SearchedFor};
use crate::refusal::{self, NewRefusal, Refused};
use crate::same_file::{self, ByList, FileLists, PlacedFrom};
use crate::schedule_settings::ScheduleSettings;
use crate::scoring_settings::ScoringSettings;
use crate::security_settings::{self, SecuritySettings};
use crate::seeding;
use crate::stall::{self, At, StuckFor, Watch};
use crate::storage_settings::StorageSettings;
use crate::task::{self, OWN, Owed, OwedSearch, TaskRecord};
use crate::task_handlers::{TITLE_LOOKUP, TITLE_REFRESH};
use crate::transfer::{self, Transfer};
use crate::verify;

/// The reason of a `client_unavailable` raised at start, and of a step that needed a client.
const NO_CLIENT: &str = "no download client configured";

/// Begins why a Download is ruled out.
const PROFILE_CHANGED: &str = "profile changed";

/// How long Jobs wait after a refusal before asking again: an Indexer turning down links,
/// the client turning down adds.
pub(crate) const RETRY_SECONDS: i64 = 600;

/// The failed try at which a Release is refused for its link.
const LINK_TRIES: u32 = 5;
/// The wait after a link's first failed try, doubled at each: the fifth is 2.5 hours in.
const LINK_WAIT: i64 = 600;

/// How long a Tracker goes unanswered before its `tracker_unavailable` is raised. A site
/// down for minutes fixes itself and needs nobody; an hour spans several Feed polls, so a
/// person hears of an outage that runs through a night.
const UNANSWERED_FOR: i64 = 3600;

/// The same for a Tracker that asks every call to wait (a 429 or a 503): it is up, and often
/// slows callers for hours.
const REFUSED_FOR: i64 = 24 * 3600;

/// A show a Feed Release names a Not listed episode of is refreshed past the File cache at
/// most this often: Feeds poll every 15 minutes, and a source rarely lists a season
/// minutes late.
const REFRESHED_FOR: i64 = 3600;

/// How long a background look-up held back with no known end waits.
const HELD_BACK_FOR: i64 = 3600;

/// Walks Jobs through the Stages. Cheap to clone.
#[derive(Clone)]
pub struct Engine {
    pub(crate) inner: Arc<Inner>,
}

/// What [`Engine::remove_title`] did, or for a plan would do.
pub struct TitleRemoval {
    pub title: Title,
    pub files: u32,
    pub deletes_files: bool,
    /// The files the Guard refused to delete, each with why; they stay on disk.
    pub kept: Vec<String>,
    /// With deleting, its files not on disk; with apply, after a scan looked for them.
    pub files_not_found: Vec<LibraryPath>,
    /// What to say before its running Downloads stop.
    pub hit_and_run: Vec<String>,
    /// False for a plan.
    pub applied: bool,
    /// `removed`, with `n files deleted` when it deleted any; for a plan, what saving would
    /// log. Null for a Title removed already.
    pub change: Option<String>,
}

/// What [`Engine::set_title`] did, so its caller need not read the event log.
#[derive(Debug, Default)]
pub struct Changed {
    /// What its events say, e.g. `profile none → hd ·
    /// not searched: no tracker`; null when the call changed nothing.
    pub change: Option<String>,
    /// The jobs a new profile judged again or started, for missing parts and held files, as
    /// they stand after.
    pub jobs: Vec<Job>,
    /// Why a new profile searched nothing; null when it searched or the profile stayed.
    pub not_searched: Option<NotSearched>,
}

pub(crate) struct Inner {
    pub(crate) settings: Live<EngineSettings>,
    pub(crate) scoring: Live<ScoringSettings>,
    pub(crate) matching: Live<MatchingSettings>,
    pub(crate) security: Live<SecuritySettings>,
    pub(crate) cleanup: Live<CleanupSettings>,
    pub(crate) cleanup_look: std::sync::Mutex<crate::cleaning_up::LastLook>,
    pub(crate) storage: Live<StorageSettings>,
    pub(crate) downloads: Live<DownloadSettings>,
    pub(crate) schedule_settings: Live<ScheduleSettings>,
    pub(crate) store: Store,
    pub(crate) bus: EventBus,
    pub(crate) plugins: Plugins,
    pub(crate) library_config: LibraryConfig,
    pub(crate) mode: Mode,
    scan: LibraryScan,
    pub(crate) wake: Notify,
    /// Media paths a placement found it may not write, for the probe loop to try again.
    probe_due: std::sync::Mutex<BTreeSet<MediaPathId>>,
    /// What [`Engine::on_disk`] gave up on, by path.
    pub(crate) hung: std::sync::Mutex<HashMap<PathBuf, AbortHandle>>,
    /// Held only for a moment: every Want read waits for it. Only the worker's round takes from
    /// it, so once found ready it stays ready while it reads.
    search_pacer: Mutex<Pacer>,
    /// [`Engine::queue_lookups`]'s last run, by the minute.
    pub(crate) lookups_queued: bowerbird_core::store::Kept<i64, AtomicBool>,
    /// [`Engine::queue_webhooks`]'s last run.
    pub(crate) webhooks_queued: bowerbird_core::store::Kept<(), ()>,
    /// Each running Download's progress as the stall check last saw it, by Job.
    watches: Mutex<HashMap<JobId, Watch>>,
    /// Each running Job's Download whose file list was read and may hold media.
    lists_read: Mutex<HashMap<JobId, ClientDownloadId>>,
    pub(crate) judged_library: crate::judged_library::KeptLibrary,
    pub(crate) stored_parts: bowerbird_core::store::Kept<(), want::StoredParts>,
    pub(crate) on_disk: bowerbird_core::store::Kept<(), media_file::OnDisk>,
    /// [`Engine::settle_wants`]'s last run, by the day and `ask_if_still_wanted_after_days`.
    settled: bowerbird_core::store::Kept<(String, u32), ()>,
    warned_no_media_path: bowerbird_core::store::Kept<Library, ()>,
    /// What each waiting Shadow choice was last judged from in this process. Empty at start,
    /// so a new build judges every choice once.
    judged_from: Mutex<HashMap<JobId, JudgedFrom>>,
    /// Each stuck Download's `stuck`, for the Live read, which never reads the store.
    pub(crate) stuck: Mutex<HashMap<ClientDownloadId, Stuck>>,
    /// The Downloads the last [`Engine::give_up_stuck`] found past their limit, and why. Not
    /// stored: the next run finds them again.
    given_up: Mutex<HashMap<ClientDownloadId, (RefusalCause, String)>>,
    /// A client chosen before that did not answer, and when: not asked again for each Download
    /// left in it.
    pub(crate) former_silent: Mutex<Option<(DownloadClientKind, Option<String>, TokioInstant)>>,
    /// The round's list, which answers fine, must not close this Warning while a Job
    /// still waits to add.
    adds_turned_down: Mutex<Option<AddsTurnedDown>>,
    /// Why a Job of this round waits: its Media path has no `download_folder`, or one the client
    /// cannot save into. The other Jobs go on.
    folder_refused: Mutex<Option<String>>,
    /// The own folders of Downloads no longer in the client, and since when.
    pub(crate) left_folders: Mutex<HashMap<PathBuf, TokioInstant>>,
    /// What the Live read asks the client for; the tick fills it.
    pub(crate) fetching: watch::Sender<Fetching>,
    /// The Trackers' answers `title_list_releases` gave, which a pick takes.
    pub(crate) pick_lists: Mutex<crate::pick::PickLists>,
    pub(crate) statting: gauges::Statting,
    /// The client's category as `/metrics` shows it.
    pub(crate) transfer: Mutex<Transfer>,
    /// The one Job whose Process and Place runs off the round (engine.md).
    pub(crate) file_work: Mutex<Option<FileWork>>,
    /// The one cross-seed whose files are read against its torrent, off the round.
    pub(crate) comparing: Mutex<Vec<crate::cross_seed::Comparing>>,
    /// Each running Job's search, off the round (searching.md).
    searches: std::sync::Mutex<HashMap<JobId, SearchWork>>,
    pub(crate) tracker_lines: crate::tracker_line::TrackerLines,
    /// The same for links: one asked of a Tracker holds back none of its searches.
    pub(crate) link_lines: crate::tracker_line::TrackerLines,
    /// Each Job's link at Fetch. An answer of `None` was not asked for.
    pub(crate) links: Beside<JobId, ReleaseId, Option<Linked>>,
    /// Each cross-seed's link.
    pub(crate) cross_seed_links: crate::cross_seed::Links,
    /// The file list of each Shadow choice about to be recorded.
    lists: Beside<JobId, ReleaseId, ()>,
    /// Each Job's choice judged against what a Feed offered since, which can read file lists.
    choices: Beside<JobId, ChoiceFrom, Result<ChoiceJudged, String>>,
    /// Each placed Job's left alternatives being judged.
    pub(crate) left_alternatives: Beside<JobId, (), ()>,
    /// The Titles whose Tasks are planned and queued now, once per call: [`Engine::queuing`].
    pub(crate) queuing: std::sync::Mutex<Vec<TitleId>>,
    /// Wakes the Task worker.
    pub(crate) tasks: Notify,
    /// A handler for each Task kind (`task_handlers::HANDLERS`).
    pub(crate) task_handlers: Vec<&'static dyn crate::task_handlers::TaskHandler>,
    pub(crate) task_clock: crate::task::TaskClock,
    /// When the waiting `title.search` Tasks are read again, by `task_clock`; none while none
    /// waits.
    pub(crate) searches_wake_at: std::sync::Mutex<Option<i64>>,
    /// Each Title whose Tuner search runs, or whose last one failed. A restart forgets
    /// both: the next ask searches.
    pub(crate) tuner_searches:
        std::sync::Mutex<HashMap<TitleId, crate::release_rank::TunerSearching>>,
}

/// One Job's Process and Place, in a task of its own so the round goes on meanwhile.
pub(crate) struct FileWork {
    pub(crate) job_id: JobId,
    /// Set when the Job is to stop: the task places nothing once it reads it.
    stop: Arc<AtomicBool>,
    task: FileTask,
}

/// One Job's search and judgment, in a task of its own so the round goes on meanwhile,
/// with what it judged from: the write checks those for moves.
struct SearchWork {
    task: tokio::task::JoinHandle<Transition>,
    running: JobRow,
    profile_id: Option<ProfileId>,
}

/// Where a Job's search runs this round.
enum Apart {
    /// In the round, awaited.
    Here,
    /// Off the round, not ended.
    Waiting,
    Done(Box<(SearchWork, Transition)>),
}

enum FileTask {
    Running(tokio::task::JoinHandle<Option<Transition>>),
    Done(Box<Option<Transition>>),
}

impl FileTask {
    fn finished(&self) -> bool {
        match self {
            Self::Running(handle) => handle.is_finished(),
            Self::Done(_) => true,
        }
    }

    /// The transition, once finished. A task that panicked placed what it placed before;
    /// `None` runs Process and Place again from the top, as a restart does.
    async fn output(self) -> Option<Transition> {
        match self {
            Self::Running(handle) => handle.await.unwrap_or_else(|error| {
                tracing::error!(%error, "processing and placing a download");
                None
            }),
            Self::Done(output) => *output,
        }
    }
}

/// Where the Job stands with the file work.
enum FileWorkFor {
    /// Its task is still working.
    Running,
    /// Its task ended with this.
    Done(Box<Option<Transition>>),
    /// Another Job's task is working.
    Busy,
    Free,
}

/// What the client said, in one call at the start of a tick, of the Downloads its Jobs
/// watch.
#[derive(Default)]
struct Polled {
    /// The client asked: its kind and address.
    client: Option<(DownloadClientKind, String)>,
    asked: HashSet<ClientDownloadId>,
    answer: Option<Result<HashMap<ClientDownloadId, ClientDownload>, OperationError>>,
    /// [`DownloadClient::why_stuck`]'s answer for each Download shown Stuck at the last poll
    /// and still downloading; none for one whose call failed.
    why_stuck: HashMap<ClientDownloadId, Option<String>>,
}

/// The worker's last probe of each Media path, and the Library Config it probed under.
#[derive(Default)]
struct MediaPathProbes {
    library: Option<Library>,
    media_paths: HashMap<MediaPathId, LastProbe>,
}

struct LastProbe {
    path: PathBuf,
    failed: Option<ProbeFailure>,
}

#[derive(Clone)]
struct ProbeFailure {
    at: Instant,
    /// Whether the folder was there: its appearing is worth a probe at once.
    existed: bool,
    error: String,
}

/// [`FolderCheck::error`] where there is none.
const NO_FOLDER: &str = "no folder there";

/// Why a Title's download waits: only a hand-written Library has such a Media path.
const NO_DOWNLOAD_FOLDER: &str = "The media path has no download folder";

/// What [`Engine::check_folder`] found at a path.
#[derive(Debug, Default, serde::Serialize, schemars::JsonSchema)]
pub struct FolderCheck {
    /// A folder is there.
    pub folder: bool,
    /// What placing a file there can do, as `media_path_list` shows a media path's probe.
    /// Absent with no folder, and in shadow, which does not probe.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub found: Option<bowerbird_core::plugin::StorageProbe>,
    /// Why there is no folder, or why the probe could not write there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// What a media path there would overlap, as its field takes it: another media path, one of
    /// Bowerbird's own folders or a folder downloads are saved in. Nothing is probed there. Of a
    /// download folder, the media path it would overlap.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlaps: Option<String>,
    /// Files would be copied here from `download_folder`, so each takes its space twice.
    pub copies: bool,
}

pub(crate) async fn folder_exists(path: &Path) -> bool {
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || path.is_dir())
        .await
        .unwrap_or(false)
}

/// An Event whose answer is the worker's next round: a match or a search a person waits
/// to see, or a running Download to leave the client. Events that start
/// their Jobs themselves wake it through `started`. `WantAdded` from the worker's own show
/// refresh also wakes it, to search the new Parts. `TitleRemoved` counts only for a Want
/// canceled before: otherwise the removal logs `WantCanceled` too.
fn wakes_worker(event: &Event) -> bool {
    matches!(
        event,
        Event::TitleRequested { .. }
            | Event::TitleIdentified { .. }
            // Any person's edit, so a change of match is searched at once.
            | Event::TitleMatchUpdated { by: Some(_), .. }
            | Event::TitleTagsUpdated { by: Some(_), .. }
            | Event::TitleProfileUpdated { by: Some(_), .. }
            | Event::TitleLocked { by: Some(_), .. }
            | Event::TitleUnlocked { by: Some(_), .. }
            | Event::TitleScopeUpdated { .. }
            | Event::TitleRequestCanceled { .. }
            | Event::TitleRemoved { .. }
            | Event::WarningAnswered { .. }
            // A Secret's name says nothing of its user: the client's password may be it.
            | Event::SecretSaved { .. }
            // Ending Onboarding raises what it held back (BEHAVIORS.md 8.12).
            | Event::OnboardingSkipped { .. }
    ) || matches!(event, Event::ConfigUpdated { keys, .. }
    // The round's list says at once whether the client saved answers.
    if keys.iter().any(|key| {
        key == "downloads.client"
            || DownloadClientKind::ALL.iter().any(|client| {
                key.strip_prefix(client.as_str())
                    .is_some_and(|key| key.starts_with('.'))
            })
    }))
}

/// The Media paths of `after` that `before` lacks or has at another path: each is scanned.
fn added_media_paths(before: Option<&Library>, after: &Library) -> Vec<MediaPathId> {
    (after.media_paths.iter())
        .filter(|media_path| {
            before
                .and_then(|before| before.media_path(&media_path.id))
                .is_none_or(|was| was.path != media_path.path)
        })
        .map(|media_path| media_path.id.clone())
        .collect()
}

/// Whether a Release has room where it is downloaded and placed.
pub(crate) enum Room {
    Fits,
    Short(NoRoom),
    /// A folder's free space cannot be read, or not in time.
    Unknown,
}

/// A Media path with too little free for a Release.
pub(crate) struct NoRoom {
    pub(crate) media_path_id: MediaPathId,
    pub(crate) needs: u64,
    free: u64,
}

impl NoRoom {
    fn reason(&self) -> String {
        format!(
            "{} · no room on media path {}: needs {}, has {}",
            DiskFault::Full,
            self.media_path_id,
            bowerbird_core::words::size(self.needs),
            bowerbird_core::words::size(self.free)
        )
    }
}

/// The failed step of a file a Media path refused: `line` is its reason, before the disk's own
/// words. With no line the error is not the disk's.
fn refused_by_disk(
    stage: Stage,
    step: JobStep,
    error: OperationError,
    line: Option<String>,
) -> NewStepResult {
    let mut failed = NewStepResult::failed(stage, step, error);
    if let Some(line) = line {
        let error = std::mem::replace(&mut failed.reason, line);
        failed.detail = Some(Box::new(StepDetail::NotPlaced { error }));
    }
    failed
}

/// Where a Title's Download is saved and placed, and as what.
struct Route {
    media_path_id: MediaPathId,
    path: PathBuf,
    folder: PathBuf,
    placed: Option<PlacedAs>,
}

/// Whether placing takes no more space than the Download does.
fn one_file(placed: Option<PlacedAs>) -> bool {
    matches!(placed, Some(PlacedAs::HardLink | PlacedAs::Shared))
}

/// The bytes Downloads underway still take, by the folder they are written to.
#[derive(Default)]
pub(crate) struct Claims(BTreeMap<PathBuf, u64>);

impl Claims {
    /// A Download of `bytes`, `left` of them still to come, is saved and placed along `route`.
    fn add(&mut self, route: Route, bytes: u64, left: u64) {
        let copy = if one_file(route.placed) { 0 } else { bytes };
        for (dir, takes) in [(route.folder, left), (route.path, copy)] {
            let claimed = self.0.entry(dir).or_default();
            *claimed = claimed.saturating_add(takes);
        }
    }

    /// What they take of the free space of `dir`.
    fn at(&self, dir: &Path) -> u64 {
        self.0.get(dir).copied().unwrap_or_default()
    }
}

/// What is free for a Release of `bytes` where that is too little: in the download folder, and in
/// the Media path too where placing it makes a copy.
fn room_short(
    bytes: u64,
    placed: Option<PlacedAs>,
    (downloads, library): (u64, u64),
) -> Option<u64> {
    let free = if one_file(placed) {
        downloads
    } else {
        downloads.min(library)
    };
    (free < bytes).then_some(free)
}

/// How much has to be exceeded for a file that did not fit to be tried again. Full with more
/// free than it needs, as under a quota, waits for still more, not for the next look.
fn tried_above(needs: u64, free: Option<u64>) -> u64 {
    needs.max(free.unwrap_or_default())
}

/// The file's size; 0 when it cannot be read.
async fn file_bytes(path: &Path) -> u64 {
    let path = path.to_path_buf();
    let read = tokio::task::spawn_blocking(move || std::fs::metadata(path));
    read.await.ok().and_then(Result::ok).map_or(0, |m| m.len())
}

/// What one advance did: the worker keeps going while a Job moves.
enum Advanced {
    Moved,
    /// Moved, taking Parts from these Jobs.
    TookFrom(Vec<JobId>),
    /// Waiting on something outside: a Download, or a client that is down.
    Waiting,
}

/// The client turning down adds, as the last add found it. Kept in memory: a restart
/// forgets it, so its first round tries an add at once.
struct AddsTurnedDown {
    reason: String,
    tried_at: i64,
    /// A Job reached the add gate since the round's list last looked: while one does,
    /// the Warning stays open. A Job waiting before the gate, such as one with
    /// nowhere to go, does not count.
    asked: bool,
}

/// A Step that ended the Job. The Part goes to `part_state`.
struct Stop {
    part_state: PartState,
    step: NewStepResult,
}

/// Why the client gave no answer about a Download.
enum Lost {
    Stop(Stop),
    /// The client no longer has the Download.
    Gone(String),
}

/// The Job's Release refused for `parts`.
struct Refusing {
    stage: Stage,
    parts: Vec<PartId>,
    reason: String,
    cause: RefusalCause,
    steps: Vec<NewStepResult>,
    /// What Place put in the Library from it; the Job then ends with it.
    placed: Option<Transition>,
    /// The video too short or empty, by its name in the Download: a `file_incomplete`.
    incomplete: Option<(String, Incomplete)>,
    /// The refused video against the held file, for a cause one of its facts decides.
    /// Boxed: large, and most Refusings have none.
    compared: Option<Box<FileComparison>>,
    /// Its Download goes at once, whatever its Tracker's rule says: it still runs, or holds a
    /// program ([`refusing_program`]).
    remove_now: bool,
    /// Its Tracker's link failed: refused there alone.
    link: bool,
}

/// What a season pack's file list does to its Job ([`Engine::file_list`]).
enum FileList {
    /// As its name reads: the Job's Parts.
    Holds,
    /// These Parts in place of the Job's, with the step that says so.
    HoldsOthers(Vec<Part>, NewStepResult),
    Refused(Box<Refusing>),
}

/// [`Engine::let_go`]'s answer: the step to record, and the Download to seed out, if kept.
struct LetGo {
    step: Option<NewStepResult>,
    seed_out: Option<NewSeedingOut>,
}

/// The Refusal of a Download given up on as stuck.
fn stuck_refusal(stuck: &StuckFor) -> (RefusalCause, String) {
    let cause = match stuck.kind {
        StuckKind::NotStarted => RefusalCause::NotStarted,
        StuckKind::Stalled => RefusalCause::Stalled,
    };
    (cause, stall::reason(stuck.kind, stuck.waited))
}

/// A running Download no person picked, and its Title.
pub(crate) struct DownloadingUnder {
    pub(crate) row: JobRow,
    release: Release,
    pub(crate) title: Title,
    pub(crate) parts: Vec<Part>,
}

/// Those of the Titles under `profile_id`.
pub(crate) fn downloading_under(
    connection: &rusqlite::Connection,
    profile_id: &ProfileId,
) -> Result<Vec<DownloadingUnder>, StoreError> {
    let mut under = Vec::new();
    for row in job::running(connection)? {
        if row.job.stage != Stage::Fetch || row.job.picked {
            continue;
        }
        let Some(release) = row.release.clone() else {
            continue;
        };
        let title = want::title(connection, &row.job.title_id)?;
        if title.profile_id.as_ref() == Some(profile_id) {
            under.push(DownloadingUnder {
                parts: want::parts(connection, &title.id)?,
                row,
                release,
                title,
            });
        }
    }
    Ok(under)
}

/// The ids of `parts` not skipped: what a running Download is judged for.
pub(crate) fn unskipped<'a>(parts: impl Iterator<Item = &'a Part>) -> Vec<PartId> {
    (parts.filter(|part| part.state != PartState::Skipped))
        .map(|part| part.id.clone())
        .collect()
}

/// What a waiting Shadow choice is judged from besides the Releases: its Title's Profile and
/// the files its Parts hold. A change to either judges it again. In memory: see compare.md.
#[derive(Debug, Clone, PartialEq)]
struct JudgedFrom {
    profile: Option<(ProfileId, Profile)>,
    files: Vec<MediaFile>,
}

/// What [`Engine::judge_choice`] judges, the choice first: with another of these it starts over.
#[derive(PartialEq)]
struct ChoiceFrom {
    /// The Downloads of the Title's running Jobs: a pack among them costs none.
    in_client: Vec<ClientDownloadId>,
    releases: Vec<ReleaseId>,
    parts: Vec<Part>,
    from: JudgedFrom,
}

/// What a Decide over a waiting Shadow choice and the Job's alternatives found.
struct ChoiceJudged {
    /// The choice's own `rule chain` step: it may no longer be accepted.
    chosen: NewStepResult,
    /// The Parts the choice still fills or betters.
    held: Vec<PartId>,
    /// The best of the others that betters the choice, with its step and why.
    better: Option<(Judged, NewStepResult, String)>,
}

/// What Decide accepted for a ruled-out Download's Parts, best first.
struct JudgedAlternatives {
    accepted: Vec<Judged>,
    /// Together they hold every Part the Download is for.
    covers: bool,
}

/// The Release that replaces a Download, and all Decide accepted with it.
struct Replacement {
    best: Judged,
    accepted: Vec<Judged>,
}

impl JudgedAlternatives {
    /// The best, when the accepted together hold every Part: a season pack is replaced by
    /// singles only when they bring every episode it would.
    fn replacement(self) -> Result<Replacement, Self> {
        match self.accepted.first() {
            Some(best) if self.covers => Ok(Replacement {
                best: best.clone(),
                accepted: self.accepted,
            }),
            _ => Err(self),
        }
    }
}

/// What a Job keeps as `alternatives` of `accepted`, best first: each name once, without
/// `taken`.
fn alternatives(accepted: &[Judged], taken: Option<&Release>) -> Vec<Release> {
    let mut kept: Vec<Release> = Vec::new();
    for judged in accepted {
        let name = &judged.release.name;
        let same = |other: &Release| other.name.eq_ignore_ascii_case(name);
        if !taken.is_some_and(same) && !kept.iter().any(same) {
            kept.push(judged.release.clone());
        }
    }
    kept.truncate(job::ALTERNATIVES_KEPT);
    kept
}

/// What [`Engine::search_and_decide`] judges and whether it may go on choosing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Judging {
    /// The Indexers' Releases, or those `offered`, with what was collected. Only a Feed's
    /// collects when something better appeared; any other chooses at once.
    Search,
    /// A Feed's `choose_at` has come: chooses from what was collected.
    Choose,
    /// The Profile changed while choosing, or before a Feed's Job first judged: judges what
    /// was collected, or what the Feed offered, under the new one and chooses at once.
    NewProfile,
}

/// What Decide made of the Releases.
enum Choice {
    /// `best` is the index of the chosen Release; `distinct` and `acceptable` count the
    /// Releases judged and accepted, by name.
    Chosen {
        best: usize,
        level: String,
        distinct: usize,
        acceptable: usize,
        detail: StepDetail,
        why: ChosenWhy,
        /// The Job's `alternatives` from Fetch through Place.
        alternatives: Vec<Release>,
    },
    Missed(bowerbird_core::Missed),
}

/// Why a running Job stops what it is doing.
enum Stopping<'a> {
    /// It ends `canceled`.
    Ended(&'static str),
    /// A person canceled its Download: it goes on to the next best Release.
    Download(&'a DownloadCancel, &'a Release),
}

/// A film's piece placed under its placing name, waiting to replace the old piece at `path`.
struct WaitingPiece {
    part: PartId,
    path: LibraryPath,
    cleared: Cleared,
    at: PathBuf,
}

/// Why one file was not placed.
enum Unplaced {
    NotLoaded,
    Failed(Box<NewStepResult>),
}

impl From<NewStepResult> for Unplaced {
    fn from(step: NewStepResult) -> Self {
        Self::Failed(Box::new(step))
    }
}

/// How Place ended.
enum Placing {
    /// The Job is canceled; nothing was placed.
    Canceled,
    Done(Transition),
    /// The Media path is not loaded: the Download waits for it.
    NotLoaded,
    /// Nothing placed, and not the Release's fault.
    Failed(Vec<NewStepResult>),
    Refuse(Refusing),
}

impl Engine {
    #[allow(
        clippy::too_many_arguments,
        reason = "one per settings section and service; main.rs calls it once"
    )]
    pub fn new(
        settings: Live<EngineSettings>,
        scoring: Live<ScoringSettings>,
        matching: Live<MatchingSettings>,
        security: Live<SecuritySettings>,
        storage: Live<StorageSettings>,
        downloads: Live<DownloadSettings>,
        schedule_settings: Live<ScheduleSettings>,
        cleanup: Live<CleanupSettings>,
        store: Store,
        bus: EventBus,
        plugins: Plugins,
        library_config: LibraryConfig,
        statting: gauges::Statting,
        mode: Mode,
    ) -> Self {
        let scan = LibraryScan::new(
            store.clone(),
            bus.clone(),
            library_config.clone(),
            plugins.container_reader.clone(),
        );
        Self {
            inner: Arc::new(Inner {
                scan,
                search_pacer: Mutex::new(settings.get().pacer()),
                schedule_settings,
                cleanup,
                cleanup_look: Default::default(),
                lookups_queued: Default::default(),
                webhooks_queued: Default::default(),
                judged_library: Default::default(),
                stored_parts: Default::default(),
                on_disk: Default::default(),
                settled: Default::default(),
                warned_no_media_path: Default::default(),
                watches: Mutex::default(),
                lists_read: Mutex::default(),
                judged_from: Mutex::default(),
                stuck: Mutex::default(),
                given_up: Mutex::default(),
                former_silent: Mutex::default(),
                adds_turned_down: Mutex::default(),
                folder_refused: Mutex::default(),
                left_folders: Mutex::default(),
                fetching: watch::Sender::default(),
                pick_lists: Mutex::default(),
                statting,
                transfer: Mutex::default(),
                file_work: Mutex::default(),
                comparing: Mutex::default(),
                searches: std::sync::Mutex::default(),
                tracker_lines: crate::tracker_line::TrackerLines::default(),
                link_lines: crate::tracker_line::TrackerLines::default(),
                links: Beside::default(),
                cross_seed_links: Beside::default(),
                lists: Beside::default(),
                choices: Beside::default(),
                left_alternatives: Beside::default(),
                queuing: std::sync::Mutex::default(),
                settings,
                scoring,
                matching,
                security,
                storage,
                downloads,
                store,
                bus,
                plugins,
                library_config,
                mode,
                wake: Notify::new(),
                probe_due: std::sync::Mutex::default(),
                hung: std::sync::Mutex::default(),
                tasks: Notify::new(),
                task_handlers: crate::task_handlers::HANDLERS.to_vec(),
                task_clock: crate::task::TaskClock::new(),
                // A restart may have left some waiting.
                searches_wake_at: std::sync::Mutex::new(Some(0)),
                tuner_searches: std::sync::Mutex::default(),
            }),
        }
    }

    /// A probe writes a file into a Media path, and creates a new one's folder: Shadow writes
    /// nothing there.
    fn probes(&self) -> bool {
        !self.inner.mode.is_shadow()
    }

    /// Whether `path` is a folder and, outside Shadow, what placing a file there can do: the
    /// probe `media_path_list` serves, recorded nowhere. Its files are removed after it.
    /// `own`: its `download_folder`, when it has one. `edited`: the Library in place of the one
    /// saved.
    pub async fn check_folder(
        &self,
        path: PathBuf,
        moving: Option<MediaPathId>,
        own: Option<PathBuf>,
        edited: Option<Library>,
    ) -> FolderCheck {
        if !path.is_absolute() {
            return FolderCheck {
                error: Some(format!(
                    "an absolute path, like {}",
                    bowerbird_core::MediaPath::EXAMPLE
                )),
                ..FolderCheck::default()
            };
        }
        let overlaps = self.overlaps(&path, moving, edited).await;
        if !folder_exists(&path).await {
            return FolderCheck {
                error: Some(NO_FOLDER.to_owned()),
                overlaps,
                ..FolderCheck::default()
            };
        }
        if overlaps.is_some() {
            return FolderCheck {
                folder: true,
                overlaps,
                ..FolderCheck::default()
            };
        }
        let (found, error) = if self.probes() {
            match self.inner.plugins.placer.probe(path.clone()).await {
                Ok(found) => (Some(found), None),
                Err(error) => (None, Some(error.message)),
            }
        } else {
            (None, None)
        };
        let writable = error.is_none() && found.as_ref().is_none_or(|found| !found.read_only);
        let own = own.filter(|own| !own.as_os_str().is_empty() && self.has_client());
        let copies = writable
            && match own {
                Some(folder) => self.check_copy(&folder, &path).await == Some(PlacedAs::Copy),
                None => false,
            };
        FolderCheck {
            folder: true,
            found,
            error,
            overlaps: None,
            copies,
        }
    }

    fn has_client(&self) -> bool {
        (self.inner.plugins.download_client)().is_some()
    }

    /// `None` when a folder cannot be written.
    async fn check_copy(&self, folder: &Path, path: &Path) -> Option<PlacedAs> {
        let placer = &self.inner.plugins.placer;
        match placer.check_copy(folder.to_owned(), path.to_owned()).await {
            Ok(placed) => Some(placed),
            Err(error) => {
                tracing::info!(download_folder = %folder.display(), path = %path.display(), %error,
                    "a copy check could not place its file");
                None
            }
        }
    }

    /// Checks each Media path whose folder and download folder were not checked yet, in Shadow
    /// too, and keeps the `files_copied` Warning in step. `raise`: a start's, which may open it.
    pub async fn check_copies(&self, raise: bool) -> Result<(), StoreError> {
        let Some(library) = self.inner.library_config.library() else {
            return Ok(());
        };
        let checks = self.inner.scan.copy_checks();
        let mut changed = checks.retain(&library);
        for media_path in &library.media_paths {
            let (id, path) = (&media_path.id, &media_path.path);
            let own = media_path.own_download_folder();
            let Some(folder) = own.filter(|_| self.has_client()) else {
                changed |= checks.remove(id);
                continue;
            };
            if checks.has(id, path, folder) {
                continue;
            }
            changed |= checks.remove(id);
            if self.folder_answers(path).await != Some(true)
                || self.folder_answers(folder).await.is_none()
                || !self.probe_writes(&library, media_path).await?
            {
                continue;
            }
            let (engine, from, into) = (self.clone(), folder.to_owned(), path.clone());
            let check = async move { engine.check_copy(&from, &into).await };
            let Some(placed) = self.on_disk(path, check).await else {
                continue;
            };
            let found = CopyCheck {
                path: path.clone(),
                placed,
                download_folder: folder.to_owned(),
            };
            checks.set(id.clone(), found);
            changed = true;
        }
        if changed {
            self.inner.bus.nudge(Nudge::CopyCheck);
        }
        if changed || raise {
            let copying = checks.copying();
            let logged = (self.inner.store)
                .call(move |c| {
                    let transaction = c.transaction()?;
                    let logged = warning::files_copied(&transaction, &copying, raise)?;
                    transaction.commit()?;
                    Ok(logged)
                })
                .await?;
            if let Some(event) = logged {
                self.inner.bus.publish(event);
            }
        }
        Ok(())
    }

    /// Whether `folder`, a Media path's `download_folder`, is a folder here and apart from every
    /// Media path, of `edited` in place of the Library saved. Writes nothing.
    pub async fn check_download_folder(
        &self,
        folder: PathBuf,
        edited: Option<Library>,
    ) -> FolderCheck {
        if !folder.is_absolute() {
            return FolderCheck {
                error: Some("an absolute path, like /downloads/films".to_owned()),
                ..FolderCheck::default()
            };
        }
        let library = edited.or_else(|| self.inner.library_config.library());
        let looked = folder.clone();
        let overlaps = tokio::task::spawn_blocking(move || {
            bowerbird_library::media_path_in_the_way(&library?, &looked)
        })
        .await
        .ok()
        .flatten();
        let folder = folder_exists(&folder).await;
        FolderCheck {
            folder,
            error: (!folder).then(|| NO_FOLDER.to_owned()),
            overlaps,
            ..FolderCheck::default()
        }
    }

    /// What a Media path at `path` would overlap: the Library's other Media paths, Bowerbird's
    /// own folders, the folders downloads are saved in. The `download_folder` of `moving` is left
    /// out: the same save may change it, and refuses an overlap.
    async fn overlaps(
        &self,
        path: &Path,
        moving: Option<MediaPathId>,
        edited: Option<Library>,
    ) -> Option<String> {
        let library_config = self.inner.library_config.clone();
        let library = edited.or_else(|| library_config.library());
        let (typed, among) = (path.to_owned(), library.clone());
        let moved = moving.clone();
        let clash = tokio::task::spawn_blocking(move || {
            library_config
                .own_folders()
                .refusal(&among?, &typed, moved.as_ref())
        })
        .await
        .ok()
        .flatten();
        if clash.is_some() {
            return clash;
        }
        let path = path.to_owned();
        tokio::task::spawn_blocking(move || {
            (library?.media_paths.iter())
                .filter(|media_path| moving.as_ref() != Some(&media_path.id))
                .find_map(|media_path| {
                    let name = bowerbird_library::download_folder_of(&media_path.id);
                    let folder = media_path.own_download_folder()?;
                    bowerbird_library::save_path_in_the_way(&path, folder, &name)
                })
        })
        .await
        .ok()
        .flatten()
    }

    /// The worker, for the life of the process. Only `serve` starts it.
    pub fn start(&self) {
        let poll = Duration::from_secs(self.inner.settings.get().poll_interval_seconds.max(1));
        // A scan writes nothing, so an added Media path is scanned in either mode.
        let probing = self.probes();
        // Apart from Jobs: probing or scanning a slow disk never holds them up.
        let library = self.clone();
        let mut changes = self.inner.library_config.config().clone();
        // Read now: a path added from here on is one to scan.
        let known = self.inner.library_config.library();
        tokio::spawn(async move {
            let mut starting = true;
            // So is one a stop came before the first scan of.
            let mut probes = MediaPathProbes {
                library: library.scanned_before(known).await,
                ..MediaPathProbes::default()
            };
            library.forget_removed_media_paths().await;
            library.probe_media_paths(&mut probes, probing).await;
            // After the probe, which creates a missing folder: a scan before it is refused, and
            // the Warning stays until the next one.
            if let Err(error) = library.scan_not_loaded().await {
                tracing::error!(%error, "scanning the media paths not loaded");
            }
            loop {
                match library.check_copies(starting).await {
                    Ok(()) => starting = false,
                    Err(error) => tracing::error!(%error, "checking whether files are copied"),
                }
                if let Err(error) = library.follow_room().await {
                    tracing::error!(%error, "following the room on media paths");
                }
                if let Err(error) = library.approve_marks().await {
                    tracing::error!(%error, "approving what is marked for cleanup");
                }
                if let Err(error) = library.clean_up().await {
                    tracing::error!(%error, "deleting what is approved for cleanup");
                }
                tokio::select! {
                    Ok(()) = changes.changed() => {}
                    () = tokio::time::sleep(poll) => {}
                }
                library.probe_media_paths(&mut probes, probing).await;
            }
        });
        // Apart from each other: a background look-up may wait for its source, and one a person
        // asked for is queued meanwhile.
        let looking = self.clone();
        tokio::spawn(async move {
            let mut every_second = every_second();
            loop {
                every_second.tick().await;
                if let Err(error) = looking.queue_lookups(date::now_seconds()).await {
                    tracing::error!(%error, "queuing look-ups");
                }
            }
        });
        let background = self.clone();
        tokio::spawn(async move {
            let mut every_second = every_second();
            loop {
                every_second.tick().await;
                if let Err(error) = background.work_background_at(date::now_seconds()).await {
                    tracing::error!(%error, "running a background task");
                }
            }
        });
        // Subscribed before returning, so an Event right after `start` is not missed.
        let mut events = self.inner.bus.subscribe();
        let woken = self.clone();
        tokio::spawn(async move {
            loop {
                match events.recv().await {
                    Ok(logged) if wakes_worker(&logged.event) => woken.inner.wake.notify_one(),
                    Ok(_) => {}
                    Err(RecvError::Lagged(skipped)) => {
                        tracing::debug!(skipped, "the worker missed events; waking it");
                        woken.inner.wake.notify_one();
                    }
                    // Never: `woken` keeps the bus sender alive.
                    Err(RecvError::Closed) => return,
                }
            }
        });
        let live = self.clone();
        tokio::spawn(async move { live.read_live_progress().await });
        let engine = self.clone();
        tokio::spawn(async move {
            engine.remove_placing_leftovers().await;
            engine.remove_unpack_folders(None).await;
            // After the sweep: it would remove a move's copy folder a Task had just begun.
            let tasks = engine.clone();
            tokio::spawn(async move { tasks.work_tasks().await });
            engine.begin_onboarding().await;
            engine.check_client_configured().await;
            engine.wait_for_client().await;
            loop {
                engine.pace().await;
                if let Err(error) = engine.round_at(date::now_seconds()).await {
                    tracing::error!(%error, "reading jobs");
                }
                metrics::counter!("bowerbird_worker_rounds_total").increment(1);
                tokio::select! {
                    () = engine.inner.wake.notified() => {}
                    () = tokio::time::sleep(poll) => {}
                }
            }
        });
    }

    /// Probes each Media path at startup, one added or given another path at once, and a Media
    /// path that failed as soon as its folder appears, or else every ten minutes (a disk mounted
    /// later). One not loaded is not probed until it is, since a probe writes. A missing folder
    /// is created first when the Media path has never held a file. A
    /// failure is logged once until it changes. A path added since `probes.library` is scanned once
    /// probed. Without `probing`, it only scans.
    async fn probe_media_paths(&self, probes: &mut MediaPathProbes, probing: bool) {
        const RETRY: Duration = Duration::from_secs(600);
        let Some(library) = self.inner.library_config.library() else {
            return;
        };
        let mut added = Vec::new();
        let noticed = date::now_seconds();
        if probes.library.as_ref() != Some(&library) {
            probes
                .media_paths
                .retain(|id, _| library.media_path(id).is_some());
            let before = probes.library.as_ref();
            added = added_media_paths(before, &library);
            probes.library = Some(library.clone());
            self.forget_removed_media_paths().await;
        }
        if probing {
            for media_path in &library.media_paths {
                let media_path_id = &media_path.id;
                let due = self.probe_due().remove(media_path_id);
                let last = (probes.media_paths.get(media_path_id))
                    .filter(|last| !due && last.path == media_path.path);
                // One that worked is not looked at again: an idle Bowerbird wakes no disk.
                if last.is_some_and(|last| last.failed.is_none()) {
                    continue;
                }
                match self.probe_writes(&library, media_path).await {
                    Ok(true) => {}
                    Ok(false) => {
                        probes.media_paths.remove(media_path_id);
                        continue;
                    }
                    Err(error) => {
                        tracing::error!(media_path = %media_path_id, %error, "looking at a media path");
                        continue;
                    }
                }
                let failed = (probes.media_paths.get(media_path_id))
                    .filter(|last| !due && last.path == media_path.path)
                    .and_then(|last| last.failed.clone());
                let (engine, id, path) =
                    (self.clone(), media_path_id.clone(), media_path.path.clone());
                let probe = async move {
                    let exists = folder_exists(&path).await;
                    if failed.is_some_and(|failed| {
                        failed.existed == exists && failed.at.elapsed() < RETRY
                    }) {
                        return None;
                    }
                    if !exists {
                        engine.create_root_folder(&id, &path).await;
                    }
                    let found = engine.inner.plugins.placer.probe(path.clone()).await;
                    let existed = found.is_ok() || folder_exists(&path).await;
                    Some((found.map_err(|error| error.message), existed))
                };
                let Some(probed) = self.on_disk(&media_path.path, probe).await else {
                    // Probed once the disk answers.
                    probes.media_paths.remove(media_path_id);
                    continue;
                };
                let Some((found, existed)) = probed else {
                    continue;
                };
                let before = probes
                    .media_paths
                    .get(media_path_id)
                    .and_then(|last| last.failed.clone());
                let failed = match &found {
                    // Probed again like a failure, in case it is remounted, but said once.
                    Ok(found) if found.read_only => {
                        const READ_ONLY: &str = "read-only";
                        if before
                            .as_ref()
                            .is_none_or(|before| before.error != READ_ONLY)
                        {
                            tracing::info!(media_path = %media_path_id, "a media path is read-only; nothing is placed there");
                        }
                        Some(ProbeFailure {
                            at: Instant::now(),
                            existed,
                            error: READ_ONLY.to_owned(),
                        })
                    }
                    Ok(found) => {
                        tracing::info!(media_path = %media_path_id, filesystem = %found.filesystem,
                        methods = ?found.methods, "probed a media path's storage");
                        None
                    }
                    Err(error) => {
                        if before.as_ref().is_none_or(|before| before.error != *error) {
                            tracing::warn!(media_path = %media_path_id, %error, "probing a media path's storage");
                        }
                        Some(ProbeFailure {
                            at: Instant::now(),
                            existed,
                            error: error.clone(),
                        })
                    }
                };
                probes.media_paths.insert(
                    media_path_id.clone(),
                    LastProbe {
                        path: media_path.path.clone(),
                        failed,
                    },
                );
                self.record_probe(media_path, found).await;
            }
        }
        // A refusal also raises a Warning; either way the Media path waits for the next scan.
        for media_path_id in added {
            if let Err(error) = self
                .queue_added_path_scan(media_path_id.clone(), noticed)
                .await
            {
                tracing::info!(media_path = %media_path_id, %error,
                    "an added media path was not queued for a scan; it waits for the next library scan");
            }
        }
    }

    /// Whether a probe may write in the Media path: it is loaded, or it never held a file, so
    /// its folder may be made.
    async fn probe_writes(
        &self,
        library: &Library,
        media_path: &MediaPath,
    ) -> Result<bool, StoreError> {
        let id = media_path.id.clone();
        let new = (self.inner.store).read(move |c| media_file::media_path_is_new(c, &id));
        if new.await? {
            return Ok(true);
        }
        self.look(library, media_path, STANDS).await?;
        Ok(!self.not_loaded(library).await?.contains(&media_path.id))
    }

    fn probe_due(&self) -> std::sync::MutexGuard<'_, BTreeSet<MediaPathId>> {
        (self.inner.probe_due.lock()).unwrap_or_else(PoisonError::into_inner)
    }

    async fn record_probe(&self, media_path: &MediaPath, found: Result<StorageProbe, String>) {
        let (id, path) = (media_path.id.clone(), media_path.path.clone());
        let recorded = self
            .inner
            .store
            .call(move |c| media_path_storage::record(c, &id, &path, &found))
            .await;
        match recorded {
            Ok(logged) => {
                if !logged.is_empty() {
                    // Once writable, the Wants headed for it may search now.
                    self.inner.wake.notify_one();
                }
                for event in logged {
                    self.inner.bus.publish(event);
                }
            }
            Err(error) => {
                tracing::error!(media_path = %media_path.id, %error, "recording a media path's probe")
            }
        }
    }

    /// Probes a Media path that just refused a file (BEHAVIORS.md 5.6): whether it is
    /// read-only. The probe loop then watches it for being writable again.
    async fn turned_read_only(&self, media_path_id: &MediaPathId) -> bool {
        let library = self.inner.library_config.library();
        let Some(media_path) = library
            .as_ref()
            .and_then(|library| library.media_path(media_path_id))
            .filter(|_| self.probes())
        else {
            return false;
        };
        let probed = self.inner.plugins.placer.probe(media_path.path.clone());
        let Ok(found) = probed.await else {
            return false;
        };
        if !found.read_only {
            return false;
        }
        self.record_probe(media_path, Ok(found)).await;
        self.probe_due().insert(media_path_id.clone());
        true
    }

    /// The disk's failure as a constant and one line, never its own text; `None` when the
    /// message is Bowerbird's.
    pub(crate) async fn disk_fault_line(
        &self,
        media_path_id: &MediaPathId,
        source: &Path,
        error: &OperationError,
    ) -> Option<String> {
        let mut fault = error.disk_fault?;
        if fault == DiskFault::Full {
            let bytes = file_bytes(source).await;
            self.media_path_full(media_path_id, bytes, false).await;
        }
        if matches!(fault, DiskFault::ReadOnly | DiskFault::NoPermission)
            && self.turned_read_only(media_path_id).await
        {
            fault = DiskFault::ReadOnly;
        }
        let line = match fault {
            DiskFault::Full => "no space left on",
            DiskFault::ReadOnly => "Bowerbird cannot write to",
            DiskFault::NoPermission => "no permission to put the file on",
            DiskFault::Other => "the file could not be put on",
        };
        Some(format!(
            "{} · {line} media path {media_path_id}",
            fault.as_str()
        ))
    }

    /// Raises the Media path's `media_path_full`: it had no room for a file of `bytes`, or a
    /// Download that needs them is `waiting`.
    async fn media_path_full(&self, media_path_id: &MediaPathId, bytes: u64, waiting: bool) {
        let id = media_path_id.clone();
        let raised = (self.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                let logged = warning::media_path_full(&transaction, &id, bytes, waiting)?;
                transaction.commit()?;
                Ok(logged)
            })
            .await;
        match raised {
            Ok(logged) => logged.into_iter().for_each(|e| self.inner.bus.publish(e)),
            Err(error) => {
                tracing::error!(media_path = %media_path_id, %error, "raising a full media path")
            }
        }
    }

    /// The Title's, by how files from its download folder were last found to be placed; none
    /// where no Media path or download folder is set.
    async fn route(&self, title: &Title) -> Option<Route> {
        let (library, choice) = self.choose_media_path(title).await.ok()?;
        let media_path = library.media_path(&choice.media_path_id)?;
        let (path, folder) = (media_path.path.clone(), media_path.own_download_folder()?);
        let checks = self.inner.scan.copy_checks();
        Some(Route {
            placed: checks.placed(&choice.media_path_id, &path, folder),
            folder: folder.to_owned(),
            path,
            media_path_id: choice.media_path_id,
        })
    }

    /// What the Downloads underway still take, that of the Job `except` left out.
    pub(crate) async fn claims(&self, except: Option<&JobId>) -> Claims {
        let mut claims = Claims::default();
        let underway = self.inner.store.call(|c| job::underway(c)).await;
        let underway = underway.unwrap_or_else(|error| {
            tracing::error!(%error, "reading the downloads underway");
            Vec::new()
        });
        // Jobs of one Title may share a Download: it counts once, and not for its own.
        let own = |one: &job::Underway| except == Some(&one.job_id);
        let mut counted: HashSet<ClientDownloadId> = (underway.iter().filter(|one| own(one)))
            .map(|one| one.client_download_id.clone())
            .collect();
        for one in underway {
            if !counted.insert(one.client_download_id) {
                continue;
            }
            if let Some(route) = self.route(&one.title).await {
                claims.add(route, one.bytes, one.left);
            }
        }
        claims
    }

    /// Whether a Release of `bytes`, `done` of them downloaded, has room beside `claims`: counted
    /// as a copy where it is not known how files are placed. One of no known size fits.
    pub(crate) async fn room_for(
        &self,
        title: &Title,
        (bytes, done): (Option<u64>, u64),
        claims: Arc<Claims>,
    ) -> Room {
        let Some(bytes) = bytes else {
            return Room::Fits;
        };
        let Some(route) = self.route(title).await else {
            return Room::Fits;
        };
        let (media_path_id, placed) = (route.media_path_id, route.placed);
        let (path, folder) = (route.path, route.folder);
        let left = async |dir: PathBuf| {
            let claimed = claims.at(&dir);
            Some(self.free_bytes(Some(dir)).await?.saturating_sub(claimed))
        };
        let (Some(downloads), Some(library)) = tokio::join!(left(folder), left(path)) else {
            return Room::Unknown;
        };
        match room_short(bytes, placed, (downloads.saturating_add(done), library)) {
            Some(free) => Room::Short(NoRoom {
                media_path_id,
                needs: bytes,
                free,
            }),
            None => Room::Fits,
        }
    }

    /// What the room there is now allows: a Job waiting for it goes on, and a Download kept
    /// because its file did not fit is placed again. Then closes the `media_path_full` of each
    /// Media path that left the Library, or where neither is short and the file that did not fit
    /// has room. Where the free space cannot be read all stays.
    pub async fn follow_room(&self) -> Result<(), StoreError> {
        // Shadow downloads and places nothing.
        let shadow = self.inner.mode.is_shadow();
        let (open, waiting, kept) = (self.inner.store)
            .call(move |c| {
                let open = warning::full_media_paths(c)?;
                if shadow {
                    return Ok((open, Vec::new(), Vec::new()));
                }
                Ok((open, job::waiting_for_room(c)?, job::kept_for_room(c)?))
            })
            .await?;
        let mut short = BTreeSet::new();
        let mut go_on = Vec::new();
        let mut claims = Arc::default();
        if !waiting.is_empty() {
            claims = Arc::new(self.claims(None).await);
        }
        for waits in waiting {
            let room = self.room_for(&waits.title, (waits.bytes, 0), claims.clone());
            match room.await {
                Room::Fits => {
                    // The next one has what this one leaves.
                    if let Some(bytes) = waits.bytes
                        && let Some(route) = self.route(&waits.title).await
                    {
                        let mut more = Claims(claims.0.clone());
                        more.add(route, bytes, bytes);
                        claims = Arc::new(more);
                    }
                    go_on.push(waits.job_id);
                }
                // Not warned of: the Title goes to another Media path since. Fetch says so.
                Room::Short(no_room)
                    if !open
                        .iter()
                        .any(|f| f.media_path_id == no_room.media_path_id) =>
                {
                    go_on.push(waits.job_id);
                }
                Room::Short(no_room) => {
                    short.insert(no_room.media_path_id);
                }
                Room::Unknown => {
                    if let Ok((_, choice)) = self.choose_media_path(&waits.title).await {
                        short.insert(choice.media_path_id);
                    }
                }
            }
        }
        let mut again = Vec::new();
        for kept in kept {
            let Ok((library, choice)) = self.choose_media_path(&kept.title).await else {
                continue;
            };
            let id = choice.media_path_id;
            let path = library.media_path(&id).map(|found| found.path.clone());
            match self.free_bytes(path).await {
                Some(free) if free > kept.no_room => again.push(kept),
                _ => {
                    short.insert(id);
                }
            }
        }
        let library = self.inner.library_config.library();
        let mut settled = Vec::new();
        for full in open {
            let media_path = (library.as_ref()).and_then(|l| l.media_path(&full.media_path_id));
            let Some(path) = media_path.map(|media_path| media_path.path.clone()) else {
                settled.push(full.id);
                continue;
            };
            if short.contains(&full.media_path_id) {
                continue;
            }
            let fits = |free: u64| free > full.bytes;
            if full.waiting || self.free_bytes(Some(path)).await.is_some_and(fits) {
                settled.push(full.id);
            }
        }
        if settled.is_empty() && go_on.is_empty() && again.is_empty() {
            return Ok(());
        }
        let (logged, moved) = (self.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                let logged = (settled.iter())
                    .map(|id| warning::close(&transaction, id))
                    .collect::<Result<Vec<_>, _>>()?;
                let mut moved = go_on;
                for job_id in &moved {
                    job::room_found(&transaction, job_id)?;
                }
                for kept in &again {
                    let started = job::place_again(&transaction, kept)?;
                    moved.extend(started.into_iter().map(|job| job.id));
                }
                transaction.commit()?;
                Ok((logged, moved))
            })
            .await?;
        for event in logged {
            self.inner.bus.publish(event);
        }
        self.started(&moved);
        Ok(())
    }

    /// `None` too on a hung mount: it holds up neither the worker's round nor the look at the
    /// other Media paths.
    async fn free_bytes(&self, path: Option<PathBuf>) -> Option<u64> {
        let placer = self.inner.plugins.placer.clone();
        let read = move |path: &Path| placer.free_bytes(path);
        self.inner.statting.one(path?, read).await
    }

    async fn not_placed(
        &self,
        media_path_id: &MediaPathId,
        source: &Path,
        error: OperationError,
    ) -> NewStepResult {
        let line = self.disk_fault_line(media_path_id, source, &error).await;
        let full = error.disk_fault == Some(DiskFault::Full);
        let mut step = refused_by_disk(Stage::Place, JobStep::Placer, error, line);
        if full {
            let free = self.free_on(media_path_id).await;
            step.no_room = Some(tried_above(file_bytes(source).await, free));
        }
        step
    }

    /// The failed step of archives whose Media path has too little free to unpack them.
    async fn not_unpacked(&self, media_path_id: &MediaPathId, needs: u64) -> NewStepResult {
        self.media_path_full(media_path_id, needs, false).await;
        let free = self.free_on(media_path_id).await;
        let no_room = NoRoom {
            media_path_id: media_path_id.clone(),
            needs,
            free: free.unwrap_or_default(),
        };
        let (outcome, reason) = (StepOutcome::Failed, no_room.reason());
        let mut step = NewStepResult::new(Stage::Process, JobStep::Processor, outcome, reason);
        step.no_room = Some(tried_above(needs, free));
        step
    }

    async fn free_on(&self, media_path_id: &MediaPathId) -> Option<u64> {
        let library = self.inner.library_config.library()?;
        let path = library.media_path(media_path_id)?.path.clone();
        self.free_bytes(Some(path)).await
    }

    /// Only for a Media path that never held a file: for one that did, a missing folder is a
    /// disk not mounted, and creating it would fill the disk underneath. `create_dir`, not
    /// `create_dir_all`: the parent must be there already.
    async fn create_root_folder(&self, media_path_id: &MediaPathId, path: &Path) {
        let id = media_path_id.clone();
        let fresh = self
            .inner
            .store
            .call(move |c| media_file::media_path_is_new(c, &id))
            .await;
        match fresh {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => {
                tracing::error!(media_path = %media_path_id, %error, "reading a media path's files");
                return;
            }
        }
        let folder = path.to_owned();
        let created = tokio::task::spawn_blocking(move || std::fs::create_dir(folder)).await;
        match created {
            Ok(Ok(())) => tracing::info!(media_path = %media_path_id, path = %path.display(),
                "created a media path's folder"),
            // The probe that follows says what is wrong.
            Ok(Err(_)) => {}
            Err(error) => {
                tracing::error!(media_path = %media_path_id, %error, "creating a media path's folder")
            }
        }
    }

    /// Scans every Media path in this call, not as Tasks, and makes a Title with no Want of what
    /// it finds: for tests, which run no Task worker. One
    /// refusing Media path is logged by the scan and does not stop the others. `None`
    /// while the Library has no Media path.
    #[cfg(feature = "testing")]
    pub async fn scan_library(
        &self,
    ) -> Result<Option<bowerbird_library::LibraryScanOutput>, OperationError> {
        if self.inner.library_config.library().is_none() {
            return Ok(None);
        }
        let input = LibraryScanInput::default();
        self.inner.scan.scan_taking(input).await.map(Some)
    }

    /// The process's one scan: every scan shares what `media_path_list` says is scanning.
    pub fn library_scan(&self) -> &LibraryScan {
        &self.inner.scan
    }

    /// Whether any Tracker is on and built: with none, nothing searches.
    pub fn any_tracker(&self) -> bool {
        !(self.inner.plugins.indexers)().is_empty()
    }

    /// The staggered search's list for `tracker`: a season's missing Parts, or one film or
    /// episode, each. Not those the worker is about to search anyway, nor what the Tracker is not
    /// used for or no Media path takes.
    pub(crate) async fn missing_searches(
        &self,
        tracker: &IndexerId,
    ) -> Result<Vec<(TitleId, Vec<PartId>)>, StoreError> {
        let Some(indexer) = (self.inner.plugins.indexers)().remove(tracker) else {
            return Ok(Vec::new());
        };
        self.missing_where(|title| indexer.searched_for(title))
            .await
    }

    /// How many searches the first good read of these Trackers' Feeds starts, each Tracker with
    /// the Titles it is searched for. One whose Feed was read before starts none, and those
    /// asked together share each search.
    pub async fn first_read_searches(
        &self,
        trackers: Vec<(IndexerId, SearchedFor)>,
    ) -> Result<usize, StoreError> {
        let unread = (self.inner.store)
            .read(move |c| {
                let mut unread = Vec::new();
                for (id, searched_for) in trackers {
                    if feed::get(c, &id)?.row.succeeded_at.is_none() {
                        unread.push(searched_for);
                    }
                }
                Ok(unread)
            })
            .await?;
        if unread.is_empty() {
            return Ok(0);
        }
        let missing = self.missing_where(|title| unread.iter().any(|searches| searches(title)));
        Ok(missing.await?.len())
    }

    /// [`Engine::missing_searches`] of the Titles `searched_for` takes.
    async fn missing_where(
        &self,
        searched_for: impl Fn(&Title) -> bool + Sync,
    ) -> Result<Vec<(TitleId, Vec<PartId>)>, StoreError> {
        let library = self.judged_library().await?;
        let clock = self.search_clock(&library).await?;
        let used = |id: &TitleId| (library.titles.titles.get(id)).is_some_and(&searched_for);
        let mut missing: Vec<WantedPart> = (library.missing.iter())
            .filter(|w| used(&w.part.title_id) && !clock.due(&w.part.id))
            .cloned()
            .collect();
        let title_ids = missing.iter().map(|w| w.part.title_id.clone()).collect();
        let unplaceable = self.unplaceable(title_ids).await?;
        missing.retain(|w| !unplaceable.contains_key(&w.part.title_id));
        (self.inner.store)
            .read(move |c| Ok(job_starts(&missing, &numbering_and_parts(c, &missing)?)))
            .await
    }

    /// Queues a `title.search` for each Title with Parts flagged [`TitleFlag::SearchAgain`] that no
    /// Download holds; [`job::apply`] takes the flag from them once every Tracker asked has
    /// answered, so a canceled Task leaves it. A Title whose Media path is not loaded keeps it.
    /// Answers how many Titles it queued.
    pub async fn search_again(&self) -> Result<usize, StoreError> {
        let flag = TitleFlag::SearchAgain;
        let flagged = (self.inner.store).call(move |c| want::flagged(c, flag));
        let flagged = flagged.await?;
        if flagged.is_empty() {
            return Ok(0);
        }
        // Left to `search_due`, which also asks the Trackers whose Feed is off.
        let library = self.judged_library().await?;
        let clock = self.search_clock(&library).await?;
        let due: HashSet<PartId> = (library.missing.iter())
            .filter(|w| clock.due(&w.part.id))
            .map(|w| w.part.id.clone())
            .collect();
        let mut queued = 0;
        for (title_id, mut parts) in flagged {
            parts.retain(|part| !due.contains(part));
            // Its Task waits for its Trackers' limits.
            if (self.not_searched(&title_id).await?).is_some_and(|why| !why.waits()) {
                continue;
            }
            let (profiles, kinds) = (self.inner.plugins.profiles.clone(), self.kinds());
            let added = self
                .inner
                .store
                .call(move |c| {
                    let transaction = c.transaction()?;
                    let mut free = Vec::new();
                    for part in parts {
                        if job::held_elsewhere(&transaction, None, &part)?.is_none() {
                            free.push(part);
                        }
                    }
                    let title = want::title(&transaction, &title_id)?;
                    // No file of a Locked Title nor a pick: its flag goes now.
                    let mut groups = search_now(&transaction, &profiles, &title)?;
                    for group in &mut groups {
                        group.retain(|part| free.contains(part));
                    }
                    groups.retain(|group| !group.is_empty());
                    free.retain(|part| !groups.iter().flatten().any(|searched| searched == part));
                    want::clear_flag(&transaction, &title_id, flag, &free)?;
                    let added = task::queue_followed(&transaction, &kinds, &title_id, groups)?;
                    transaction.commit()?;
                    Ok(added)
                })
                .await?;
            queued += usize::from(added);
        }
        if queued > 0 {
            self.searches_owed();
        }
        Ok(queued)
    }

    /// The `metadata_refresh` run started at `since`: queues a background `title.refresh` Task
    /// for each filled Title whose facts are older than its [`pacing::refresh_age`], or that is due
    /// at any age, and answers how many it queued: a Title whose Task waits already is none.
    /// [`Engine::work_background_at`] runs them.
    pub async fn refresh_titles_since(&self, since: i64) -> Result<usize, OperationError> {
        let kinds = self.kinds();
        let (mut due, waiting) = (self.inner.store)
            .call(move |c| {
                let at_any_age = want::due_at_any_age(c)?;
                let mut due = Vec::new();
                for (title, filled_at) in want::filled_titles(c)? {
                    let parts = want::parts(c, &title.id)?;
                    let age = pacing::refresh_age(&title, &parts, since);
                    let good_for = if at_any_age.contains(&title.id) {
                        0
                    } else {
                        age
                    };
                    let due_at = filled_at.saturating_add(good_for);
                    if due_at <= since {
                        due.push((age, due_at, filled_at, title.id));
                    }
                }
                Ok((due, task::refreshing_titles(c, &kinds)?))
            })
            .await?;
        // What changes most often goes first.
        due.sort_by_key(|(age, due_at, ..)| (*age, *due_at));
        let tasks = (due.into_iter())
            // A Task the Title was looked up since ends without a look-up: it is none.
            .filter(|(_, _, filled_at, id)| waiting.get(id).is_none_or(|at| at <= filled_at))
            .map(|(.., id)| crate::task_handlers::background_refresh(id, since))
            .collect();
        Ok(self.queue_tasks(tasks).await?.len())
    }

    /// Makes every Title due, so the next `metadata_refresh` run looks each up again. One whose
    /// Task waits after a failed look-up waits no longer: that Task is canceled.
    pub async fn make_titles_due(&self) -> Result<(), OperationError> {
        let kinds = self.kinds();
        (self.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                want::make_refresh_due(&transaction)?;
                task::cancel_put_off(&transaction, &kinds)?;
                Ok(transaction.commit()?)
            })
            .await?;
        Ok(())
    }

    /// Advances every running Job as far as it goes now, file work included. A failing Job
    /// is logged and left for the next tick; it never holds back the others.
    pub async fn tick(&self) -> Result<(), StoreError> {
        self.tick_at(date::now_seconds()).await
    }

    /// [`Engine::tick`] at `now`, Unix seconds: when a choosing Job chooses is measured
    /// against it.
    pub async fn tick_at(&self, now: i64) -> Result<(), StoreError> {
        self.finish_file_work().await;
        self.round(now, true).await
    }

    /// The worker's round at `now`: [`Engine::tick_at`], but file work runs apart and the
    /// round never waits for it (engine.md).
    pub async fn round_at(&self, now: i64) -> Result<(), StoreError> {
        self.round(now, false).await
    }

    /// Waits for the file work that is running, if any, to end.
    async fn finish_file_work(&self) {
        let mut slot = self.inner.file_work.lock().await;
        if let Some(work) = slot.as_mut().filter(|work| !work.task.finished()) {
            let task = std::mem::replace(&mut work.task, FileTask::Done(Box::new(None)));
            work.task = FileTask::Done(Box::new(task.output().await));
        }
    }

    /// With `in_line`, a Job's file work is awaited where it starts.
    async fn round(&self, now: i64, in_line: bool) -> Result<(), StoreError> {
        if let Err(error) = self
            .inner
            .store
            .call(|c| job::forget_stale_collected(c))
            .await
        {
            tracing::error!(%error, "forgetting collected releases");
        }
        let task_now = self.now();
        if let Err(error) = (self.inner.store)
            .call(move |c| last_search::drop_old_links(c, task_now))
            .await
        {
            tracing::error!(%error, "dropping old searches' links");
        }
        match self
            .inner
            .store
            .call(|c| want::mark_out(c, &date::today()))
            .await
        {
            Ok(out) if !out.is_empty() => {
                tracing::info!(parts = out.len(), "unreleased parts are out, now missing");
            }
            Ok(_) => {}
            Err(error) => tracing::error!(%error, "marking out parts missing"),
        }
        // Before reading the running Jobs, so a tick judges a Feed's Job this starts.
        if let Err(error) = self.judge_left_alternatives(now, in_line).await {
            tracing::error!(%error, "judging placed jobs' alternatives");
        }
        let running = self.inner.store.call(|c| job::running(c)).await?;
        let runs = |id: &JobId| running.iter().any(|row| row.job.id == *id);
        self.inner.watches.lock().await.retain(|id, _| runs(id));
        self.inner.lists_read.lock().await.retain(|id, _| runs(id));
        self.inner.judged_from.lock().await.retain(|id, _| runs(id));
        self.searches().retain(|id, work| {
            if !runs(id) {
                work.task.abort();
            }
            runs(id)
        });
        let fetches = |id: &JobId| {
            (running.iter()).any(|row| row.job.id == *id && row.job.stage == Stage::Fetch)
        };
        self.inner.links.retain(fetches);
        self.inner.lists.retain(fetches);
        self.inner.choices.retain(fetches);
        self.inner.stuck.lock().await.retain(|id, _| {
            (running.iter()).any(|row| row.job.client_download_id.as_ref() == Some(id))
        });
        {
            // Guards the slot should a running Job ever end outside `advance`: its result
            // would never be collected and no other Job could start file work.
            let mut slot = self.inner.file_work.lock().await;
            if slot
                .as_ref()
                .is_some_and(|work| !runs(&work.job_id) && work.task.finished())
                && let Some(work) = slot.take()
                && let Some(placed) = work.task.output().await
                && !placed.media_files.is_empty()
            {
                tracing::warn!(job_id = %work.job_id, "files placed for an ended job are unrecorded");
            }
        }
        let polled = self.poll(&running).await;
        // Jobs another took Parts from this round: their rows above are stale.
        let mut took_from = HashSet::new();
        for mut job in running {
            if took_from.contains(&job.job.id) {
                let id = job.job.id.clone();
                job = self.inner.store.call(move |c| job::get(c, &id)).await?;
                if job.job.state != JobState::Running {
                    continue;
                }
            }
            loop {
                let id = job.job.id.clone();
                match self.advance(&job, &polled, now, in_line).await {
                    Ok(Advanced::Waiting) => break,
                    Ok(Advanced::Moved) => {}
                    Ok(Advanced::TookFrom(ids)) => took_from.extend(ids),
                    Err(error) => {
                        tracing::error!(job_id = %id, %error, "advancing a job");
                        break;
                    }
                }
                job = self.inner.store.call(move |c| job::get(c, &id)).await?;
                if job.job.state != JobState::Running {
                    break;
                }
            }
        }
        self.settle_wants().await;
        self.forget_removed_indexers().await;
        // Before the list, which then holds what this added.
        self.cross_seed(now, in_line).await;
        let listed = self.read_category().await;
        // The sweep reads Jobs after the list. Safe while only this tick sets seeding_since:
        // a Job placed between the two would be missing from the list and stop seeding.
        if let Err(error) = self.end_seeding(now, listed.as_deref()).await {
            tracing::error!(%error, "removing placed downloads");
        }
        self.remove_left_folders().await;
        Ok(())
    }

    /// Every Download the running Jobs watch in Fetch, in one call to the client.
    async fn poll(&self, running: &[JobRow]) -> Polled {
        let Some(client) = (self.inner.plugins.download_client)() else {
            return Polled::default();
        };
        let at = (client.kind(), client.address());
        // One left in another client can have the same id here, for a Download this round takes
        // out and adds anew.
        let mut fetching = Fetching::new();
        let watched = |row: &&JobRow| row.job.stage == Stage::Fetch && row.is_in(at.0, &at.1);
        for row in running.iter().filter(watched) {
            if let Some(id) = &row.job.client_download_id {
                let parts = fetching.entry(id.clone()).or_default();
                parts.extend(row.job.part_ids.iter().cloned());
            }
        }
        let ids: Vec<ClientDownloadId> = fetching.keys().cloned().collect();
        self.inner.fetching.send_if_modified(|was| {
            let changed = *was != fetching;
            *was = fetching;
            changed
        });
        if ids.is_empty() {
            return Polled::default();
        }
        let started = TokioInstant::now();
        let answer = client.downloads(&ids).await.map(by_id);
        tracing::debug!(
            asked = ids.len(),
            listed = answer.as_ref().ok().map(HashMap::len),
            "exception.type" = answer.as_ref().err().map(|error| error.kind.as_str()),
            took_ms = started.elapsed().as_millis(),
            "polled the download client"
        );
        self.client_said(&answer).await;
        let why_stuck = match &answer {
            Ok(listed) => self.why_stuck(client.as_ref(), listed).await,
            Err(_) => HashMap::new(),
        };
        Polled {
            client: Some(at),
            asked: ids.into_iter().collect(),
            answer: Some(answer),
            why_stuck,
        }
    }

    /// Asks the client why, once for each Download shown Stuck that still downloads: only
    /// the client knows a Tracker's error. A failed call keeps the last reason and raises
    /// nothing, as the poll's own call speaks for the client.
    async fn why_stuck(
        &self,
        client: &dyn DownloadClient,
        listed: &HashMap<ClientDownloadId, ClientDownload>,
    ) -> HashMap<ClientDownloadId, Option<String>> {
        let shown: Vec<ClientDownloadId> = (self.inner.stuck.lock().await.keys())
            .filter(|id| {
                listed
                    .get(*id)
                    .is_some_and(|download| download.state == DownloadState::Downloading)
            })
            .cloned()
            .collect();
        let mut reasons = HashMap::new();
        for id in shown {
            match client.why_stuck(&id).await {
                Ok(reason) => {
                    reasons.insert(id, reason);
                }
                Err(error) => tracing::debug!(%error, "asking the client why a download is stuck"),
            }
        }
        reasons
    }

    /// The client's category, read once a round after the Jobs moved, so a Download added
    /// and placed in this round is in it. `None` without a client or when it did not answer.
    /// A store error skips this round's metrics but still hands the list to the seeding sweep.
    async fn read_category(&self) -> Option<Vec<ClientDownload>> {
        let Some(client) = (self.inner.plugins.download_client)() else {
            self.no_client().await;
            return None;
        };
        let listed = client.list().await;
        let not_added = {
            let mut turned_down = self.inner.adds_turned_down.lock().await;
            if turned_down.as_ref().is_some_and(|it| !it.asked) {
                *turned_down = None;
            }
            turned_down.as_mut().map(|it| {
                it.asked = false;
                it.reason.clone()
            })
        };
        let folder_refused = self.inner.folder_refused.lock().await.take();
        let not_added = not_added.or(folder_refused);
        let said = match &listed {
            Ok(listed) => match not_added.or_else(|| client_stopped(listed)) {
                Some(reason) => ClientSaid::Unavailable(ClientState::Error, reason),
                None => ClientSaid::Settled,
            },
            Err(_) => ClientSaid::of(&listed),
        };
        self.client_warning(said).await;
        match listed {
            Ok(listed) => {
                match self
                    .inner
                    .store
                    .call(|c| job::held_download_indexers(c))
                    .await
                {
                    Ok(indexers) => {
                        let moved = self.inner.transfer.lock().await.read(&listed, &indexers);
                        transfer::count(moved);
                    }
                    Err(error) => tracing::error!(%error, "reading held downloads' indexers"),
                }
                Some(listed)
            }
            Err(error) => {
                let mut transfer = self.inner.transfer.lock().await;
                if !transfer.failing() {
                    tracing::warn!(%error, "reading the download client's category");
                }
                transfer.failed();
                None
            }
        }
    }

    /// Removes each Download left seeding for a Job, placed or seeding out, with its files
    /// once its Tracker's rule says so now. Only Downloads a Job added are tracked, and the
    /// client removes only those in its own category. `listed` is this round's read of the
    /// category.
    async fn end_seeding(
        &self,
        now: i64,
        listed: Option<&[ClientDownload]>,
    ) -> Result<(), StoreError> {
        if (self.inner.plugins.download_client)().is_none() {
            return Ok(());
        }
        let seeding = self.inner.store.call(move |c| job::seeding(c, now)).await?;
        if seeding.is_empty() {
            return Ok(());
        }
        let rules = &self.inner.plugins.seeding_rules;
        let ratios = listed.map(|listed| {
            listed
                .iter()
                .map(|download| (download.client_download_id.clone(), download.figures.ratio))
                .collect::<HashMap<_, _>>()
        });
        for seeding in seeding {
            let job::Seeding {
                job_id,
                stage,
                client_download_id: id,
                seeded,
                indexer_id,
                hold,
                placeable,
                removal_unanswered,
                cross_seed,
                ..
            } = seeding;
            // `Engine::cross_seed` starts it or removes it.
            if cross_seed.is_some_and(CrossSeed::is_unfinished) {
                continue;
            }
            let ratio = match &ratios {
                Some(ratios) => match ratios.get(&id) {
                    Some(ratio) => *ratio,
                    // Gone from the client's category: no longer Bowerbird's to remove.
                    None => {
                        tracing::debug!(%job_id, "seeding download gone from the client");
                        self.stop_seeding(&job_id, &id, hold, None).await;
                        self.left_by_hand(&id).await;
                        continue;
                    }
                },
                None => None,
            };
            if placeable && !removal_unanswered {
                continue;
            }
            let rule = indexer_id
                .as_ref()
                .map_or(SeedingRule::UNMANAGED, |id| rules(id));
            let removal = if removal_unanswered {
                Some(REMOVAL_UNANSWERED.to_owned())
            } else {
                seeding::removal(&rule, ratio, seeded)
            };
            let Some(reason) = removal else {
                continue;
            };
            tracing::debug!(
                %job_id,
                indexer_id = indexer_id.as_ref().map(tracing::field::display),
                ratio,
                seeded = ?seeded,
                ?hold,
                %reason,
                "seeding rule met; removing the download"
            );
            let step = match self.remove_download((&job_id, hold), &id).await {
                Ok(removed) => removed.map(|(outcome, detail)| {
                    NewStepResult::new(
                        stage,
                        JobStep::DownloadClient,
                        outcome,
                        format!("{detail}: {reason}"),
                    )
                }),
                Err(error) => {
                    tracing::warn!(%job_id, %error, "removing a download; retrying");
                    // With no list the client is down, and each call can take its whole timeout.
                    if listed.is_none() {
                        return Ok(());
                    }
                    continue;
                }
            };
            self.stop_seeding(&job_id, &id, hold, step).await;
        }
        Ok(())
    }

    pub(crate) async fn stop_seeding(
        &self,
        job_id: &JobId,
        id: &ClientDownloadId,
        hold: job::Hold,
        step: Option<NewStepResult>,
    ) {
        let (job, download) = (job_id.clone(), id.clone());
        let stopped = self
            .inner
            .store
            .call(move |c| job::stop_seeding(c, &job, &download, hold, step.as_ref()))
            .await;
        match stopped {
            // Pages showing it Seeding re-read.
            Ok(()) => self.inner.bus.nudge(Nudge::Job {
                job_id: job_id.clone(),
            }),
            Err(error) => tracing::error!(%job_id, %error, "forgetting a seeding download"),
        }
    }

    /// What becomes of a Download its Job lets go of with nothing placed from it: the one
    /// decision behind every refusal and cancel (a Job that ends otherwise: `seed_out_ended`).
    /// A `complete` one seeds out under its
    /// Tracker's rule, as a placed one does, and goes in `end_seeding`; one the rule removes
    /// at once (`seed_time: 0s`), or an incomplete one, is removed now. `Err` while the client is
    /// unreachable.
    async fn let_go(
        &self,
        job_id: &JobId,
        id: &ClientDownloadId,
        release: Option<&Release>,
        complete: bool,
        stage: Stage,
    ) -> Result<LetGo, OperationError> {
        // Trackers count a snatch at completion: removing a complete one early is a
        // hit-and-run, and an incomplete one cannot seed what it lacks.
        let kept = release.filter(|_| complete).and_then(|release| {
            let rule = (self.inner.plugins.seeding_rules)(&release.indexer_id);
            seeding::removal(&rule, None, Duration::ZERO)
                .is_none()
                .then_some((rule.enabled, release))
        });
        tracing::debug!(
            %job_id,
            complete,
            kept = kept.is_some(),
            managed = kept.as_ref().map(|(managed, _)| *managed),
            "letting go of a download"
        );
        if let Some((managed, release)) = kept {
            return Ok(LetGo {
                step: Some(Self::kept_step(stage, managed)),
                seed_out: Some(NewSeedingOut {
                    client_download_id: id.clone(),
                    indexer_id: release.indexer_id.clone(),
                    release_name: release.name.clone(),
                    removal_unanswered: false,
                    unplaced: false,
                    no_room: None,
                }),
            });
        }
        let removed = self.remove_download((job_id, job::Hold::Own), id).await?;
        Ok(LetGo {
            step: removed.map(|(outcome, reason)| {
                NewStepResult::new(stage, JobStep::DownloadClient, outcome, reason)
            }),
            seed_out: None,
        })
    }

    /// `ended`, a Job that failed with nothing or only some placed, lets go of its Download:
    /// it seeds out under its Tracker's rule, as one `let_go` keeps does. The client is not
    /// asked, as it may be what failed, so one perhaps unfinished counts as complete: an early
    /// removal would be a hit-and-run. With `unplaced` it stays while its files may still be
    /// placed (`job::Seeding::placeable`), even under `0s`.
    fn seed_out_ended(
        &self,
        job: &Job,
        release: &Release,
        ended: Transition,
        unplaced: bool,
    ) -> Transition {
        let Some(id) = &job.client_download_id else {
            return ended;
        };
        let rule = (self.inner.plugins.seeding_rules)(&release.indexer_id);
        let mut steps = ended.steps;
        let no_room = steps.iter().filter_map(|step| step.no_room).max();
        // The last step says why the Job ended.
        let at = steps.len().saturating_sub(1);
        steps.insert(at, Self::kept_step(ended.stage, rule.enabled));
        Transition {
            steps,
            seed_out: Some(NewSeedingOut {
                client_download_id: id.clone(),
                indexer_id: release.indexer_id.clone(),
                release_name: release.name.clone(),
                removal_unanswered: false,
                unplaced,
                no_room,
            }),
            ..ended
        }
    }

    /// One wording for both ways a Job keeps a Download it lets go of.
    fn kept_step(stage: Stage, managed: bool) -> NewStepResult {
        let detail = if managed {
            "kept: Managed"
        } else {
            "kept: unmanaged"
        };
        NewStepResult::new(stage, JobStep::DownloadClient, StepOutcome::Ok, detail)
    }

    /// Wants a Library scan filled go, and ones long out with nothing found ask whether
    /// they are still wanted. Errors are logged; the next tick retries. A round that changed
    /// nothing they read leaves the next with nothing to do.
    async fn settle_wants(&self) {
        let bus = self.inner.bus.clone();
        let after_days = (self.inner.schedule_settings.get()).ask_if_still_wanted_after_days();
        let today = date::today();
        let settled = self
            .inner
            .store
            .call_kept(&self.inner.settled, (today.clone(), after_days), move |c| {
                let fulfilled = want::fulfill_all(c, &bus)?;
                let asked = warning::ask_still_wanted(c, &bus, &today, after_days)?;
                if (fulfilled, asked) != (0, 0) {
                    tracing::info!(fulfilled, asked, "settled wants");
                }
                Ok(())
            })
            .await;
        match settled {
            Ok(_) => {}
            Err(error) => tracing::error!(%error, "settling wants"),
        }
    }

    /// What the worker does unasked: search Parts that are due.
    /// Errors are logged; the next run retries.
    async fn pace(&self) {
        self.search_paced(date::now_seconds()).await;
    }

    /// [`Engine::pace`] at `now`, Unix seconds, after the look-ups due then, run in this call and
    /// not as Tasks: for tests, which run no Task worker.
    #[cfg(feature = "testing")]
    pub async fn pace_at(&self, now: i64) {
        if let Err(error) = self.look_up_at(now).await {
            tracing::error!(%error, "looking up titles");
        }
        self.search_paced(now).await;
    }

    async fn search_paced(&self, now: i64) {
        if let Err(error) = self.warn_no_media_path().await {
            tracing::error!(%error, "warning of titles no media path takes");
        }
        // With no Indexer a search fails at once, and pacing reads that failed Job as a
        // search: no Part would get its real first search.
        if self.any_tracker()
            && let Err(error) = self.search_due(now).await
        {
            tracing::error!(%error, "searching due parts");
        }
    }

    /// When each Title's next search starts at `now`, Unix seconds: the sooner of the due
    /// search, paced as `search_due` paces it, and its first in the queue. None for a
    /// Title no Job may start for, or with no search to come: its Feeds bring it. A Title whose every Tracker waits for its limits starts when the
    /// first takes a search again; those are the second answer.
    async fn search_starts(
        &self,
        now: i64,
    ) -> Result<(HashMap<TitleId, i64>, HashMap<TitleId, NotSearched>), StoreError> {
        let library = self.judged_library().await?;
        let clock = self.search_clock(&library).await?;
        let (missing, spent) = (self.searchable(&library, &clock)).await?;
        let group = |part: &Part| (part.title_id.clone(), part.season, part.state);
        let asked: HashSet<_> = (missing.iter())
            .filter(|w| clock.asked.contains(&w.part.id))
            .map(|w| group(&w.part))
            .collect();
        // Each group once, in the order the search pacer hands them out.
        let mut grouped = asked.clone();
        let due: Vec<TitleId> = (missing.iter())
            .filter(|w| grouped.insert(group(&w.part)))
            .map(|w| w.part.title_id.clone())
            .collect();
        let paced = (self.inner.search_pacer.lock().await).starts(now, &vec![0; due.len()]);
        let mut starts: HashMap<TitleId, i64> = HashMap::new();
        let mut sooner = |title_id: TitleId, at: i64| {
            let start = starts.entry(title_id).or_insert(at);
            *start = (*start).min(at);
        };
        for (title_id, ..) in asked {
            sooner(title_id, now);
        }
        for (title_id, at) in due.into_iter().zip(paced) {
            sooner(title_id, at);
        }
        let kinds = self.kinds();
        let queued = (self.inner.store).read(move |c| task::search_starts(c, &kinds));
        for (title_id, at) in queued.await? {
            sooner(title_id, at.max(now));
        }
        let held = (spent.iter())
            .map(|(id, wait)| (id.clone(), wait.why))
            .collect();
        starts.extend(spent.into_iter().map(|(id, wait)| (id, wait.until)));
        Ok((starts, held))
    }

    /// [`Engine::search_starts`] for the Want reads, which the store area registers.
    pub fn search_at_of(&self) -> want::SearchAtOf {
        let engine = self.clone();
        Arc::new(move || {
            let engine = engine.clone();
            Box::pin(async move {
                let (starts, held) = engine.search_starts(date::now_seconds()).await?;
                let wanted = Arc::clone(&engine.judged_library().await?.titles);
                Ok(want::SearchStarts {
                    wanted: Some(wanted),
                    at: (starts.into_iter())
                        .map(|(id, at)| (id, date::timestamp(at)))
                        .collect(),
                    held,
                })
            })
        })
    }

    pub(crate) fn unplaceable_of(&self) -> want::UnplaceableOf {
        media_path_storage::unplaceable_of(self.inner.library_config.clone(), self.inner.mode)
    }

    /// What every page's Want read serves a Want's state with (`want::with_state`).
    pub fn served(&self) -> want::Served {
        let plugins = &self.inner.plugins;
        want::Served {
            unplaceable_of: self.unplaceable_of(),
            has_indexer: crate::plugins::has_indexer(Arc::clone(&plugins.indexers)),
            is_searched: crate::plugins::is_searched(Arc::clone(&plugins.indexers)),
            judged_of: judged_of(plugins.profiles.clone()),
        }
    }

    /// [`held_facts`] under the settings and Trackers of each call: how `file.keep`'s two
    /// files are shown.
    pub fn facts_of(&self) -> bowerbird_library::doctor::FactsOf {
        let profiles = self.inner.plugins.profiles.clone();
        let settings = self.inner.settings.clone();
        let order_of = crate::decide::tracker_order_of(Arc::clone(&self.inner.plugins.indexers));
        Arc::new(move |connection, part_id, file| {
            let languages = settings.get().languages.clone();
            held_facts(
                connection,
                &profiles,
                (&languages, &order_of),
                part_id,
                file,
            )
        })
    }

    /// [`Engine::lookup_starts`] for the Want reads, which the store area registers.
    pub fn match_at_of(&self) -> want::MatchAtOf {
        let engine = self.clone();
        Arc::new(move || {
            let engine = engine.clone();
            Box::pin(async move {
                let due = engine.lookup_starts(date::now_seconds()).await?;
                Ok((due.into_iter())
                    .map(|(id, at)| (id, date::timestamp(at)))
                    .collect())
            })
        })
    }

    /// Only what [`bowerbird_metadata::find`] takes; the rest is left for `title_update` with
    /// the candidates recorded. Several fitting results mark the Title as needing a match,
    /// and it is not tried again.
    pub(crate) async fn match_want(&self, want: Want, now: i64) -> Result<(), StoreError> {
        let source = self.inner.plugins.metadata_source.as_ref();
        let found = bowerbird_metadata::find_for_want(source, &want.title).await;
        let (want_id, title_id) = (want.id, want.title.id);
        let unmatched = match found {
            Ok(Matched {
                metadata,
                namesakes,
            }) => {
                let metadata =
                    bowerbird_metadata::completed(source, &self.inner.store, &title_id, metadata)
                        .await?;
                let bus = self.inner.bus.clone();
                let today = date::date(now.div_euclid(86_400));
                let (id, title) = (want_id.clone(), title_id.clone());
                let adopt_kept_of = media_file::adopt_kept_of(self.inner.library_config.clone());
                let matched = self
                    .inner
                    .store
                    .call(move |c| {
                        let want = want::match_title(
                            c,
                            &bus,
                            &id,
                            &metadata,
                            namesakes,
                            &today,
                            now,
                            &adopt_kept_of,
                            None,
                        )?;
                        if want.matched {
                            bowerbird_metadata::clear_attempt(c, &title)?;
                        }
                        Ok(want)
                    })
                    .await;
                match matched {
                    Ok(want) if want.matched => {
                        tracing::info!(want_id = %want.id, title = %want.title.name, "matched");
                        return Ok(());
                    }
                    // Its ids stayed with a Title it was kept apart from: the next try
                    // waits out the backoff like a miss.
                    Ok(_) => store_refused("kept apart, no id left".into()),
                    // Matched by an agent meanwhile, or a Kind that disagrees.
                    Err(StoreError::Conflict(reason)) => store_refused(reason),
                    Err(error) => return Err(error),
                }
            }
            Err(unmatched) => unmatched,
        };
        tracing::info!(%want_id, reason = %unmatched.reason, needs_pick = unmatched.needs_pick,
            "left pending for an agent");
        let by_ids = !want.title.ids.is_empty();
        let bus = self.inner.bus.clone();
        self.inner
            .store
            .call(move |c| {
                let attempt = bowerbird_metadata::record_attempt(c, &title_id, &unmatched, now)?;
                if by_ids && attempt.not_found_in_row >= warning::NO_MATCH_AFTER {
                    let raised = warning::no_match(c, &title_id, &want_id, &attempt.ids_tried)?;
                    if let Some(raised) = raised {
                        bus.publish(raised);
                    }
                }
                if unmatched.needs_pick {
                    want::mark_needs_pick(c, &bus, &want_id, None)?;
                }
                Ok(())
            })
            .await
    }

    /// Matches a Title a scan adopted as a Want's would be.
    pub(crate) async fn match_adopted(&self, title: Title, now: i64) -> Result<(), StoreError> {
        let source = self.inner.plugins.metadata_source.as_ref();
        let found = bowerbird_metadata::find_for_adopted(source, &self.inner.store, &title).await?;
        self.settle_adopted(title.id, found, now).await
    }

    async fn settle_adopted(
        &self,
        title_id: TitleId,
        found: Result<Matched, NoMatch>,
        now: i64,
    ) -> Result<(), StoreError> {
        let unmatched = match found {
            Ok(Matched {
                metadata,
                namesakes,
            }) => {
                let bus = self.inner.bus.clone();
                let today = date::today();
                let id = title_id.clone();
                let matched = self
                    .inner
                    .store
                    .call(move |c| {
                        let (title, _) =
                            want::match_adopted(c, &bus, &id, &metadata, namesakes, &today, None)?;
                        bowerbird_metadata::clear_attempt(c, &id)?;
                        Ok(title)
                    })
                    .await;
                match matched {
                    Ok(title) => {
                        tracing::info!(title_id = %title.id, title = %title.name,
                            "matched an adopted title");
                        return Ok(());
                    }
                    // Wanted meanwhile, or another Title it cannot merge into.
                    Err(StoreError::Conflict(reason)) => store_refused(reason),
                    Err(error) => return Err(error),
                }
            }
            Err(unmatched) => unmatched,
        };
        tracing::info!(%title_id, reason = %unmatched.reason, needs_pick = unmatched.needs_pick,
            "adopted title left unmatched");
        let bus = self.inner.bus.clone();
        self.inner
            .store
            .call(move |c| {
                bowerbird_metadata::leave_adopted_unmatched(
                    c, &bus, &title_id, &unmatched, now, None,
                )
            })
            .await
    }

    /// Runs the next background look-up or refresh: the worker calls this once a second, so one a
    /// second at most, also of cached answers. The source's own Rate limit holds it back further.
    pub async fn work_background_at(&self, now: i64) -> Result<(), StoreError> {
        let kinds = self.kinds();
        let next = (self.inner.store)
            .call(move |c| {
                task::take_apart(c, &kinds, true, &[TITLE_LOOKUP, TITLE_REFRESH], &[], 1, now)
            })
            .await?;
        let Some(task) = next.into_iter().next() else {
            return Ok(());
        };
        let ran = if task.change.kind == TITLE_LOOKUP {
            self.look_up_first(&task, now).await.map(drop)
        } else {
            self.refresh_again(&task, now).await
        };
        self.settle_background(task, ran).await
    }

    pub(crate) async fn settle_background(
        &self,
        task: TaskRecord,
        ran: Result<(), Again>,
    ) -> Result<(), StoreError> {
        (self.inner.store)
            .call(move |c| match ran {
                Err(again) => task::put_off(c, &task.id, again.until, again.why, again.failures),
                Ok(()) => task::end(c, &task.id, Ok(None)).map(drop),
            })
            .await
    }

    /// Runs a background `title.refresh`.
    async fn refresh_again(&self, task: &TaskRecord, now: i64) -> Result<(), Again> {
        let mut failures = task.failures;
        let (wait, why) = match self.refresh_in_background(task, now).await {
            Ok(LookedUp::Refreshed) => return Ok(()),
            Ok(LookedUp::HeldBack(wait)) => {
                let wait = wait.map_or(HELD_BACK_FOR, |wait| {
                    i64::try_from(wait.as_secs()).unwrap_or(i64::MAX).max(1)
                });
                (wait, None)
            }
            Ok(LookedUp::NotKnown(why)) => {
                failures = task::Failures {
                    not_known: failures.not_known.saturating_add(1),
                    faults: 0,
                    ..failures
                };
                (
                    pacing::NOT_KNOWN_BACKOFF.wait(failures.not_known),
                    Some(why),
                )
            }
            failed @ (Ok(LookedUp::Failed(_)) | Err(_)) => {
                failures.faults = failures.faults.saturating_add(1);
                let why = match failed {
                    Ok(LookedUp::Failed(why)) => why,
                    Err(error) => error.to_string(),
                    Ok(_) => String::new(),
                };
                (pacing::fault_wait(failures.faults), Some(why))
            }
        };
        Err(Again {
            until: now.saturating_add(wait),
            why,
            failures,
        })
    }

    /// Looks up a background `title.refresh`'s Title, unless it left the Library or was looked up
    /// since the Task was queued.
    async fn refresh_in_background(
        &self,
        task: &TaskRecord,
        now: i64,
    ) -> Result<LookedUp, StoreError> {
        let Some(id) = task.change.title_id.clone() else {
            return Ok(LookedUp::Refreshed);
        };
        let title = (self.inner.store)
            .read(move |c| want::filled_title(c, &id))
            .await?;
        let queued_at = date::seconds(&task.queued_at).unwrap_or(now);
        match title {
            // The File cache keeps an answer that was no use, such as a show with no episodes.
            Some((title, filled_at)) if filled_at < queued_at && task.failures.faults > 0 => {
                past_the_cache(self.refresh_title(title, now)).await
            }
            Some((title, filled_at)) if filled_at < queued_at => {
                self.refresh_title(title, now).await
            }
            _ => Ok(LookedUp::Refreshed),
        }
    }

    /// Refreshes the show past the File cache, unless it was looked up in the last hour; answers
    /// whether it did.
    pub(crate) async fn refresh_past_the_cache(
        &self,
        title: Title,
        now: i64,
    ) -> Result<bool, StoreError> {
        let id = title.id.clone();
        let last = (self.inner.store)
            .read(move |c| want::looked_up_at(c, &id))
            .await?;
        if last.is_some_and(|at| at > now.saturating_sub(REFRESHED_FOR)) {
            return Ok(false);
        }
        past_the_cache(self.refresh_title(title, now)).await?;
        Ok(true)
    }

    /// A failed lookup keeps what is stored, and one held back does not count as a lookup.
    async fn refresh_title(&self, title: Title, now: i64) -> Result<LookedUp, StoreError> {
        let title_id = title.id.clone();
        let looked_up = self.look_up_again(title).await;
        if !matches!(looked_up, Ok(LookedUp::HeldBack(_))) {
            let refreshed = matches!(looked_up, Ok(LookedUp::Refreshed));
            (self.inner.store)
                .call(move |c| {
                    if refreshed {
                        bowerbird_metadata::source_answered(c, now)?;
                    }
                    want::set_looked_up(c, &title_id, now, refreshed)
                })
                .await?;
        }
        looked_up
    }

    async fn look_up_again(&self, title: Title) -> Result<LookedUp, StoreError> {
        let title_id = title.id;
        let source = self.inner.plugins.metadata_source.as_ref();
        let metadata = match source.lookup(title.kind, &title.ids).await {
            Ok(metadata) => metadata,
            Err(error) if error.held_back => {
                tracing::debug!(%title_id, %error, "refreshing a title waits");
                return Ok(LookedUp::HeldBack(error.retry_after));
            }
            Err(error) => {
                tracing::warn!(%title_id, %error, "refreshing a title");
                return Ok(if error.kind == ErrorKind::NotFound {
                    LookedUp::NotKnown(error.message)
                } else {
                    LookedUp::Failed(error.message)
                });
            }
        };
        let store = &self.inner.store;
        let metadata = bowerbird_metadata::completed(source, store, &title_id, metadata).await?;
        let today = date::today();
        let (id, bus) = (title_id.clone(), self.inner.bus.clone());
        let refreshed = self
            .inner
            .store
            .call(move |c| want::refresh_title(c, &bus, &id, &metadata, &today))
            .await;
        match refreshed {
            Ok(refreshed) if refreshed.added.is_empty() && refreshed.redated.is_empty() => {
                Ok(LookedUp::Refreshed)
            }
            Ok(refreshed) => {
                tracing::info!(%title_id, added = refreshed.added.len(),
                    redated = refreshed.redated.len(), "refreshed a title");
                Ok(LookedUp::Refreshed)
            }
            // A Want asked for again and not matched yet, or an answer listing no episodes
            // after one that listed some.
            Err(StoreError::Conflict(reason)) => {
                tracing::info!(%title_id, %reason, "Title not refreshed");
                Ok(LookedUp::Failed(reason))
            }
            Err(error) => Err(error),
        }
    }

    /// Parts asked for since their last search, all now, and those never searched for real, as
    /// the pacer allows.
    async fn search_due(&self, now: i64) -> Result<(), StoreError> {
        let library = self.judged_library().await?;
        let clock = self.search_clock(&library).await?;
        // Before pacing, so Parts no Job may start for never spend the searches others could use.
        let (due, _) = (self.searchable(&library, &clock)).await?;
        let (due, titles) = (self.inner.store)
            .read(move |c| {
                let titles = numbering_and_parts(c, &due)?;
                Ok((due, titles))
            })
            .await?;
        let (asked, unasked): (Vec<_>, Vec<_>) = (job_starts(&due, &titles).into_iter())
            .partition(|(_, parts)| parts.iter().any(|id| clock.asked.contains(id)));
        let taken = (self.inner.search_pacer.lock().await).take(now, unasked.len());
        if !due.is_empty() {
            tracing::debug!(
                due = due.len(),
                asked = asked.len(),
                unasked = unasked.len(),
                taken,
                "searching due parts"
            );
        }
        let starts = (asked.into_iter())
            .chain(unasked.into_iter().take(taken))
            .map(|(title_id, parts)| (title_id, parts, Asks::Every))
            .collect();
        let started = self.start_jobs(starts, Vec::new()).await?;
        if started > 0 {
            tracing::info!(jobs = started, "searching due parts");
        }
        Ok(())
    }

    async fn search_clock<'a>(
        &self,
        library: &'a JudgedLibrary,
    ) -> Result<SearchClock<'a>, StoreError> {
        let parts: Vec<PartId> = (library.missing.iter())
            .map(|w| w.part.id.clone())
            .collect();
        Ok(SearchClock {
            history: (self.inner.store)
                .read(move |c| job::history(c, &parts))
                .await?,
            asked: &library.asked,
            found_missing: &library.found_missing,
        })
    }

    /// The Trackers whose Feed is on.
    fn followed(&self) -> BTreeSet<IndexerId> {
        ((self.inner.plugins.indexers)().into_iter())
            .filter(|(_, indexer)| indexer.has_feed())
            .map(|(id, _)| id)
            .collect()
    }

    /// [`media_path_storage::warn_no_media_path`], with the Library as Config holds it now.
    async fn warn_no_media_path(&self) -> Result<(), StoreError> {
        let Some(library) = self.inner.library_config.library() else {
            return Ok(());
        };
        let bus = self.inner.bus.clone();
        (self.inner.store)
            .call_kept(
                &self.inner.warned_no_media_path,
                library.clone(),
                move |c| {
                    let transaction = c.transaction()?;
                    let logged = media_path_storage::warn_no_media_path(&transaction, &library)?;
                    transaction.commit()?;
                    for event in logged {
                        bus.publish(event);
                    }
                    Ok(())
                },
            )
            .await?;
        Ok(())
    }

    /// The Trackers that take no search now, by their limits.
    async fn tracker_waits(&self) -> BTreeMap<IndexerId, SearchWait> {
        let mut waits = BTreeMap::new();
        for (id, indexer) in (self.inner.plugins.indexers)() {
            if let Some(wait) = indexer.search_wait().await {
                waits.insert(id, wait);
            }
        }
        waits
    }

    /// Those of the Titles none of the Trackers a search `asks` can take it for now: no Job
    /// searches for them.
    async fn untracked(
        &self,
        title_ids: BTreeSet<TitleId>,
        asks: Asks,
    ) -> Result<BTreeMap<TitleId, Untracked>, StoreError> {
        let titles = self
            .inner
            .store
            .read(move |c| {
                title_ids
                    .iter()
                    .map(|id| want::title(c, id))
                    .collect::<Result<Vec<_>, _>>()
            })
            .await?;
        Ok(self.untracked_among(titles.iter(), asks).await)
    }

    /// [`Engine::untracked`] of Titles already read.
    async fn untracked_among(
        &self,
        titles: impl Iterator<Item = &Title>,
        asks: Asks,
    ) -> BTreeMap<TitleId, Untracked> {
        let indexers = (self.inner.plugins.indexers)();
        let waits = self.tracker_waits().await;
        titles
            .filter_map(|title| {
                let used: Vec<&IndexerId> = (indexers.iter())
                    .filter(|(_, indexer)| reached(indexer.as_ref(), asks))
                    .filter(|(_, indexer)| indexer.searched_for(title))
                    .map(|(id, _)| id)
                    .collect();
                if used.is_empty() {
                    return Some((title.id.clone(), Untracked::NoTracker));
                }
                let first = first_wait(&waits, used)?;
                Some((title.id.clone(), Untracked::Waits(first)))
            })
            .collect()
    }

    /// The Trackers whose last call, under [`RETRY_SECONDS`] ago, got no answer.
    async fn silent_trackers(&self) -> Result<BTreeMap<IndexerId, SearchWait>, StoreError> {
        let now = self.now();
        let feeds = self.inner.store.read(|c| feed::all(c)).await?;
        Ok((feeds.into_iter())
            .filter_map(|feed| Some((feed.indexer_id, asked_again(feed.unanswered_at?))))
            .filter(|(_, wait)| wait.until > now)
            .collect())
    }

    /// Until when each of the queued `title.search` Tasks waits, by its Title and what it owes;
    /// none for one with a Tracker to ask now. A Tracker that gave no answer holds back only the
    /// searches that name it: one of every Tracker asks it at once.
    pub(crate) async fn search_waits(
        &self,
        tasks: &[(TitleId, Vec<OwedSearch>)],
    ) -> Result<Vec<Option<SearchWait>>, StoreError> {
        let mut waits = self.silent_trackers().await?;
        waits.extend(self.tracker_waits().await);
        if waits.is_empty() {
            return Ok(vec![None; tasks.len()]);
        }
        let titles: BTreeSet<TitleId> = tasks.iter().map(|(id, _)| id.clone()).collect();
        let every = self.untracked(titles.clone(), Asks::Every).await?;
        let followed = self.untracked(titles, Asks::Followed).await?;
        let whole = |title_id: &TitleId, followed_only: bool| {
            let untracked = if followed_only { &followed } else { &every };
            match untracked.get(title_id) {
                Some(Untracked::Waits(wait)) => Some(*wait),
                _ => None,
            }
        };
        Ok((tasks.iter())
            .map(|(title_id, owed)| {
                if owed.is_empty() {
                    return whole(title_id, false);
                }
                let each: Option<Vec<SearchWait>> = (owed.iter())
                    .map(|search| match &search.trackers[..] {
                        [] => whole(title_id, search.followed_only),
                        trackers => first_wait(&waits, trackers),
                    })
                    .collect();
                each?.into_iter().min_by_key(|wait| wait.until)
            })
            .collect())
    }

    /// The [`JudgedLibrary::missing`] that are due, without those of a Title
    /// [`Engine::unplaceable`] or [`Engine::untracked`] names: else one heads the queue every
    /// time. Last, the Titles left out whole while their Trackers wait, and the first wait to end.
    async fn searchable(
        &self,
        library: &JudgedLibrary,
        clock: &SearchClock<'_>,
    ) -> Result<(Vec<WantedPart>, BTreeMap<TitleId, SearchWait>), StoreError> {
        let titles = &library.titles;
        let due: Vec<&WantedPart> = (library.missing.iter())
            .filter(|w| clock.due(&w.part.id))
            .collect();
        let title_ids: BTreeSet<TitleId> = (due.iter()).map(|w| w.part.title_id.clone()).collect();
        let listed = title_ids.iter().filter_map(|id| titles.titles.get(id));
        let untracked = self.untracked_among(listed, Asks::Every).await;
        let unplaceable = if self.inner.library_config.library().is_some() {
            let (unplaceable_of, titles) = (self.unplaceable_of(), Arc::clone(titles));
            (self.inner.store)
                .read(move |c| {
                    let listed: Vec<&Title> = (title_ids.iter())
                        .filter_map(|id| titles.titles.get(id))
                        .collect();
                    unplaceable_of(c, &listed, Some(&titles.figures.placed))
                })
                .await?
        } else {
            HashMap::new()
        };
        let mut spent: BTreeMap<TitleId, SearchWait> = BTreeMap::new();
        let missing: Vec<WantedPart> = (due.into_iter())
            .filter(|w| !unplaceable.contains_key(&w.part.title_id))
            .filter(|w| match untracked.get(&w.part.title_id) {
                None => true,
                Some(Untracked::NoTracker) => false,
                Some(Untracked::Waits(wait)) => {
                    let first = spent.entry(w.part.title_id.clone()).or_insert(*wait);
                    if wait.until < first.until {
                        *first = *wait;
                    }
                    false
                }
            })
            .cloned()
            .collect();
        for kept in &missing {
            spent.remove(&kept.part.title_id);
        }
        Ok((missing, spent))
    }

    /// [`media_path_storage::unplaceable`]: the Titles no Job may start for. Looks at no disk.
    pub(crate) async fn unplaceable(
        &self,
        title_ids: BTreeSet<TitleId>,
    ) -> Result<BTreeMap<TitleId, want::Unplaceable>, StoreError> {
        let Some(library) = self.inner.library_config.library() else {
            return Ok(BTreeMap::new());
        };
        let mode = self.inner.mode;
        self.inner
            .store
            .read(move |c| media_path_storage::unplaceable(c, &library, mode, &title_ids))
            .await
    }

    /// Refuses a person's search for a Title [`Engine::unplaceable`] names.
    pub(crate) async fn check_placeable(&self, title_id: &TitleId) -> Result<(), OperationError> {
        let unplaceable = self
            .unplaceable_now(BTreeSet::from([title_id.clone()]))
            .await?;
        match unplaceable.get(title_id) {
            Some(why) => Err(OperationError::new(ErrorKind::Conflict, why.refusal())),
            None => Ok(()),
        }
    }

    /// One Job per entry, except for Titles [`Engine::unplaceable`] names; returns how many
    /// started.
    pub(crate) async fn start_jobs(
        &self,
        starts: Vec<(TitleId, Vec<PartId>, Asks)>,
        offered: Vec<Release>,
    ) -> Result<usize, StoreError> {
        let unplaceable = self
            .unplaceable_now(starts.iter().map(|(id, ..)| id.clone()).collect())
            .await?;
        let (starts, held_back): (Vec<_>, Vec<_>) =
            (starts.into_iter()).partition(|(id, ..)| !unplaceable.contains_key(id));
        let passed = (held_back.into_iter())
            .filter(|(id, ..)| matches!(unplaceable.get(id), Some(want::Unplaceable::NotLoaded(_))))
            .map(|(id, parts, _)| (id, parts))
            .collect();
        self.pass_over(passed).await?;
        if !unplaceable.is_empty() {
            tracing::debug!(
                unplaceable = unplaceable.len(),
                starting = starts.len(),
                "no job for titles no media path takes"
            );
        }
        if starts.is_empty() {
            return Ok(0);
        }
        let started = self
            .inner
            .store
            .call(move |c| {
                let mut started = Vec::new();
                for (title_id, parts, asks) in starts {
                    started.extend(job::start(c, &title_id, &[parts], &offered, asks)?);
                }
                Ok(started)
            })
            .await?;
        self.started(started.iter().map(|job| &job.id));
        Ok(started.len())
    }

    /// Says each Job changed and wakes the worker for them.
    pub(crate) fn started<'a>(&self, job_ids: impl IntoIterator<Item = &'a JobId>) {
        let mut any = false;
        for job_id in job_ids {
            any = true;
            self.inner.bus.nudge(Nudge::Job {
                job_id: job_id.clone(),
            });
        }
        if any {
            self.inner.wake.notify_one();
        }
    }

    /// [`Engine::search_title`] for a matched Want's Title.
    pub async fn search(&self, want_id: WantId) -> Result<Vec<Job>, OperationError> {
        let title_id = self.matched_title(want_id).await?;
        self.search_title(title_id).await
    }

    pub(crate) async fn matched_title(&self, want_id: WantId) -> Result<TitleId, OperationError> {
        let id = want_id.clone();
        let want = self.inner.store.call(move |c| want::get(c, &id)).await?;
        if !want.matched {
            return Err(OperationError::new(
                ErrorKind::Conflict,
                format!("want {want_id} is not matched to a title yet"),
            ));
        }
        Ok(want.title.id)
    }

    /// Starts a Job for each group [`search_now`] gives, now, and ends a Feed Job's wait for
    /// the Title (`job::ask`). The Jobs of [`search_choices`] are answered too.
    pub async fn search_title(&self, title_id: TitleId) -> Result<Vec<Job>, OperationError> {
        self.search_within(title_id, None).await
    }

    /// [`Engine::search_title`], or only the season of `ask`, which it makes wanted.
    pub(crate) async fn search_within(
        &self,
        title_id: TitleId,
        ask: Option<SeasonAsk>,
    ) -> Result<Vec<Job>, OperationError> {
        self.check_placeable(&title_id).await?;
        let profiles = self.inner.plugins.profiles.clone();
        let (indexers, kinds) = ((self.inner.plugins.indexers)(), self.kinds());
        let (mut jobs, started, choices, logged) = self
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                // BEHAVIORS.md 1.2: nothing is searched, and no running Job asked.
                if want::is_not_matched(&transaction, &title_id)? {
                    return Ok((Vec::new(), Vec::new(), false, Vec::new()));
                }
                let (only, logged) = want_season(&transaction, &title_id, ask.as_ref())?;
                let title = want::title(&transaction, &title_id)?;
                // Asking for the best again lets picked files be bettered.
                job::forget_picks(&transaction, &title_id, only.as_ref())?;
                // Asking ends a Feed's wait: its Job searches now and chooses at once.
                let mut asked = Vec::new();
                for row in job::running(&transaction)? {
                    let of_ask = row.job.title_id == title_id && row.job.holds_any(only.as_ref());
                    if of_ask && job::ask(&transaction, &row.job.id)? {
                        asked.push(job::get(&transaction, &row.job.id)?.job);
                    }
                }
                let choices = within(
                    search_choices(&transaction, &profiles, &title)?,
                    only.as_ref(),
                );
                for part_id in choices.iter().flatten() {
                    if let Some(id) = job::held_elsewhere(&transaction, None, part_id)?
                        && !asked.iter().any(|job| job.id == id)
                    {
                        asked.push(job::get(&transaction, &id)?.job);
                    }
                }
                let owed = owed_choices(choices, &indexers, &title);
                task::ask(&transaction, &kinds, &title_id, &owed, None)?;
                let started = start_search_now(&transaction, &profiles, &title, only.as_ref())?;
                transaction.commit()?;
                Ok((asked, started, !owed.is_empty(), logged))
            })
            .await?;
        for event in logged {
            self.inner.bus.publish(event);
        }
        if choices {
            self.searches_owed();
        }
        jobs.extend(started);
        self.started(jobs.iter().map(|job| &job.id));
        Ok(jobs)
    }

    /// Starts a Job for each group [`search_now`] gives, now. Not an ask: it ends no
    /// Feed's wait and keeps a person's picks and stops. Answers the searches of
    /// [`search_choices`], which the Task owes from then on, so a restart loses none.
    async fn search_title_once(
        &self,
        task_id: &TaskId,
        title_id: TitleId,
    ) -> Result<Vec<OwedSearch>, OperationError> {
        if self.not_searched(&title_id).await?.is_some() {
            return Ok(Vec::new());
        }
        let profiles = self.inner.plugins.profiles.clone();
        let indexers = (self.inner.plugins.indexers)();
        let task_id = task_id.clone();
        let (started, owed) = self
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                let title = want::title(&transaction, &title_id)?;
                let choices = search_choices(&transaction, &profiles, &title)?;
                let owed = owed_choices(choices, &indexers, &title);
                if !owed.is_empty() {
                    task::set_owed(&transaction, &task_id, owed.clone(), None)?;
                }
                let started = start_search_now(&transaction, &profiles, &title, None)?;
                transaction.commit()?;
                Ok((started, owed))
            })
            .await?;
        self.started(started.iter().map(|job| &job.id));
        Ok(owed)
    }

    /// What [`Engine::search_title`] would search, queued while the Title's Trackers wait
    /// (`why`, from [`Engine::not_searched`]): an ask waits for them, not for a Schedule.
    pub(crate) async fn owe_title(
        &self,
        title_id: &TitleId,
        why: NotSearched,
    ) -> Result<(), StoreError> {
        self.owe(title_id, why, Owes::Whole(None)).await
    }

    /// [`Engine::owe_title`] for what `owes` names.
    pub(crate) async fn owe(
        &self,
        title_id: &TitleId,
        why: NotSearched,
        owes: Owes,
    ) -> Result<(), StoreError> {
        if why == NotSearched::NotLoaded {
            let id = title_id.clone();
            let parts = (self.inner.store)
                .read(move |c| want::parts(c, &id))
                .await?;
            let parts = parts.into_iter().map(|part| part.id).collect();
            return self.pass_over(vec![(title_id.clone(), parts)]).await;
        }
        if !why.waits() {
            return Ok(());
        }
        let wait = match self
            .untracked(BTreeSet::from([title_id.clone()]), Asks::Every)
            .await?
            .get(title_id)
        {
            Some(Untracked::Waits(wait)) => *wait,
            // It ended meanwhile.
            _ => SearchWait {
                why,
                until: date::now_seconds(),
            },
        };
        let profiles = self.inner.plugins.profiles.clone();
        let (indexers, kinds) = ((self.inner.plugins.indexers)(), self.kinds());
        let id = title_id.clone();
        let logged = (self.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                let (groups, logged) = match owes {
                    Owes::Held(seasons) => {
                        let title = want::title(&transaction, &id)?;
                        let held = search_held(&transaction, &profiles, &title, seasons.as_ref())?;
                        (held, Vec::new())
                    }
                    Owes::Whole(ask) => {
                        let (only, logged) = want_season(&transaction, &id, ask.as_ref())?;
                        let title = want::title(&transaction, &id)?;
                        job::forget_picks(&transaction, &id, only.as_ref())?;
                        let choices = search_choices(&transaction, &profiles, &title)?;
                        let owed = owed_choices(within(choices, only.as_ref()), &indexers, &title);
                        task::ask(&transaction, &kinds, &id, &owed, Some(wait))?;
                        let groups = search_now(&transaction, &profiles, &title)?;
                        (within(groups, only.as_ref()), logged)
                    }
                };
                let owed = groups.into_iter().map(OwedSearch::whole).collect();
                task::owe(&transaction, &kinds, &id, owed, wait)?;
                transaction.commit()?;
                Ok(logged)
            })
            .await?;
        for event in logged {
            self.inner.bus.publish(event);
        }
        self.searches_owed();
        Ok(())
    }

    /// Runs a `title.search` Task: what it owes, else its whole Title once. While every
    /// Tracker for that waits, the Task is marked to wait, and starts nothing.
    pub(crate) async fn search_queued(
        &self,
        task_id: &TaskId,
        title_id: &TitleId,
        owed: &[OwedSearch],
    ) -> Result<(), OperationError> {
        if !owed.is_empty() {
            return Ok(self.search_owed(task_id, title_id, owed).await?);
        }
        let asked = [(title_id.clone(), Vec::new())];
        if let [Some(wait)] = self.search_waits(&asked).await?[..] {
            return Ok(self.task_waits(task_id, wait).await?);
        }
        let owed = self.search_title_once(task_id, title_id.clone()).await?;
        Ok(self.search_owed(task_id, title_id, &owed).await?)
    }

    async fn task_waits(&self, id: &TaskId, wait: SearchWait) -> Result<(), StoreError> {
        let id = id.clone();
        (self.inner.store)
            .call(move |c| task::set_waits(c, &id, wait))
            .await
    }

    /// Runs the searches a `title.search` Task owes. One whose Trackers still wait stays owed,
    /// and the Task waits again.
    async fn search_owed(
        &self,
        task_id: &TaskId,
        title_id: &TitleId,
        owed: &[OwedSearch],
    ) -> Result<(), StoreError> {
        for owed in owed {
            let (id, title, search) = (task_id.clone(), title_id.clone(), owed.clone());
            let left = (self.inner.store)
                .call(move |c| {
                    let transaction = c.transaction()?;
                    let removed = want::title(&transaction, &title)?.removed;
                    let left = if removed {
                        None
                    } else {
                        search.left(&transaction)?
                    };
                    if left.is_none() {
                        task::settle_owed(&transaction, &id, &search)?;
                        transaction.commit()?;
                    }
                    Ok(left)
                })
                .await?;
            let Some(search) = &left else {
                continue;
            };
            let asked = [(title_id.clone(), vec![search.clone()])];
            if let [Some(wait)] = self.search_waits(&asked).await?[..] {
                self.task_waits(task_id, wait).await?;
                continue;
            }
            // Whole, a Job searches it; else the Trackers left out are asked here, and a Job
            // judges only what they found, as the others answered already.
            let found = if search.trackers.is_empty() {
                FoundOwed::default()
            } else {
                self.ask_owed(title_id, search).await?
            };
            let (id, title, owed) = (task_id.clone(), title_id.clone(), owed.clone());
            let search = search.clone();
            let (offered, answered) = (found.releases.clone(), found.answered);
            let (kinds, profiles) = (self.kinds(), self.inner.plugins.profiles.clone());
            let started = (self.inner.store)
                .call(move |c| {
                    let transaction = c.transaction()?;
                    task::settle_owed(&transaction, &id, &owed)?;
                    let mut part_ids = search.part_ids.clone();
                    if search.followed_only && search.trackers.is_empty() {
                        // It may have waited long: a Title Locked since asks for no better file.
                        let now = want::title(&transaction, &title)?;
                        let now = search_now(&transaction, &profiles, &now)?;
                        part_ids.retain(|part| now.iter().flatten().any(|asked| asked == part));
                    }
                    if let Some(job_id) = &search.job_id {
                        job::answered_later(&transaction, job_id, &answered)?;
                        let trackers = &search.trackers;
                        // With none named, the Job started below asks them all.
                        if !trackers.is_empty() && trackers.iter().all(|id| answered.contains(id)) {
                            job::answered_at_last(&transaction, job_id, &title, &part_ids)?;
                        }
                    }
                    if let Some(again) = found.again {
                        task::owe(&transaction, &kinds, &title, vec![again.search], again.wait)?;
                    }
                    let started = if search.trackers.is_empty() || !offered.is_empty() {
                        let found_by = search.job_id.as_ref();
                        let groups = std::slice::from_ref(&part_ids);
                        job::start_in(&transaction, &title, groups, &offered, found_by)?
                    } else {
                        Vec::new()
                    };
                    if search.followed_only {
                        job::follow_only(&transaction, &started)?;
                    }
                    transaction.commit()?;
                    Ok(started)
                })
                .await?;
            self.started(started.iter().map(|job| &job.id));
            // A Job that holds the Parts takes them as it takes a Feed's.
            let started: Vec<JobId> = started.into_iter().map(|job| job.id).collect();
            self.offer_to_jobs(title_id, &started, found.releases, date::now_seconds())
                .await?;
        }
        Ok(())
    }

    /// Asks the Trackers still to ask of `search` for its Parts.
    async fn ask_owed(
        &self,
        title_id: &TitleId,
        search: &OwedSearch,
    ) -> Result<FoundOwed, StoreError> {
        let id = title_id.clone();
        let (title, parts) = (self.inner.store)
            .call(move |c| Ok((want::title(c, &id)?, want::parts(c, &id)?)))
            .await?;
        let held: Vec<Part> = (parts.iter())
            .filter(|part| search.part_ids.contains(&part.id) && part.state != PartState::Skipped)
            .cloned()
            .collect();
        if held.is_empty() {
            return Ok(FoundOwed::default());
        }
        let mut trackers = search.trackers.clone();
        if search.followed_only {
            // One's Feed may have been switched off since.
            let followed = self.followed();
            trackers.retain(|id| followed.contains(id));
        }
        let gathered = self
            .gather(
                &title,
                &held,
                (&parts, None),
                (&[], None),
                &mut Vec::new(),
                date::now_seconds(),
                Asker::Owed(&trackers),
            )
            .await;
        let again = gathered.to_ask_again().map(|(trackers, wait)| Owed {
            search: OwedSearch {
                trackers,
                since: date::now_seconds(),
                ..search.clone()
            },
            wait,
        });
        Ok(FoundOwed {
            releases: gathered.found.into_iter().filter_map(Result::ok).collect(),
            answered: gathered.answered,
            again,
        })
    }

    /// Those of `title_ids` a `title.search` would start a search for now.
    pub(crate) async fn searched_once(
        &self,
        title_ids: BTreeSet<TitleId>,
    ) -> Result<Vec<TitleId>, OperationError> {
        let untracked = self.untracked(title_ids.clone(), Asks::Every).await?;
        let unplaceable = self.unplaceable(title_ids.clone()).await?;
        let profiles = self.inner.plugins.profiles.clone();
        Ok(self
            .inner
            .store
            .call(move |c| {
                let mut searched = Vec::new();
                for id in title_ids {
                    // One whose Trackers wait is queued: its Task waits for them.
                    if untracked.get(&id) == Some(&Untracked::NoTracker)
                        || unplaceable.contains_key(&id)
                        || want::is_not_matched(c, &id)?
                    {
                        continue;
                    }
                    let title = want::title(c, &id)?;
                    if !search_now(c, &profiles, &title)?.is_empty()
                        || !search_choices(c, &profiles, &title)?.is_empty()
                    {
                        searched.push(id);
                    }
                }
                Ok(searched)
            })
            .await?)
    }

    /// The Parts [`Engine::search_title`] would search now, starting nothing; none, with why,
    /// when nothing would be searched: for tests.
    #[cfg(feature = "testing")]
    pub async fn search_plan(
        &self,
        title_id: TitleId,
    ) -> Result<(Vec<PartId>, Option<NotSearched>), OperationError> {
        self.plan_within(title_id, None).await
    }

    /// The Parts [`Engine::search_within`] would search now, starting nothing; none, with why,
    /// when nothing would be searched.
    pub(crate) async fn plan_within(
        &self,
        title_id: TitleId,
        ask: Option<SeasonAsk>,
    ) -> Result<(Vec<PartId>, Option<NotSearched>), OperationError> {
        if let Some(why) = self.not_searched(&title_id).await? {
            return Ok((Vec::new(), Some(why)));
        }
        let profiles = self.inner.plugins.profiles.clone();
        let groups = self
            .inner
            .store
            .call(move |c| {
                // As `search_title` searches; dropping the transaction rolls it back.
                let transaction = c.transaction()?;
                let (only, _) = want_season(&transaction, &title_id, ask.as_ref())?;
                job::forget_picks(&transaction, &title_id, only.as_ref())?;
                let title = want::title(&transaction, &title_id)?;
                let mut groups = search_now(&transaction, &profiles, &title)?;
                groups.extend(search_choices(&transaction, &profiles, &title)?);
                Ok(within(groups, only.as_ref()))
            })
            .await?;
        Ok((groups.into_iter().flatten().collect(), None))
    }

    /// How many searches giving the Title `profile_id` would start now, as
    /// [`Engine::set_title`] starts them, or its refusal; nothing is written.
    pub(crate) async fn profile_searches(
        &self,
        title_id: &TitleId,
        profile_id: &ProfileId,
    ) -> Result<u32, OperationError> {
        let searched = !(self.not_searched(title_id).await?).is_some_and(|why| !why.waits());
        let (id, to) = (title_id.clone(), profile_id.clone());
        let profiles = self.inner.plugins.profiles.clone();
        let searches = self
            .inner
            .store
            .call(move |c| {
                // Dropping the transaction rolls it back.
                let transaction = c.transaction()?;
                let before = want::title(&transaction, &id)?;
                if asks_held(&transaction, &before)? {
                    if want::ask_held_in(&transaction, &id, &to, false, None)?.is_none() {
                        return Err(holds_nothing_asked(&before));
                    }
                } else if before.profile_id.as_ref() == Some(&to) {
                    return Ok(0);
                } else {
                    job::forget_picks(&transaction, &id, None)?;
                }
                if !searched {
                    return Ok(0);
                }
                let change = TitleChange {
                    profile_id: Some(to),
                    locked: None,
                };
                let title = want::set_title_in(&transaction, &id, &change)?;
                Ok(search_now(&transaction, &profiles, &title)?.len())
            })
            .await?;
        Ok(u32::try_from(searches).unwrap_or(u32::MAX))
    }

    /// How many searches setting the Title's Locked to `locked` would start now, as
    /// [`Engine::set_title`] starts them; only unlocking a Locked Title starts any.
    pub(crate) async fn locked_searches(
        &self,
        title_id: &TitleId,
        locked: bool,
    ) -> Result<u32, OperationError> {
        if locked || (self.not_searched(title_id).await?).is_some_and(|why| !why.waits()) {
            return Ok(0);
        }
        let id = title_id.clone();
        let profiles = self.inner.plugins.profiles.clone();
        let searches = self
            .inner
            .store
            .call(move |c| {
                // Dropping the transaction rolls it back.
                let transaction = c.transaction()?;
                if !want::title(&transaction, &id)?.locked {
                    return Ok(0);
                }
                let change = TitleChange {
                    profile_id: None,
                    locked: Some(false),
                };
                let title = want::set_title_in(&transaction, &id, &change)?;
                Ok(search_held(&transaction, &profiles, &title, None)?.len())
            })
            .await?;
        Ok(u32::try_from(searches).unwrap_or(u32::MAX))
    }

    /// Whether the Title's Want is canceled ([`want::is_canceled`]).
    pub(crate) async fn is_canceled(&self, title_id: &TitleId) -> Result<bool, StoreError> {
        let id = title_id.clone();
        self.inner
            .store
            .call(move |c| want::is_canceled(c, &id))
            .await
    }

    /// [`cleanup::refuse_search`].
    pub(crate) async fn refuse_marked_search(&self, title_id: &TitleId) -> Result<(), StoreError> {
        let id = title_id.clone();
        let store = &self.inner.store;
        store.read(move |c| cleanup::refuse_search(c, &id)).await
    }

    /// Why a search for the Title would start nothing, if it would not.
    pub(crate) async fn not_searched(
        &self,
        title_id: &TitleId,
    ) -> Result<Option<NotSearched>, StoreError> {
        let untracked = (self.untracked(BTreeSet::from([title_id.clone()]), Asks::Every)).await?;
        let id = title_id.clone();
        let not_matched = (self.inner.store)
            .call(move |c| want::is_not_matched(c, &id))
            .await?;
        let unplaceable = self.unplaceable(BTreeSet::from([title_id.clone()])).await?;
        let untracked = untracked.get(title_id);
        let why = NotSearched::of(
            untracked != Some(&Untracked::NoTracker),
            !not_matched,
            unplaceable
                .get(title_id)
                .map(want::Unplaceable::not_searched),
        );
        Ok(why.or(match untracked {
            Some(Untracked::Waits(wait)) => Some(wait.why),
            _ => None,
        }))
    }

    /// What `title_update` runs. A new Profile is in effect at
    /// once (BEHAVIORS.md 2.8): a Job choosing for the Title, or a Feed's Job not yet judged, is
    /// judged again under it and chooses at once, and what [`search_now`] gives is searched like
    /// any search, through the Indexers' rate limits, not left to the Feeds.
    /// Turning locked off searches the same way for what [`search_held`] gives.
    /// `title.profile_updated`, `title.locked` and `title.unlocked` say what it did; a call that
    /// changes nothing logs nothing. A Title given its first Want logs `title.requested` before. A running Download the new Profile rules out is
    /// replaced once another is found ([`Engine::ruled_out`]). Answers also the Want it gave
    /// a Title that had none.
    pub async fn set_title(
        &self,
        title_id: TitleId,
        change: TitleChange,
        by: String,
    ) -> Result<(Title, Changed, Option<WantId>), OperationError> {
        self.change_title(title_id, change, true, by).await
    }

    /// [`Engine::set_title`], and with `searching` off it searches for nothing and leaves each
    /// running Download to its end: a change of many Titles whose Preview said so.
    pub(crate) async fn change_title(
        &self,
        title_id: TitleId,
        change: TitleChange,
        searching: bool,
        by: String,
    ) -> Result<(Title, Changed, Option<WantId>), OperationError> {
        if let Some(profile_id) = change.profile_id.clone() {
            bowerbird_wants::check_profile(&self.inner.plugins.profiles, &profile_id)?;
            // The Profile is the Want's: only a Want looks for better. A Title with none
            // gets one over what it holds, as a scan's adopted Profile gives it, and is
            // searched at once as a new Profile on a Want is.
            let unsearched = if searching {
                self.not_searched(&title_id).await?
            } else {
                None
            };
            let id = title_id.clone();
            let (change, by) = (change.clone(), by.clone());
            let profiles = self.inner.plugins.profiles.clone();
            let adopted = self
                .inner
                .store
                .call(move |c| {
                    bowerbird_wants::recheck_profile(&profiles, &profile_id)?;
                    let transaction = c.transaction()?;
                    let before = want::title(&transaction, &id)?;
                    if !asks_held(&transaction, &before)? {
                        return Ok(None);
                    }
                    let added =
                        want::ask_held_in(&transaction, &id, &profile_id, false, Some(by.clone()))?;
                    let Some((_, added)) = added else {
                        return Err(holds_nothing_asked(&before));
                    };
                    let title = want::set_title_in(&transaction, &id, &change)?;
                    let from = before.profile_id.as_ref().map_or("none", ProfileId::as_str);
                    let mut did = Vec::new();
                    let started = match unsearched {
                        None if !searching => Vec::new(),
                        None => {
                            let parts = want::parts(&transaction, &id)?;
                            let started = start_search_now(&transaction, &profiles, &title, None)?;
                            did.extend(searching_words(&parts, &started));
                            started
                        }
                        Some(reason) => {
                            did.push(format!("not searched: {}", reason.words()));
                            Vec::new()
                        }
                    };
                    let profile = format!("profile {from} → {profile_id}");
                    let settings = settings_words(&before, &title);
                    let words = |settings: Option<String>| {
                        (std::iter::once(profile.clone())
                            .chain(settings)
                            .chain(did.clone()))
                        .collect::<Vec<_>>()
                        .join(" · ")
                    };
                    let said = words(settings);
                    let Some(want) = want::of_title(&transaction, &id)? else {
                        return Err(StoreError::Conflict(format!(
                            "{} lost the want it was just given",
                            before.name
                        )));
                    };
                    let want_id = want.id.clone();
                    let mut events = added;
                    let changed = Event::TitleProfileUpdated {
                        by: Some(by.clone()),
                        title: title.clone(),
                        change: words(None),
                    };
                    events.push(event_log::append(&transaction, &changed)?);
                    if let Some(event) = locked_event(&before, &title, Some(by), None) {
                        events.push(event_log::append(&transaction, &event)?);
                    }
                    transaction.commit()?;
                    Ok(Some((title, events, said, started, want_id)))
                })
                .await?;
            if let Some((title, events, said, started, want_id)) = adopted {
                for event in events {
                    self.inner.bus.publish(event);
                }
                self.started(started.iter().map(|job| &job.id));
                if let Some(why) = unsearched {
                    self.owe_title(&title.id, why).await?;
                }
                let changed = Changed {
                    change: Some(said),
                    jobs: started,
                    not_searched: unsearched,
                };
                return Ok((title, changed, Some(want_id)));
            }
        }
        loop {
            let set = self.try_set_title(title_id.clone(), change.clone(), searching, by.clone());
            if let Some((title, changed, unlocked)) = set.await? {
                if let Some(why) = changed.not_searched {
                    let owes = if unlocked {
                        Owes::Held(None)
                    } else {
                        Owes::Whole(None)
                    };
                    self.owe(&title.id, why, owes).await?;
                }
                return Ok((title, changed, None));
            }
            tracing::info!(%title_id, "the job or its title changed while judging; judging again");
        }
    }

    /// [`Engine::set_title`], or `None` with nothing written when a Job it judged again
    /// (choosing, or a Feed's Job not yet judged) changed before its write: a Feed collected
    /// or offered more for it, or its Profile moved. Answers too whether it only unlocked
    /// the Title, whose search is then [`search_held`]'s.
    async fn try_set_title(
        &self,
        title_id: TitleId,
        change: TitleChange,
        searching: bool,
        by: String,
    ) -> Result<Option<(Title, Changed, bool)>, OperationError> {
        let now = date::now_seconds();
        let id = title_id.clone();
        let (before, parts, rejudge) = self
            .inner
            .store
            .call(move |c| {
                let mut rejudge = Vec::new();
                for row in job::choosing_or_unjudged(c)? {
                    if row.job.title_id == id {
                        let seen = job::collected_ids(c, &row.job.part_ids)?;
                        rejudge.push((row, seen));
                    }
                }
                Ok((want::title(c, &id)?, want::parts(c, &id)?, rejudge))
            })
            .await?;
        let new_profile = change
            .profile_id
            .clone()
            .filter(|to| before.profile_id.as_ref() != Some(to));
        let mut rejudged = Vec::new();
        if let Some(profile_id) = &new_profile {
            let mut judging = before.clone();
            judging.profile_id = Some(profile_id.clone());
            for (running, seen) in rejudge {
                let held: Vec<Part> = parts
                    .iter()
                    .filter(|part| running.job.part_ids.contains(&part.id))
                    .cloned()
                    .collect();
                let transition = self
                    .search_and_decide(
                        &running,
                        &judging,
                        &held,
                        parts.clone(),
                        now,
                        Judging::NewProfile,
                    )
                    .await;
                rejudged.push((running, seen, transition));
            }
        }
        // Turning locked off is an ask for better files.
        let unlocked = new_profile.is_none() && before.locked && change.locked == Some(false);
        let asked = searching && (new_profile.is_some() || unlocked);
        let unsearched = if asked {
            self.not_searched(&title_id).await?
        } else {
            None
        };
        let search = asked && unsearched.is_none();
        let profiles = self.inner.plugins.profiles.clone();
        let unplaceable_of = self.unplaceable_of();
        let set = self
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                for (running, seen, _) in &rejudged {
                    // One that chose meanwhile keeps its choice, below.
                    if job::get(&transaction, &running.job.id)?.rejudged_by_new_profile()
                        && (job::judged_stale(
                            &transaction,
                            &running.job,
                            before.profile_id.as_ref(),
                        )? || job::collected_ids(&transaction, &running.job.part_ids)? != *seen
                            || job::offered_moved(
                                &transaction,
                                &running.job.id,
                                &running.offered,
                                &running.from_feed,
                                running.followed_only,
                            )?)
                    {
                        return Ok(None);
                    }
                }
                if let Some(to) = &new_profile {
                    bowerbird_wants::recheck_profile(&profiles, to)?;
                }
                let title = want::set_title_in(&transaction, &title_id, &change)?;
                if change.locked == Some(true) {
                    want::refuse_to_stop_moving(&transaction, &unplaceable_of, &title_id)?;
                }
                // A new Profile is an ask for the best again: picked files may be bettered.
                if new_profile.is_some() {
                    job::forget_picks(&transaction, &title_id, None)?;
                }
                // Read before a Job judged again here moves on to Fetch: that one is taken.
                // Only an unpicked Download in Fetch is judged again ([`Engine::ruled_out`]).
                let (downloading, unchanged): (Vec<JobRow>, Vec<JobRow>) = if new_profile.is_some()
                {
                    job::running(&transaction)?
                        .into_iter()
                        .filter(|row| {
                            row.job.title_id == title_id
                                && !matches!(row.job.stage, Stage::Search | Stage::Decide)
                        })
                        .partition(|row| row.job.stage == Stage::Fetch && !row.job.picked)
                } else {
                    Default::default()
                };
                let downloading: Vec<JobId> = downloading.into_iter().map(|r| r.job.id).collect();
                if searching {
                    job::ask_profile_check(&transaction, &downloading)?;
                }
                let kept = unchanged.iter().filter(|row| row.job.picked).count();
                let unchanged = unchanged.len() - kept;
                let mut did = Vec::new();
                let mut jobs = Vec::new();
                let mut events = Vec::new();
                let mut nudges = Vec::new();
                for (running, _, transition) in rejudged {
                    // The worker may have chosen meanwhile; its choice stands. One whose
                    // Parts a Job judged here took, or that would take a Part a Job chose
                    // for, is left to the worker, which judges it again at `choose_at`.
                    // Read again: an apply earlier in this loop may have moved it.
                    if !job::get(&transaction, &running.job.id)?.rejudged_by_new_profile()
                        || job::claim_moved(
                            &transaction,
                            &running.job,
                            transition.parts.as_deref(),
                        )?
                    {
                        continue;
                    }
                    did.push(rejudged_words(&transition));
                    // A Decide transition places nothing, so retires no file.
                    let applied = job::apply(&transaction, &running.job, transition, None, now)?;
                    events.extend(applied.events);
                    nudges.extend(applied.folded);
                    nudges.extend(applied.took_from);
                    jobs.push(job::get(&transaction, &running.job.id)?.job);
                    nudges.push(running.job.id);
                }
                if search {
                    let started = if unlocked {
                        let groups = search_held(&transaction, &profiles, &title, None)?;
                        job::start_in(&transaction, &title.id, &groups, &[], None)?
                    } else {
                        start_search_now(&transaction, &profiles, &title, None)?
                    };
                    did.extend(searching_words(&parts, &started));
                    nudges.extend(started.iter().map(|job| job.id.clone()));
                    jobs.extend(started);
                }
                did.extend(unsearched.map(|why| format!("not searched: {}", why.words())));
                let settings = settings_words(&before, &title);
                let by = Some(by);
                let mut changes = Vec::new();
                let said = match new_profile {
                    Some(to) => {
                        if !downloading.is_empty() {
                            let n = downloading.len();
                            let judged = if searching {
                                "judged again"
                            } else {
                                "unchanged"
                            };
                            did.push(format!("{n} downloading, {judged}"));
                        }
                        if kept > 0 {
                            did.push(format!("{kept} downloading, pick kept"));
                        }
                        if unchanged > 0 {
                            did.push(format!("{unchanged} downloading, unchanged"));
                        }
                        let from = before.profile_id.as_ref().map_or("none", ProfileId::as_str);
                        let words = |mut did: Vec<String>| {
                            if did.is_empty() {
                                did.push("nothing to do".into());
                            }
                            format!("profile {from} → {to} · {}", did.join(" · "))
                        };
                        changes.push(Event::TitleProfileUpdated {
                            by: by.clone(),
                            title: title.clone(),
                            change: words(did.clone()),
                        });
                        changes.extend(locked_event(&before, &title, by, None));
                        did.splice(0..0, settings.clone());
                        Some(words(did))
                    }
                    None if unlocked => {
                        let searched = (!did.is_empty()).then(|| did.join(" · "));
                        changes.extend(locked_event(&before, &title, by, searched));
                        did.splice(0..0, settings.clone());
                        Some(did.join(" · "))
                    }
                    None => {
                        changes.extend(locked_event(&before, &title, by, None));
                        None
                    }
                };
                let changed = Changed {
                    change: said.or(settings),
                    jobs,
                    not_searched: unsearched,
                };
                for event in &changes {
                    events.push(event_log::append(&transaction, event)?);
                }
                transaction.commit()?;
                Ok(Some((title, changed, events, nudges)))
            })
            .await?;
        let Some((title, changed, events, nudges)) = set else {
            return Ok(None);
        };
        for event in events {
            self.inner.bus.publish(event);
        }
        self.started(&nudges);
        Ok(Some((title, changed, unlocked)))
    }

    /// [`Engine::set_title`] for the Want's Title.
    pub async fn set_profile(
        &self,
        want_id: WantId,
        profile_id: ProfileId,
        by: String,
    ) -> Result<(Want, Changed), OperationError> {
        let id = want_id.clone();
        let want = self.inner.store.call(move |c| want::get(c, &id)).await?;
        let change = TitleChange {
            profile_id: Some(profile_id.clone()),
            ..TitleChange::default()
        };
        if want.title.profile_id.as_ref() == Some(&profile_id) {
            return Ok((want, Changed::default()));
        }
        let (_, changed, _) = self.set_title(want.title.id, change, by).await?;
        let want = self
            .inner
            .store
            .call(move |c| want::get(c, &want_id))
            .await?;
        Ok((want, changed))
    }

    pub(crate) fn languages(&self, title: &Title) -> Languages {
        Languages::new(&self.listed_languages(), title)
    }

    /// `engine.languages`.
    pub(crate) fn listed_languages(&self) -> Vec<LanguagePoints> {
        self.inner.settings.get().languages.clone()
    }

    /// `storage.allow_unchecked_files`: placement and the Rule chain read this one switch.
    pub(crate) fn allow_unchecked_files(&self) -> bool {
        self.inner.storage.get().allow_unchecked_files
    }

    /// The `matching` switches `title_match` reads.
    pub(crate) fn name_checks(&self) -> NameChecks {
        self.inner.matching.get().names()
    }

    /// The settings the Rule chain reads, for `release_explain` and the Check.
    pub fn chain_settings_of(&self) -> bowerbird_profiles::ChainSettingsOf {
        crate::engine_settings::chain_settings_of(
            self.inner.settings.clone(),
            self.inner.storage.clone(),
            self.inner.matching.clone(),
        )
    }

    /// `scoring.wait_for_better`, in seconds.
    pub(crate) fn wait_for_better(&self) -> i64 {
        self.inner.scoring.get().wait_for_better.as_i64()
    }

    /// [`Engine::set_profile`], or with no Profile [`Engine::search_title`], for a repeated
    /// title_create, which the store area registers.
    pub fn ask_again_of(&self) -> want::AskAgainOf {
        let engine = self.clone();
        Arc::new(move |want_id, profile_id, by| {
            let engine = engine.clone();
            Box::pin(async move {
                match profile_id {
                    Some(profile_id) => {
                        let (want, changed) = engine.set_profile(want_id, profile_id, by).await?;
                        Ok((want, changed.change))
                    }
                    None => engine.search_asked(want_id).await,
                }
            })
        })
    }

    /// [`Engine::search`] for a Want asked for again, with what it started in words, or why
    /// it started nothing.
    async fn search_asked(
        &self,
        want_id: WantId,
    ) -> Result<(Want, Option<String>), OperationError> {
        let title_id = self.matched_title(want_id.clone()).await?;
        let change = match self.not_searched(&title_id).await? {
            Some(why) => {
                self.owe_title(&title_id, why).await?;
                Some(format!("not searched: {}", why.words()))
            }
            None => {
                let id = title_id.clone();
                let parts = self.inner.store.call(move |c| want::parts(c, &id)).await?;
                let started = self.search_title(title_id).await?;
                searching_words(&parts, &started)
            }
        };
        let want = self
            .inner
            .store
            .call(move |c| want::get(c, &want_id))
            .await?;
        Ok((want, change))
    }

    async fn advance(
        &self,
        running: &JobRow,
        polled: &Polled,
        now: i64,
        in_line: bool,
    ) -> Result<Advanced, StoreError> {
        let job = &running.job;
        let title_id = job.title_id.clone();
        let (title, parts, unwanted) = self
            .inner
            .store
            .call(move |c| {
                Ok((
                    want::title(c, &title_id)?,
                    want::parts(c, &title_id)?,
                    Unwanted::of(c, &title_id)?,
                ))
            })
            .await?;
        let held: Vec<Part> = parts
            .iter()
            .filter(|part| job.part_ids.contains(&part.id))
            .cloned()
            .collect();
        // First, so a removal reports its own reason rather than the cancel it also makes.
        let stop = if title.removed {
            Some(Stopping::Ended("its title was removed from the library"))
        } else if let Some(reason) = stop_reason(job, &title, &held, unwanted) {
            Some(Stopping::Ended(reason))
        } else {
            match (&running.cancel, &running.release) {
                (Some(cancel), Some(release))
                    if job.client_download_id == cancel.client_download_id =>
                {
                    Some(Stopping::Download(cancel, release))
                }
                _ => None,
            }
        };
        if stop.is_some() {
            self.stop_search(&job.id);
            self.inner.links.stop(&job.id);
        }
        let mut profile_judged = None;
        // A search run off the round judged from this row, not the one read now.
        let mut searched_from = None;
        let transition = match (stop, job.stage, &running.release, &job.client_download_id) {
            (Some(stop), ..) => match self.file_work_for(&job.id, true).await {
                // The Download's files are in use until the task stops.
                FileWorkFor::Running if in_line => {
                    self.finish_file_work().await;
                    return Ok(Advanced::Moved);
                }
                FileWorkFor::Running => return Ok(Advanced::Waiting),
                // Placed before it read the stop: recorded.
                FileWorkFor::Done(placed)
                    if (*placed)
                        .as_ref()
                        .is_some_and(|t| !t.media_files.is_empty()) =>
                {
                    *placed
                }
                FileWorkFor::Done(_) | FileWorkFor::Busy | FileWorkFor::Free => match stop {
                    Stopping::Ended(reason) => {
                        self.cancel(job, running.release.as_ref(), polled, reason)
                            .await
                    }
                    Stopping::Download(cancel, release) => match &cancel.pick {
                        Some(pick) => {
                            self.picked_over(job, &title, &held, release, cancel, pick)
                                .await
                        }
                        None => {
                            self.cancel_download(job, &title, &held, release, cancel, polled)
                                .await
                        }
                    },
                },
            },
            (_, Stage::Search | Stage::Decide, _, _) => {
                if running.found_by.as_ref() == Some(&job.id) {
                    let (title_id, job_id) = (job.title_id.clone(), job.id.clone());
                    let unsearched = (self.inner.store)
                        .call(move |c| job::unsearched_beside(c, &title_id, &job_id))
                        .await?;
                    if unsearched {
                        return Ok(Advanced::Waiting);
                    }
                }
                let choose_at = running.job.choose_at.as_deref().and_then(date::seconds);
                // Only a Feed's Releases wait (BEHAVIORS.md 4.6); an asked Job's `offered` is
                // emptied, so it searches.
                let judging = match choose_at {
                    Some(at) if running.fed() && at > now => return Ok(Advanced::Waiting),
                    Some(_) if running.fed() => Judging::Choose,
                    _ => Judging::Search,
                };
                let asks = judging == Judging::Search && running.offered.is_empty();
                let apart = if asks {
                    self.search_apart(running, &title, &held, &parts, now, in_line)
                        .await
                } else {
                    Apart::Here
                };
                match apart {
                    Apart::Here => {
                        profile_judged = Some(title.profile_id.clone());
                        Some(
                            self.search_and_decide(running, &title, &held, parts, now, judging)
                                .await,
                        )
                    }
                    Apart::Waiting => return Ok(Advanced::Waiting),
                    Apart::Done(done) => {
                        let (work, transition) = *done;
                        profile_judged = Some(work.profile_id);
                        searched_from = Some(work.running);
                        Some(transition)
                    }
                }
            }
            (_, Stage::Fetch, Some(release), None) => {
                // Started before its Title became unplaceable: it waits rather than download.
                let title_ids = BTreeSet::from([title.id.clone()]);
                if !self.unplaceable_now(title_ids).await?.is_empty() {
                    return Ok(Advanced::Waiting);
                }
                // Invariant 7: the one place Shadow stops. Before any client check, so
                // Shadow needs none.
                if self.inner.mode.is_shadow() {
                    if job.shadowed_at.is_none() {
                        self.shadow(job, &title, &held, &parts, release, in_line)
                            .await?
                    } else {
                        let waits =
                            self.shadow_waits(running, &title, &held, &parts, release, in_line);
                        let Some(transition) = waits.await? else {
                            return Ok(Advanced::Waiting);
                        };
                        Some(transition)
                    }
                } else if job.shadowed_at.is_some() {
                    Some(shadow_choice_dropped())
                } else {
                    self.fetch(running, &title, &held, &parts, release, now, in_line)
                        .await
                }
            }
            (_, Stage::Fetch, Some(release), Some(id)) => {
                self.watch(running, &title, &held, release, id, polled, now, in_line)
                    .await
            }
            (_, Stage::Process | Stage::Place, Some(release), Some(id)) => {
                match self.file_work_for(&job.id, false).await {
                    FileWorkFor::Done(transition) => *transition,
                    FileWorkFor::Running if in_line => {
                        self.finish_file_work().await;
                        return Ok(Advanced::Moved);
                    }
                    FileWorkFor::Running | FileWorkFor::Busy => return Ok(Advanced::Waiting),
                    FileWorkFor::Free => {
                        // Downloaded before a rule change left no Media path taking it, or its
                        // own was not loaded: it waits.
                        let title_ids = BTreeSet::from([title.id.clone()]);
                        let unplaceable = self.unplaceable(title_ids).await?;
                        if !matches!(
                            unplaceable.get(&title.id),
                            Some(
                                want::Unplaceable::NoMediaPath(_) | want::Unplaceable::NotLoaded(_)
                            )
                        ) {
                            let working = self
                                .start_file_work(running, &title, held, release, id)
                                .await;
                            if working && in_line {
                                self.finish_file_work().await;
                                return Ok(Advanced::Moved);
                            }
                        }
                        return Ok(Advanced::Waiting);
                    }
                }
            }
            (_, stage, _, _) => Some(ended_on(Stop {
                part_state: PartState::Missing,
                step: NewStepResult::new(
                    stage,
                    JobStep::Engine,
                    StepOutcome::Failed,
                    "the job lost its release or download; start a new search",
                ),
            })),
        };
        let Some(mut transition) = transition else {
            return Ok(Advanced::Waiting);
        };
        let owed = transition.owed.take();
        let (owes, kinds) = (owed.is_some(), self.kinds());
        tracing::debug!(
            job_id = %job.id,
            want_id = job.want_id.as_ref().map(tracing::field::display),
            title_id = %title.id,
            from = %job.stage,
            to = %transition.stage,
            state = %transition.state,
            parts = %transition.part_state,
            step = transition.steps.last().map(|step| tracing::field::display(&step.step)),
            outcome = transition.steps.last().map(|step| step.outcome.as_str()),
            reason = transition.steps.last().map(|step| step.reason.as_str()),
            "Job step"
        );
        let basis = searched_from.as_ref().unwrap_or(running);
        let job = basis.job.clone();
        let job_id = job.id.clone();
        let (offered, from_feed) = (basis.offered.clone(), basis.from_feed.clone());
        let followed_only = basis.followed_only;
        let claims = transition.parts.clone();
        let library_config = self.inner.library_config.clone();
        // The Profile, `choose_at`, what a Feed offered, the Parts another Job holds or
        // whether they are still wanted may have moved while this judged outside the store.
        let applied = self
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                if let Some(profile_id) = &profile_judged
                    && (job::judged_stale(&transaction, &job, profile_id.as_ref())?
                        || job::offered_moved(
                            &transaction,
                            &job.id,
                            &offered,
                            &from_feed,
                            followed_only,
                        )?
                        || job::claim_moved(&transaction, &job, claims.as_deref())?
                        || stops_now(&transaction, &job)?)
                {
                    return Ok(None);
                }
                let applied =
                    job::apply(&transaction, &job, transition, Some(&library_config), now)?;
                if let Some(owed) = owed {
                    task::owe(
                        &transaction,
                        &kinds,
                        &job.title_id,
                        vec![owed.search],
                        owed.wait,
                    )?;
                }
                transaction.commit()?;
                // After the commit and before the lock is let go: see library.md, "A scan
                // decides what is gone under the store's lock".
                for cleared in &applied.retired {
                    delete_cleared(cleared);
                }
                Ok(Some(applied))
            })
            .await?;
        let Some(applied) = applied else {
            tracing::info!(%job_id, "the job or its title changed while judging");
            return Ok(Advanced::Moved);
        };
        for event in applied.events {
            self.inner.bus.publish(event);
        }
        if let Some(job_id) = applied.folded {
            self.inner.bus.nudge(Nudge::Job { job_id });
        }
        if owes {
            self.searches_owed();
        }
        self.started(applied.started.iter());
        self.started(applied.took_from.iter());
        self.inner.bus.nudge(Nudge::Job { job_id });
        if title.kind == Kind::Film
            && let Some(file) = applied.upgraded.first()
        {
            // The Job has already succeeded; a failed Warning must not fail it.
            if let Err(error) = self.warn_beside(&title, file).await {
                tracing::warn!(title_id = %title.id, %error, "raising a videos_beside warning");
            }
        }
        if applied.took_from.is_empty() {
            Ok(Advanced::Moved)
        } else {
            Ok(Advanced::TookFrom(applied.took_from))
        }
    }

    /// A Job's search off the round: started here, or its outcome once it ended. With
    /// `in_line` (a tick) one running is awaited and none is started.
    async fn search_apart(
        &self,
        running: &JobRow,
        title: &Title,
        held: &[Part],
        parts: &[Part],
        now: i64,
        in_line: bool,
    ) -> Apart {
        let id = &running.job.id;
        let work = {
            let mut searches = self.searches();
            match searches.get(id) {
                None if in_line => return Apart::Here,
                None => {
                    let engine = self.clone();
                    let (row, title_read) = (running.clone(), title.clone());
                    let (held, parts) = (held.to_vec(), parts.to_vec());
                    let task = tokio::spawn(async move {
                        let decided = engine.search_and_decide(
                            &row,
                            &title_read,
                            &held,
                            parts,
                            now,
                            Judging::Search,
                        );
                        let transition = decided.await;
                        engine.inner.wake.notify_one();
                        transition
                    });
                    let work = SearchWork {
                        task,
                        running: running.clone(),
                        profile_id: title.profile_id.clone(),
                    };
                    searches.insert(id.clone(), work);
                    return Apart::Waiting;
                }
                Some(work) if !in_line && !work.task.is_finished() => return Apart::Waiting,
                Some(_) => searches.remove(id),
            }
        };
        let Some(mut work) = work else {
            return Apart::Here;
        };
        match (&mut work.task).await {
            Ok(transition) => Apart::Done(Box::new((work, transition))),
            // A panic: the next round searches again.
            Err(error) => {
                tracing::error!(job_id = %id, %error, "searching");
                Apart::Waiting
            }
        }
    }

    /// Ends a Job's search off the round; its waits at the Trackers give up their turns.
    fn stop_search(&self, job_id: &JobId) {
        if let Some(work) = self.searches().remove(job_id) {
            work.task.abort();
        }
    }

    fn searches(&self) -> std::sync::MutexGuard<'_, HashMap<JobId, SearchWork>> {
        (self.inner.searches.lock()).unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Run again from the top after a restart: searching twice is harmless, and the step
    /// results of a half-done run were never written. A Feed's Job, once choosing, searches
    /// no more: at `choose_at` it chooses from what it collected.
    async fn search_and_decide(
        &self,
        running: &JobRow,
        title: &Title,
        held: &[Part],
        parts: Vec<Part>,
        now: i64,
        judging: Judging,
    ) -> Transition {
        let job = &running.job;
        let fed = running.fed();
        let plugins = &self.inner.plugins;
        let order = decide::tracker_order(plugins.indexers.as_ref(), title);
        let used = decide::used(plugins.indexers.as_ref(), title);
        let languages = self.languages(title);
        let allow_unchecked_files = self.allow_unchecked_files();
        let names = self.name_checks();
        let mut steps = Vec::new();
        let mut releases = Vec::new();
        let mut unsearched = Vec::new();
        let mut asked = BTreeSet::new();
        let mut held_back = BTreeMap::new();
        let mut again = None;
        let Some(profile_id) = &title.profile_id else {
            steps.push(NewStepResult::new(
                Stage::Decide,
                JobStep::Profile,
                StepOutcome::Failed,
                "the title has no profile; give it one with title_update",
            ));
            return ended(Stage::Decide, JobState::Failed, PartState::Missing, steps);
        };
        let profile = match plugins.profiles.compiled(profile_id) {
            Ok(compiled) => compiled,
            Err(error) => {
                steps.push(NewStepResult::failed(
                    Stage::Decide,
                    StepName::Profile(profile_id.clone()),
                    error,
                ));
                return ended(Stage::Decide, JobState::Failed, PartState::Missing, steps);
            }
        };
        let ranking = Ranking {
            profile: profile.clone(),
            kind: title.kind,
            languages: languages.clone(),
            order: order.clone(),
        };
        let job_parts = job.part_ids.clone();
        let collected = match self
            .inner
            .store
            .call({
                let ranking = ranking.clone();
                move |c| job::collected(c, &job_parts, &ranking)
            })
            .await
        {
            Ok(collected) => collected,
            Err(error) => {
                steps.push(NewStepResult::new(
                    Stage::Search,
                    JobStep::Collected,
                    StepOutcome::Failed,
                    error.to_string(),
                ));
                return ended(Stage::Decide, JobState::Failed, PartState::Missing, steps);
            }
        };
        let first_seen: HashMap<ReleaseId, i64> = collected
            .iter()
            .map(|kept| (kept.release.id.clone(), kept.published_at))
            .collect();
        if let Some(chosen) = self.kept_download(&profile, title, held, &parts).await {
            let left: Vec<PartId> = (job.part_ids.iter())
                .filter(|part| !chosen.held.contains(part))
                .cloned()
                .collect();
            let brought = (running.offered.iter().chain(&running.from_feed).cloned())
                .chain(collected.into_iter().map(|kept| kept.release));
            let mut choose = NewStepResult::new(
                Stage::Decide,
                JobStep::Choose,
                StepOutcome::Ok,
                "its download is still in the download client",
            );
            choose.release_name = Some(chosen.release.name.clone());
            let event = Event::TitleMatched {
                by: None,
                job_id: job.id.clone(),
                title: title.clone(),
                want_id: job.want_id.clone(),
                parts: (parts.into_iter())
                    .filter(|part| chosen.held.contains(&part.id))
                    .collect(),
                release_id: chosen.release.id.clone(),
                release_name: chosen.release.name.clone(),
                why: None,
            };
            return Transition {
                events: vec![event],
                // Judged against the files once they are placed.
                alternatives: Alternatives::Set(brought.collect()),
                starts: (!left.is_empty()).then(|| Starts {
                    groups: vec![left],
                    offered: running.offered.clone(),
                }),
                parts: Some(chosen.held.clone()),
                steps: vec![judged_step(&chosen, &profile), choose],
                release: Some(chosen.release),
                ..ended(
                    Stage::Fetch,
                    JobState::Running,
                    PartState::Searching,
                    Vec::new(),
                )
            };
        }
        // A Feed's Job not yet judged has collected nothing: it judges what was offered.
        let from_collected = match judging {
            Judging::Search => false,
            Judging::Choose => true,
            Judging::NewProfile => !running.unjudged(),
        };
        if from_collected {
            steps.push(NewStepResult::new(
                Stage::Search,
                JobStep::Collected,
                StepOutcome::Ok,
                format!("{} collected", decide::releases_words(collected.len())),
            ));
            releases.extend(collected.into_iter().map(|kept| kept.release));
        } else {
            let gathered = self
                .gather(
                    title,
                    held,
                    (&parts, None),
                    (&running.offered, running.found_by.as_ref()),
                    &mut steps,
                    now,
                    if running.followed_only {
                        Asker::FollowedJob
                    } else {
                        Asker::Job
                    },
                )
                .await;
            again = gathered.to_ask_again();
            asked = gathered.answered;
            held_back = gathered.held;
            gathered.found.into_iter().for_each(|found| match found {
                Ok(release) => releases.push(release),
                Err(indexer_id) => unsearched.push(indexer_id),
            });
            if !running.from_feed.is_empty() {
                steps.push(offered_step(&running.from_feed, None));
                for release in &running.from_feed {
                    if !releases.iter().any(|known| known.id == release.id) {
                        releases.push(release.clone());
                    }
                }
            }
            for kept in collected {
                if !releases.iter().any(|release| release.id == kept.release.id) {
                    releases.push(kept.release);
                }
            }
        }
        asked.extend(releases.iter().map(|release| release.indexer_id.clone()));
        let asked = asked.len();
        if asked == 0
            && unsearched.iter().all(|id| held_back.contains_key(id))
            && let Some(wait) = first_wait(&held_back, &unsearched)
        {
            let search = OwedSearch {
                followed_only: running.followed_only,
                ..OwedSearch::whole(job.part_ids.clone())
            };
            return waits(steps, Owed { search, wait });
        }
        // The Trackers that answered are judged now; the rest are asked once they take a search.
        let owed = again.map(|(trackers, wait)| Owed {
            search: OwedSearch {
                part_ids: job.part_ids.clone(),
                trackers,
                job_id: Some(job.id.clone()),
                followed_only: running.followed_only,
                missing_only: false,
                since: date::now_seconds(),
            },
            wait,
        });
        if judging == Judging::NewProfile {
            steps.push(NewStepResult::new(
                Stage::Decide,
                JobStep::Profile,
                StepOutcome::Ok,
                format!("now {profile_id}"),
            ));
        }
        let wait_for_better = self.wait_for_better();
        let read = self
            .inner
            .store
            .call({
                let parts = parts.clone();
                move |c| decide_inputs(c, &parts)
            })
            .await;
        let inputs = match read {
            Ok(read) => read,
            Err(error) => {
                steps.push(NewStepResult::new(
                    Stage::Decide,
                    JobStep::MediaFile,
                    StepOutcome::Failed,
                    error.to_string(),
                ));
                return ended(Stage::Decide, JobState::Failed, PartState::Missing, steps);
            }
        };
        let found = releases.len();
        let parser = bowerbird_profiles::parser::for_kind(title.kind);
        let (decide_title, job_parts) = (title.clone(), job.part_ids.clone());
        let missed_job = job.id.clone();
        let terms = asked_terms(&steps);
        let all_parts = parts.clone();
        // Decide parses and judges every Release: CPU work.
        let decided = tokio::task::spawn_blocking(move || {
            let wanted = Wanted {
                title: &decide_title,
                languages: &languages,
                allow_unchecked_files,
                names,
                job_parts: &job_parts,
                pack_for: None,
                parts: &parts,
                orders: &Orders::new(&inputs.orders, &parts),
                on_disk: &inputs.on_disk,
                incomplete: &inputs.incomplete,
                sharing: &inputs.sharing,
                refused: &inputs.refused,
                running: &inputs.running,
                holders: &inputs.holders,
                uncounted: &inputs.uncounted,
                left_out: &inputs.left_out,
                same_named: &inputs.same_named,
                file_lists: &inputs.file_lists,
                in_client: &inputs.in_client,
            };
            let (judged, best) = decide::decide(parser, &profile, &wanted, &order, &used, releases);
            let steps: Vec<NewStepResult> = judged
                .iter()
                .map(|judged| judged_step(judged, &profile))
                .collect();
            let choice = match best {
                None => {
                    let mut missed = decide::missed(
                        &judged,
                        &missed_job,
                        &job_parts,
                        &profile,
                        asked,
                        unsearched,
                        terms,
                    );
                    decide::mark_held(&mut missed, &inputs.held_from);
                    Choice::Missed(missed)
                }
                Some((best, fit)) => {
                    let (decided_by, acceptable, next_score) = decide::decided(&judged, best);
                    let distinct = decide::distinct(&judged);
                    let others = decide::best_first(judged.clone());
                    let level = decide::chosen_words(
                        &profile,
                        &fit,
                        &languages,
                        judged[best].spoken.language,
                    );
                    Choice::Chosen {
                        why: ChosenWhy {
                            decided_by,
                            acceptable,
                        },
                        alternatives: alternatives(&others, Some(&judged[best].release)),
                        best,
                        level,
                        distinct,
                        acceptable,
                        detail: StepDetail::Chosen {
                            found,
                            distinct,
                            acceptable,
                            level: fit.level + 1,
                            level_name: profile.level_name(fit.level),
                            levels: profile.level_count(),
                            on_target: fit.on_target,
                            largest: profile.takes_largest(fit.level),
                            decided_by,
                            score: judged[best].score.clone(),
                            next_score,
                        },
                    }
                }
            };
            (judged, steps, choice)
        })
        .await;
        let (judged, judged_steps, choice) = match decided {
            Ok(decided) => decided,
            Err(error) => {
                steps.push(NewStepResult::new(
                    Stage::Decide,
                    JobStep::RuleChain,
                    StepOutcome::Failed,
                    error.to_string(),
                ));
                return ended(Stage::Decide, JobState::Failed, PartState::Missing, steps);
            }
        };
        // A pack of several seasons passed over that would bring a season not searched yet:
        // that season's search may need it, so the choice waits for it (4.5).
        if !fed && judged.iter().any(|judged| judged.waits) {
            steps.extend(judged_steps);
            steps.push(NewStepResult::new(
                Stage::Search,
                JobStep::WaitForSeasons,
                StepOutcome::Ok,
                "a pack of several seasons waits for the other seasons' searches",
            ));
            let found = judged.into_iter().map(|judged| judged.release).collect();
            return Transition {
                waits_with: Some(found),
                owed,
                ..ended(
                    Stage::Search,
                    JobState::Running,
                    PartState::Searching,
                    steps,
                )
            };
        }
        tracing::debug!(
            job_id = %job.id,
            want_id = job.want_id.as_ref().map(tracing::field::display),
            title_id = %title.id,
            ?judging,
            found,
            accepted = judged.iter().filter(|j| j.outcome == StepOutcome::Accepted).count(),
            ruled_out = %decide::ruled_out_counts(&judged),
            chosen = match &choice {
                Choice::Chosen { best, .. } => Some(judged[*best].release.name.as_str()),
                Choice::Missed(_) => None,
            },
            level = match &choice {
                Choice::Chosen { level, .. } => Some(level.as_str()),
                Choice::Missed(_) => None,
            },
            missed = match &choice {
                Choice::Missed(missed) => Some(missed.lead.as_str()),
                Choice::Chosen { .. } => None,
            },
            "Decide"
        );
        let (best, level, distinct, acceptable, chosen_detail, why, others) = match choice {
            Choice::Missed(missed) => {
                self.recognize(&judged).await;
                steps.extend(judged_steps);
                let mut choose = NewStepResult::new(
                    Stage::Decide,
                    JobStep::Choose,
                    StepOutcome::Failed,
                    missed.lead.clone(),
                );
                choose.detail = Some(Box::new(StepDetail::Missed { missed }));
                steps.push(choose);
                return Transition {
                    owed,
                    ..ended(Stage::Decide, JobState::Failed, PartState::Missing, steps)
                };
            }
            Choice::Chosen {
                best,
                level,
                distinct,
                acceptable,
                detail,
                why,
                alternatives,
            } => (best, level, distinct, acceptable, detail, why, alternatives),
        };
        let chosen = &judged[best];
        if judging == Judging::Search && fed {
            let published = |judged: &Judged| {
                (judged.release.published_at.as_deref())
                    .and_then(date::seconds)
                    .or_else(|| first_seen.get(&judged.release.id).copied())
                    .unwrap_or(now)
            };
            let accepted = (judged.iter()).filter(|judged| judged.outcome == StepOutcome::Accepted);
            let collect = decide::collect(accepted, published, wait_for_better, now, ranking);
            if collect.choose_at > now {
                let at = date::timestamp(collect.choose_at);
                let mut step = NewStepResult::new(
                    Stage::Decide,
                    JobStep::Collect,
                    StepOutcome::Ok,
                    format!(
                        "choosing at {at}: {} seen, best {level}",
                        decide::releases_words(acceptable)
                    ),
                );
                step.release_name = Some(chosen.release.name.clone());
                step.detail = Some(Box::new(StepDetail::Choosing {
                    choose_at: at,
                    releases: acceptable,
                    best: chosen.release.name.clone(),
                    level_name: level,
                }));
                steps.push(step);
                return Transition {
                    collect: Some(collect),
                    ..ended(
                        Stage::Decide,
                        JobState::Running,
                        PartState::Searching,
                        steps,
                    )
                };
            }
        }
        steps.extend(judged_steps);
        let mut choose = NewStepResult::new(
            Stage::Decide,
            JobStep::Choose,
            StepOutcome::Ok,
            format!("best of {}: {level}", decide::releases_words(distinct)),
        );
        choose.release_name = Some(chosen.release.name.clone());
        choose.detail = Some(Box::new(chosen_detail));
        steps.push(choose);
        let event = Event::TitleMatched {
            by: None,
            job_id: job.id.clone(),
            title: title.clone(),
            want_id: job.want_id.clone(),
            parts: all_parts
                .into_iter()
                .filter(|part| chosen.held.contains(&part.id))
                .collect(),
            release_id: chosen.release.id.clone(),
            release_name: chosen.release.name.clone(),
            why: Some(why),
        };
        Transition {
            release: Some(chosen.release.clone()),
            parts: Some(chosen.held.clone()),
            events: vec![event],
            alternatives: Alternatives::Set(others),
            starts: let_go_starts(&job.part_ids, chosen, &judged),
            owed,
            ..ended(Stage::Fetch, JobState::Running, PartState::Searching, steps)
        }
    }

    /// The best Release a missing episode of `held` can be placed from with no new download: the
    /// client still has it, finished, and Decide takes it, whether or not its Tracker is on. One
    /// whose files were at fault was refused, so Decide turns it down and a search goes on. An
    /// episode that ever had a file from it is left to the search: that file is damaged or gone.
    async fn kept_download(
        &self,
        profile: &CompiledProfile,
        title: &Title,
        held: &[Part],
        parts: &[Part],
    ) -> Option<Judged> {
        let missing: Vec<PartId> = (held.iter())
            .filter(|part| matches!(part.state, PartState::Missing | PartState::Searching))
            .map(|part| part.id.clone())
            .collect();
        if title.kind != Kind::Show || missing.is_empty() {
            return None;
        }
        let kept = self.in_client(title).await;
        if kept.is_empty() {
            return None;
        }
        let releases: Vec<Release> = kept.into_iter().map(|(_, release)| release).collect();
        let trackers = releases.iter().map(|one| one.indexer_id.clone()).collect();
        let under = (profile.clone(), trackers);
        let judged = match (self.judge_under(under, title, parts, &missing, None, releases)).await {
            Ok((judged, ..)) => judged,
            Err(error) => {
                tracing::warn!(title_id = %title.id, %error, "judging the downloads still in the client");
                return None;
            }
        };
        for mut one in decide::best_first(judged) {
            let (title_id, release) = (title.id.clone(), one.release.clone());
            let placed = (self.inner.store)
                .call(move |c| job::placed_from(c, &title_id, &release))
                .await;
            let placed = match placed {
                Ok(placed) => placed,
                Err(error) => {
                    tracing::error!(title_id = %title.id, %error, "reading what a download was placed as");
                    return None;
                }
            };
            (one.held).retain(|part| missing.contains(part) && !placed.contains(part));
            if !one.held.is_empty() && self.finished(&one.release, title).await.is_some() {
                return Some(one);
            }
        }
        None
    }

    /// The Title's finished Downloads the client still has, by their Releases.
    async fn in_client(&self, title: &Title) -> Vec<(ClientDownloadId, Release)> {
        let title_id = title.id.clone();
        let kept = (self.inner.store).call(move |c| job::in_client(c, &title_id));
        kept.await.unwrap_or_else(|error| {
            tracing::error!(title_id = %title.id, %error, "reading the downloads still in the client");
            Vec::new()
        })
    }

    /// The Download of `release` another running Job of the Title has in this client.
    async fn beside(
        &self,
        release: &Release,
        title: &Title,
        client: &dyn DownloadClient,
    ) -> Option<ClientDownloadId> {
        let running = self.inner.store.call(|c| job::running(c)).await;
        let running = running.unwrap_or_else(|error| {
            tracing::error!(title_id = %title.id, %error, "reading the running downloads");
            Vec::new()
        });
        let (kind, address) = (client.kind(), client.address());
        (running.into_iter())
            .filter(|row| row.job.title_id == title.id && row.is_in(kind, &address))
            .filter(|row| (row.release.as_ref()).is_some_and(|known| known.id == release.id))
            .find_map(|row| row.job.client_download_id)
    }

    /// The Download of `release` the client still has finished, and no other Title's Job has. A
    /// client that cannot be reached does not say no: the Job waits for it at Fetch.
    async fn finished(&self, release: &Release, title: &Title) -> Option<ClientDownloadId> {
        let kept = self.in_client(title).await;
        let (id, _) = kept.into_iter().find(|(_, known)| known.id == release.id)?;
        let client = (self.inner.plugins.download_client)()?;
        let read = client.downloads(std::slice::from_ref(&id)).await.map(by_id);
        self.client_said(&read).await;
        let finished = match read {
            Ok(read) => (read.get(&id)).is_some_and(|one| one.state == DownloadState::Completed),
            Err(error) => error.kind == ErrorKind::Unavailable,
        };
        let ours = matches!(self.held_for_another(&id, &title.id).await, Ok(None));
        (finished && ours).then_some(id)
    }

    /// The Releases a Feed or the Job `found_by` offered, or each Indexer's search: `Err`
    /// names an Indexer that could not be searched. Records a Search step for each; answers
    /// also the Indexers that answered and those whose limits held a search back. With no
    /// `orders` given, the Title's are read from the store. A Job's search asks no season a
    /// Tracker answered lately; Choose asks it, to list what that season holds.
    #[allow(
        clippy::too_many_arguments,
        reason = "the title's parts, what was offered, the steps, the clock and who asks"
    )]
    pub(crate) async fn gather(
        &self,
        title: &Title,
        held: &[Part],
        (parts, orders): (&[Part], Option<&[EpisodeOrder]>),
        (offered, found_by): (&[Release], Option<&JobId>),
        steps: &mut Vec<NewStepResult>,
        now: i64,
        asker: Asker<'_>,
    ) -> Gathered {
        let plugins = &self.inner.plugins;
        let query = search_query(title, held, parts);
        let episode_orders = match (query.season, orders) {
            (None, _) => Vec::new(),
            (Some(_), Some(orders)) => orders.to_vec(),
            (Some(_), None) => self.episode_orders(title).await,
        };
        let orders = Orders::new(&episode_orders, parts);
        let queries = queries_after(&query, held, title, &orders);
        let season = season_after(&query, title.numbering());
        let mut found = Vec::new();
        let configured = offered.is_empty().then(|| (plugins.indexers)());
        let any_configured = configured.as_ref().is_some_and(|all| !all.is_empty());
        let indexers = if let Some(configured) = configured {
            (configured.into_iter())
                .filter(|(id, indexer)| {
                    let asked = match asker {
                        Asker::Owed(trackers) | Asker::Preview(trackers) => trackers.contains(id),
                        Asker::FollowedJob => reached(indexer.as_ref(), Asks::Followed),
                        Asker::PickRelease(_, only) => only.is_none_or(|only| only.contains(id)),
                        Asker::Job => true,
                    };
                    asked && indexer.searched_for(title)
                })
                .collect()
        } else {
            steps.push(offered_step(offered, found_by));
            found.extend(offered.iter().cloned().map(Ok));
            BTreeMap::new()
        };
        let season_asked = match (&season, query.season) {
            (Some(_), Some(number))
                if matches!(asker, Asker::Job | Asker::FollowedJob | Asker::Owed(_)) =>
            {
                self.season_asked(title, number, now).await
            }
            _ => HashSet::new(),
        };
        let mut answered = BTreeSet::new();
        let (mut held_back, mut unanswered) = (BTreeMap::new(), BTreeMap::new());
        let searched_at = self.now();
        let asking = Asking {
            title,
            held,
            parts,
            episode_orders: &episode_orders,
            query: &query,
            queries: &queries,
            season: season.as_ref(),
            now,
            line: (!matches!(asker, Asker::PickRelease(..))).then_some(&title.id),
        };
        // Every Tracker at once: a search waits only for the Trackers it asks.
        let asked = (indexers.iter()).map(|(id, indexer)| {
            let asked = asking.ask(self, id, indexer.as_ref(), season_asked.contains(id));
            async move {
                let answer = asked.await;
                if let Asker::PickRelease(Some(list), _) = asker {
                    self.tracker_answered(list, id, (&answer.0, answer.1.clone()))
                        .await;
                }
                answer
            }
        });
        let asked = futures::future::join_all(asked).await;
        for (id, (tracker_steps, releases, wait)) in indexers.keys().zip(asked) {
            steps.extend(tracker_steps);
            if let Some(wait) = wait {
                if wait.why == NotSearched::Unanswered {
                    unanswered.insert(id.clone(), wait);
                } else {
                    held_back.insert(id.clone(), wait);
                }
            }
            let Some(releases) = releases else {
                found.push(Err(id.clone()));
                continue;
            };
            answered.insert(id.clone());
            found.extend(releases.into_iter().map(Ok));
        }
        if indexers.is_empty() && offered.is_empty() {
            steps.push(NewStepResult::new(
                Stage::Search,
                JobStep::Indexers,
                StepOutcome::Failed,
                // Should only happen when a Used for changed after the Job started.
                if any_configured {
                    "No tracker used for it"
                } else {
                    "No tracker"
                },
            ));
        }
        tracing::debug!(
            title_id = %title.id,
            ?query,
            trackers = indexers.len(),
            offered = offered.len(),
            found = found.iter().filter(|found| found.is_ok()).count(),
            unsearched = found.iter().filter(|found| found.is_err()).count(),
            "gathered releases"
        );
        // One whose later query was held back has not answered in full.
        let in_full: BTreeSet<IndexerId> = (answered.iter())
            .filter(|id| !held_back.contains_key(*id))
            .cloned()
            .collect();
        if !in_full.is_empty() {
            let (title, held) = (title.clone(), held.to_vec());
            let releases = found.iter().filter_map(|found| found.as_ref().ok());
            let releases = releases.cloned().collect();
            let title_id = title.id.clone();
            let kept = (self.inner.store)
                .call(move |c| {
                    let search = last_search::Search {
                        title: &title,
                        parts: &held,
                        answered: in_full,
                        releases,
                        at: searched_at,
                    };
                    last_search::keep(c, search)
                })
                .await;
            if let Err(error) = kept {
                tracing::error!(%title_id, %error, "keeping what a search found");
            }
        }
        let releases = found.iter().filter_map(|found| found.as_ref().ok());
        let ids: Vec<PartId> = held.iter().map(|part| part.id.clone()).collect();
        self.read_file_lists(title, parts, &ids, releases.cloned().collect(), asking.line)
            .await;
        Gathered {
            found,
            answered,
            held: held_back,
            unanswered,
        }
    }

    /// The Trackers that answered a search for the Title's `season` within [`pacing::SEARCH_REST`]. A failed read asks again.
    async fn season_asked(&self, title: &Title, season: u32, now: i64) -> HashSet<IndexerId> {
        let since = now.saturating_sub(pacing::SEARCH_REST);
        let id = title.id.clone();
        let asked = (self.inner.store)
            .call(move |c| job::season_asked(c, &id, season, since))
            .await;
        asked.unwrap_or_else(|error| {
            tracing::error!(title_id = %title.id, %error, "reading the season searches");
            HashSet::new()
        })
    }

    /// The Title's other Episode orders. A failed read asks by the aired numbers alone.
    async fn episode_orders(&self, title: &Title) -> Vec<EpisodeOrder> {
        let id = title.id.clone();
        match self.inner.store.call(move |c| want::orders(c, &id)).await {
            Ok(orders) => orders,
            Err(error) => {
                tracing::error!(title_id = %title.id, %error, "reading the episode orders");
                Vec::new()
            }
        }
    }

    /// One search of `indexer` for `query` with its Search `terms`, recorded as a Search
    /// step. `Err` when it failed, with the wait when the Tracker's limits, or its own ask to
    /// slow down, held it back: no failure of the Tracker's; or when the Tracker gave no answer.
    /// With a `line`, it waits its turn there first.
    async fn search_on(
        &self,
        id: &IndexerId,
        indexer: &dyn IndexerProtocol,
        query: &SearchQuery,
        (step, line): (StepName, Option<&TitleId>),
        steps: &mut Vec<NewStepResult>,
        now: i64,
    ) -> Result<Vec<Release>, Option<SearchWait>> {
        let turn = match line {
            Some(title_id) => Some(self.inner.tracker_lines.turn(id, title_id).await),
            None => None,
        };
        let searched = indexer.search(query).await;
        drop(turn);
        // After it: the first search of a day asks the site what it finds by.
        let terms = indexer.search_terms(query).await;
        match searched {
            Ok(releases) => {
                count_search(id);
                let reason = format!("{} releases", releases.len());
                let mut step = NewStepResult::new(Stage::Search, step, StepOutcome::Ok, reason);
                step.detail = Some(Box::new(StepDetail::Searched {
                    indexer_ids: vec![id.clone()],
                    releases: releases.len(),
                    feed: false,
                    terms,
                    failed: None,
                }));
                steps.push(step);
                self.indexer_worked(id, Worked::Read, now).await;
                Ok(releases)
            }
            Err(error) => {
                let mut wait = held_back(indexer, &error).await;
                let failed = Some(search_failure(&error, wait.as_ref()));
                if wait.is_none() {
                    count_search(id);
                    metrics::counter!("bowerbird_indexer_search_failures_total", "indexer" => id.to_string())
                        .increment(1);
                }
                if let Some(cause) = failing_cause(&error) {
                    self.indexer_failed(id, cause, error.message.clone()).await;
                } else {
                    match &wait {
                        Some(wait) if wait.why == NotSearched::RateLimited => {
                            self.tracker_refused(id, &error.message, now).await;
                        }
                        None if unanswered(&error) => {
                            self.tracker_unanswered(id, &error.message, now).await;
                            wait = Some(asked_again(self.now()));
                        }
                        _ => {}
                    }
                }
                let mut step = NewStepResult::failed(Stage::Search, step, error);
                step.detail = Some(Box::new(StepDetail::Searched {
                    indexer_ids: vec![id.clone()],
                    releases: 0,
                    feed: false,
                    terms,
                    failed,
                }));
                steps.push(step);
                Err(wait)
            }
        }
    }

    /// Whether the Indexer turned down a link within the last ten minutes: its Jobs wait
    /// rather than ask again every poll (BEHAVIORS.md 7.4). Store errors are logged.
    pub(crate) async fn turning_down_links(&self, indexer_id: &IndexerId) -> bool {
        let id = indexer_id.clone();
        match self.inner.store.call(move |c| feed::get(c, &id)).await {
            Ok(stored) => {
                stored.turning_down_links()
                    && stored.failed_at.is_some_and(|at| {
                        at.saturating_add(RETRY_SECONDS) > bowerbird_core::date::now_seconds()
                    })
            }
            Err(error) => {
                tracing::error!(%indexer_id, %error, "reading the indexer's link failure");
                false
            }
        }
    }

    /// Marks the Indexer failing for `cause`: its `indexer_failing` Warning raised or
    /// reworded. The site answered, so its `tracker_unavailable` closes.
    pub(crate) async fn indexer_failed(
        &self,
        indexer_id: &IndexerId,
        cause: FailingCause,
        reason: String,
    ) {
        let id = indexer_id.clone();
        let now = bowerbird_core::date::now_seconds();
        let logged = self
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                feed::failed(&transaction, &id, cause, &reason, now)?;
                let mut logged = Vec::from_iter(warning::indexer_failing(
                    &transaction,
                    &id,
                    cause.words(),
                    &reason,
                )?);
                if feed::answered(&transaction, &id)? {
                    logged.extend(warning::close_all(
                        &transaction,
                        &Subject::Indexer(id.clone()),
                        WarningKind::TrackerUnavailable,
                    )?);
                }
                transaction.commit()?;
                Ok(logged)
            })
            .await;
        match logged {
            Ok(logged) => {
                for logged in logged {
                    self.inner.bus.publish(logged);
                }
                self.inner.bus.nudge(Nudge::Feed {
                    indexer_id: indexer_id.clone(),
                });
            }
            Err(error) => tracing::error!(%indexer_id, %error, "marking the indexer failing"),
        }
    }

    /// Records the Indexer worked at `now`. Clears its failing, and closes its Warning, if
    /// what `worked` disproves the cause. The site answered, so its `tracker_unavailable`
    /// closes.
    pub(crate) async fn indexer_worked(&self, indexer_id: &IndexerId, worked: Worked, now: i64) {
        let id = indexer_id.clone();
        let recorded = self
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                let (failing, changed) = feed::worked(&transaction, &id, worked, now)?;
                if worked == Worked::Link {
                    refusal::links_work(&transaction, &id)?;
                }
                let unanswered = feed::answered(&transaction, &id)?;
                let mut closed = Vec::new();
                if failing {
                    closed.extend(warning::close_all(
                        &transaction,
                        &Subject::Indexer(id.clone()),
                        WarningKind::IndexerFailing,
                    )?);
                }
                if unanswered {
                    closed.extend(warning::close_all(
                        &transaction,
                        &Subject::Indexer(id.clone()),
                        WarningKind::TrackerUnavailable,
                    )?);
                }
                transaction.commit()?;
                Ok((failing || unanswered || changed).then_some(closed))
            })
            .await;
        match recorded {
            Ok(Some(closed)) => {
                for logged in closed {
                    self.inner.bus.publish(logged);
                }
                self.inner.bus.nudge(Nudge::Feed {
                    indexer_id: indexer_id.clone(),
                });
            }
            Ok(None) => {}
            Err(error) => {
                tracing::error!(%indexer_id, %error, "recording the indexer answered");
            }
        }
    }

    /// [`Engine::indexer_worked`] for an `indexer_test` of the saved Tracker, which the
    /// indexers area registers.
    pub fn tracker_worked_of(
        &self,
    ) -> Arc<dyn Fn(IndexerId) -> futures::future::BoxFuture<'static, ()> + Send + Sync> {
        let engine = self.clone();
        Arc::new(move |id| {
            let engine = engine.clone();
            Box::pin(async move {
                (engine.indexer_worked(&id, Worked::Read, date::now_seconds())).await;
            })
        })
    }

    /// A Feed poll or search at `now` went unanswered with `error`: raises the Tracker's
    /// `tracker_unavailable` once none has answered for [`UNANSWERED_FOR`].
    pub(crate) async fn tracker_unanswered(&self, indexer_id: &IndexerId, error: &str, now: i64) {
        let at = self.now();
        self.tracker_silent(indexer_id, error, move |c, id| {
            let since = feed::unanswered(c, id, now, at)?;
            Ok((now.saturating_sub(since) >= UNANSWERED_FOR).then_some(since))
        })
        .await;
    }

    /// The Tracker asked a Feed poll or search at `now` to wait, with `error`: raises its
    /// `tracker_unavailable` once it has asked every call to for [`REFUSED_FOR`]. A spent
    /// daily quota is not this.
    pub(crate) async fn tracker_refused(&self, indexer_id: &IndexerId, error: &str, now: i64) {
        self.tracker_silent(indexer_id, error, move |c, id| {
            feed::refused(c, id, now, REFUSED_FOR)
        })
        .await;
    }

    /// Raises the Tracker's `tracker_unavailable` when `record` says since when it is due.
    async fn tracker_silent(
        &self,
        indexer_id: &IndexerId,
        error: &str,
        record: impl FnOnce(&rusqlite::Connection, &IndexerId) -> Result<Option<i64>, StoreError>
        + Send
        + 'static,
    ) {
        let (id, error) = (indexer_id.clone(), error.to_owned());
        let raised = self
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                let raised = match record(&transaction, &id)? {
                    Some(since) => warning::tracker_unavailable(&transaction, &id, since, &error)?,
                    None => None,
                };
                transaction.commit()?;
                Ok(raised)
            })
            .await;
        match raised {
            Ok(raised) => {
                if let Some(logged) = raised {
                    self.inner.bus.publish(logged);
                }
                self.inner.bus.nudge(Nudge::Feed {
                    indexer_id: indexer_id.clone(),
                });
            }
            Err(error) => tracing::error!(%indexer_id, %error, "recording the tracker unanswered"),
        }
    }

    /// Closes the `indexer_failing` and `tracker_unavailable` of each Indexer no longer
    /// configured or off, and clears its failing, `unanswered_since` and `worked_at`: no poll
    /// or search runs for it again to do so.
    async fn forget_removed_indexers(&self) {
        let failing = match self
            .inner
            .store
            .call(|c| {
                let mut warned = warning::failing_indexers(c)?;
                warned.extend(warning::unavailable_trackers(c)?);
                // Under an hour unanswered there is no Warning yet, only the Feed's field.
                warned.extend(
                    feed::all(c)?
                        .into_iter()
                        .filter(|stored| {
                            stored.unanswered_since.is_some()
                                || stored.refused_since.is_some()
                                || stored.worked_at.is_some()
                        })
                        .map(|stored| stored.indexer_id),
                );
                Ok(warned)
            })
            .await
        {
            Ok(failing) if failing.is_empty() => return,
            Ok(failing) => failing,
            Err(error) => {
                tracing::error!(%error, "reading failing indexers");
                return;
            }
        };
        let configured = (self.inner.plugins.indexers)();
        let removed: BTreeSet<IndexerId> = failing
            .into_iter()
            .filter(|id| !configured.contains_key(id))
            .collect();
        if removed.is_empty() {
            return;
        }
        self.forget_calls(removed).await;
    }

    /// The Trackers call their sites with other values than before: a new key or address. What
    /// their calls came to says nothing of those, so their Warnings close and nothing reads
    /// failing.
    pub async fn trackers_changed(&self, changed: BTreeSet<IndexerId>) {
        self.forget_calls(changed.clone()).await;
        for indexer_id in changed {
            self.inner.bus.nudge(Nudge::Feed { indexer_id });
        }
    }

    async fn forget_calls(&self, trackers: BTreeSet<IndexerId>) {
        let closed = self
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                let mut closed = Vec::new();
                for id in &trackers {
                    feed::forget_calls(&transaction, id)?;
                    closed.extend(warning::close_all(
                        &transaction,
                        &Subject::Indexer(id.clone()),
                        WarningKind::IndexerFailing,
                    )?);
                    closed.extend(warning::close_all(
                        &transaction,
                        &Subject::Indexer(id.clone()),
                        WarningKind::TrackerUnavailable,
                    )?);
                }
                transaction.commit()?;
                Ok(closed)
            })
            .await;
        match closed {
            Ok(closed) => {
                for logged in closed {
                    self.inner.bus.publish(logged);
                }
            }
            Err(error) => tracing::error!(%error, "forgetting what trackers' calls came to"),
        }
    }

    /// The Shadow choice, recorded as `title.shadow_matched`; the Job stays at Fetch, waiting.
    async fn shadow(
        &self,
        job: &Job,
        title: &Title,
        held: &[Part],
        parts: &[Part],
        release: &Release,
        in_line: bool,
    ) -> Result<Option<Transition>, StoreError> {
        // As a Fetch in Active reads it.
        if !job.picked && same_file::replaces(held) {
            let (engine, title, listed) = (self.clone(), title.clone(), release.clone());
            let reading = async move {
                engine.read_file_list_once(&title, &listed).await;
                engine.inner.wake.notify_one();
            };
            let read =
                (self.inner.lists).step(job.id.clone(), release.id.clone(), in_line, reading);
            if read.await.is_none() {
                return Ok(None);
            }
        }
        let by_list = self
            .judged_by_list(job, title, (parts, held), release)
            .await;
        let narrower = match by_list {
            Some(ByList::NotTaken(transition)) => return Ok(Some(*transition)),
            Some(ByList::Takes(takes, step)) => Some((takes, step)),
            None => None,
        };
        let (job_id, name) = (job.id.clone(), release.name.clone());
        let judged = self
            .inner
            .store
            .call(move |c| job::judged(c, &job_id, &name))
            .await?;
        let Some((takes, step)) = narrower else {
            return Ok(Some(shadowed(
                job,
                title,
                held,
                release,
                judged.as_ref(),
                None,
                Vec::new(),
            )));
        };
        let detail = step.detail.as_deref().cloned();
        Ok(Some(Transition {
            parts: Some(takes.iter().map(|part| part.id.clone()).collect()),
            ..shadowed(
                job,
                title,
                &takes,
                release,
                detail.as_ref(),
                None,
                vec![step],
            )
        }))
    }

    /// A waiting Shadow choice: it ends `canceled` once every Part it holds has a file that
    /// appeared since the choice, and gives way to an alternative the Profile counts as better
    /// than it. Judged again when what it was judged from changed ([`JudgedFrom`]): no longer
    /// taken, it ends `canceled`; still taken, its step is written again when it reads
    /// otherwise, and it lets go of the Parts it no longer takes. New alternatives judge it
    /// too, so they can also end it. A picked one only ever ends on such a file. `None` while
    /// nothing holds.
    async fn shadow_waits(
        &self,
        running: &JobRow,
        title: &Title,
        held: &[Part],
        parts: &[Part],
        release: &Release,
        in_line: bool,
    ) -> Result<Option<Transition>, StoreError> {
        let job = &running.job;
        let wanted: Vec<&Part> = (held.iter())
            .filter(|part| part.state != PartState::Skipped)
            .collect();
        let ids: Vec<PartId> = wanted.iter().map(|part| part.id.clone()).collect();
        let files = self
            .inner
            .store
            .call(move |c| {
                let mut files = Vec::new();
                for id in &ids {
                    files.push(media_file::live(c, id)?);
                }
                Ok(files)
            })
            .await?;
        // Adopting a file makes its Part available: until then nothing appeared.
        let appeared = wanted.iter().all(|part| part.state == PartState::Available)
            && (files.iter())
                .all(|live| live.iter().any(|f| !running.shadowed_over.contains(&f.id)));
        if appeared {
            let step =
                NewStepResult::new(Stage::Fetch, JobStep::Shadow, StepOutcome::Ok, "on disk");
            return Ok(Some(ended(
                Stage::Fetch,
                JobState::Canceled,
                PartState::Missing,
                vec![step],
            )));
        }
        // A pick is the person's (BEHAVIORS.md 4.9): what a feed brought stays an alternative, for
        // when they ask for the best again (`job::forget_picks`).
        if job.picked {
            return Ok(None);
        }
        let from = JudgedFrom {
            profile: self.saved_profile(title),
            files: files.into_iter().flatten().collect(),
        };
        let stale = (self.inner.judged_from.lock().await.get(&job.id)) != Some(&from);
        if !stale && running.alternatives.is_empty() {
            return Ok(None);
        }
        let seen: Vec<ReleaseId> = (running.alternatives.iter())
            .map(|known| known.id.clone())
            .collect();
        let others = (release, running.alternatives.as_slice());
        let judged = self.judge_choice(running, title, parts, others, from.clone(), in_line);
        let Some(judged) = judged.await else {
            return Ok(None);
        };
        // Kept on an error too, so the same warning does not repeat every round. Kept before
        // the transition is stored: a failed write waits for a change or the next start.
        (self.inner.judged_from.lock().await).insert(job.id.clone(), from);
        let unchanged = || Transition {
            alternatives: Alternatives::Drop(seen.clone()),
            ..ended(
                Stage::Fetch,
                JobState::Running,
                PartState::Searching,
                Vec::new(),
            )
        };
        let ChoiceJudged {
            chosen,
            held: takes,
            better,
        } = match judged {
            Ok(judged) => judged,
            Err(error) => {
                tracing::warn!(job_id = %job.id, %error, "judging a shadow choice again");
                return Ok(Some(unchanged()));
            }
        };
        if let Some((best, judged_step, reason)) = better {
            let best = best.release;
            let mut step =
                NewStepResult::new(Stage::Fetch, JobStep::Shadow, StepOutcome::Ok, reason);
            step.release_name = Some(best.name.clone());
            let detail = judged_step.detail.as_deref().cloned();
            return Ok(Some(Transition {
                release: Some(best.clone()),
                alternatives: Alternatives::Drop(seen),
                ..shadowed(
                    job,
                    title,
                    held,
                    &best,
                    detail.as_ref(),
                    Some(release),
                    vec![judged_step, step],
                )
            }));
        }
        if chosen.outcome != StepOutcome::Accepted {
            let mut step = NewStepResult::new(
                Stage::Fetch,
                JobStep::Shadow,
                StepOutcome::Ok,
                job::JUDGED_NOT_TAKEN,
            );
            step.release_name = Some(release.name.clone());
            return Ok(Some(ended(
                Stage::Fetch,
                JobState::Canceled,
                PartState::Missing,
                vec![chosen, step],
            )));
        }
        let (job_id, name) = (job.id.clone(), release.name.clone());
        let stored = (self.inner.store)
            .call(move |c| job::latest_judged(c, &job_id, &name))
            .await?;
        let same = stored.is_some_and(|stored| {
            stored.outcome == chosen.outcome
                && stored.reason == chosen.reason
                && stored.detail.as_ref() == chosen.detail.as_deref()
        });
        // Checked even when the step reads the same.
        let kept: Vec<PartId> = (job.part_ids.iter())
            .filter(|id| {
                takes.contains(id)
                    || (held.iter()).any(|part| part.id == **id && part.state == PartState::Skipped)
            })
            .cloned()
            .collect();
        let narrowed = !takes.is_empty() && kept.len() < job.part_ids.len();
        if same && !narrowed {
            return Ok((!seen.is_empty()).then(unchanged));
        }
        let mut transition = unchanged();
        if !same {
            transition.steps.push(chosen);
        }
        if narrowed {
            transition.parts = Some(kept);
        }
        Ok(Some(transition))
    }

    fn saved_profile(&self, title: &Title) -> Option<(ProfileId, Profile)> {
        let id = title.profile_id.clone()?;
        let profile = self.inner.plugins.profiles.get(&id).ok()?;
        Some((id, profile))
    }

    /// [`Engine::judge_choice_now`] beside the round, as it can wait for a file list. `None`
    /// while it judges.
    async fn judge_choice(
        &self,
        running: &JobRow,
        title: &Title,
        parts: &[Part],
        (choice, others): (&Release, &[Release]),
        from: JudgedFrom,
        in_line: bool,
    ) -> Option<Result<ChoiceJudged, String>> {
        let title_id = title.id.clone();
        let there = (self.inner.store).call(move |c| job::running_in_client(c, &title_id));
        let in_client = match there.await {
            Ok(there) => there.into_iter().map(|(id, _)| id).collect(),
            Err(error) => return Some(Err(error.to_string())),
        };
        let basis = ChoiceFrom {
            in_client,
            releases: std::iter::once(choice)
                .chain(others)
                .map(|release| release.id.clone())
                .collect(),
            parts: parts.to_vec(),
            from,
        };
        let (engine, row, title) = (self.clone(), running.clone(), title.clone());
        let (parts, choice, others) = (parts.to_vec(), choice.clone(), others.to_vec());
        let judging = async move {
            let judged = engine
                .judge_choice_now(&row, &title, &parts, &choice, &others)
                .await;
            engine.inner.wake.notify_one();
            judged
        };
        let id = running.job.id.clone();
        (self.inner.choices).step(id, basis, in_line, judging).await
    }

    /// [`Engine::judge_choice_once`], over again while the better one's file list is read for the
    /// first time: it may be the file held.
    async fn judge_choice_now(
        &self,
        running: &JobRow,
        title: &Title,
        parts: &[Part],
        choice: &Release,
        others: &[Release],
    ) -> Result<ChoiceJudged, String> {
        loop {
            let judged = self
                .judge_choice_once(running, title, parts, choice, others)
                .await?;
            let replacing = (judged.better.as_ref())
                .map(|(best, ..)| best)
                .filter(|best| !best.compared.is_empty());
            match replacing {
                Some(best) if self.read_file_list_once(title, &best.release).await => {}
                _ => return Ok(judged),
            }
        }
    }

    /// Decide over a Job's choice and `others`: the choice's own step, and
    /// the best other that holds every Part the choice holds and that
    /// [`CompiledProfile::upgrade`] counts as better than it, with its `rule chain` step and
    /// why it is better.
    async fn judge_choice_once(
        &self,
        running: &JobRow,
        title: &Title,
        parts: &[Part],
        choice: &Release,
        others: &[Release],
    ) -> Result<ChoiceJudged, String> {
        let mut releases = vec![choice.clone()];
        releases.extend(
            (others.iter())
                .filter(|other| other.id != choice.id)
                .cloned(),
        );
        let (ids, line) = (&running.job.part_ids, Some(&title.id));
        self.read_file_lists(title, parts, ids, vec![choice.clone()], line)
            .await;
        let (judged, profile, order) = self
            .judge_kept(title, parts, &running.job.part_ids, None, releases)
            .await?;
        let (chosen, others): (Vec<Judged>, Vec<Judged>) = judged
            .into_iter()
            .partition(|judged| judged.release.id == choice.id);
        let Some(chosen) = chosen.into_iter().next() else {
            return Err(format!("Decide judged no {}", choice.name));
        };
        if chosen.outcome != StepOutcome::Accepted {
            self.recognize(std::slice::from_ref(&chosen)).await;
        }
        let better = decide::best_first(others)
            .into_iter()
            .find_map(|candidate| {
                let fit = candidate.fit?;
                let covers = (chosen.held.iter()).all(|part| candidate.held.contains(part));
                let (held, offered) = (&chosen.release.indexer_id, &candidate.release.indexer_id);
                let upgrade = profile.outranks(
                    (&chosen.quality, chosen.measured, chosen.spoken),
                    (&candidate.quality, &fit, candidate.spoken),
                    &Provenance {
                        held: Some(held.clone()),
                        held_tracker: order.points(Some(held)),
                        offered: Some(offered.clone()),
                        offered_tracker: order.points(Some(offered)),
                    },
                    title.kind,
                );
                (covers && upgrade.better).then(|| {
                    let step = judged_step(&candidate, &profile);
                    let line = bowerbird_core::words::comparison_line(&upgrade);
                    (candidate, step, line)
                })
            });
        Ok(ChoiceJudged {
            chosen: judged_step(&chosen, &profile),
            held: chosen.held,
            better,
        })
    }

    /// A crash between `add` and the write below adds the Release again on restart; a
    /// torrent client sees the same info hash and keeps one. The link is asked for beside the
    /// round, and everything before it is asked again in the round that adds what it gave.
    #[allow(
        clippy::too_many_arguments,
        reason = "the job's parts as `advance` holds them, and the tick's clock"
    )]
    async fn fetch(
        &self,
        running: &JobRow,
        title: &Title,
        held: &[Part],
        parts: &[Part],
        release: &Release,
        now: i64,
        in_line: bool,
    ) -> Option<Transition> {
        let job = &running.job;
        let Some(client) = (self.inner.plugins.download_client)() else {
            return Some(ended_on(Stop {
                part_state: PartState::Missing,
                step: NewStepResult::new(
                    Stage::Fetch,
                    JobStep::DownloadClient,
                    StepOutcome::Failed,
                    NO_CLIENT,
                ),
            }));
        };
        // While another Title's Job runs with the Download, the store answers, not the Tracker.
        if let Some(waited) = &running.put_off {
            // Before asking who holds it: with the other Job already gone from it, this one
            // would add it again.
            let stuck = self.inner.given_up.lock().await.get(waited).cloned();
            if let Some(refused) = stuck {
                return self
                    .refuse_all(job, title, held, release, Stage::Fetch, refused)
                    .await;
            }
            match self.held_for_another(waited, &title.id).await {
                Ok(Some((_, OtherTitleHolds::Running))) => return None,
                Ok(Some((other, OtherTitleHolds::Placed))) => {
                    let job = &Job {
                        client_download_id: Some(waited.clone()),
                        ..job.clone()
                    };
                    return self
                        .refuse_placed_as(job, title, held, release, &other)
                        .await;
                }
                // The next transition, without `put_off`, ends the wait (`job::apply` writes it on
                // every transition).
                Ok(None) => {}
                Err(error) => {
                    tracing::error!(%error, "reading which jobs hold a download; retrying");
                    return None;
                }
            }
        }
        // Placed from as it is: no link is asked of the Tracker, which may be off.
        // Read by another Episode order, its files say first whether it is this Job's.
        let beside = if under_another_order(title, release, held) {
            None
        } else {
            self.beside(release, title, client.as_ref()).await
        };
        let there = match beside {
            Some(id) => Some((id, "downloading already")),
            None => (self.finished(release, title).await).map(|id| (id, "downloaded before")),
        };
        if let Some((id, reason)) = there {
            let mut step = NewStepResult::new(
                Stage::Fetch,
                JobStep::DownloadClient,
                StepOutcome::Ok,
                reason,
            );
            step.release_name = Some(release.name.clone());
            return Some(Transition {
                client_download_id: Some(id),
                client: client.kind(),
                client_address: Some(client.address()),
                ..ended(
                    Stage::Fetch,
                    JobState::Running,
                    PartState::Downloading,
                    vec![step],
                )
            });
        }
        if job.no_room.is_some() {
            return None;
        }
        // The add would fail too: the torrent file would cost a call to the Indexer for
        // nothing.
        if self.client_refusing_adds(now).await {
            return None;
        }
        let taken = match self.download_folder(title).await {
            Ok(folder) => match client.takes_folder(&folder).await {
                // Not this folder's fault: the client did not answer.
                Err(error) if ClientState::of(&error) != ClientState::Error => {
                    self.client_said(&Err::<(), _>(error)).await;
                    return None;
                }
                taken => taken.map_err(|error| error.message),
            },
            Err(why) => Err(why),
        };
        if let Err(why) = taken {
            *self.inner.folder_refused.lock().await = Some(why);
            return None;
        }
        let (title_id, of) = (title.id.clone(), release.clone());
        let bytes = (self.inner.store)
            .call(move |c| same_file::own_bytes(c, &title_id, &of))
            .await
            .inspect_err(|error| tracing::error!(%error, "reading a torrent's size; retrying"))
            .ok()?;
        if let Some(waits) = self.waits_for_room(job, title, release, (bytes, 0)).await {
            return Some(waits);
        }
        let indexer_id = &release.indexer_id;
        let tries = running.link_tries_of(release);
        if tries.is_some_and(|tries| tries.next_at > now)
            || (!self.inner.links.has(&job.id, &release.id)
                && self.turning_down_links(indexer_id).await)
        {
            return None;
        }
        // Without the Indexer's Config the link's Secret markers cannot be filled. Its
        // Tracker was switched off while the add was held back; no Refusal, so it is taken
        // once on again.
        let Some(indexer) = (self.inner.plugins.indexers)().remove(indexer_id) else {
            let mut step = NewStepResult::new(
                Stage::Fetch,
                JobStep::Tracker,
                StepOutcome::Failed,
                "its tracker is off",
            );
            step.release_name = Some(release.name.clone());
            return Some(ended(
                Stage::Fetch,
                JobState::Failed,
                PartState::Missing,
                vec![step],
            ));
        };
        let Linked {
            fetched,
            hashes,
            files: read_now,
        } = self
            .link_beside((&job.id, &title.id), &indexer, release, in_line)
            .await?;
        if let (Some(listed), Some(hashes)) = (&release.info_hash, &hashes)
            && !hashes.matches(listed)
        {
            self.indexer_worked(indexer_id, Worked::Link, now).await;
            let reason = "the file is not the torrent that was listed";
            let refused = (RefusalCause::WrongTorrent, reason.to_owned());
            return self.refuse_link(job, title, held, release, refused).await;
        }
        // A whole download to learn the list: a pick may still take it.
        if matches!(fetched, Ok(FetchedLink::Magnet(_)))
            && !job.picked
            && under_another_order(title, release, held)
        {
            self.indexer_worked(indexer_id, Worked::Link, now).await;
            let reason = "unsure: a magnet, its files unlisted";
            let refusing = refusing(
                Stage::Fetch,
                held,
                (RefusalCause::Unsure, reason.to_owned()),
                Vec::new(),
            );
            return self.refuse(job, title, held, release, refusing).await;
        }
        let read_at_fetch = read_now.is_some();
        let own_bytes = read_now.as_deref().map(same_file::total);
        let mut narrower = None;
        if let Some(files) = &read_now {
            self.keep_file_list(title, release, files.clone()).await;
            match self
                .judged_by_list(job, title, (parts, held), release)
                .await
            {
                Some(ByList::NotTaken(transition)) => {
                    self.indexer_worked(indexer_id, Worked::Link, now).await;
                    return Some(*transition);
                }
                Some(ByList::Takes(takes, step)) => narrower = Some((takes, step)),
                None => {}
            }
        }
        // Every path starts with the torrent's name.
        let torrent_name = (read_now.iter().flatten().next())
            .and_then(|file| file.path.iter().next())
            .map(|name| name.to_string_lossy().into_owned());
        // A magnet's list is first read once the Download completes (`watch`), and kept: the
        // pack is not downloaded again to learn it.
        let listed = match &fetched {
            Ok(FetchedLink::Magnet(_)) => self.kept_file_list(title, release).await?,
            _ => read_now,
        };
        if let Some(files) = &listed
            && let Some(refusing) = self.not_as_listed(job, held, release, files)
        {
            self.indexer_worked(indexer_id, Worked::Link, now).await;
            return self.refuse(job, title, held, release, refusing).await;
        }
        let holds_others = match listed {
            Some(files) => match self
                .file_list(job, title, held, release, &files, now)
                .await?
            {
                FileList::Holds => narrower,
                FileList::HoldsOthers(parts, step) => Some((parts, step)),
                FileList::Refused(refusing) => {
                    self.indexer_worked(indexer_id, Worked::Link, now).await;
                    return self.refuse(job, title, held, release, *refusing).await;
                }
            },
            None => None,
        };
        if own_bytes.is_some()
            && let Some(waits) = (self.waits_for_room(job, title, release, (own_bytes, 0))).await
        {
            self.indexer_worked(indexer_id, Worked::Link, now).await;
            return Some(waits);
        }
        let (held, mut steps, parts) = match &holds_others {
            Some((parts, step)) => (
                parts.as_slice(),
                vec![step.clone()],
                Some(parts.iter().map(|part| part.id.clone()).collect()),
            ),
            None => (held, Vec::new(), None),
        };
        let unread = matches!(fetched, Ok(FetchedLink::Torrent(_))) && hashes.is_none();
        let added = match fetched {
            Ok(fetched) => {
                let folder = match self.download_folder(title).await {
                    Ok(folder) => folder,
                    Err(why) => {
                        *self.inner.folder_refused.lock().await = Some(why);
                        return None;
                    }
                };
                let ids = own_folder::ids_of(&client, release, &fetched).await;
                let own = ids.as_ref().ok().and_then(|ids| ids.first());
                let folder = self.own_folder(own, folder).await;
                let cleared = match ids {
                    Ok(ids) => self.clear_given_up(client.as_ref(), ids).await,
                    Err(error) => Err(error),
                };
                let added = match cleared {
                    Ok(()) => client.add(release, fetched, &folder).await,
                    Err(error) => Err(error),
                };
                if added.is_err() {
                    self.left_folder(folder).await;
                }
                self.client_added(&added, now).await;
                added
            }
            Err(error) => {
                return self
                    .link_failed(running, title, held, release, error, now)
                    .await;
            }
        };
        match added {
            Ok(id) => {
                self.inner.links.stop(&job.id);
                self.indexer_worked(indexer_id, Worked::Link, now).await;
                match self.held_for_another(&id, &title.id).await {
                    Ok(None) => {}
                    Ok(Some((other, OtherTitleHolds::Placed))) => {
                        let job = &Job {
                            client_download_id: Some(id),
                            ..job.clone()
                        };
                        return self
                            .refuse_placed_as(job, title, held, release, &other)
                            .await;
                    }
                    // That Job may yet refuse it, so this one waits rather than refuse for
                    // good. The round advances this Job again at once, and only the stored
                    // `put_off` stops it fetching in a loop, also after a restart.
                    Ok(Some((other, OtherTitleHolds::Running))) => {
                        let mut step = NewStepResult::new(
                            Stage::Fetch,
                            JobStep::DownloadClient,
                            StepOutcome::Ok,
                            format!("waiting: its download runs as {other}"),
                        );
                        step.release_name = Some(release.name.clone());
                        steps.push(step);
                        return Some(Transition {
                            put_off: Some(id),
                            parts,
                            ..ended(Stage::Fetch, JobState::Running, PartState::Searching, steps)
                        });
                    }
                    Err(error) => {
                        // Adding again next tick answers the same id.
                        tracing::error!(%error, "reading which jobs hold a download; retrying");
                        return None;
                    }
                }
                let mut step = NewStepResult::new(
                    Stage::Fetch,
                    JobStep::DownloadClient,
                    StepOutcome::Ok,
                    "sent to the download client",
                );
                step.release_name = Some(release.name.clone());
                steps.push(step);
                let event = Event::TitleDownloadStarted {
                    job_id: job.id.clone(),
                    title: title.clone(),
                    want_id: job.want_id.clone(),
                    parts: held
                        .iter()
                        .map(|part| Part {
                            state: PartState::Downloading,
                            ..part.clone()
                        })
                        .collect(),
                    release_id: release.id.clone(),
                    release_name: release.name.clone(),
                    client_download_id: id.clone(),
                };
                Some(Transition {
                    client_download_id: Some(id),
                    client: client.kind(),
                    client_address: Some(client.address()),
                    listed: read_at_fetch,
                    torrent_name,
                    events: vec![event],
                    parts,
                    ..ended(
                        Stage::Fetch,
                        JobState::Running,
                        PartState::Downloading,
                        steps,
                    )
                })
            }
            Err(error) if error.kind == ErrorKind::Unavailable => {
                tracing::warn!(%error, "the download client is unavailable; retrying");
                None
            }
            // A plain failure would grab the same Release again at the next search.
            Err(error) => {
                let refusing = refusing(
                    Stage::Fetch,
                    held,
                    (RefusalCause::NotAdded, error.message),
                    Vec::new(),
                );
                let refusing = Refusing {
                    link: unread,
                    ..refusing
                };
                self.refuse(job, title, held, release, refusing).await
            }
        }
    }

    /// The Tracker handed over nothing for `release`'s link. One that went unanswered is asked
    /// for again, and refused at the [`LINK_TRIES`]th try. A try made while the Tracker itself
    /// fails does not count.
    async fn link_failed(
        &self,
        running: &JobRow,
        title: &Title,
        held: &[Part],
        release: &Release,
        error: OperationError,
        now: i64,
    ) -> Option<Transition> {
        let (job, indexer_id) = (&running.job, &release.indexer_id);
        match error.kind {
            // A wrong or expired key would refuse every Release from the Indexer in turn.
            ErrorKind::Forbidden => {
                tracing::warn!(%indexer_id, %error, "the indexer turned down a link; waiting");
                return None;
            }
            ErrorKind::Unavailable => {}
            _ => {
                let refused = (RefusalCause::NotAdded, error.message);
                return self.refuse_link(job, title, held, release, refused).await;
            }
        }
        let of_the_tracker = !error.unanswered()
            || error.indexer_failing.is_some()
            || self.has_tracker_failure(indexer_id).await;
        if of_the_tracker {
            tracing::warn!(%indexer_id, %error, "the tracker is unavailable; retrying");
            return None;
        }
        let before = (running.link_tries_of(release)).map_or(0, |tries| tries.failed);
        let failed = before.saturating_add(1);
        if failed >= LINK_TRIES {
            let reason = format!("its link failed {failed} times: {}", error.message);
            let refused = (RefusalCause::NotAdded, reason);
            return self.refuse_link(job, title, held, release, refused).await;
        }
        let reason = format!(
            "link try {failed} of {LINK_TRIES} failed: {}",
            error.message
        );
        let mut step =
            NewStepResult::new(Stage::Fetch, JobStep::Tracker, StepOutcome::Failed, reason);
        step.release_name = Some(release.name.clone());
        Some(Transition {
            link_tries: Some(LinkTries {
                release_id: release.id.clone(),
                failed,
                next_at: now.saturating_add(LINK_WAIT << before),
            }),
            ..ended(
                Stage::Fetch,
                JobState::Running,
                PartState::Searching,
                vec![step],
            )
        })
    }

    /// Whether the Tracker as a whole is failing, unanswered or asking for a pause, as its last
    /// calls left it. Store errors are logged.
    async fn has_tracker_failure(&self, indexer_id: &IndexerId) -> bool {
        let id = indexer_id.clone();
        match self.inner.store.call(move |c| feed::get(c, &id)).await {
            Ok(stored) => stored.has_failure(),
            Err(error) => {
                tracing::error!(%indexer_id, %error, "reading the tracker's failure");
                true
            }
        }
    }

    /// Refuses the Release on its Tracker alone, for its link.
    async fn refuse_link(
        &self,
        job: &Job,
        title: &Title,
        held: &[Part],
        release: &Release,
        refused: (RefusalCause, String),
    ) -> Option<Transition> {
        let refusing = Refusing {
            link: true,
            ..refusing(Stage::Fetch, held, refused, Vec::new())
        };
        self.refuse(job, title, held, release, refusing).await
    }

    /// Reads a season pack's `files` against the Title's Episode orders, before any
    /// of it is placed. A pick's Parts settle an Unsure list. `None`: the store did not
    /// answer, and the round tries again.
    async fn file_list(
        &self,
        job: &Job,
        title: &Title,
        held: &[Part],
        release: &Release,
        files: &[DownloadFile],
        now: i64,
    ) -> Option<FileList> {
        let parsed = bowerbird_profiles::parser::for_kind(title.kind).parse_release(release);
        if title.kind != Kind::Show || !parsed.is_season_pack() {
            return Some(FileList::Holds);
        }
        // What Place would find after the whole download.
        if bowerbird_library::names_no_episode_at_all(title, files) {
            let labels: Vec<String> = held.iter().map(decide::label).collect();
            let unnumbered = bowerbird_library::names_no_episode(title, files);
            let reason = no_file_reason(&labels.join(", "), &unnumbered);
            let refused = (RefusalCause::NoVideo, reason);
            let refusing = refusing(Stage::Fetch, held, refused, Vec::new());
            return Some(FileList::Refused(Box::new(refusing)));
        }
        let id = title.id.clone();
        let read = (self.inner.store)
            .call(move |c| Ok((want::parts(c, &id)?, want::orders(c, &id)?)))
            .await;
        let (parts, orders) = match read {
            Ok(read) => read,
            Err(error) => {
                tracing::error!(%error, "reading a title's episode orders; retrying");
                return None;
            }
        };
        let another = under_another_order(title, release, held);
        if orders.is_empty() {
            return Some(FileList::Holds);
        }
        let numbers = bowerbird_library::file_numbers(files);
        let settle: &[PartId] = if job.picked { &job.part_ids } else { &[] };
        let orders = Orders::new(&orders, &parts);
        let today = now / 86_400;
        let read = orders.read_pack(
            &parts,
            &parsed.seasons,
            &numbers,
            title.status,
            today,
            settle,
        );
        let refused =
            |cause, reason| Box::new(refusing(Stage::Fetch, held, (cause, reason), Vec::new()));
        Some(match read {
            // Never placed on the name's numbers: they are not the Job's.
            PackRead::Aired if another => {
                let mut aired: Vec<String> = (numbers.iter())
                    .filter(|at| parsed.seasons.contains(&at.season))
                    .filter_map(|at| {
                        (parts.iter()).find(|part| {
                            part.season == Some(at.season) && part.number == Some(at.number)
                        })
                    })
                    .map(decide::label)
                    .collect();
                aired.sort_unstable();
                aired.dedup();
                let reason = if aired.is_empty() {
                    "its files name no episode".to_owned()
                } else {
                    format!("its files are {}", decide::span_words(aired))
                };
                FileList::Refused(refused(RefusalCause::WrongVideo, reason))
            }
            PackRead::Aired => FileList::Holds,
            PackRead::NoPart => FileList::Refused(refused(
                RefusalCause::WrongVideo,
                "its files name no part".to_owned(),
            )),
            PackRead::Other(read) => {
                let words = decide::span_words(read.iter().map(|(part, _)| decide::label(part)));
                let holds: Vec<Part> = (read.iter().map(|(part, _)| *part))
                    .filter(|part| {
                        job.part_ids.contains(&part.id)
                            || matches!(part.state, PartState::Missing | PartState::Searching)
                    })
                    .cloned()
                    .collect();
                if holds.is_empty() {
                    let reason = format!("its files are {words}, none of them wanted");
                    FileList::Refused(refused(RefusalCause::WrongVideo, reason))
                } else if holds.len() == job.part_ids.len()
                    && holds.iter().all(|part| job.part_ids.contains(&part.id))
                {
                    FileList::Holds
                } else {
                    let mut step = NewStepResult::new(
                        Stage::Fetch,
                        JobStep::FileList,
                        StepOutcome::Ok,
                        format!("its files are {words}"),
                    );
                    step.release_name = Some(release.name.clone());
                    FileList::HoldsOthers(holds, step)
                }
            }
            PackRead::Unsure(readings) => {
                let reason = format!("unsure: {}", decide::unsure_pack_words(&readings));
                FileList::Refused(refused(RefusalCause::Unsure, reason))
            }
        })
    }

    /// Keeps the Download's progress on its Parts while it runs, written when it changed.
    /// A Download that vanished or came out far smaller than its Release said gets
    /// the Release refused; so is one the `stuck_downloads` check gave up on.
    #[allow(
        clippy::too_many_arguments,
        reason = "the job's parts as `advance` holds them, the tick's poll and clock"
    )]
    async fn watch(
        &self,
        running: &JobRow,
        title: &Title,
        held: &[Part],
        release: &Release,
        id: &ClientDownloadId,
        polled: &Polled,
        now: i64,
        in_line: bool,
    ) -> Option<Transition> {
        let job = &running.job;
        // The client chosen now can hold the same torrent, of another program.
        let status = match self.of_this_client(running) {
            Ok(()) => self.download(id, polled).await,
            Err(lost) => Err(lost),
        };
        let status = match status {
            Ok(status) => status?,
            Err(Lost::Gone(_))
                if !self.client_switched(running) && self.still_unlisted(&job.id).await =>
            {
                tracing::debug!(job_id = %job.id, "the added download is not listed yet; waiting");
                return None;
            }
            Err(lost) => {
                return self
                    .lost(running, title, held, release, Stage::Fetch, lost)
                    .await;
            }
        };
        let running_now = live_progress::running(status.state);
        self.inner.fetching.send_if_modified(|fetching| {
            if running_now {
                // Another Job may share the Download.
                let parts = fetching.entry(id.clone()).or_default();
                let known = parts.len();
                let new = (job.part_ids.iter()).filter(|part| !parts.contains(part));
                let new: Vec<PartId> = new.cloned().collect();
                parts.extend(new);
                parts.len() != known
            } else {
                fetching.remove(id).is_some()
            }
        });
        let mut stuck = None;
        if running_now {
            let at = At::now(now);
            let limits = self.inner.downloads.get().stuck();
            let watch = self.observe(job, &status, &limits, at).await;
            stuck = stall::waiting(&watch, &limits, at);
            let why = polled.why_stuck.get(id).cloned();
            self.keep_progress(job, &status, &watch, stuck, why, at)
                .await;
        }
        let reason = match status.state {
            DownloadState::Completed => {
                let DownloadFiles { save_path, files } = match self.files(Stage::Fetch, id).await {
                    Ok(files) => files?,
                    Err(lost) => {
                        return self
                            .lost(running, title, held, release, Stage::Fetch, lost)
                            .await;
                    }
                };
                if let Some(refusing) = self.not_media(held, &files) {
                    return self.refuse(job, title, held, release, refusing).await;
                }
                match short_of(release, &files) {
                    Some(reason) => (RefusalCause::Short, reason),
                    None => {
                        // A magnet's list is first known here. A torrent file's reading at
                        // Fetch stands: read again, a season closed since could make it
                        // Unsure.
                        let listed = if running.listed.as_ref() == Some(id) {
                            FileList::Holds
                        } else {
                            let kept = as_listed(&save_path, &files);
                            self.keep_file_list(title, release, kept).await;
                            self.file_list(job, title, held, release, &files, now)
                                .await?
                        };
                        let (mut steps, parts) = match listed {
                            FileList::Holds => (Vec::new(), None),
                            FileList::HoldsOthers(parts, step) => (
                                vec![step],
                                Some(parts.iter().map(|part| part.id.clone()).collect()),
                            ),
                            FileList::Refused(refusing) => {
                                self.inner.watches.lock().await.remove(&job.id);
                                return self.refuse(job, title, held, release, *refusing).await;
                            }
                        };
                        self.inner.watches.lock().await.remove(&job.id);
                        steps.insert(
                            0,
                            NewStepResult::new(
                                Stage::Fetch,
                                JobStep::DownloadClient,
                                StepOutcome::Ok,
                                match files.len() {
                                    1 => "completed, 1 file".to_owned(),
                                    n => format!("completed, {n} files"),
                                },
                            ),
                        );
                        return Some(Transition {
                            steps,
                            parts,
                            ..ended(
                                Stage::Process,
                                JobState::Running,
                                PartState::Processing,
                                Vec::new(),
                            )
                        });
                    }
                }
            }
            // The client's own fault: the round's list raises its Warning, and the Job
            // waits for a person to start it again there.
            DownloadState::Error => return None,
            DownloadState::Queued | DownloadState::Downloading | DownloadState::Paused => {
                let must_finish = self.must_finish(release, &status.figures);
                if must_finish.is_none()
                    && let Some(let_go) =
                        (self.running_list(running, title, held, release, &status)).await
                {
                    return Some(let_go);
                }
                if must_finish.is_none()
                    && let Some(stuck) = stuck.filter(|stuck| stuck.up)
                    && self.inner.given_up.lock().await.contains_key(id)
                {
                    self.inner.stuck.lock().await.remove(id);
                    let refused = stuck_refusal(&stuck);
                    return self
                        .refuse_all(job, title, held, release, Stage::Fetch, refused)
                        .await;
                }
                if job.picked {
                    return None;
                }
                let Some(out) = self.ruled_out(running, title, held, release).await else {
                    return self
                        .bettered(running, title, held, release, must_finish, in_line)
                        .await;
                };
                if let Some(at) = must_finish {
                    return self.finish_first(job, held, at, None, &out).await;
                }
                return self
                    .replace_ruled_out(running, title, held, release, &out, now)
                    .await;
            }
        };
        self.refuse_all(job, title, held, release, Stage::Fetch, reason)
            .await
    }

    /// The Refusal of a Download whose `files` hold a program, or cannot be a release's.
    fn not_media(&self, held: &[Part], files: &[DownloadFile]) -> Option<Refusing> {
        let refused =
            (self.inner.security.get()).refused_program(files, self.allow_unchecked_files());
        if let Some(program) = refused {
            return Some(refusing_program(Stage::Fetch, held, &program, Vec::new()));
        }
        let media = bowerbird_library::may_hold_media(files.iter().map(|file| file.path.as_path()));
        let cause = RefusalCause::NotMedia;
        let refused = (cause, cause.as_str().to_owned());
        (!media).then(|| refusing(Stage::Fetch, held, refused, Vec::new()))
    }

    /// [`Engine::not_media`], or the Refusal of one not yet downloaded that is far larger than
    /// listed. A person who picked it chose it over its size, so then only the room for it counts.
    fn not_as_listed(
        &self,
        job: &Job,
        held: &[Part],
        release: &Release,
        files: &[DownloadFile],
    ) -> Option<Refusing> {
        if let Some(refusing) = self.not_media(held, files) {
            return Some(refusing);
        }
        let (listed, bytes) = (release.bytes, same_file::total(files));
        let reason = (self.inner.security.get()).larger_than_listed(listed, bytes);
        let refused = (
            RefusalCause::LargerThanListed,
            reason.filter(|_| !job.picked)?,
        );
        Some(refusing(Stage::Fetch, held, refused, Vec::new()))
    }

    /// The Job waiting at Fetch, when its Media path has no room for `release` of this size: all
    /// its bytes, and those downloaded.
    async fn waits_for_room(
        &self,
        job: &Job,
        title: &Title,
        release: &Release,
        size: (Option<u64>, u64),
    ) -> Option<Transition> {
        let claims = Arc::new(self.claims(Some(&job.id)).await);
        let Room::Short(short) = self.room_for(title, size, claims).await else {
            return None;
        };
        self.media_path_full(&short.media_path_id, short.needs, true)
            .await;
        let reason = short.reason();
        let mut step =
            NewStepResult::new(Stage::Fetch, JobStep::Room, StepOutcome::Ok, reason.clone());
        step.release_name = Some(release.name.clone());
        Some(Transition {
            no_room: Some(reason),
            ..ended(
                Stage::Fetch,
                JobState::Running,
                PartState::Searching,
                vec![step],
            )
        })
    }

    /// What the files of a running Download make of it, when its torrent file was not read before
    /// it was added: refused by [`Engine::not_as_listed`], or let go of until there is room. Asks
    /// the client each round until it knows the files.
    async fn running_list(
        &self,
        running: &JobRow,
        title: &Title,
        held: &[Part],
        release: &Release,
        status: &ClientDownload,
    ) -> Option<Transition> {
        let (job, id) = (&running.job, &status.client_download_id);
        let job_id = &job.id;
        if running.listed.as_ref() == Some(id)
            || self.inner.lists_read.lock().await.get(job_id) == Some(id)
        {
            return None;
        }
        // A client that does not answer is asked again next round.
        let DownloadFiles { save_path, files } = self.files(Stage::Fetch, id).await.ok()??;
        if files.is_empty() {
            return None;
        }
        if let Some(refusing) = self.not_as_listed(job, held, release, &files) {
            let refusing = Refusing {
                remove_now: true,
                ..refusing
            };
            return self.refuse(job, title, held, release, refusing).await;
        }
        // Once for each torrent: with its list kept, Fetch looks for room for all of it. Asked
        // again after a restart, space the client set aside for it would read as taken.
        let mut waits = None;
        if self.kept_file_list(title, release).await?.is_none() {
            let bytes = same_file::total(&files);
            if release.bytes.is_none_or(|listed| bytes > listed) {
                let size = (Some(bytes), status.figures.bytes_done.unwrap_or(0));
                waits = self.waits_for_room(job, title, release, size).await;
            }
            if let Some(waits) = &mut waits {
                // With the client away, looked at again next round.
                let let_go = self.let_go_refused(job, release, false, Stage::Fetch).await;
                waits.steps.splice(0..0, let_go.ok()?.step);
                waits.let_go = true;
                self.inner.stuck.lock().await.remove(id);
            }
            let kept = as_listed(&save_path, &files);
            self.keep_file_list(title, release, kept).await;
        }
        if waits.is_none() {
            let mut read = self.inner.lists_read.lock().await;
            read.insert(job_id.clone(), id.clone());
        }
        waits
    }

    /// The share its Tracker makes the Download of `release` finish from, once past it.
    fn must_finish(&self, release: &Release, figures: &DownloadFigures) -> Option<Percent> {
        let must_finish = (self.inner.plugins.hit_and_run_threshold)(&release.indexer_id)?;
        figures.is_past(must_finish.at).then_some(must_finish.at)
    }

    /// Replaces the running Download with a Release offered since it was chosen that its
    /// Title's Profile counts as better and that holds every Part it does. One that must finish
    /// keeps running ([`Engine::finish_first`]).
    async fn bettered(
        &self,
        running: &JobRow,
        title: &Title,
        held: &[Part],
        release: &Release,
        must_finish: Option<Percent>,
        in_line: bool,
    ) -> Option<Transition> {
        let new = &running.newly_offered;
        if new.is_empty() {
            return None;
        }
        let job = &running.job;
        let others: Vec<Release> = (running.alternatives.iter())
            .filter(|known| new.contains(&known.id))
            .cloned()
            .collect();
        let title_id = title.id.clone();
        let parts = self.inner.store.call(move |c| want::parts(c, &title_id));
        let judged = match parts.await {
            Ok(parts) => {
                let from = JudgedFrom {
                    profile: self.saved_profile(title),
                    files: Vec::new(),
                };
                self.judge_choice(running, title, &parts, (release, &others), from, in_line)
                    .await?
            }
            Err(error) => Err(error.to_string()),
        };
        // Before the Download is let go: another Job may have chosen for an episode of the better
        // one since. Judged again next round, without it.
        if let Ok(ChoiceJudged {
            better: Some((best, ..)),
            ..
        }) = &judged
        {
            let (job, claims) = (job.clone(), best.held.clone());
            let moved = (self.inner.store).call(move |c| job::claim_moved(c, &job, Some(&claims)));
            match moved.await {
                Ok(false) => {}
                Ok(true) => return None,
                Err(error) => {
                    tracing::warn!(job_id = %running.job.id, %error, "reading who holds a pack's episodes");
                    return None;
                }
            }
        }
        // One Decide could not judge is judged again once the Download is placed.
        let (job_id, seen) = (job.id.clone(), new.clone());
        let written = (self.inner.store).call(move |c| job::judged_offers(c, &job_id, &seen));
        if let Err(error) = written.await {
            tracing::warn!(job_id = %job.id, %error, "keeping what a download was judged against");
            return None;
        }
        let judged = match judged {
            Ok(judged) => judged,
            Err(error) => {
                tracing::warn!(job_id = %job.id, %error, "judging a download against new releases");
                return None;
            }
        };
        // With the choice no longer taken, anything would hold all it holds.
        if judged.chosen.outcome != StepOutcome::Accepted {
            // Only a Download already found ruled out ([`Engine::replace_ruled_out`]).
            if must_finish.is_some() || !self.found_ruled_out(job, release).await {
                return None;
            }
            let out = format!("{PROFILE_CHANGED}: {}", judged.chosen.reason);
            let known = running.alternatives.clone();
            return match self
                .replace_by(job, title, held, release, &out, known)
                .await
            {
                Ok(replaced) => replaced.ok(),
                Err(error) => {
                    tracing::warn!(job_id = %job.id, %error, "judging alternatives");
                    None
                }
            };
        }
        let (best, judged_step, reason) = judged.better?;
        if let Some(at) = must_finish {
            return self
                .finish_first(job, held, at, Some(&best.release), &reason)
                .await;
        }
        let taken = best.release.id.clone();
        let replacement = Replacement {
            best,
            accepted: Vec::new(),
        };
        let mut transition = self
            .replaced(
                job,
                title,
                held,
                release,
                (RefusalCause::Bettered, reason),
                replacement,
            )
            .await;
        transition.steps.insert(0, judged_step);
        transition.alternatives = Alternatives::Drop(vec![taken]);
        Some(transition)
    }

    /// Keeps a Download past the share its Tracker makes it finish from, though `better`
    /// would replace it, and flags its Title: the `search_again` Schedule searches
    /// once it is done. Said once per Download.
    async fn finish_first(
        &self,
        job: &Job,
        held: &[Part],
        at: Percent,
        better: Option<&Release>,
        why: &str,
    ) -> Option<Transition> {
        let (title_id, parts) = (job.title_id.clone(), unskipped(held.iter()));
        let flag = TitleFlag::SearchAgain;
        let flagged = (self.inner.store).call(move |c| want::set_flag(c, &title_id, flag, &parts));
        match flagged.await {
            Ok(true) => {}
            Ok(false) => return None,
            Err(error) => {
                tracing::warn!(job_id = %job.id, %error, "flagging a title search_again");
                return None;
            }
        }
        let mut step = NewStepResult::new(
            Stage::Fetch,
            JobStep::FinishFirst,
            StepOutcome::Ok,
            format!("past {at}, so it finishes: {why}"),
        );
        step.release_name = better.map(|better| better.name.clone());
        Some(ended(
            Stage::Fetch,
            JobState::Running,
            PartState::Downloading,
            vec![step],
        ))
    }

    /// Writes the progress to the Download's Parts when it changed, and keeps its stuck
    /// state for the Live read. `why` is this poll's [`DownloadClient::why_stuck`], if asked
    /// and answered; else the kept reason stands.
    async fn keep_progress(
        &self,
        job: &Job,
        status: &ClientDownload,
        watch: &Watch,
        stuck: Option<StuckFor>,
        why: Option<Option<String>>,
        at: At,
    ) {
        let id = &status.client_download_id;
        let mut progress =
            DownloadProgress::new(job.part_ids.clone(), status, date::timestamp(at.wall));
        progress.slow = stall::slow(watch, status);
        {
            let mut shown = self.inner.stuck.lock().await;
            progress.stuck = stuck.filter(StuckFor::shown).map(|stuck| {
                let kept = shown.get(id).and_then(|kept| kept.reason.clone());
                stuck.served(why.unwrap_or(kept))
            });
            match &progress.stuck {
                Some(stuck) => {
                    shown.insert(id.clone(), stuck.clone());
                }
                None => {
                    shown.remove(id);
                }
            }
        }
        let (download, job_id) = (progress.clone(), job.id.clone());
        let written = self
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                let kept = want::set_download(&transaction, &progress)?;
                let logged = if kept.now_stuck {
                    automated::download(&transaction, Trigger::TitleDownloadStalled, &job_id)?
                } else {
                    Vec::new()
                };
                transaction.commit()?;
                Ok((kept.changed, logged))
            })
            .await;
        match written {
            Ok((changed, logged)) => {
                for event in logged {
                    self.inner.bus.publish(event);
                }
                if changed {
                    self.inner.bus.nudge(Nudge::Download {
                        download: Box::new(download),
                    });
                }
            }
            Err(error) => {
                tracing::warn!(job_id = %job.id, %error, "keeping download progress");
            }
        }
    }

    /// What this poll saw of the Download, remembered. The first poll after a restart picks up
    /// the stored progress, so its time keeps counting.
    async fn observe(
        &self,
        job: &Job,
        status: &ClientDownload,
        limits: &stall::Limits,
        at: At,
    ) -> Watch {
        let last = self.inner.watches.lock().await.get(&job.id).copied();
        let last = match last {
            Some(last) => Some(last),
            None => {
                let parts = job.part_ids.clone();
                let stored = self
                    .inner
                    .store
                    .call(move |c| want::download_of(c, &parts))
                    .await;
                (stored.ok().flatten())
                    .filter(|stored| stored.client_download_id == status.client_download_id)
                    .and_then(|stored| stall::resumed(&stored, stall::done(status), at))
            }
        };
        let watch = stall::observe(last, status, limits, at);
        self.inner
            .watches
            .lock()
            .await
            .insert(job.id.clone(), watch);
        watch
    }

    /// What the `stuck_downloads` Schedule runs: finds each Download stuck past its limit, for
    /// the worker to give up on at its next look. One its Tracker makes finish is kept, though
    /// another Title's Job waiting on it moves on. Answers how many it gives up on; `None`
    /// while the client does not answer, as nothing is known of a Download then.
    pub async fn give_up_stuck(&self) -> Result<Option<usize>, StoreError> {
        let running = self.inner.store.call(|c| job::running(c)).await?;
        let fetching: Vec<(JobId, ClientDownloadId, Release)> = (running.into_iter())
            .filter(|row| row.job.stage == Stage::Fetch)
            .filter_map(|row| Some((row.job.id, row.job.client_download_id?, row.release?)))
            .collect();
        let ids: Vec<ClientDownloadId> = fetching.iter().map(|(_, id, _)| id.clone()).collect();
        let Some(client) = (self.inner.plugins.download_client)() else {
            return Ok(None);
        };
        let listed = match client.downloads(&ids).await {
            Ok(listed) => by_id(listed),
            Err(error) => {
                tracing::debug!(%error, "looking for stuck downloads");
                return Ok(None);
            }
        };
        let (limits, now) = (self.inner.downloads.get().stuck(), At::now(self.now()));
        let mut given_up = HashMap::new();
        let mut canceled = 0;
        {
            let watches = self.inner.watches.lock().await;
            for (job_id, id, release) in fetching {
                let (Some(watch), Some(status)) = (watches.get(&job_id), listed.get(&id)) else {
                    continue;
                };
                let stuck = stall::waiting(watch, &limits, now).filter(|stuck| stuck.up);
                let Some(stuck) = stuck.filter(|_| status.state == DownloadState::Downloading)
                else {
                    continue;
                };
                canceled += usize::from(self.must_finish(&release, &status.figures).is_none());
                given_up.insert(id, stuck_refusal(&stuck));
            }
        }
        *self.inner.given_up.lock().await = given_up;
        self.inner.wake.notify_one();
        Ok(Some(canceled))
    }

    /// Replaces a Download the Profile rules out (`out` says why) with another Release that
    /// fits it: one of the Job's `alternatives`, else from a search. With nothing found it
    /// goes on, and its Title is flagged like one with a Download that must finish.
    async fn replace_ruled_out(
        &self,
        running: &JobRow,
        title: &Title,
        held: &[Part],
        release: &Release,
        out: &str,
        now: i64,
    ) -> Option<Transition> {
        let job = &running.job;
        let known = &running.alternatives;
        if !known.is_empty() {
            match self
                .replace_by(job, title, held, release, out, known.clone())
                .await
            {
                Ok(Ok(transition)) => return Some(transition),
                Ok(Err(_)) => {}
                Err(error) => {
                    tracing::warn!(job_id = %job.id, %error, "judging alternatives");
                    return None;
                }
            }
        }
        let title_id = title.id.clone();
        let parts = self.inner.store.call(move |c| want::parts(c, &title_id));
        let parts = match parts.await {
            Ok(parts) => parts,
            Err(error) => {
                tracing::warn!(job_id = %job.id, %error, "reading parts to replace a download");
                return None;
            }
        };
        let mut steps = Vec::new();
        let Gathered {
            found,
            answered,
            held: held_back,
            ..
        } = self
            .gather(
                title,
                held,
                (&parts, None),
                (&[], None),
                &mut steps,
                now,
                Asker::Job,
            )
            .await;
        // Asked still, so the poll after their limits end searches.
        if answered.is_empty() && !held_back.is_empty() {
            return None;
        }
        let mut releases: Vec<Release> = found.into_iter().filter_map(Result::ok).collect();
        for known in known {
            if !releases.iter().any(|found| found.id == known.id) {
                releases.push(known.clone());
            }
        }
        let accepted = match self
            .replace_by(job, title, held, release, out, releases)
            .await
        {
            Ok(Ok(mut transition)) => {
                steps.append(&mut transition.steps);
                transition.steps = steps;
                return Some(transition);
            }
            Ok(Err(accepted)) => accepted,
            Err(error) => {
                tracing::warn!(job_id = %job.id, %error, "judging a ruled-out download's search");
                return None;
            }
        };
        let wanted = unskipped(held.iter());
        let (job_id, release_id) = (job.id.clone(), release.id.clone());
        let (title_id, flagged) = (title.id.clone(), wanted.clone());
        let written = (self.inner.store).call(move |c| {
            let transaction = c.transaction()?;
            want::set_flag(&transaction, &title_id, TitleFlag::SearchAgain, &flagged)?;
            job::profile_checked(&transaction, &job_id, &release_id)?;
            transaction.commit()?;
            Ok(())
        });
        if let Err(error) = written.await {
            tracing::warn!(job_id = %job.id, %error, "flagging a title search_again");
        }
        let holding = (wanted.iter())
            .filter(|part| accepted.iter().any(|one| one.held.contains(part)))
            .count();
        let nothing = if holding == 0 {
            "nothing else fits".to_owned()
        } else {
            format!("others hold {holding} of {}", wanted.len())
        };
        let mut kept = NewStepResult::new(
            Stage::Fetch,
            JobStep::Replace,
            StepOutcome::Failed,
            format!("{out}: {nothing}"),
        );
        kept.release_name = Some(release.name.clone());
        steps.push(kept);
        Some(Transition {
            alternatives: Alternatives::Set(alternatives(&accepted, None)),
            ..ended(
                Stage::Fetch,
                JobState::Running,
                PartState::Downloading,
                steps,
            )
        })
    }

    /// The ruled-out Download replaced by the best of `releases`, when those accepted together
    /// hold every Part it is for; else those accepted.
    async fn replace_by(
        &self,
        job: &Job,
        title: &Title,
        held: &[Part],
        release: &Release,
        out: &str,
        releases: Vec<Release>,
    ) -> Result<Result<Transition, Vec<Judged>>, String> {
        let title_id = title.id.clone();
        let parts = (self.inner.store)
            .call(move |c| want::parts(c, &title_id))
            .await
            .map_err(|error| error.to_string())?;
        let wanted = unskipped(held.iter());
        let judged = self
            .judge_alternatives(title, &parts, &wanted, release, releases)
            .await?;
        let replacement = match judged.replacement() {
            Ok(replacement) => replacement,
            Err(judged) => return Ok(Err(judged.accepted)),
        };
        let why = (RefusalCause::RuledOut, out.to_owned());
        Ok(Ok(self
            .replaced(job, title, held, release, why, replacement)
            .await))
    }

    /// [`job::found_ruled_out`]; false when that cannot be read.
    async fn found_ruled_out(&self, job: &Job, release: &Release) -> bool {
        let (job_id, name) = (job.id.clone(), release.name.clone());
        let found = (self.inner.store).call(move |c| job::found_ruled_out(c, &job_id, &name));
        found.await.unwrap_or_else(|error| {
            tracing::warn!(job_id = %job.id, %error, "reading whether a download is ruled out");
            false
        })
    }

    /// Why the Title's Profile rules out the running Download's Release, once a change of it
    /// asked ([`ProfileCheck`]): judged at the first poll after, which searches at once for
    /// another.
    async fn ruled_out(
        &self,
        running: &JobRow,
        title: &Title,
        held: &[Part],
        release: &Release,
    ) -> Option<String> {
        let job = &running.job;
        running.profile_check?;
        let wanted = unskipped(held.iter());
        if wanted.is_empty() {
            return None;
        }
        let title_id = title.id.clone();
        let parts = self.inner.store.call(move |c| want::parts(c, &title_id));
        let judged = match parts.await {
            Ok(parts) => {
                let one = vec![release.clone()];
                self.judge_kept(title, &parts, &wanted, None, one).await
            }
            Err(error) => Err(error.to_string()),
        };
        let out = match judged {
            Ok((judged, ..)) => (judged.into_iter())
                .find(|one| one.outcome != StepOutcome::Accepted)
                .map(|one| format!("{PROFILE_CHANGED}: {}", one.reason)),
            Err(error) => {
                tracing::warn!(job_id = %job.id, %error, "judging a download under its profile");
                return None;
            }
        };
        if out.is_none() {
            let (job_id, release_id) = (job.id.clone(), release.id.clone());
            let write =
                (self.inner.store).call(move |c| job::profile_checked(c, &job_id, &release_id));
            if let Err(error) = write.await {
                tracing::warn!(job_id = %job.id, %error, "keeping what a profile says of a download");
            }
        }
        out
    }

    /// The running Downloads under the Profiles are judged again and, where these rule them
    /// out, replaced: what a save of their Levels asks for when it may search.
    pub(crate) async fn recheck_downloads(
        &self,
        profile_ids: BTreeSet<ProfileId>,
    ) -> Result<(), StoreError> {
        (self.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                let mut ids = Vec::new();
                for profile_id in &profile_ids {
                    let under = downloading_under(&transaction, profile_id)?;
                    ids.extend(under.into_iter().map(|one| one.row.job.id));
                }
                job::ask_profile_check(&transaction, &ids)?;
                transaction.commit()?;
                Ok(())
            })
            .await
    }

    /// Whether saving `edited` as Profile `profile_id` changes how it judges a file: its Levels
    /// or its tolerance. A new Profile does not: it has no Titles yet.
    pub fn judges_anew(&self, profile_id: &ProfileId, edited: &Profile) -> bool {
        (self.inner.plugins.profiles.get(profile_id))
            .is_ok_and(|saved| saved.levels != edited.levels || saved.tolerance != edited.tolerance)
    }

    /// How many running Downloads saving `edited` as Profile `profile_id` rules out that it does
    /// not rule out now, as [`Engine::ruled_out`] judges them; nothing is written. An edit that
    /// keeps its Levels rules out none.
    pub async fn ruled_out_by_edit(
        &self,
        profile_id: &ProfileId,
        edited: &Profile,
    ) -> Result<u32, OperationError> {
        let profiles = &self.inner.plugins.profiles;
        // A new Profile has no Titles yet.
        let Ok(saved) = profiles.get(profile_id) else {
            return Ok(0);
        };
        if saved.levels == edited.levels {
            return Ok(0);
        }
        // An invalid edit is refused at its own field by the item's check.
        let Ok(compiled) = profiles.compile(profile_id, edited) else {
            return Ok(0);
        };
        let id = profile_id.clone();
        let running = (self.inner.store)
            .call(move |c| downloading_under(c, &id))
            .await?;
        let mut out = 0u32;
        for one in &running {
            if self.rules_out(compiled.clone(), one).await? {
                out = out.saturating_add(1);
            }
        }
        Ok(out)
    }

    /// Whether `profile` rules out the running Download, as [`Engine::ruled_out`] judges it.
    pub(crate) async fn rules_out(
        &self,
        profile: CompiledProfile,
        running: &DownloadingUnder,
    ) -> Result<bool, OperationError> {
        let DownloadingUnder {
            row,
            release,
            title,
            parts,
        } = running;
        let part_ids = &row.job.part_ids;
        let wanted = unskipped(parts.iter().filter(|part| part_ids.contains(&part.id)));
        if wanted.is_empty() {
            return Ok(false);
        }
        let used = decide::used(self.inner.plugins.indexers.as_ref(), title);
        let releases = vec![release.clone()];
        let (judged, ..) = self
            .judge_under((profile, used), title, parts, &wanted, None, releases)
            .await
            .map_err(|error| OperationError::new(ErrorKind::Internal, error))?;
        Ok((judged.iter()).any(|one| one.outcome != StepOutcome::Accepted))
    }

    /// Decide over `releases` for `wanted`, the `ruled_out` one refused among them.
    async fn judge_alternatives(
        &self,
        title: &Title,
        parts: &[Part],
        wanted: &[PartId],
        ruled_out: &Release,
        releases: Vec<Release>,
    ) -> Result<JudgedAlternatives, String> {
        let (judged, _, _) = self
            .judge_kept(title, parts, wanted, Some(ruled_out), releases)
            .await?;
        let accepted = decide::best_first(judged);
        let covers = wanted
            .iter()
            .all(|part| accepted.iter().any(|judged| judged.held.contains(part)));
        Ok(JudgedAlternatives { accepted, covers })
    }

    /// Decide over a Job's kept `releases` for `job_parts` outside a Decide round,
    /// `ruled_out` refused among them.
    pub(crate) async fn judge_kept(
        &self,
        title: &Title,
        parts: &[Part],
        job_parts: &[PartId],
        ruled_out: Option<&Release>,
        releases: Vec<Release>,
    ) -> Result<(Vec<Judged>, CompiledProfile, TrackerOrder), String> {
        let profile_id = title
            .profile_id
            .as_ref()
            .ok_or("the title has no profile")?;
        let profile = (self.inner.plugins.profiles)
            .compiled(profile_id)
            .map_err(|error| error.message)?;
        let used = decide::used(self.inner.plugins.indexers.as_ref(), title);
        self.judge_under(
            (profile, used),
            title,
            parts,
            job_parts,
            ruled_out,
            releases,
        )
        .await
    }

    /// [`Engine::judge_kept`] under `profile`, which need not be saved, of the Trackers in `used`.
    async fn judge_under(
        &self,
        (profile, used): (CompiledProfile, HashSet<IndexerId>),
        title: &Title,
        parts: &[Part],
        job_parts: &[PartId],
        ruled_out: Option<&Release>,
        releases: Vec<Release>,
    ) -> Result<(Vec<Judged>, CompiledProfile, TrackerOrder), String> {
        let read = parts.to_vec();
        let mut inputs = self
            .inner
            .store
            .call(move |c| decide_inputs(c, &read))
            .await
            .map_err(|error| error.to_string())?;
        if let Some(ruled_out) = ruled_out {
            for part_id in job_parts {
                (inputs.refused.entry(part_id.clone()).or_default()).push(Refused {
                    release_name: ruled_out.name.clone(),
                    reason: "ruled out".into(),
                    cause: RefusalCause::RuledOut,
                    blocked: false,
                    unsure: false,
                    link_of: None,
                });
            }
        }
        let order = decide::tracker_order(self.inner.plugins.indexers.as_ref(), title);
        let languages = self.languages(title);
        let allow_unchecked_files = self.allow_unchecked_files();
        let names = self.name_checks();
        let (title, parts, job_parts) = (title.clone(), parts.to_vec(), job_parts.to_vec());
        // Decide parses and judges every Release: CPU work.
        tokio::task::spawn_blocking(move || {
            let wanted = Wanted {
                title: &title,
                languages: &languages,
                allow_unchecked_files,
                names,
                job_parts: &job_parts,
                pack_for: None,
                parts: &parts,
                orders: &Orders::new(&inputs.orders, &parts),
                on_disk: &inputs.on_disk,
                incomplete: &inputs.incomplete,
                sharing: &inputs.sharing,
                refused: &inputs.refused,
                running: &inputs.running,
                holders: &inputs.holders,
                uncounted: &inputs.uncounted,
                left_out: &inputs.left_out,
                same_named: &inputs.same_named,
                file_lists: &inputs.file_lists,
                in_client: &inputs.in_client,
            };
            let parser = bowerbird_profiles::parser::for_kind(title.kind);
            let (judged, _) = decide::decide(parser, &profile, &wanted, &order, &used, releases);
            (judged, profile, order)
        })
        .await
        .map_err(|error| error.to_string())
    }

    /// Removes the Download giving way, `why` says to what, and takes the best in its place.
    /// Nothing is refused: a better Release or the Profile keeps it from being chosen again. Parts
    /// a ruled-out one held and the best does not get Jobs of their own, each judging the rest
    /// accepted first.
    async fn replaced(
        &self,
        job: &Job,
        title: &Title,
        held: &[Part],
        release: &Release,
        (cause, reason): (RefusalCause, String),
        replacement: Replacement,
    ) -> Transition {
        let Replacement { best, accepted } = replacement;
        let wanted: Vec<PartId> = held
            .iter()
            .filter(|part| part.state != PartState::Skipped)
            .map(|part| part.id.clone())
            .collect();
        if let Some(id) = &job.client_download_id {
            self.inner.stuck.lock().await.remove(id);
        }
        let complete = seeding::complete_when_refused(cause);
        let removed = (self
            .let_go_refused(job, release, complete, Stage::Fetch)
            .await)
            .unwrap_or_else(|error| left_in_client(Stage::Fetch, job, release, &error));
        let mut steps: Vec<NewStepResult> = removed.step.into_iter().collect();
        let with = format!("with {}: {reason}", best.release.name);
        let mut replace = NewStepResult::new(Stage::Fetch, JobStep::Replace, StepOutcome::Ok, with);
        replace.release_name = Some(best.release.name.clone());
        steps.push(replace);
        let let_go: Vec<Vec<PartId>> = wanted
            .iter()
            .filter(|part| !best.held.contains(part))
            .map(|part| vec![part.clone()])
            .collect();
        let starts = (cause == RefusalCause::RuledOut && !let_go.is_empty()).then(|| Starts {
            groups: let_go,
            offered: (accepted.iter())
                .map(|judged| judged.release.clone())
                .collect(),
        });
        let event = Event::TitleDownloadReplaced {
            job_id: job.id.clone(),
            title: title.clone(),
            want_id: job.want_id.clone(),
            parts: held
                .iter()
                .filter(|part| wanted.contains(&part.id))
                .cloned()
                .collect(),
            release_id: release.id.clone(),
            release_name: release.name.clone(),
            reason,
            cause,
            replacement: best.release.name.clone(),
        };
        Transition {
            release: Some(best.release.clone()),
            parts: Some(best.held.clone()),
            events: vec![event],
            let_go: true,
            alternatives: Alternatives::Set(alternatives(&accepted, Some(&best.release))),
            starts,
            seed_out: removed.seed_out,
            ..ended(Stage::Fetch, JobState::Running, PartState::Searching, steps)
        }
    }

    /// Whether the Job's Download, missing from the client, is still within its first-listing
    /// grace; remembers when it was first missed.
    async fn still_unlisted(&self, job: &JobId) -> bool {
        let mut watches = self.inner.watches.lock().await;
        let Some(waiting) = stall::unlisted(watches.get(job).copied(), TokioInstant::now()) else {
            return false;
        };
        watches.insert(job.clone(), waiting);
        true
    }

    /// Refuses the Release for every Part the Job holds that is still wanted.
    async fn refuse_all(
        &self,
        job: &Job,
        title: &Title,
        held: &[Part],
        release: &Release,
        stage: Stage,
        refused: (RefusalCause, String),
    ) -> Option<Transition> {
        let refusing = refusing(stage, held, refused, Vec::new());
        self.refuse(job, title, held, release, refusing).await
    }

    /// Records the Refusal, removes the Download when nothing was placed from it, and
    /// sends the Job back to Search at once for the Parts still wanted, however many
    /// Releases were refused before. With `placed` the Job ends: what it placed stays, and
    /// the Feeds bring the rest.
    async fn refuse(
        &self,
        job: &Job,
        title: &Title,
        held: &[Part],
        release: &Release,
        refusing: Refusing,
    ) -> Option<Transition> {
        let Refusing {
            stage,
            parts,
            reason,
            cause,
            mut steps,
            placed,
            incomplete,
            compared,
            remove_now,
            link,
        } = refusing;
        let warning = incomplete.map(|(file, why)| {
            let found = why.words();
            let subject = Subject::Title(title.id.clone());
            let message = format!(
                "{}: {file} refused · {found} · {}",
                title.name, release.name
            );
            NewWarning {
                want_id: job.want_id.clone(),
                part_ids: parts.clone(),
                // The release's own name for it, which nothing finds the file by.
                paths: vec![clean_name(&file)],
                reason: Some(found),
                cause: Some(why.cause()),
                release_id: Some(release.id.clone()),
                release_name: Some(release.name.clone()),
                ..NewWarning::new(WarningKind::FileIncomplete, subject, message)
            }
        });
        let mut seed_out = None;
        if placed.is_none() {
            let complete = !remove_now && seeding::complete_when_refused(cause);
            let let_go = match self.let_go_refused(job, release, complete, stage).await {
                Ok(let_go) => let_go,
                Err(error) => left_in_client(stage, job, release, &error),
            };
            steps.extend(let_go.step);
            seed_out = let_go.seed_out;
        }
        let mut step =
            NewStepResult::new(stage, JobStep::Refuse, StepOutcome::Failed, reason.clone());
        step.release_name = Some(release.name.clone());
        step.detail = compared.as_ref().map(|compared| {
            Box::new(StepDetail::FileCompared {
                compared: (**compared).clone(),
            })
        });
        steps.push(step);
        let events = vec![Event::TitleRefused {
            by: None,
            job_id: job.id.clone(),
            title: title.clone(),
            want_id: job.want_id.clone(),
            parts: held
                .iter()
                .filter(|part| parts.contains(&part.id))
                .cloned()
                .collect(),
            release_id: release.id.clone(),
            release_name: release.name.clone(),
            reason: reason.clone(),
            cause,
        }];
        let refused = Some(NewRefusal {
            parts: parts.clone(),
            release_id: release.id.clone(),
            release_name: release.name.clone(),
            client_download_id: job.client_download_id.clone(),
            reason,
            cause,
            // Nothing is wrong with a stuck one's file: a person may still pick it.
            blocked_by: matches!(cause, RefusalCause::NotStarted | RefusalCause::Stalled)
                .then(|| OWN.to_owned()),
            unsure: cause == RefusalCause::Unsure,
            compared: compared.map(|compared| *compared),
            link_of: link.then(|| release.indexer_id.clone()),
        });
        if let Some(mut placed) = placed {
            placed.steps.extend(steps);
            placed.events.extend(events);
            return Some(Transition {
                refused,
                warning,
                ..placed
            });
        }
        // The next Release is chosen by the Profile, not picked: a Job of its own takes it.
        if parts.is_empty() || job.picked {
            return Some(Transition {
                events,
                refused,
                seed_out,
                warning,
                ..ended(stage, JobState::Failed, PartState::Missing, steps)
            });
        }
        Some(Transition {
            events,
            parts: Some(parts),
            refused,
            seed_out,
            warning,
            alternatives: Alternatives::Set(Vec::new()),
            ..ended(
                Stage::Search,
                JobState::Running,
                PartState::Searching,
                steps,
            )
        })
    }

    /// Lets go of the Job's refused Download, nothing placed from it (`let_go`). `Err` while
    /// the client is unreachable.
    async fn let_go_refused(
        &self,
        job: &Job,
        release: &Release,
        complete: bool,
        stage: Stage,
    ) -> Result<LetGo, OperationError> {
        self.inner.watches.lock().await.remove(&job.id);
        let Some(id) = &job.client_download_id else {
            return Ok(LetGo {
                step: None,
                seed_out: None,
            });
        };
        self.let_go(&job.id, id, Some(release), complete, stage)
            .await
    }

    /// Ends the Job `canceled` and lets go of its Download (`let_go`). Safe: placing ends a
    /// Job, so a running one has placed nothing, and Fetch refuses a Download outside
    /// Bowerbird's category. `None` while the client is unreachable.
    async fn cancel(
        &self,
        job: &Job,
        release: Option<&Release>,
        polled: &Polled,
        reason: &str,
    ) -> Option<Transition> {
        let mut steps = Vec::new();
        let mut seed_out = None;
        if let Some(id) = &job.client_download_id {
            // Past Fetch it completed; in Fetch it may have since the last tick.
            let complete = match job.stage {
                Stage::Fetch => match self.download(id, polled).await {
                    Ok(None) => return None,
                    Ok(Some(download)) => download.state == DownloadState::Completed,
                    Err(_) => false,
                },
                Stage::Process | Stage::Place => true,
                Stage::Search | Stage::Decide => false,
            };
            match self.let_go(&job.id, id, release, complete, job.stage).await {
                Ok(let_go) => {
                    steps.extend(let_go.step);
                    seed_out = let_go.seed_out;
                }
                Err(error) => {
                    tracing::warn!(%error, "download client unavailable; retrying");
                    return None;
                }
            }
        }
        steps.push(NewStepResult::new(
            job.stage,
            JobStep::Cancel,
            StepOutcome::Failed,
            reason,
        ));
        Some(Transition {
            seed_out,
            ..ended(job.stage, JobState::Canceled, PartState::Missing, steps)
        })
    }

    /// Another Title whose Job runs with the Download or placed from it, placed first: its
    /// name and year. A torrent client answers an add of a torrent it holds,
    /// or held, with that Download's id, so one wrongly named Release would be placed as two
    /// Titles.
    async fn held_for_another(
        &self,
        id: &ClientDownloadId,
        title_id: &TitleId,
    ) -> Result<Option<(String, OtherTitleHolds)>, StoreError> {
        let (id, title_id) = (id.clone(), title_id.clone());
        let other = self
            .inner
            .store
            .call(move |c| {
                job::download_holders(c, &id)?
                    .into_iter()
                    .filter(|holder| holder.title_id != title_id)
                    .filter_map(|holder| Some((holder.placed_as()?, holder)))
                    .min_by_key(|(holds, _)| *holds)
                    .map(|(holds, holder)| Ok((want::title(c, &holder.title_id)?, holds)))
                    .transpose()
            })
            .await?;
        Ok(other.map(|(other, holds)| {
            let name = bowerbird_core::title::name_and_year(&other.name, other.year);
            (name, holds)
        }))
    }

    /// One Download is placed as one Title; the fresh copy the add made is let go.
    async fn refuse_placed_as(
        &self,
        job: &Job,
        title: &Title,
        held: &[Part],
        release: &Release,
        other: &str,
    ) -> Option<Transition> {
        let reason = format!("its download was placed as {other}");
        self.refuse_all(
            job,
            title,
            held,
            release,
            Stage::Fetch,
            (RefusalCause::OtherTitle, reason),
        )
        .await
    }

    /// Removes the Download a pick replaces, as a cancel does, and goes on at Fetch with the
    /// pick (BEHAVIORS.md 1.24). The Release replaced is blocked, as a canceled one is. `None`
    /// while the client is unreachable: the person asked it gone.
    async fn picked_over(
        &self,
        job: &Job,
        title: &Title,
        held: &[Part],
        release: &Release,
        cancel: &DownloadCancel,
        pick: &job::PickOver,
    ) -> Option<Transition> {
        if let Some(id) = &cancel.client_download_id {
            self.inner.stuck.lock().await.remove(id);
        }
        // Not complete: removed at once, unless another hold remains.
        let removed = match (self.let_go_refused(job, release, false, Stage::Fetch)).await {
            Ok(removed) => removed,
            Err(error) => {
                tracing::warn!(%error, "download client unavailable; retrying");
                return None;
            }
        };
        let wanted: Vec<PartId> = held
            .iter()
            .filter(|part| part.state != PartState::Skipped)
            .map(|part| part.id.clone())
            .collect();
        let reason = "replaced by a pick".to_owned();
        let mut steps: Vec<NewStepResult> = removed.step.into_iter().collect();
        let mut refuse = NewStepResult::new(
            Stage::Fetch,
            JobStep::Refuse,
            StepOutcome::Failed,
            reason.clone(),
        );
        refuse.release_name = Some(release.name.clone());
        steps.push(refuse);
        let mut replace = NewStepResult::new(
            Stage::Fetch,
            JobStep::Replace,
            StepOutcome::Ok,
            format!("with {}", pick.release.name),
        );
        replace.release_name = Some(pick.release.name.clone());
        steps.push(replace);
        let event = Event::TitleDownloadReplaced {
            job_id: job.id.clone(),
            title: title.clone(),
            want_id: job.want_id.clone(),
            parts: (held.iter())
                .filter(|part| wanted.contains(&part.id))
                .cloned()
                .collect(),
            release_id: release.id.clone(),
            release_name: release.name.clone(),
            reason: reason.clone(),
            cause: RefusalCause::Canceled,
            replacement: pick.release.name.clone(),
        };
        Some(Transition {
            release: Some(pick.release.clone()),
            parts: Some(pick.parts.clone()),
            events: vec![event],
            refused: Some(NewRefusal {
                parts: wanted,
                release_id: release.id.clone(),
                release_name: release.name.clone(),
                client_download_id: job.client_download_id.clone(),
                reason,
                cause: RefusalCause::Canceled,
                blocked_by: Some(cancel.by.clone()),
                unsure: false,
                compared: None,
                link_of: None,
            }),
            // Nothing betters a pick.
            alternatives: Alternatives::Set(Vec::new()),
            seed_out: removed.seed_out,
            ..ended(Stage::Fetch, JobState::Running, PartState::Searching, steps)
        })
    }

    /// Removes the Download a person canceled, with its files, unless another hold remains,
    /// and ends the Job. One that completed since the cancel was asked is placed: the cancel is
    /// forgotten. Its Release is blocked: only a pick takes it again (BEHAVIORS.md 5.15).
    /// `None` while the client is unreachable: the person asked it gone.
    async fn cancel_download(
        &self,
        job: &Job,
        title: &Title,
        held: &[Part],
        release: &Release,
        cancel: &DownloadCancel,
        polled: &Polled,
    ) -> Option<Transition> {
        let complete = match &cancel.client_download_id {
            Some(id) => {
                job.stage != Stage::Fetch
                    || matches!(self.download(id, polled).await,
                        Ok(Some(status)) if status.state == DownloadState::Completed)
            }
            None => false,
        };
        if complete {
            let (job_id, title) = (job.id.clone(), title.clone());
            let unplaceable_of = self.unplaceable_of();
            let forgotten = (self.inner.store).call(move |c| {
                if want::moves_nowhere(c, &unplaceable_of, &title)? {
                    return Ok(false);
                }
                job::forget_cancel(c, &job_id)?;
                Ok(true)
            });
            match forgotten.await {
                Ok(false) => {}
                Ok(true) => return None,
                Err(error) => {
                    tracing::warn!(job_id = %job.id, %error, "forgetting a cancel");
                    return None;
                }
            }
        }
        if let Some(id) = &cancel.client_download_id {
            self.inner.stuck.lock().await.remove(id);
        }
        let cause = RefusalCause::Canceled;
        // Not complete: removed at once, unless another hold remains.
        let let_go = match self.let_go_refused(job, release, false, job.stage).await {
            Ok(let_go) => let_go,
            Err(error) => {
                tracing::warn!(%error, "download client unavailable; retrying");
                return None;
            }
        };
        let reason = format!("{} · download stopped by hand", cause.as_str());
        let mut step = NewStepResult::new(
            job.stage,
            JobStep::Refuse,
            StepOutcome::Failed,
            reason.clone(),
        );
        step.release_name = Some(release.name.clone());
        step.detail = Some(Box::new(StepDetail::Canceled {
            by: cancel.by.clone(),
        }));
        let steps = let_go.step.into_iter().chain([step]).collect();
        let event = Event::TitleRefused {
            by: Some(cancel.by.clone()),
            job_id: job.id.clone(),
            title: title.clone(),
            want_id: job.want_id.clone(),
            parts: held.to_vec(),
            release_id: release.id.clone(),
            release_name: release.name.clone(),
            reason: reason.clone(),
            cause,
        };
        Some(Transition {
            events: vec![event],
            refused: Some(NewRefusal {
                parts: held.iter().map(|part| part.id.clone()).collect(),
                release_id: release.id.clone(),
                release_name: release.name.clone(),
                client_download_id: job.client_download_id.clone(),
                reason,
                cause: RefusalCause::Canceled,
                blocked_by: Some(cancel.by.clone()),
                unsure: false,
                compared: None,
                link_of: None,
            }),
            seed_out: let_go.seed_out,
            ..ended(job.stage, JobState::Failed, PartState::Missing, steps)
        })
    }

    /// Removes the Download unless a hold other than `letting_go` remains, its files with it
    /// unless `keep_files` says why not: the step result to record, if any. The last holder
    /// to let go removes it, so every Tracker's rule is met first. `Err` while the client is
    /// unreachable.
    pub(crate) async fn remove_download(
        &self,
        letting_go: (&JobId, job::Hold),
        id: &ClientDownloadId,
    ) -> Result<Option<(StepOutcome, String)>, OperationError> {
        let (job_id, hold) = letting_go;
        let held_id = id.clone();
        let held = self
            .inner
            .store
            .call(move |c| job::download_holders(c, &held_id))
            .await
            .map(|holders| {
                holders.iter().any(|holder| {
                    holder.in_client() && !(holder.job_id == *job_id && holder.hold == hold)
                })
            });
        Ok(match (held, (self.inner.plugins.download_client)()) {
            (Ok(true), _) => Some((StepOutcome::Ok, "kept: a job still holds it".into())),
            (Ok(false), Some(client)) => {
                let leaving = match self.seed_folder_of(id).await? {
                    None => self.keep_files(client.as_ref(), id).await?,
                    Some(own) => self.leaving(client.as_ref(), id, &own).await?,
                };
                let removed = client.remove(id, leaving.files).await;
                self.client_said(&removed).await;
                let not_found = |error: &OperationError| error.kind == ErrorKind::NotFound;
                if removed.as_ref().err().is_none_or(not_found) {
                    match leaving.save_path.clone() {
                        Some(save_path) => self.left_folder(save_path).await,
                        None => self.left_by_hand(id).await,
                    }
                }
                if removed.is_ok() {
                    let ended = leaving.clone();
                    // Of no use to anyone: its failure is logged.
                    let _ = tokio::task::spawn_blocking(move || ended.delete_begun()).await;
                }
                match removed {
                    Ok(()) => Some(match leaving.kept {
                        Some(reason) => (
                            StepOutcome::Ok,
                            format!("removed from the download client, its files kept: {reason}"),
                        ),
                        None => (StepOutcome::Ok, "removed from the download client".into()),
                    }),
                    Err(error) if error.kind == ErrorKind::NotFound => None,
                    Err(error) if error.kind == ErrorKind::Unavailable => return Err(error),
                    Err(error) => Some((StepOutcome::Failed, error.message)),
                }
            }
            (Ok(false), None) => None,
            (Err(error), _) => Some((StepOutcome::Failed, error.to_string())),
        })
    }

    /// How the Download leaves the client: with its files, unless `guard::keep_files` or a
    /// client-side reason (files call failed, no Library, files another torrent uses) says why
    /// not. One with no file yet keeps none, so it gives no reason.
    async fn keep_files(
        &self,
        client: &dyn DownloadClient,
        id: &ClientDownloadId,
    ) -> Result<Leaving, OperationError> {
        let files = client.files(id).await;
        self.client_said(&files).await;
        let (save_path, listed) = match &files {
            Ok(files) => (Some(files.save_path.clone()), files.files.clone()),
            Err(_) => (None, Vec::new()),
        };
        let kept = match self.keeps(files).await? {
            None => self.shared(client, id).await,
            kept => kept,
        };
        let mut leaving = match kept {
            Some(_) if self.never_written(client, id, listed).await? => Leaving::keeping(None),
            kept => kept.into(),
        };
        leaving.save_path = save_path;
        Ok(leaving)
    }

    /// Whether the Download has no file to keep: none of `listed` is here, and the client has
    /// not a byte of it. The client is asked last, so nothing was written when they were looked
    /// for. One it checks can be a finished one, at any progress.
    async fn never_written(
        &self,
        client: &dyn DownloadClient,
        id: &ClientDownloadId,
        listed: Vec<DownloadFile>,
    ) -> Result<bool, OperationError> {
        let absent = |file: &DownloadFile| {
            guard::on_disk(&file.path).is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
        };
        let absent = tokio::task::spawn_blocking(move || listed.iter().all(absent)).await;
        if !absent.unwrap_or(false) {
            return Ok(false);
        }
        let there = client.downloads(std::slice::from_ref(id)).await;
        self.client_said(&there).await;
        match there {
            Ok(there) => Ok((there.first()).is_some_and(|download| {
                has_nothing(download) && download.message.as_deref() != Some(CHECKING)
            })),
            Err(error) if error.kind == ErrorKind::Unavailable => Err(error),
            Err(_) => Ok(false),
        }
    }

    pub(crate) async fn keeps(
        &self,
        files: Result<DownloadFiles, OperationError>,
    ) -> Result<Option<String>, OperationError> {
        let files = match files {
            Ok(files) => files.files,
            Err(error) if error.kind == ErrorKind::Unavailable => return Err(error),
            Err(error) => {
                return Ok(Some(format!(
                    "where they are is unknown: {}",
                    error.message
                )));
            }
        };
        let Some(library) = self.inner.library_config.library() else {
            return Ok(Some("no library in config".into()));
        };
        let kept = tokio::task::spawn_blocking(move || {
            guard::keep_files(&library, files.iter().map(|file| file.path.as_path()))
        })
        .await;
        Ok(kept.unwrap_or_else(|error| Some(error.to_string())))
    }

    /// Why the Download's files must stay for another torrent in the client, if they must. Asked
    /// last, right before the removal: another program can add a torrent at any time.
    pub(crate) async fn shared(
        &self,
        client: &dyn DownloadClient,
        id: &ClientDownloadId,
    ) -> Option<String> {
        match client.shares_files(id).await {
            Ok(false) => None,
            Ok(true) => Some("another torrent in the download client uses them".into()),
            Err(error) => {
                tracing::warn!(%id, %error, "whether another torrent uses its files is unknown");
                Some("the download client did not say if another torrent uses them".into())
            }
        }
    }

    pub(crate) async fn inside_library(&self, files: Vec<DownloadFile>) -> Option<String> {
        let library = self.inner.library_config.library()?;
        tokio::task::spawn_blocking(move || {
            guard::inside_library(&library, files.iter().map(|file| file.path.as_path()))
        })
        .await
        .unwrap_or_else(|error| Some(error.to_string()))
    }

    /// Keeps `client_unavailable` to what the client's last call said: raised while it is
    /// unavailable, closed by any answer, a refusal included, except one marked `error`:
    /// only the round's list closes that, and not while a Job still waits to add after a
    /// turned-down add ([`Self::read_category`]). [`Self::client_added`] records one.
    pub(crate) async fn client_said<T>(&self, result: &Result<T, OperationError>) {
        self.client_warning(ClientSaid::of(result)).await;
    }

    /// [`Self::client_said`] of an add, remembering one the client turned down.
    pub(crate) async fn client_added(
        &self,
        added: &Result<ClientDownloadId, OperationError>,
        now: i64,
    ) {
        let mut turned_down = self.inner.adds_turned_down.lock().await;
        *turned_down = match added {
            Err(error)
                if error.kind == ErrorKind::Unavailable
                    && ClientState::of(error) == ClientState::Error =>
            {
                Some(AddsTurnedDown {
                    reason: error.message.clone(),
                    tried_at: now,
                    asked: true,
                })
            }
            // Any other answer closes the Warning (`client_said`); keeping the state would
            // reopen it at the round's list.
            _ => None,
        };
        drop(turned_down);
        self.client_said(added).await;
    }

    /// Marks [`AddsTurnedDown::asked`], then answers whether an add now would fail: the
    /// client turned one down within [`RETRY_SECONDS`], or `client_unavailable` is open for
    /// any state but `error`. An open `error` from a Download the client stopped holds back
    /// nothing. A store error reads as not: the add then finds out for itself.
    async fn client_refusing_adds(&self, now: i64) -> bool {
        if let Some(turned_down) = &mut *self.inner.adds_turned_down.lock().await {
            turned_down.asked = true;
        }
        self.adds_refused(now).await
    }

    /// [`Self::client_refusing_adds`] with nothing marked: a cross-seed that waits keeps no
    /// Warning open.
    pub(crate) async fn adds_refused(&self, now: i64) -> bool {
        if let Some(turned_down) = &*self.inner.adds_turned_down.lock().await {
            if now < turned_down.tried_at.saturating_add(RETRY_SECONDS) {
                return true;
            }
            tracing::debug!(reason = %turned_down.reason, "the client turned down adds; trying one again");
        }
        let open = self
            .inner
            .store
            .call(|c| {
                warning::open_about(c, &Subject::DownloadClient, WarningKind::ClientUnavailable)
            })
            .await;
        match open {
            Ok(open) => open.iter().any(Warning::client_down),
            Err(error) => {
                tracing::error!(%error, "reading the download client's warning");
                false
            }
        }
    }

    async fn client_warning(&self, said: ClientSaid) {
        let logged = self
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                let logged = match &said {
                    ClientSaid::Unavailable(state, reason) => {
                        warning::client_unavailable(&transaction, *state, reason)?
                            .into_iter()
                            .collect()
                    }
                    ClientSaid::Answered => warning::client_available(&transaction)?,
                    ClientSaid::Settled => warning::close_all(
                        &transaction,
                        &Subject::DownloadClient,
                        WarningKind::ClientUnavailable,
                    )?,
                };
                transaction.commit()?;
                Ok(logged)
            })
            .await;
        match logged {
            Ok(logged) => {
                for event in logged {
                    self.inner.bus.publish(event);
                }
            }
            Err(error) => tracing::error!(%error, "recording the download client's state"),
        }
    }

    /// At start: see [`onboarding::begin`].
    pub async fn begin_onboarding(&self) {
        let media_paths = self.inner.library_config.media_paths();
        let begun = (self.inner.store)
            .call(move |c| onboarding::begin(c, media_paths))
            .await;
        if let Err(error) = begun {
            tracing::error!(%error, "beginning onboarding");
        }
    }

    /// At start and each round: with no download client configured, nothing is ever
    /// downloaded, so once Onboarding has ended it is a `client_unavailable`. With one configured, an open one stays as
    /// it is: a restart is no change of state, and the round's `read_category` closes or
    /// rewords it.
    pub async fn check_client_configured(&self) {
        if (self.inner.plugins.download_client)().is_none() {
            self.no_client().await;
        }
    }

    /// BEHAVIORS.md 8.12. Settled while unfinished, on purpose: it closes an `error`-kind
    /// client Warning, which no longer applies when no client exists.
    async fn no_client(&self) {
        let library_config = self.inner.library_config.clone();
        let unfinished = self
            .inner
            .store
            .call(move |c| onboarding::unfinished(c, library_config.media_paths()))
            .await;
        let said = match unfinished {
            Ok(true) => ClientSaid::Settled,
            Ok(false) => ClientSaid::Unavailable(ClientState::Off, NO_CLIENT.to_owned()),
            Err(error) => {
                tracing::error!(%error, "reading whether onboarding is unfinished");
                return;
            }
        };
        self.client_warning(said).await;
    }

    /// At start, before the first round: lists the client until it answers, or
    /// [`START_WAITS`] are spent, so a client or network that comes up a moment after
    /// Bowerbird raises no `client_unavailable`. Records nothing: the first round's
    /// own calls decide the Warning. Only a missed answer (no `client_state`) waits; a
    /// refusal or an unreadable answer goes straight to the round.
    pub async fn wait_for_client(&self) {
        let Some(client) = (self.inner.plugins.download_client)() else {
            return;
        };
        let missed = |listed: &Result<Vec<ClientDownload>, OperationError>| {
            matches!(listed, Err(error)
                if error.kind == ErrorKind::Unavailable && error.client_state.is_none())
        };
        let _ = start::tried("download client", &START_WAITS, missed, || client.list()).await;
    }

    /// What the client says of the Download: from the tick's poll when it asked, else
    /// asked now. `Ok(None)` while the client is unreachable: try again next tick.
    async fn download(
        &self,
        id: &ClientDownloadId,
        polled: &Polled,
    ) -> Result<Option<ClientDownload>, Lost> {
        // Its address was emptied: the Download waits for the next one.
        let Some(client) = (self.inner.plugins.download_client)() else {
            return Ok(None);
        };
        let asked_now;
        let asked =
            polled.asked.contains(id) && polled.client == Some((client.kind(), client.address()));
        let answer = match polled.answer.as_ref().filter(|_| asked) {
            Some(answer @ Ok(_)) => answer,
            Some(answer @ Err(error)) if error.kind == ErrorKind::Unavailable => answer,
            // Added this tick, after the poll; or the poll failed, maybe for another
            // Download's sake, which must not stop this Job.
            _ => {
                asked_now = client.downloads(std::slice::from_ref(id)).await.map(by_id);
                self.client_said(&asked_now).await;
                &asked_now
            }
        };
        match answer {
            Ok(read) => match read.get(id) {
                Some(download) => Ok(Some(download.clone())),
                None => Err(Lost::Gone(
                    "the download is gone from the client".to_owned(),
                )),
            },
            Err(error) => lost_to(Stage::Fetch, error.clone()),
        }
    }

    /// The Download's files. `Ok(None)` while the client is unreachable.
    async fn files(
        &self,
        stage: Stage,
        id: &ClientDownloadId,
    ) -> Result<Option<DownloadFiles>, Lost> {
        let Some(client) = (self.inner.plugins.download_client)() else {
            return Ok(None);
        };
        let files = client.files(id).await;
        self.client_said(&files).await;
        match files {
            Ok(files) => Ok(Some(files)),
            Err(error) => lost_to(stage, error),
        }
    }

    /// Another client is chosen than the one the Job's Download is in, or it has another
    /// address.
    fn client_switched(&self, running: &JobRow) -> bool {
        (self.inner.plugins.download_client)()
            .is_some_and(|client| !running.is_in(client.kind(), &client.address()))
    }

    fn of_this_client(&self, running: &JobRow) -> Result<(), Lost> {
        match self.client_switched(running) {
            true => Err(Lost::Gone("the download client changed".to_owned())),
            false => Ok(()),
        }
    }

    /// A Download the client lost stops the Job, or refuses its Release when it is gone. One
    /// in the client chosen before refuses nothing: one in progress is removed there, and its
    /// Release is fetched again.
    async fn lost(
        &self,
        running: &JobRow,
        title: &Title,
        held: &[Part],
        release: &Release,
        stage: Stage,
        lost: Lost,
    ) -> Option<Transition> {
        let job = &running.job;
        match lost {
            Lost::Gone(_) if self.client_switched(running) => {
                self.inner.watches.lock().await.remove(&job.id);
                let left = self.leave_client(running).await;
                let mut step = NewStepResult::new(
                    stage,
                    JobStep::DownloadClient,
                    left.outcome(),
                    left.words(running.client),
                );
                step.release_name = Some(release.name.clone());
                Some(Transition {
                    let_go: true,
                    ..ended(
                        Stage::Fetch,
                        JobState::Running,
                        PartState::Searching,
                        vec![step],
                    )
                })
            }
            Lost::Stop(stop) => {
                self.inner.watches.lock().await.remove(&job.id);
                Some(self.seed_out_ended(job, release, ended_on(stop), false))
            }
            Lost::Gone(reason) => {
                self.refuse_all(
                    job,
                    title,
                    held,
                    release,
                    stage,
                    (RefusalCause::Vanished, reason),
                )
                .await
            }
        }
    }

    /// Where `job_id` stands with the file work, taking its result once it ended. With `stop`,
    /// tells its task to place nothing.
    async fn file_work_for(&self, job_id: &JobId, stop: bool) -> FileWorkFor {
        let mut slot = self.inner.file_work.lock().await;
        let Some(work) = slot.as_ref() else {
            return FileWorkFor::Free;
        };
        if work.job_id != *job_id {
            return FileWorkFor::Busy;
        }
        if stop {
            work.stop.store(true, Ordering::Relaxed);
        }
        if !work.task.finished() {
            return FileWorkFor::Running;
        }
        match slot.take() {
            Some(work) => FileWorkFor::Done(Box::new(work.task.output().await)),
            None => FileWorkFor::Free,
        }
    }

    /// Process and Place for `job` in a task of its own; the round that collects its
    /// result applies it. One at a time: engine.md. False when it waits for a move, so there is
    /// no file work to wait on.
    async fn start_file_work(
        &self,
        running: &JobRow,
        title: &Title,
        held: Vec<Part>,
        release: &Release,
        id: &ClientDownloadId,
    ) -> bool {
        let stop = Arc::new(AtomicBool::new(false));
        let (engine, running, title, release, id) = (
            self.clone(),
            running.clone(),
            title.clone(),
            release.clone(),
            id.clone(),
        );
        let job_id = running.job.id.clone();
        // Two rounds at once (a test's `tick` while the worker runs) start one task. A Title
        // with a move queued or running places nothing until the move ends: a file placed
        // between its file Tasks would stay behind in the old Media path. Nor while its Tasks
        // are planned: the move's plan would miss the file.
        let mut slot = self.inner.file_work.lock().await;
        if slot.is_some() {
            return true;
        }
        if (self.inner.queuing.lock())
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&title.id)
        {
            return false;
        }
        let title_id = title.id.clone();
        match (self.inner.store)
            .call(move |c| crate::moving::moving(c, &title_id))
            .await
        {
            Ok(false) => {}
            Ok(true) => return false,
            Err(error) => {
                tracing::error!(%error, title_id = %title.id, "reading the title's queued moves");
                return false;
            }
        }
        let task = {
            let (stop, job_id) = (stop.clone(), job_id.clone());
            tokio::spawn(async move {
                let placed = engine
                    .process_and_place(&running, &title, held, &release, &id, &stop)
                    .await;
                tracing::debug!(%job_id, "processing and placing ended");
                engine.inner.wake.notify_one();
                placed
            })
        };
        *slot = Some(FileWork {
            job_id,
            stop,
            task: FileTask::Running(task),
        });
        true
    }

    /// Process and Place, run again from the top after a restart: the Download is unpacked
    /// again from the archives the client still holds. `None` once `stop` is read, with nothing
    /// placed, and when the Media path is not loaded: it runs again once it is.
    async fn process_and_place(
        &self,
        running: &JobRow,
        title: &Title,
        held: Vec<Part>,
        release: &Release,
        id: &ClientDownloadId,
        stop: &AtomicBool,
    ) -> Option<Transition> {
        let job = &running.job;
        let found = match self.of_this_client(running) {
            Ok(()) => self.files(Stage::Process, id).await,
            Err(lost) => Err(lost),
        };
        let DownloadFiles { save_path, files } = match found {
            Ok(files) => files?,
            Err(lost) => {
                return self
                    .lost(running, title, &held, release, Stage::Process, lost)
                    .await;
            }
        };
        // A scan would adopt files saved inside a Media path, and removing the Download would
        // then delete Library files.
        if let Some(reason) = self.inside_library(files.clone()).await {
            let failed = ended(
                Stage::Process,
                JobState::Failed,
                PartState::Missing,
                vec![NewStepResult::new(
                    Stage::Process,
                    JobStep::DownloadClient,
                    StepOutcome::Failed,
                    format!("{reason}; give downloads their own folder"),
                )],
            );
            return Some(self.seed_out_ended(job, release, failed, true));
        }
        // The old file goes only because Decide judged this one an upgrade over it, or a
        // person picked it to replace the old one.
        let profile = title
            .profile_id
            .as_ref()
            .and_then(|id| self.inner.plugins.profiles.compiled(id).ok());
        let retire = profile.is_some() || job.picked;
        // Before retiring the old file or joining its folder: one a tidy script moved is
        // replaced where it is now, and its old folder is not made again.
        if let Err(error) = self.find_moved(&title.id, true).await {
            tracing::warn!(job_id = %job.id, %error, "looking for moved files before placing");
        }
        let overruled = if job.picked {
            self.overruled(title, release)
        } else {
            Overruled::default()
        };
        // A pick overrules the Profile: Verify still reads the file, but no Level is asked.
        let placing = self
            .place(
                &job.id,
                title,
                (profile.as_ref().filter(|_| !job.picked), overruled),
                held.clone(),
                release,
                (&save_path, files),
                stop,
            )
            .await;
        self.remove_unpack_folders(Some(&job.id)).await;
        let with_placed = |mut transition: Transition| {
            let placed: Vec<Part> = held
                .iter()
                .filter(|part| {
                    transition
                        .media_files
                        .iter()
                        .any(|file| file.part_id == part.id)
                })
                .map(|part| Part {
                    state: PartState::Available,
                    ..part.clone()
                })
                .collect();
            if !placed.is_empty() {
                let files = self.absolute(
                    transition
                        .media_files
                        .iter()
                        .map(|file| (&file.media_path_id, file.path.as_str())),
                );
                transition.events.insert(
                    0,
                    Event::TitlePlaced {
                        job_id: job.id.clone(),
                        title: title.clone(),
                        want_id: job.want_id.clone(),
                        parts: placed,
                        release_id: release.id.clone(),
                        release_name: release.name.clone(),
                        files,
                        // Filled in by the transaction that replaces them.
                        replaced: Vec::new(),
                    },
                );
            }
            Transition {
                retire,
                ..transition
            }
        };
        match placing {
            Placing::Canceled | Placing::NotLoaded => None,
            // Some Parts placed and the rest not: the Download stays for those too.
            Placing::Done(transition) if transition.state == JobState::Failed => {
                Some(self.seed_out_ended(job, release, with_placed(transition), true))
            }
            Placing::Done(transition) => Some(with_placed(transition)),
            Placing::Failed(steps) => {
                let failed = ended(Stage::Place, JobState::Failed, PartState::Missing, steps);
                Some(self.seed_out_ended(job, release, failed, true))
            }
            Placing::Refuse(refusing) => {
                let refusing = Refusing {
                    placed: refusing.placed.map(with_placed),
                    ..refusing
                };
                self.refuse(job, title, &held, release, refusing).await
            }
        }
    }

    /// What a pick of `release` for `title` overruled in its name. An agent's never did (4.8).
    fn overruled(&self, title: &Title, release: &Release) -> Overruled {
        let parsed = bowerbird_profiles::parser::for_kind(title.kind).parse_release(release);
        let decision = ChainDecision::of(&Candidate {
            release,
            parsed: &parsed,
            title,
            same_named: &[],
            languages: &self.languages(title),
            allow_unchecked_files: self.allow_unchecked_files(),
            names: self.name_checks(),
        });
        Overruled {
            other_title: decision.rejects(TITLE_MATCH),
            extras: decision.rejects(REJECT_EXTRAS),
        }
    }

    /// Places each matched video once and records it for every Part it holds. Ends well
    /// only when every held Part still wanted has a file. Parts the Matcher found no video
    /// for refuse the Release, as do bytes the Processor or Verify read and found wrong;
    /// any other failure ends the Job, a file Bowerbird cannot read at all among them
    /// ([`Blame`]). A video no better than its held file refuses only its own Parts
    /// ([`refuse_no_better`]).
    #[allow(
        clippy::too_many_arguments,
        reason = "one placement's parts, passed once"
    )]
    async fn place(
        &self,
        job_id: &JobId,
        title: &Title,
        (profile, overruled): (Option<&CompiledProfile>, Overruled),
        held: Vec<Part>,
        release: &Release,
        (save_path, files): (&Path, Vec<DownloadFile>),
        stop: &AtomicBool,
    ) -> Placing {
        let plugins = &self.inner.plugins;
        let mut steps = Vec::new();
        let (library, choice) = match self.choose_media_path(title).await {
            Ok(chosen) => chosen,
            Err(why) => {
                steps.push(NewStepResult::new(
                    Stage::Place,
                    JobStep::Library,
                    StepOutcome::Failed,
                    why,
                ));
                return Placing::Failed(steps);
            }
        };
        steps.push(NewStepResult::new(
            Stage::Place,
            JobStep::MediaPathChoice,
            StepOutcome::Ok,
            format!(
                "{} · {} · {}",
                choice.media_path_id,
                choice.path.display(),
                choice.reason
            ),
        ));
        let Some(media_path) = library.media_path(&choice.media_path_id).cloned() else {
            steps.push(NewStepResult::new(
                Stage::Place,
                JobStep::Library,
                StepOutcome::Failed,
                format!("no media path {} in config", choice.media_path_id),
            ));
            return Placing::Failed(steps);
        };
        let media_path_id = choice.media_path_id;
        // A failed check refuses: placing where it may not is what it guards against.
        let guard = {
            let (library, config) = (library.clone(), self.inner.library_config.clone());
            self.inner
                .store
                .call(move |c| Guard::new(c, library, &config))
                .await
                .map_err(|error| format!("checking media path {media_path_id}: {error}"))
        };
        if let Ok(guard) = &guard
            && guard.absent(&media_path_id).is_some()
        {
            return self.not_placed_yet(&library, &media_path).await;
        }
        let guard = {
            guard.and_then(|guard| match guard.refused(&media_path_id) {
                Some(why) => Err(why.to_owned()),
                None => Ok(guard),
            })
        };
        let guard = match guard {
            Ok(guard) => Arc::new(guard),
            Err(why) => {
                steps.push(NewStepResult::new(
                    Stage::Place,
                    JobStep::Guard,
                    StepOutcome::Failed,
                    why,
                ));
                return Placing::Failed(steps);
            }
        };
        // In the Media path, so moving what it made into place is a rename.
        let unpacked = plugins
            .processor
            .as_ref()
            .filter(|processor| files.iter().any(|file| processor.takes(file)))
            .map(|processor| (processor, media_path.path.join(unpack_folder_name(job_id))));
        let mut unread = Vec::new();
        let files = if let Some((processor, dir)) = &unpacked {
            // A run a restart cut short left files there, and placing never replaces one.
            remove_unpack_folder(media_path.path.clone(), dir.clone()).await;
            let (taken, loose): (Vec<DownloadFile>, Vec<DownloadFile>) =
                files.into_iter().partition(|file| processor.takes(file));
            let step = JobStep::Processor;
            let limits = (self.inner.security.get()).unpack(self.allow_unchecked_files());
            match processor.process(&taken, dir, limits).await {
                Ok(Processed::Done { made, unread: left }) => {
                    if let Some(empty) = unpacked_empty(&made).await {
                        let name = empty.path.file_name().unwrap_or_default().to_string_lossy();
                        let why = Incomplete::UnpackFailed;
                        let reason = format!("{name}: {}", why.words());
                        steps.push(NewStepResult::new(
                            Stage::Process,
                            step,
                            StepOutcome::Rejected,
                            reason.clone(),
                        ));
                        let mut refusing = refused(
                            Stage::Process,
                            &held,
                            (RefusalCause::Processor, reason),
                            steps,
                        );
                        if let Placing::Refuse(refusing) = &mut refusing {
                            refusing.incomplete = Some((name.into_owned(), why));
                        }
                        return refusing;
                    }
                    if left.is_empty() {
                        steps.push(NewStepResult::new(
                            Stage::Process,
                            step,
                            StepOutcome::Ok,
                            match made.len() {
                                1 => "1 file".to_owned(),
                                n => format!("{n} files"),
                            },
                        ));
                    }
                    unread = left;
                    loose.into_iter().chain(made).collect()
                }
                Ok(Processed::NoRoom { needs }) => {
                    // What it wrote is no longer counted as taken.
                    remove_unpack_folder(media_path.path.clone(), dir.clone()).await;
                    steps.push(self.not_unpacked(&media_path_id, needs).await);
                    return Placing::Failed(steps);
                }
                Ok(Processed::HoldsProgram { archive, program }) => {
                    // Only its list was read, so it is a check and no unpacking.
                    let reason = security_settings::program_reason(&program);
                    steps.push(NewStepResult::new(
                        Stage::Process,
                        JobStep::Verify,
                        StepOutcome::Rejected,
                        format!("{archive}, not unpacked: {reason}"),
                    ));
                    let refusing = refusing_program(Stage::Process, &held, &program, steps);
                    return Placing::Refuse(refusing);
                }
                Ok(Processed::Refused { reason }) => {
                    steps.push(NewStepResult::new(
                        Stage::Process,
                        step,
                        StepOutcome::Rejected,
                        reason.clone(),
                    ));
                    return refused(
                        Stage::Process,
                        &held,
                        (RefusalCause::Processor, reason),
                        steps,
                    );
                }
                Err(error) => {
                    let line = self.disk_fault_line(&media_path_id, dir, &error).await;
                    steps.push(refused_by_disk(Stage::Process, step, error, line));
                    return Placing::Failed(steps);
                }
            }
        } else {
            files
        };
        if stop.load(Ordering::Relaxed) {
            return Placing::Canceled;
        }
        // Only a file made in the Unpack folder moves: a Download's keeps seeding.
        let moving: Vec<PlacementMethod> = std::iter::once(PlacementMethod::Move)
            .chain(PlacementMethod::ORDER)
            .collect();
        let held_ids: Vec<PartId> = held.iter().map(|part| part.id.clone()).collect();
        // A Part skipped since the grab is not placed.
        let wanted: Vec<Part> = held
            .into_iter()
            .filter(|part| part.state != PartState::Skipped)
            .collect();
        let id = title.id.clone();
        let read = (self.inner.store)
            .call(move |c| Ok((want::parts(c, &id)?, want::orders(c, &id)?)))
            .await;
        let (all_parts, orders) = match read {
            Ok(read) => read,
            Err(error) => {
                steps.push(NewStepResult::failed(
                    Stage::Place,
                    JobStep::Store,
                    error.into(),
                ));
                return Placing::Failed(steps);
            }
        };
        let read_as = read_as(title, release, &held_ids, &all_parts, &orders, &files);
        let matches =
            bowerbird_library::match_files(title, &wanted, &all_parts, &files, &read_as, overruled);
        tracing::debug!(
            %job_id,
            title_id = %title.id,
            files = files.len(),
            wanted = wanted.len(),
            matched = matches.len(),
            "matched the download's files to parts"
        );
        if !unread.is_empty() {
            let step = JobStep::Processor;
            if let Some(needed) = needed_unread(&unread, &wanted, &matches, &files) {
                let reason = needed.reason.clone();
                steps.push(NewStepResult::new(
                    Stage::Process,
                    step,
                    StepOutcome::Rejected,
                    reason.clone(),
                ));
                return refused(
                    Stage::Process,
                    &wanted,
                    (RefusalCause::Processor, reason),
                    steps,
                );
            }
            let reasons: Vec<&str> = unread.iter().map(|u| u.reason.as_str()).collect();
            steps.push(NewStepResult::new(
                Stage::Process,
                step,
                StepOutcome::Ok,
                format!("done; unread, not needed: {}", reasons.join("; ")),
            ));
        }
        // One video per path, with every Part it holds, in the Parts' order. A film in
        // numbered pieces is one video of every piece.
        type Pieces = Vec<(PathBuf, Option<(bowerbird_library::Joined, u32)>)>;
        let mut videos: Vec<(Pieces, Vec<&Part>)> = Vec::new();
        for part in &wanted {
            let found: Pieces = matches
                .iter()
                .filter(|m| m.part_id == part.id)
                .map(|m| (m.path.clone(), m.piece))
                .collect();
            let Some((path, piece)) = found.first() else {
                continue;
            };
            if piece.is_some() {
                videos.push((found, vec![part]));
                continue;
            }
            let path = path.clone();
            match videos.iter_mut().find(|(pieces, _)| pieces[0].0 == path) {
                Some((_, parts)) => parts.push(part),
                None => videos.push((vec![(path, None)], vec![part])),
            }
        }
        // The Release names quality and edition better than a file inside it; Verify
        // corrects the resolution from the container. Every video is verified before any
        // is placed, so a refused Release leaves nothing in the Library.
        let parser = bowerbird_profiles::parser::for_kind(title.kind);
        // Every Part of the Title, so the Release's running time is Decide's.
        let parts = all_parts.clone();
        let wanted_ids: Vec<PartId> = wanted.iter().map(|part| part.id.clone()).collect();
        let title_id = title.id.clone();
        let judging = guard.clone();
        let read = self
            .inner
            .store
            .call(move |c| {
                let inputs = decide_inputs(c, &parts)?;
                let lengths = Lengths::read(c, &title_id, &wanted_ids)?;
                let judged = JudgedFiles::read(c, &judging, &wanted_ids)?;
                Ok((inputs, lengths, judged))
            })
            .await;
        let (inputs, lengths, judged) = match read {
            Ok(read) => read,
            Err(error) => {
                steps.push(NewStepResult::failed(
                    Stage::Place,
                    JobStep::Store,
                    error.into(),
                ));
                return Placing::Failed(steps);
            }
        };
        let matching = self.inner.matching.get();
        let languages = self.languages(title);
        let allow_unchecked_files = self.allow_unchecked_files();
        let parsed = parser.parse_release(release);
        let release_in = languages.spoken_of(&parsed.languages, parsed.several_tracks);
        let order = decide::tracker_order(self.inner.plugins.indexers.as_ref(), title);
        let running = &inputs.running;
        let release_running = {
            let orders = Orders::new(&orders, &all_parts);
            let published_at = release.published_at.as_deref();
            // Unsettled, as Decide reads it.
            let named = decide::named(&parsed, published_at, &all_parts, &orders, &[]);
            let over = decide::measured_over(&named, &held_ids, &inputs.uncounted);
            decide::running_of(title.kind, running, &over)
        };
        let mut verified = Vec::with_capacity(videos.len());
        // Each video measured no better than a held file: its Parts, and why.
        let mut no_better_parts: Vec<(Vec<PartId>, String)> = Vec::new();
        let by_folder = match title.kind {
            Kind::Film => Vec::new(),
            Kind::Show => bowerbird_library::named_by_folder(&files),
        };
        for (pieces, parts) in videos {
            let labels: Vec<String> = parts.iter().map(|part| decide::label(part)).collect();
            let names: Vec<String> = pieces
                .iter()
                .map(|(path, _)| {
                    path.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into()
                })
                .collect();
            // Pieces numbered only by their folders share a file name.
            let alike = names.iter().skip(1).any(|name| *name == names[0]);
            let shown_names: Vec<String> = if alike {
                pieces
                    .iter()
                    .zip(&names)
                    .map(|((path, _), name)| {
                        let folder = path.parent().and_then(Path::file_name);
                        let folder = folder.unwrap_or_default().to_string_lossy();
                        format!("{folder}/{name}")
                    })
                    .collect()
            } else {
                names.clone()
            };
            let file_name = shown_names.join(" + ");
            let joined = pieces[0].1.map(|(joined, _)| joined);
            let part_ids: Vec<PartId> = parts.iter().map(|part| part.id.clone()).collect();
            let file_running = decide::running_of(title.kind, running, &part_ids);
            // The Library never joins an episode's pieces, and one piece is not the episode
            // or the film.
            let in_pieces = match (joined, title.kind) {
                (Some(_), Kind::Show) => Some("an episode in numbered pieces"),
                (Some(_), Kind::Film) => None,
                (None, _) if !matching.refuse_one_disc_of_a_set => None,
                (None, kind) => match bowerbird_library::lone_piece(kind, &pieces[0].0) {
                    // A disc-marked video that runs the whole listed length is no disc of it.
                    // An assumed length or an unread one cannot show that.
                    Some(why) if !file_running.assumed => {
                        let read = plugins.container_reader.read(&pieces[0].0).await;
                        let runs = read.ok().flatten().and_then(|container| container.duration);
                        let listed = Duration::from_secs(file_running.length.seconds());
                        let whole =
                            runs.is_some_and(|runs| bowerbird_library::runs_whole(runs, listed));
                        (!whole).then_some(why)
                    }
                    why => why,
                },
            }
            .map(|why| (RefusalCause::NoVideo, why.to_owned()));
            let named = in_pieces.or_else(|| {
                let judged = (pieces.iter().zip(&names))
                    .filter(|((path, _), _)| !by_folder.contains(&path.as_path()));
                judged.map(|(_, name)| name).find_map(|name| {
                    let release = &release.name;
                    bowerbird_library::names_another(
                        title, &parts, release, name, &read_as, overruled,
                    )
                    .map(|another| (RefusalCause::WrongVideo, another))
                })
            });
            let shown: Vec<String> = pieces
                .iter()
                .map(|(path, _)| path.display().to_string())
                .collect();
            let mut matched = NewStepResult::new(
                Stage::Place,
                JobStep::Matcher,
                StepOutcome::Ok,
                shown.join(" + "),
            );
            if wanted.len() > 1 {
                matched.reason = format!("{}: {}", labels.join(", "), matched.reason);
            }
            if let Some((cause, why)) = named {
                matched.outcome = StepOutcome::Rejected;
                matched.reason = format!("{}: {why}", matched.reason);
                steps.push(matched);
                let refusal = (cause, format!("{file_name}: {why}"));
                return refused(Stage::Place, &wanted, refusal, steps);
            }
            steps.push(matched);
            let mut parsed = parser.parse_release(release);
            let judged_bytes = decide::share(release.bytes, release_running, file_running);
            let own_bytes = pieces
                .iter()
                .map(|(path, _)| files.iter().find(|file| file.path == *path))
                .map(|file| file.map(|file| file.bytes))
                .sum::<Option<u64>>();
            // Per Part, as Decide judged it.
            let parts_in_file = parts.len().max(1) as u64;
            let sized = |bytes: Option<u64>| {
                let claimed = parsed
                    .quality
                    .with_size(bytes.map(|bytes| bytes / parts_in_file));
                let measured = Measured {
                    bytes,
                    running: file_running,
                    hdr_unread: false,
                };
                (claimed, measured)
            };
            // Decide's share, not the file's own bytes: a sample left out of a narrow size range
            // would drop the file below the Level that took it. Verify measures it
            // over the container's running time.
            let (claimed, measured) = sized(judged_bytes.or(own_bytes));
            let mut claim = (claimed, measured);
            let mut unchecked_why = None;
            // The first piece that cannot be read is the one a refusal names.
            let mut read = Vec::with_capacity(pieces.len());
            let mut unread = None;
            for (index, (path, _)) in pieces.iter().enumerate() {
                match plugins.container_reader.read(path).await {
                    Ok(Some(container)) => read.push(container),
                    Ok(None) => unread = Some((index, None)),
                    Err(error) => unread = Some((index, Some(error))),
                }
                if unread.is_some() {
                    break;
                }
            }
            let headers: Vec<(Header, Option<Tracks>)> = (read.iter())
                .map(|container| (Header::from(container), Some(container.tracks.clone())))
                .collect();
            let mut shown_name = file_name.clone();
            // A video placed on its size alone has no tracks or length to judge.
            let all_read = unread.is_none();
            let checked = match unread {
                None => {
                    let piece_lengths: Vec<Option<Duration>> =
                        read.iter().map(|c| c.duration).collect();
                    let whole = Container {
                        duration: piece_lengths
                            .iter()
                            .try_fold(Duration::ZERO, |sum, length| Some(sum + (*length)?)),
                        ..read[0].clone()
                    };
                    if joined
                        .is_some_and(|joined| !bowerbird_library::certain(joined, &piece_lengths))
                    {
                        let reason = "numbered pieces, not certainly one film".to_owned();
                        Err((RefusalCause::Verify, reason, None))
                    } else {
                        let short = matching.refuse_film_under_half_length;
                        verify::verify(title.kind, &whole, claimed, measured, profile, short)
                            .map(|v| {
                                parsed.quality = v.quality;
                                (v.reason, v.quality, v.measured)
                            })
                            .map_err(|refused| (refused.cause, refused.reason, refused.incomplete))
                    }
                }
                Some((index, None)) => {
                    let path = &pieces[index].0;
                    shown_name.clone_from(&shown_names[index]);
                    let why = unchecked(path).unwrap_or(Unchecked::Container);
                    unchecked_why = Some(why);
                    // A piece unread cannot show its set is one film.
                    if allow_unchecked_files && joined.is_none() {
                        // The file's own size: the Release's share would re-pass Decide's check.
                        let (claimed, measured) = sized(own_bytes);
                        // Sized alike, so a left-out sample is never "below the claim".
                        claim = (claimed, measured);
                        verify::size_only(why, claimed, measured, profile)
                            .map(|reason| (reason, claimed, measured))
                            .map_err(|reason| (RefusalCause::BelowClaim, reason, None))
                    } else {
                        let reason = verify::unchecked_reason(why).to_owned();
                        Err((RefusalCause::Unchecked, reason, None))
                    }
                }
                Some((_, Some(error))) if Blame::of_unchecked(error.why) == Blame::Person => {
                    steps.push(NewStepResult::new(
                        Stage::Place,
                        JobStep::Verify,
                        StepOutcome::Failed,
                        cannot_read(&error),
                    ));
                    return Placing::Failed(steps);
                }
                Some((index, Some(error))) => {
                    let path = &pieces[index].0;
                    shown_name.clone_from(&shown_names[index]);
                    // On disk: the client lists the size the file should have.
                    let size = tokio::fs::metadata(path)
                        .await
                        .map_or(0, |metadata| metadata.len());
                    Err((
                        RefusalCause::Verify,
                        format!("{}: {error}", verify::unchecked_reason(error.why)),
                        Incomplete::of_unchecked(error.why, size, error.declared_bytes),
                    ))
                }
            };
            let mut no_better = false;
            let checked = checked.and_then(|(reason, quality, measured)| {
                // A pick comes with no Profile: it is taken in any language (4.8).
                if let Some(why) = profile.and_then(|_| wrong_language(&languages, &read)) {
                    return Err((RefusalCause::WrongLanguage, why, None));
                }
                let short = profile.and_then(|profile| {
                    falls_short(
                        profile,
                        &inputs,
                        &part_ids,
                        claim,
                        (&languages, release_in, &release.indexer_id, &order),
                        (&quality, measured),
                        title.kind,
                    )
                });
                match short {
                    Some(Short::BelowClaim(why)) => Err((RefusalCause::BelowClaim, why, None)),
                    Some(Short::NoBetter(why)) => {
                        no_better = true;
                        Err((RefusalCause::NotBetter, why, None))
                    }
                    None => {
                        let (held, listed) = lengths.of(&part_ids);
                        // As the language, a pick is placed anyway (4.8).
                        let judged = profile.filter(|_| all_read);
                        match judged.and_then(|_| matching_refusal(&matching, &read, held, listed))
                        {
                            Some((cause, why)) => Err((cause, why, None)),
                            None => Ok(reason),
                        }
                    }
                }
            });
            tracing::debug!(
                %job_id,
                file = %file_name,
                judged_bytes,
                own_bytes,
                running = ?file_running,
                unchecked = ?unchecked_why,
                refused = checked.as_ref().err().map(|(cause, ..)| cause.as_str()),
                "verified a video"
            );
            match checked {
                Ok(reason) => {
                    steps.push(NewStepResult::new(
                        Stage::Place,
                        JobStep::Verify,
                        StepOutcome::Ok,
                        format!("{file_name}: {reason}"),
                    ));
                }
                // A pack's other videos still place: only this one's Parts keep their files.
                Err((_, reason, _)) if no_better => {
                    let mut reason = format!("{shown_name}: {reason}");
                    if wanted.len() > 1 {
                        reason = format!("{}: {reason}", labels.join(", "));
                    }
                    steps.push(NewStepResult::new(
                        Stage::Place,
                        JobStep::Verify,
                        StepOutcome::Rejected,
                        reason.clone(),
                    ));
                    no_better_parts.push((part_ids, reason));
                    continue;
                }
                Err((cause, reason, incomplete)) => {
                    let reason = format!("{shown_name}: {reason}");
                    steps.push(NewStepResult::new(
                        Stage::Place,
                        JobStep::Verify,
                        StepOutcome::Rejected,
                        reason.clone(),
                    ));
                    let compared =
                        file_compared(cause, &read, own_bytes, || lengths.facts(&part_ids));
                    let mut refusing = refused(Stage::Place, &wanted, (cause, reason), steps);
                    if let Placing::Refuse(refusing) = &mut refusing {
                        refusing.incomplete = incomplete.map(|why| (shown_name, why));
                        refusing.compared = compared.map(Box::new);
                    }
                    return refusing;
                }
            }
            for (index, (path, piece)) in pieces.into_iter().enumerate() {
                verified.push((
                    path,
                    parts.clone(),
                    parsed.clone(),
                    unchecked_why,
                    headers.get(index).cloned().unwrap_or_default(),
                    judged_bytes,
                    piece,
                ));
            }
        }
        if verified.is_empty()
            && let Some((_, reason)) = no_better_parts.first()
        {
            let refusal = (RefusalCause::NotBetter, reason.clone());
            return refused(Stage::Place, &wanted, refusal, steps);
        }
        // The last point that places nothing: once placing starts, it ends and is recorded.
        if stop.load(Ordering::Relaxed) {
            return Placing::Canceled;
        }
        let mut media_files = Vec::new();
        let mut waiting_pieces: Vec<WaitingPiece> = Vec::new();
        let mut went = false;
        let naming = self.inner.library_config.naming();
        for (path, parts, parsed, unchecked_why, (header, tracks), judged_bytes, piece) in verified
        {
            let existing = {
                let (part, id) = (parts[0].clone(), media_path_id.clone());
                let guard = guard.clone();
                self.inner
                    .store
                    .call(move |c| {
                        media_file::existing_folder(c, &part, &id, |file| guard.there(file))
                    })
                    .await
                    .unwrap_or_else(|error| {
                        tracing::warn!(%error, "reading where a title's files are");
                        None
                    })
            };
            // Moved away and not found again, the scan refused: placed as for a Part
            // with no file, rather than in a folder made again.
            let existing = match existing {
                Some(folder) if !is_dir(&media_path.path, &folder).await => None,
                existing => existing,
            };
            let placed_path = match path.extension().and_then(|e| e.to_str()) {
                Some(extension) => naming::placed_path(
                    &naming,
                    title,
                    &parts,
                    &parsed,
                    extension,
                    existing.as_ref(),
                )
                .map_err(|error| error.to_string()),
                None => Err(format!("{} has no extension", path.display())),
            };
            let placed_path = match (placed_path, piece) {
                (Ok(placed_path), Some((joined, number))) => {
                    naming::piece_path(&placed_path, joined, number)
                }
                (Ok(placed_path), None) => placed_path,
                (Err(reason), _) => {
                    steps.push(NewStepResult::new(
                        Stage::Place,
                        JobStep::Naming,
                        StepOutcome::Failed,
                        reason,
                    ));
                    continue;
                }
            };
            let holding = (job_id.clone(), media_path_id.clone(), placed_path.clone());
            let recorded = self
                .inner
                .store
                .call(move |c| {
                    let (job, id, at) = (holding.0.as_str(), &holding.1, &holding.2);
                    let resumed = in_flight::named_by(c, job, id, at)?;
                    in_flight::record(c, job, id, at)?;
                    Ok(resumed)
                })
                .await;
            let resumed = match recorded {
                Ok(resumed) => resumed,
                Err(error) => {
                    steps.push(NewStepResult::new(
                        Stage::Place,
                        JobStep::Placer,
                        StepOutcome::Failed,
                        format!("recording {placed_path} before placing it: {error}"),
                    ));
                    continue;
                }
            };
            let retiring = match self
                .overwrite(
                    &guard,
                    (&media_path_id, &placed_path),
                    title,
                    (&parts, &judged),
                    &path,
                )
                .await
            {
                Overwrite::Free => None,
                Overwrite::Retire(cleared) => Some(cleared),
                Overwrite::AlreadyPlaced { bytes } => {
                    steps.push(NewStepResult::new(
                        Stage::Place,
                        JobStep::Placer,
                        StepOutcome::Ok,
                        // A take of the Release a held file came from finds it too.
                        if resumed {
                            format!("{placed_path} in {media_path_id}, placed before a restart")
                        } else {
                            format!("{placed_path} in {media_path_id}, already in place")
                        },
                    ));
                    media_files.extend(parts.iter().map(|part| NewMediaFile {
                        part_id: part.id.clone(),
                        media_path_id: media_path_id.clone(),
                        path: placed_path.clone(),
                        bytes,
                        quality: parsed.quality,
                        resolution: header.resolution(unchecked_why),
                        revision: parsed.revision,
                        unchecked: unchecked_why,
                        judged_bytes,
                        header,
                        tracks: tracks.clone(),
                        piece: piece.map(|(_, number)| number),
                    }));
                    continue;
                }
                Overwrite::Refused(reason) => {
                    steps.push(NewStepResult::new(
                        Stage::Place,
                        JobStep::Guard,
                        StepOutcome::Failed,
                        reason,
                    ));
                    continue;
                }
            };
            let mut destination = DestinationPath::new(media_path.path.join(placed_path.as_str()));
            // A piece under an old piece's name waits beside it, named as a placing file,
            // until every piece is placed: then the old pieces are replaced together.
            let mut retiring = retiring;
            let mut waiting = None;
            if piece.is_some()
                && let Some(at) = destination.placing_path(job_id)
                && let Some(cleared) = retiring.take()
            {
                let (job, recording) = (job_id.clone(), at.clone());
                let recorded = self
                    .inner
                    .store
                    .call(move |c| placing::record(c, &job, &recording))
                    .await;
                if let Err(error) = recorded {
                    steps.push(NewStepResult::new(
                        Stage::Place,
                        JobStep::Placer,
                        StepOutcome::Failed,
                        format!("recording {placed_path} before placing it: {error}"),
                    ));
                    continue;
                }
                destination = DestinationPath::new(at.clone());
                waiting = Some(WaitingPiece {
                    part: parts[0].id.clone(),
                    path: placed_path.clone(),
                    cleared,
                    at,
                });
            }
            let made = (unpacked.as_ref())
                .map(|(_, dir)| dir)
                .filter(|dir| path.starts_with(dir));
            let source = match made {
                Some(dir) => SourcePath::in_folder(dir, &path),
                None => SourcePath::in_download(save_path, &path),
            };
            let placed = match self
                .place_at(
                    job_id,
                    source,
                    destination,
                    (&guard, &media_path_id, &placed_path),
                    retiring,
                    if made.is_some() {
                        &moving
                    } else {
                        &PlacementMethod::ORDER
                    },
                )
                .await
            {
                Ok(placed) => placed,
                Err(unplaced) => {
                    if let Some(piece) = waiting {
                        self.forget_placing(piece.at).await;
                    }
                    match unplaced {
                        Unplaced::NotLoaded => {
                            went = true;
                            break;
                        }
                        Unplaced::Failed(step) => steps.push(*step),
                    }
                    continue;
                }
            };
            waiting_pieces.extend(waiting);
            steps.push(NewStepResult::new(
                Stage::Place,
                JobStep::Placer,
                StepOutcome::Ok,
                format!("{placed_path} in {media_path_id}: {}", placed.placed_as),
            ));
            for part in parts {
                media_files.push(NewMediaFile {
                    part_id: part.id.clone(),
                    media_path_id: media_path_id.clone(),
                    path: placed_path.clone(),
                    bytes: placed.bytes,
                    quality: parsed.quality,
                    resolution: header.resolution(unchecked_why),
                    revision: parsed.revision,
                    unchecked: unchecked_why,
                    judged_bytes,
                    header,
                    tracks: tracks.clone(),
                    piece: piece.map(|(_, number)| number),
                });
            }
        }
        if went || (!waiting_pieces.is_empty() && !still_loaded(&guard, &media_path_id).await) {
            // What this run placed is found in place by the next one; the waiting pieces are
            // removed, and placed again.
            let mut unplaced = held_ids.clone();
            self.replace_pieces(job_id, waiting_pieces, &mut unplaced)
                .await;
            return self.not_placed_yet(&library, &media_path).await;
        }
        // Recorded, half a film would retire the whole one it replaces. Its pieces placed
        // under new names stay on disk, named in a step.
        let mut halved: Vec<PartId> = wanted
            .iter()
            .map(|part| part.id.clone())
            .filter(|id| {
                let placed = media_files.iter().filter(|f| f.part_id == *id).count();
                placed > 0 && placed < matches.iter().filter(|m| m.part_id == *id).count()
            })
            .collect();
        let waiting_paths: Vec<LibraryPath> = waiting_pieces
            .iter()
            .map(|piece| piece.path.clone())
            .collect();
        steps.extend(
            self.replace_pieces(job_id, waiting_pieces, &mut halved)
                .await,
        );
        let left: Vec<String> = media_files
            .iter()
            .filter(|file| halved.contains(&file.part_id) && !waiting_paths.contains(&file.path))
            .map(|file| file.path.to_string())
            .collect();
        if !left.is_empty() {
            steps.push(NewStepResult::new(
                Stage::Place,
                JobStep::Placer,
                StepOutcome::Failed,
                format!(
                    "{}: placed without its other pieces, not recorded",
                    left.join(", ")
                ),
            ));
        }
        if !halved.is_empty() {
            media_files.retain(|file| !halved.contains(&file.part_id));
        }
        let unconfirmed = unconfirmed(&media_path.path, &media_files).await;
        let no_better_ids: Vec<PartId> = (no_better_parts.iter())
            .flat_map(|(ids, _)| ids.iter().cloned())
            .collect();
        let without: Vec<&Part> = wanted
            .iter()
            .filter(|part| !no_better_ids.contains(&part.id))
            .filter(|part| !media_files.iter().any(|file| file.part_id == part.id))
            .collect();
        let placing = if without.is_empty() {
            Placing::Done(Transition {
                media_files,
                placed_in: Some(media_path.path),
                unconfirmed,
                judged,
                ..ended(
                    Stage::Place,
                    JobState::Succeeded,
                    PartState::Available,
                    steps,
                )
            })
        } else {
            let unmatched_labels: Vec<String> = without
                .iter()
                .filter(|part| !matches.iter().any(|m| m.part_id == part.id))
                .map(|part| decide::label(part))
                .collect();
            // Naming or the Placer failing is not the Release's fault.
            let unmatched = unmatched_labels.len() == without.len();
            let what = match title.kind {
                Kind::Film => "this film".to_owned(),
                Kind::Show => unmatched_labels.join(", "),
            };
            let unnumbered = match title.kind {
                Kind::Film => Vec::new(),
                Kind::Show => bowerbird_library::names_no_episode(title, &files),
            };
            let mut reason = no_file_reason(&what, &unnumbered);
            if unnumbered.is_empty()
                && unmatched
                && files
                    .iter()
                    .any(|file| bowerbird_library::is_sample(&file.path))
            {
                reason.push_str(", only a sample");
            }
            // A Part that matched has its own failed step already: naming, Guard or Placer.
            if !unmatched_labels.is_empty() {
                steps.push(NewStepResult::new(
                    Stage::Place,
                    JobStep::Matcher,
                    StepOutcome::Failed,
                    reason.clone(),
                ));
            }
            let parts: Vec<PartId> = without.iter().map(|part| part.id.clone()).collect();
            if media_files.is_empty() {
                if unmatched {
                    Placing::Refuse(Refusing {
                        stage: Stage::Place,
                        parts,
                        reason,
                        cause: RefusalCause::NoVideo,
                        steps,
                        placed: None,
                        incomplete: None,
                        compared: None,
                        link: false,
                        remove_now: false,
                    })
                } else {
                    Placing::Failed(steps)
                }
            } else {
                // The placed Parts are recorded and go `available`.
                let placed = Transition {
                    media_files,
                    placed_in: Some(media_path.path),
                    unconfirmed,
                    judged,
                    ..ended(Stage::Place, JobState::Failed, PartState::Missing, steps)
                };
                if unmatched {
                    Placing::Refuse(Refusing {
                        stage: Stage::Place,
                        parts,
                        reason,
                        cause: RefusalCause::NoVideo,
                        steps: Vec::new(),
                        placed: Some(placed),
                        incomplete: None,
                        compared: None,
                        link: false,
                        remove_now: false,
                    })
                } else {
                    Placing::Done(placed)
                }
            }
        };
        refuse_no_better(placing, no_better_parts, &held_ids)
    }
}

impl Engine {
    /// The Media path went while a file was about to be placed there: keeps that it is not
    /// loaded, unless a look now finds it is, and the Job goes on at once.
    async fn not_placed_yet(&self, library: &Library, media_path: &MediaPath) -> Placing {
        if let Err(error) = self.look(library, media_path, Duration::ZERO).await {
            tracing::error!(media_path = %media_path.id, %error, "looking at a media path");
        }
        Placing::NotLoaded
    }

    /// The `download_folder` of the Media path the Title's files go to, or why there is none. The
    /// Title is read again: a Tag saved while the torrent file was fetched counts.
    async fn download_folder(&self, title: &Title) -> Result<PathBuf, String> {
        let id = title.id.clone();
        let now = self.inner.store.call(move |c| want::title(c, &id)).await;
        let (library, choice) = self
            .choose_media_path(now.as_ref().unwrap_or(title))
            .await?;
        (library.media_path(&choice.media_path_id))
            .and_then(MediaPath::own_download_folder)
            .map(Path::to_owned)
            .ok_or_else(|| NO_DOWNLOAD_FOLDER.to_owned())
    }

    /// The Library and the Media path the Title's files go to, or why there is none.
    pub(crate) async fn choose_media_path(
        &self,
        title: &Title,
    ) -> Result<(Library, MediaPathChoice), String> {
        let id = title.id.clone();
        let placed = match self
            .inner
            .store
            .call(move |connection| want::media_paths_of_title(connection, &id))
            .await
        {
            Ok(placed) => placed,
            Err(error) => {
                tracing::warn!(%error, title_id = %title.id, "reading where a title's files are");
                TitleMediaPaths::default()
            }
        };
        let library = self
            .inner
            .library_config
            .library()
            .ok_or_else(|| "no library in config".to_owned())?;
        let choice = bowerbird_library::media_path_choice::choose(&library, title, &placed)
            .ok_or_else(|| bowerbird_library::media_path_choice::none_takes(title))?;
        Ok((library, choice))
    }

    /// Takes the Title out of the Library and cancels its Want. Its files are deleted only
    /// when `delete_files_of_removed_titles` permits, and then only its media files: subtitles,
    /// artwork and folders stay. Their rows stay, marked gone, as history. A file the Guard
    /// refuses stays on disk and is named in `kept`; the Title is removed all the same.
    /// With deleting, the whole removal is refused, plan too, while a Media path of its files
    /// may not be mounted.
    /// A plan changes nothing and says what removing would do. In Shadow, a removal that would
    /// delete files is refused, plan too.
    /// An apply refuses without its plan's `deletes_files`, and when deleting has changed since.
    /// Refused, plan too, while a Download of it is moving into the Library.
    pub async fn remove_title(
        &self,
        title_id: TitleId,
        commit: want::Commit,
        by: String,
        shown_deletes: Option<bool>,
    ) -> Result<TitleRemoval, OperationError> {
        let plan = commit == want::Commit::Plan;
        let delete = self.inner.storage.get().delete_files_of_removed_titles;
        let shadow = self.inner.mode.is_shadow();
        if !plan {
            deletes_as_planned(shown_deletes, delete, "remove again")?;
        }
        // A plan changes nothing, so it does not scan.
        let files_not_found = if delete {
            self.find_moved(&title_id, !plan && !shadow).await?
        } else {
            Vec::new()
        };
        let library_config = self.inner.library_config.clone();
        let unplaceable_of = self.unplaceable_of();
        let hit_and_runs = self.hit_and_runs();
        let (title, hit_and_run, files, cleared, kept, logged, removed) = self
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                if !want::moving(&transaction, &unplaceable_of, &title_id)?.is_empty() {
                    return Err(StoreError::Conflict(want::MOVING.into()));
                }
                // Read before want::remove_title so plan and apply count the same files;
                // that holds only while canceling a Want leaves media_file rows alone.
                let live = media_file::live_of_title(&transaction, &title_id)?;
                let mut files: Vec<MediaFile> = Vec::new();
                for file in &live {
                    if !files
                        .iter()
                        .any(|f| f.media_path_id == file.media_path_id && f.path == file.path)
                    {
                        files.push(file.clone());
                    }
                }
                if delete && shadow && !files.is_empty() {
                    return Ok(Err(OperationError::new(
                        ErrorKind::Conflict,
                        "Shadow deletes no files",
                    )
                    .with_hint(
                        "turn storage.delete_files_of_removed_titles off, then remove again",
                    )));
                }
                let going: Vec<MediaFileId> = live.iter().map(|f| f.id.clone()).collect();
                let ClearedFiles {
                    cleared,
                    deleted,
                    kept,
                    ..
                } = if delete {
                    match clear_files(&transaction, &library_config, &files, &going)? {
                        Ok(cleared) => cleared,
                        Err(refused) => return Ok(Err(refused)),
                    }
                } else {
                    ClearedFiles::default()
                };
                let title = want::title(&transaction, &title_id)?;
                let stopped = hit_and_runs.of_title(&transaction, &title_id, |_, _| Ok(true))?;
                // Removed already: a repeat changes nothing and logs nothing.
                if plan || title.removed {
                    let removes = !title.removed;
                    return Ok(Ok((
                        title,
                        stopped,
                        files,
                        cleared,
                        kept,
                        Vec::new(),
                        removes,
                    )));
                }
                let (_, mut logged) = want::remove_title(&transaction, &title_id, &by)?;
                if delete {
                    for file in &files {
                        media_file::mark_gone(
                            &transaction,
                            &file.media_path_id,
                            std::slice::from_ref(&file.path),
                        )?;
                    }
                    // Nothing is on disk: asked for again, every Part is fetched anew.
                    for part in want::parts(&transaction, &title_id)? {
                        want::set_part_state(&transaction, &part.id, PartState::Skipped)?;
                    }
                }
                let title = want::title(&transaction, &title_id)?;
                let event = Event::TitleRemoved {
                    by,
                    title: title.clone(),
                    files_deleted: delete,
                    files: deleted,
                    kept: kept.clone(),
                };
                logged.push(bowerbird_core::store::event_log::append(
                    &transaction,
                    &event,
                )?);
                transaction.commit()?;
                for file in &cleared {
                    delete_cleared(file);
                }
                Ok(Ok((title, stopped, files, cleared, kept, logged, true)))
            })
            .await??;
        for event in logged {
            self.inner.bus.publish(event);
        }
        let change = removed.then(|| match cleared.len() {
            0 => "removed".to_owned(),
            1 => "removed · 1 file deleted".to_owned(),
            n => format!("removed · {n} files deleted"),
        });
        Ok(TitleRemoval {
            title,
            files: u32::try_from(files.len()).unwrap_or(u32::MAX),
            deletes_files: delete,
            kept,
            files_not_found,
            hit_and_run,
            applied: !plan,
            change,
        })
    }

    /// `file.keep`, with [`bowerbird_library::doctor::keep`]'s rules. Dropped files are
    /// deleted while `storage.delete_files_of_removed_titles` is on, so it is refused in Shadow then, as
    /// a removal is. A plan checks and changes nothing. An apply refuses without its plan's
    /// `deletes_files`, and when deleting has changed since. Returns the kept file's Title.
    pub async fn keep_file(
        &self,
        kept: bowerbird_library::doctor::FileAt,
        dropped: Vec<bowerbird_library::doctor::FileAt>,
        commit: want::Commit,
        by: String,
        shown_deletes: Option<bool>,
    ) -> Result<TitleId, OperationError> {
        let plan = commit == want::Commit::Plan;
        let delete = self.inner.storage.get().delete_files_of_removed_titles;
        if !plan {
            deletes_as_planned(shown_deletes, delete, "keep again")?;
        }
        if delete && self.inner.mode.is_shadow() {
            return Err(
                OperationError::new(ErrorKind::Conflict, "Shadow deletes no files")
                    .with_hint("turn storage.delete_files_of_removed_titles off, then keep again"),
            );
        }
        let library_config = self.inner.library_config.clone();
        let reader = Arc::clone(&self.inner.plugins.container_reader);
        let read = bowerbird_library::doctor::read_kept(reader.as_ref(), &library_config, &kept);
        let read = read.await;
        let (title_id, logged) = (self.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                let Some(library) = library_config.library() else {
                    return Ok(Err("no library in config".to_owned()));
                };
                let guard = delete
                    .then(|| Guard::new(&transaction, library.clone(), &library_config))
                    .transpose()?;
                let kept_at = kept.clone();
                let done = match bowerbird_library::doctor::keep(
                    &transaction,
                    &library,
                    guard.as_ref(),
                    &kept,
                    &read,
                    &dropped,
                    &by,
                )? {
                    Ok(done) => done,
                    Err(refused) => return Ok(Err(refused)),
                };
                let Some(title_id) = done.title_id.clone() else {
                    return Ok(Err("neither file is in the library".to_owned()));
                };
                if plan {
                    return Ok(Ok((title_id, Vec::new())));
                }
                let mut logged = done.logged;
                let event = Event::TitleDeduplicated {
                    by: by.clone(),
                    title: want::title(&transaction, &title_id)?,
                    media_path_id: kept_at.media_path_id,
                    path: kept_at.path.as_str().to_owned(),
                    dropped: dropped
                        .iter()
                        .map(|at| at.path.as_str().to_owned())
                        .collect(),
                    files_deleted: delete,
                    files: (dropped.iter().filter(|_| delete))
                        .filter_map(|at| {
                            let media_path = library.media_path(&at.media_path_id)?;
                            Some(media_path.path.join(at.path.as_str()))
                        })
                        .collect(),
                };
                logged.push(bowerbird_core::store::event_log::append(
                    &transaction,
                    &event,
                )?);
                for removed in &done.removed {
                    let event = Event::TitleRemoved {
                        by: by.clone(),
                        title: want::title(&transaction, removed)?,
                        files_deleted: delete,
                        files: Vec::new(),
                        kept: Vec::new(),
                    };
                    logged.push(bowerbird_core::store::event_log::append(
                        &transaction,
                        &event,
                    )?);
                }
                transaction.commit()?;
                for file in &done.cleared {
                    delete_cleared(file);
                }
                Ok(Ok((title_id, logged)))
            })
            .await?
            .map_err(|refused| OperationError::new(ErrorKind::Conflict, refused))?;
        for event in logged {
            self.inner.bus.publish(event);
        }
        Ok(title_id)
    }

    /// A tidy script may have moved the Title's files since the last scan. When a live
    /// file is not at its path, one scan of its Media path (every Media path when the missing
    /// files span several) moves its record to where it is, so what follows acts on the file
    /// there. Without `scan`, only says which are not found. Returns, as recorded, the files
    /// still not found: gone, or the scan refused.
    pub(crate) async fn find_moved(
        &self,
        title_id: &TitleId,
        scan: bool,
    ) -> Result<Vec<LibraryPath>, OperationError> {
        let (_, missing) = self.live_and_missing(title_id).await?;
        if missing.is_empty() || !scan {
            return Ok(paths_of(&missing));
        }
        let missing_count = missing.len();
        let media_paths: BTreeSet<&MediaPathId> =
            missing.iter().map(|file| &file.media_path_id).collect();
        let input = LibraryScanInput {
            media_path_id: match media_paths.into_iter().collect::<Vec<_>>()[..] {
                [one] => Some(one.clone()),
                _ => None,
            },
            ..LibraryScanInput::default()
        };
        if let Err(error) = self.inner.scan.scan(input).await {
            tracing::info!(%title_id, %error, "a scan for moved files was refused");
        }
        let (live, still) = self.live_and_missing(title_id).await?;
        let found = |file: &MediaFile| {
            live.iter().any(|row| row.id == file.id) && !still.iter().any(|row| row.id == file.id)
        };
        let lost: Vec<MediaFile> = missing.into_iter().filter(|file| !found(file)).collect();
        tracing::debug!(%title_id, missing = missing_count, lost = lost.len(), "scanned for moved files");
        Ok(paths_of(&lost))
    }

    /// The Title's live files, and those of them not at their path.
    async fn live_and_missing(
        &self,
        title_id: &TitleId,
    ) -> Result<(Vec<MediaFile>, Vec<MediaFile>), OperationError> {
        let id = title_id.clone();
        let live = self
            .inner
            .store
            .call(move |c| media_file::live_of_title(c, &id))
            .await?;
        let Some(library) = self.inner.library_config.library() else {
            return Ok((live, Vec::new()));
        };
        let checked = live.clone();
        let missing = bowerbird_core::blocking(move || {
            checked
                .into_iter()
                .filter(|file| {
                    library.media_path(&file.media_path_id).is_some_and(|m| {
                        !missing_from_disk(&m.path, vec![file.path.clone()]).is_empty()
                    })
                })
                .collect()
        })
        .await?;
        Ok((live, missing))
    }

    /// Where the files are on disk, once each, for an Event. A file whose Media path is no
    /// longer in Config is left out.
    fn absolute<'a>(
        &self,
        files: impl Iterator<Item = (&'a MediaPathId, &'a str)>,
    ) -> Vec<PathBuf> {
        let Some(library) = self.inner.library_config.library() else {
            return Vec::new();
        };
        let mut absolute = Vec::new();
        for (media_path_id, path) in files {
            if let Some(media_path) = library.media_path(media_path_id) {
                let path = media_path.path.join(path);
                if !absolute.contains(&path) {
                    absolute.push(path);
                }
            }
        }
        absolute
    }

    /// Drops the record of a placing file once it is gone; one the Placer could not
    /// remove stays recorded for [`Self::remove_placing_leftovers`].
    async fn forget_placing(&self, temp: PathBuf) {
        let gone = tokio::task::spawn_blocking({
            let temp = temp.clone();
            move || {
                std::fs::symlink_metadata(&temp)
                    .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
            }
        })
        .await
        .unwrap_or(false);
        if gone
            && let Err(error) = self
                .inner
                .store
                .call(move |c| placing::forget(c, &temp))
                .await
        {
            tracing::warn!(%error, "forgetting a placement's placing file");
        }
    }

    /// Removes the placing files placements recorded and a crash left in the Library.
    /// Only at startup, before the worker places anything: none is in use.
    pub async fn remove_placing_leftovers(&self) {
        let recorded = match self.inner.store.call(|c| placing::all(c)).await {
            Ok(recorded) => recorded,
            Err(error) => {
                tracing::error!(%error, "reading placements' placing files");
                return;
            }
        };
        if !recorded.is_empty() {
            tracing::debug!(
                files = recorded.len(),
                "removing placing files a crash left"
            );
        }
        let library = self.inner.library_config.library();
        for (job_id, temp) in recorded {
            let media_path = (library.iter())
                .flat_map(|library| &library.media_paths)
                .map(|media_path| media_path.path.as_path())
                .find(|path| temp.starts_with(path));
            let on = media_path.or(temp.parent()).unwrap_or(&temp);
            // Asked first, not given up on: the same Job may be writing that file by the time the
            // disk answers.
            if self.folder_answers(on).await.is_none() {
                continue;
            }
            let removing = temp.clone();
            let removed = tokio::task::spawn_blocking(move || placing::remove(&job_id, &removing))
                .await
                .unwrap_or_else(|error| Err(std::io::Error::other(error)));
            match removed {
                Ok(()) => {
                    let forgetting = temp.clone();
                    if let Err(error) = self
                        .inner
                        .store
                        .call(move |c| placing::forget(c, &forgetting))
                        .await
                    {
                        tracing::warn!(%error, "forgetting a placement's placing file");
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, path = %temp.display(), "removing a placement's placing file a crash left");
                }
            }
        }
    }

    /// Removes `job`'s Unpack folder from every Media path, or with `None`, every one there and
    /// every Move to copy's folder: only at startup, before the worker places anything, when
    /// any is a crash's leftover.
    pub async fn remove_unpack_folders(&self, job: Option<&JobId>) {
        let Some(library) = self.inner.library_config.library() else {
            return;
        };
        let mut roots = Vec::new();
        for media_path in library.media_paths {
            // Asked first, not given up on: a later removal could take a running Job's folder.
            if self.folder_answers(&media_path.path).await.is_some() {
                roots.push(media_path.path);
            }
        }
        let job = job.cloned();
        let removed = tokio::task::spawn_blocking(move || {
            for root in &roots {
                let dirs: Vec<PathBuf> = match &job {
                    Some(job) => vec![root.join(unpack_folder_name(job))],
                    // Not mounted, or unreadable: nothing of ours can be there either.
                    None => std::fs::read_dir(root)
                        .into_iter()
                        .flatten()
                        .filter_map(Result::ok)
                        .filter(|entry| {
                            let name = entry.file_name();
                            is_unpack_folder_name(&name)
                                || crate::moving::is_move_folder_name(&name)
                        })
                        .map(|entry| entry.path())
                        .collect(),
                };
                for dir in dirs {
                    if let Err(error) = confined::remove_dir_all(root, &dir) {
                        tracing::warn!(%error, path = %dir.display(), "removing an unpack folder");
                    }
                }
            }
        })
        .await;
        if let Err(error) = removed {
            tracing::error!(%error, "removing unpack folders");
        }
    }

    /// The Guard's word on what is at `placed_path`.
    async fn overwrite(
        &self,
        guard: &Guard,
        (media_path_id, placed_path): (&MediaPathId, &LibraryPath),
        title: &Title,
        (parts, judged): (&[&Part], &JudgedFiles),
        source: &Path,
    ) -> Overwrite {
        let (guard, id, at) = (guard.clone(), media_path_id.clone(), placed_path.clone());
        let title_id = title.id.clone();
        let parts: Vec<PartId> = parts.iter().map(|part| part.id.clone()).collect();
        let (judged, source) = (judged.clone(), source.to_owned());
        let checked = self
            .inner
            .store
            .call(move |c| {
                let own = (&parts[..], &judged);
                guard::overwrite(c, &guard, &id, &at, &title_id, own, &source)
            })
            .await;
        checked
            .unwrap_or_else(|error| Overwrite::Refused(format!("checking {placed_path}: {error}")))
    }

    /// Renames each Part's waiting pieces over its old pieces, all or none
    /// ([`guard::replace_all`]), unless the Part is in `unplaced`; a Part whose old pieces
    /// stay joins it. Every waiting file left is removed.
    async fn replace_pieces(
        &self,
        job_id: &JobId,
        waiting: Vec<WaitingPiece>,
        unplaced: &mut Vec<PartId>,
    ) -> Vec<NewStepResult> {
        let mut steps = Vec::new();
        let left: Vec<PathBuf> = waiting.iter().map(|piece| piece.at.clone()).collect();
        let mut by_part: BTreeMap<PartId, Vec<(Cleared, PathBuf)>> = BTreeMap::new();
        for piece in waiting {
            by_part
                .entry(piece.part)
                .or_default()
                .push((piece.cleared, piece.at));
        }
        for (part, pieces) in by_part {
            if unplaced.contains(&part) {
                continue;
            }
            let replaced = tokio::task::spawn_blocking(move || guard::replace_all(&pieces))
                .await
                .unwrap_or_else(|error| Err(std::io::Error::other(error)));
            if let Err(error) = replaced {
                let step = if error.kind() == std::io::ErrorKind::AlreadyExists {
                    JobStep::Guard
                } else {
                    JobStep::Placer
                };
                steps.push(NewStepResult::new(
                    Stage::Place,
                    step,
                    StepOutcome::Failed,
                    format!("replacing the old pieces: {error}"),
                ));
                unplaced.push(part);
            }
        }
        for at in left {
            let (job, removing) = (job_id.clone(), at.clone());
            let removed =
                tokio::task::spawn_blocking(move || placing::remove(&job, &removing)).await;
            if let Ok(Err(error)) = removed {
                tracing::warn!(%error, path = %at.display(), "removing a waiting piece");
            }
            self.forget_placing(at).await;
        }
        steps
    }

    /// Records the placing file, then places `source`. The Parts' own file under the same
    /// name is replaced by one rename once the new file is written, so a failure keeps it.
    /// Whether the Media path is loaded is asked again once the file is written: nothing takes
    /// its final name in one that is not.
    async fn place_at(
        &self,
        job_id: &JobId,
        source: SourcePath,
        destination: DestinationPath,
        (guard, media_path_id, placed_path): (&Guard, &MediaPathId, &LibraryPath),
        retiring: Option<Cleared>,
        methods: &[PlacementMethod],
    ) -> Result<Placed, Unplaced> {
        let failed_step = |reason: String| {
            NewStepResult::new(Stage::Place, JobStep::Placer, StepOutcome::Failed, reason)
        };
        let temp = destination.placing_path(job_id);
        if let Some(temp) = temp.clone() {
            let job_id = job_id.clone();
            self.inner
                .store
                .call(move |c| placing::record(c, &job_id, &temp))
                .await
                .map_err(|error| {
                    failed_step(format!(
                        "recording {placed_path} before placing it: {error}"
                    ))
                })?;
        }
        let replacing = retiring.is_some();
        let retire: Retire = {
            let (guard, id) = (guard.clone(), media_path_id.clone());
            Box::new(move |placing: &Path| {
                if !guard.still_loaded(&id) {
                    return Err(std::io::Error::other("the media path is not loaded"));
                }
                match retiring {
                    Some(cleared) => guard::replace(&cleared, placing),
                    None => Ok(false),
                }
            })
        };
        let placed = self
            .inner
            .plugins
            .placer
            .place(source.clone(), destination, job_id, methods, Some(retire))
            .await;
        if let Some(temp) = temp {
            self.forget_placing(temp).await;
        }
        tracing::debug!(
            %job_id,
            source = %source.as_path().display(),
            destination = %placed_path,
            replacing,
            method = placed.as_ref().ok().map(|placed| placed.method.as_str()),
            placed_as = placed.as_ref().ok().map(|placed| placed.placed_as.as_str()),
            fell_back = placed.as_ref().ok().map(|placed| placed.fell_back.len()),
            "exception.type" = placed.as_ref().err().map(|error| error.kind.as_str()),
            "placed a file"
        );
        let error = match placed {
            Ok(placed) => return Ok(placed),
            Err(error) => error,
        };
        if !still_loaded(guard, media_path_id).await {
            return Err(Unplaced::NotLoaded);
        }
        // A file came to the destination after the Guard's check: the Guard's to explain,
        // and a person's to settle.
        if error.kind == ErrorKind::Conflict {
            let step = NewStepResult::failed(Stage::Place, JobStep::Guard, error);
            return Err(step.into());
        }
        let step = self.not_placed(media_path_id, source.as_path(), error);
        Err(step.await.into())
    }

    /// After a film is placed, a `videos_beside` Warning names the other videos in the new
    /// file's folder that may be other films: an upgrade deletes only the Part's own
    /// files, so a person decides on the rest. A length that cannot be read counts as a
    /// film's. Loose at the Media path, everything is beside it, so nothing is named.
    async fn warn_beside(&self, title: &Title, file: &NewMediaFile) -> Result<(), StoreError> {
        let Some(media_path) = self
            .inner
            .library_config
            .library()
            .and_then(|library| library.media_path(&file.media_path_id).cloned())
        else {
            return Ok(());
        };
        let Some((folder, placed)) = file.path.as_str().rsplit_once('/') else {
            return Ok(());
        };
        let dir = media_path.path.join(folder);
        let names = tokio::task::spawn_blocking(move || {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                return Vec::new();
            };
            entries
                .filter_map(|entry| entry.ok())
                .filter(|entry| entry.file_type().is_ok_and(|t| t.is_file()))
                .filter_map(|entry| entry.file_name().into_string().ok())
                // As a scan: macOS puts a hidden `._` file beside each one on exFAT.
                .filter(|name| !name.starts_with('.'))
                .filter(|name| bowerbird_library::is_main_video(Path::new(name)))
                .collect::<Vec<String>>()
        })
        .await
        .unwrap_or_default();
        let mut beside = Vec::new();
        for name in names {
            if name == placed {
                continue;
            }
            let path = LibraryPath::new(format!("{folder}/{name}"));
            // Another Title's file is where it belongs.
            let (media_path_id, at) = (file.media_path_id.clone(), path.clone());
            let holders = self
                .inner
                .store
                .call(move |c| media_file::live_at(c, &media_path_id, &at))
                .await?;
            if holders.iter().any(|part_id| *part_id != file.part_id) {
                continue;
            }
            let read = self
                .inner
                .plugins
                .container_reader
                .read(&media_path.path.join(path.as_str()))
                .await;
            let short =
                matches!(read, Ok(Some(Container { duration: Some(d), .. })) if d < FEATURE_LENGTH);
            if !short {
                beside.push(name);
            }
        }
        if beside.is_empty() {
            return Ok(());
        }
        beside.sort();
        let message = format!(
            "{}: placed beside {}: {}",
            title.name,
            if beside.len() == 1 {
                "1 video".to_owned()
            } else {
                format!("{} videos", beside.len())
            },
            beside.join(", ")
        );
        let new = NewWarning {
            part_ids: vec![file.part_id.clone()],
            paths: beside
                .iter()
                .map(|name| format!("{folder}/{name}"))
                .collect(),
            ..NewWarning::new(
                WarningKind::VideosBeside,
                Subject::Title(title.id.clone()),
                message,
            )
        };
        let logged = self
            .inner
            .store
            .call(move |c| {
                let open = warning::open_about(c, &new.subject, new.kind)?;
                if let Some(same) = open.iter().find(|w| w.message == new.message) {
                    return warning::again(c, &same.id);
                }
                warning::raise(c, &new).map(Some)
            })
            .await?;
        if let Some(logged) = logged {
            self.inner.bus.publish(logged);
        }
        Ok(())
    }
}

async fn is_dir(media_path: &Path, folder: &naming::ExistingFolder) -> bool {
    let (naming::ExistingFolder::Folder(folder) | naming::ExistingFolder::Show(folder)) = folder;
    tokio::fs::metadata(media_path.join(folder.as_str()))
        .await
        .is_ok_and(|metadata| metadata.is_dir())
}

/// Once each: a file holding two episodes has a row for each.
fn paths_of(files: &[MediaFile]) -> Vec<LibraryPath> {
    let mut seen: Vec<(&MediaPathId, &LibraryPath)> = Vec::new();
    for file in files {
        if !seen.contains(&(&file.media_path_id, &file.path)) {
            seen.push((&file.media_path_id, &file.path));
        }
    }
    seen.into_iter().map(|(_, path)| path.clone()).collect()
}

/// [`Guard::still_loaded`], off the runtime.
async fn still_loaded(guard: &Guard, media_path_id: &MediaPathId) -> bool {
    let (guard, id) = (guard.clone(), media_path_id.clone());
    (tokio::task::spawn_blocking(move || guard.still_loaded(&id)).await).unwrap_or(false)
}

/// The Parts of `placed` with a file the disk did not confirm, each with why. One placed before
/// a restart is asked about too.
async fn unconfirmed(media_path: &Path, placed: &[NewMediaFile]) -> BTreeMap<PartId, String> {
    let mut unconfirmed = BTreeMap::new();
    for file in placed {
        let (root, new) = (media_path.to_owned(), media_path.join(file.path.as_str()));
        let confirmed = tokio::task::spawn_blocking(move || guard::confirm(&root, &new))
            .await
            .unwrap_or_else(|error| Err(io::Error::other(error)));
        if let Err(error) = confirmed {
            let why = format!("the disk did not confirm the new file: {error}");
            unconfirmed.insert(file.part_id.clone(), why);
        }
    }
    unconfirmed
}

/// What [`clear_files`] lets go.
#[derive(Default)]
pub(crate) struct ClearedFiles {
    pub(crate) cleared: Vec<Cleared>,
    /// The recorded size of each of `cleared`, in its order.
    pub(crate) bytes: Vec<u64>,
    /// Those of `cleared`, under the Media path as configured, not resolved: a Sink's path
    /// mappings name the configured path.
    pub(crate) deleted: Vec<PathBuf>,
    /// Those the Guard refused, each with why.
    pub(crate) kept: Vec<String>,
    /// The files whose rows go: all but `kept`, so also those not on disk.
    pub(crate) gone: Vec<MediaFile>,
}

/// Asks the Guard for each of `files`, one row per file; `going` are all the rows that go. The
/// caller marks the rows gone, commits, then calls [`delete_cleared`]. Refused whole while a
/// Media path of them is not loaded.
pub(crate) fn clear_files(
    transaction: &rusqlite::Connection,
    library_config: &LibraryConfig,
    files: &[MediaFile],
    going: &[MediaFileId],
) -> Result<Result<ClearedFiles, OperationError>, StoreError> {
    let mut all = ClearedFiles::default();
    let Some(library) = library_config.library() else {
        let refused = |file: &MediaFile| format!("{}: no library in config", file.path);
        all.kept = files.iter().map(refused).collect();
        return Ok(Ok(all));
    };
    let guard = Guard::new(transaction, library.clone(), library_config)?;
    if let Some(refused) = refuse_absent(&guard, files) {
        return Ok(Err(refused));
    }
    for file in files {
        match guard::clear(transaction, &guard, &file.id, &file.part_id, going)? {
            Clearance::Delete(cleared) => {
                all.deleted.extend(
                    library
                        .media_path(&file.media_path_id)
                        .map(|m| m.path.join(file.path.as_str())),
                );
                all.cleared.push(cleared);
                all.bytes.push(file.bytes);
            }
            Clearance::Keep => {}
            Clearance::Refused(reason) => {
                all.kept.push(reason);
                continue;
            }
        }
        all.gone.push(file.clone());
    }
    Ok(Ok(all))
}

/// What letting go of some of a Title's Parts takes with it. Nothing has changed yet.
pub(crate) struct PartsToClear {
    parts: Vec<Part>,
    live: Vec<MediaFile>,
    pub(crate) files: ClearedFiles,
    /// Files that also hold a Part not picked, so they stay.
    pub(crate) shared: Vec<LibraryPath>,
}

fn is_same_file(a: &MediaFile, b: &MediaFile) -> bool {
    a.media_path_id == b.media_path_id && a.path == b.path
}

/// Asks the Guard for the files of the Title's Parts `of` picks, each once. Refused whole as
/// [`clear_files`] is.
pub(crate) fn parts_to_clear(
    transaction: &rusqlite::Connection,
    library_config: &LibraryConfig,
    title_id: &TitleId,
    of: impl Fn(&Part) -> bool,
) -> Result<Result<PartsToClear, OperationError>, StoreError> {
    let parts: Vec<Part> = (want::parts(transaction, title_id)?.into_iter())
        .filter(|part| of(part))
        .collect();
    let live = media_file::live_of_title(transaction, title_id)?;
    let (picked, others): (Vec<&MediaFile>, Vec<&MediaFile>) =
        (live.iter()).partition(|file| parts.iter().any(|part| part.id == file.part_id));
    let going: Vec<MediaFileId> = picked.iter().map(|file| file.id.clone()).collect();
    let mut once: Vec<&MediaFile> = Vec::new();
    for file in picked {
        if !once.iter().any(|seen| is_same_file(seen, file)) {
            once.push(file);
        }
    }
    let (shared, files): (Vec<&MediaFile>, Vec<&MediaFile>) =
        (once.into_iter()).partition(|file| others.iter().any(|other| is_same_file(other, file)));
    let shared = shared.into_iter().map(|file| file.path.clone()).collect();
    let files: Vec<MediaFile> = files.into_iter().cloned().collect();
    Ok(
        clear_files(transaction, library_config, &files, &going)?.map(|files| PartsToClear {
            parts,
            live,
            files,
            shared,
        }),
    )
}

/// Lets go of them in the caller's transaction, the one that asked: their rows are marked gone, a
/// Part left without a file is neither missing nor a Warning, and a mark for cleanup without a
/// file ends. The caller commits, then deletes what is `cleared`.
pub(crate) fn let_go(
    transaction: &rusqlite::Connection,
    title_id: &TitleId,
    going: PartsToClear,
) -> Result<ClearedFiles, StoreError> {
    let PartsToClear {
        parts,
        live,
        mut files,
        shared,
    } = going;
    for file in &files.gone {
        let path = std::slice::from_ref(&file.path);
        media_file::mark_gone(transaction, &file.media_path_id, path)?;
    }
    let still = media_file::live_of_title(transaction, title_id)?;
    for part in &parts {
        let went = (live.iter()).any(|row| {
            row.part_id == part.id && files.gone.iter().any(|file| is_same_file(row, file))
        });
        if went && !still.iter().any(|file| file.part_id == part.id) {
            want::set_part_state(transaction, &part.id, PartState::Skipped)?;
        }
    }
    cleanup::settle(transaction, title_id)?;
    let why = "it also holds an episode of another season";
    let shared = shared.iter().map(|path| format!("{path}: {why}"));
    files.kept.splice(0..0, shared);
    Ok(files)
}

/// BEHAVIORS.md 8.4: removing with deleting stops whole at a Media path of `files` not loaded. Going
/// ahead would answer files deleted that are not, and drop the rows of files the next scan
/// finds again.
fn refuse_absent(guard: &Guard, files: &[MediaFile]) -> Option<OperationError> {
    let why = files
        .iter()
        .find_map(|file| guard.absent(&file.media_path_id))?;
    Some(
        OperationError::new(ErrorKind::Conflict, format!("{why}; nothing removed")).with_hint(
            format!("{}, then remove again", bowerbird_library::CHECK_MOUNTED),
        ),
    )
}

fn by_id(read: Vec<ClientDownload>) -> HashMap<ClientDownloadId, ClientDownload> {
    read.into_iter()
        .map(|download| (download.client_download_id.clone(), download))
        .collect()
}

/// What a call to the client makes of `client_unavailable`.
enum ClientSaid {
    /// Raise it, or reword the open one.
    Unavailable(ClientState, String),
    /// It answered: close it, unless it is an `error`, which a call that worked says
    /// nothing about.
    Answered,
    /// The round's list found no `error`: close it whatever it is.
    Settled,
}

impl ClientSaid {
    fn of<T>(result: &Result<T, OperationError>) -> Self {
        match result {
            Err(error) if error.kind == ErrorKind::Unavailable => {
                Self::Unavailable(ClientState::of(error), error.message.clone())
            }
            _ => Self::Answered,
        }
    }
}

/// Why no file is `what`, with the first few of the videos whose names give no episode
/// (`unnumbered`) and how many more.
fn no_file_reason(what: &str, unnumbered: &[String]) -> String {
    const SHOWN: usize = 3;
    let reason = format!("{} · no file is {what}", RefusalCause::NoVideo.as_str());
    let shown = unnumbered[..unnumbered.len().min(SHOWN)].join(", ");
    match unnumbered.len() {
        0 => reason,
        n if n > SHOWN => format!("{reason}; names no episode: {shown} and {} more", n - SHOWN),
        _ => format!("{reason}; names no episode: {shown}"),
    }
}

/// Why the client is at fault for a Download it stopped, if one in `listed` is.
fn client_stopped(listed: &[ClientDownload]) -> Option<String> {
    let mut stopped = listed
        .iter()
        .filter(|download| download.state == DownloadState::Error);
    let first = stopped.next()?;
    let said = first
        .message
        .as_ref()
        .map(|message| format!(" ({message})"))
        .unwrap_or_default();
    let more = match stopped.count() {
        0 => String::new(),
        n => format!(" and {n} more"),
    };
    Some(format!("{}{said}{more}", first.name))
}

fn lost_to<T>(stage: Stage, error: OperationError) -> Result<Option<T>, Lost> {
    match error.kind {
        ErrorKind::Unavailable => {
            tracing::warn!(%error, "download client unavailable; retrying");
            Ok(None)
        }
        ErrorKind::NotFound => Err(Lost::Gone(format!(
            "the download is gone from the client: {}",
            error.message
        ))),
        _ => Err(Lost::Stop(Stop {
            part_state: PartState::Missing,
            step: NewStepResult::failed(stage, JobStep::DownloadClient, error),
        })),
    }
}

/// Whether a failed Feed poll or search went unanswered: [`OperationError::unanswered`] with
/// no failing cause.
pub(crate) fn unanswered(error: &OperationError) -> bool {
    error.unanswered() && failing_cause(error).is_none()
}

/// A search `id` answered or failed; one its limits held back was not made.
fn count_search(id: &IndexerId) {
    metrics::counter!("bowerbird_indexer_searches_total", "indexer" => id.to_string()).increment(1);
}

/// The wait a search that failed with `error` meets at the Tracker: its limits refused the
/// call, or the site asked it to slow down.
async fn held_back(indexer: &dyn IndexerProtocol, error: &OperationError) -> Option<SearchWait> {
    if error.kind != ErrorKind::Unavailable || failing_cause(error).is_some() {
        return None;
    }
    if let Some(wait) = indexer.search_wait().await {
        return Some(wait);
    }
    // A pause shorter than the other Trackers' answers.
    Some(SearchWait {
        why: NotSearched::RateLimited,
        until: date::now_seconds().saturating_add(asked_to_wait(error)?),
    })
}

/// The wait of a search the Tracker gave no answer to at `at`.
fn asked_again(at: i64) -> SearchWait {
    SearchWait {
        why: NotSearched::Unanswered,
        until: at.saturating_add(RETRY_SECONDS),
    }
}

fn every_second() -> tokio::time::Interval {
    let mut every_second = tokio::time::interval(Duration::from_secs(1));
    every_second.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    every_second
}

/// How the lookup of a stored Title ended.
enum LookedUp {
    Refreshed,
    /// The source answered that it does not know the Title, in these words.
    NotKnown(String),
    /// Why, for any other failure: no fault of the Title's.
    Failed(String),
    /// `OperationError::held_back`, and its `retry_after`.
    HeldBack(Option<Duration>),
}

/// The seconds a failed Feed poll or search was asked to wait, with no failing cause.
pub(crate) fn asked_to_wait(error: &OperationError) -> Option<i64> {
    if error.kind != ErrorKind::Unavailable || failing_cause(error).is_some() {
        return None;
    }
    let left = error.retry_after?.as_secs();
    Some(i64::try_from(left).unwrap_or(i64::MAX))
}

/// What a failed Feed poll or search makes its Indexer failing for; none when the site is
/// merely down.
pub(crate) fn failing_cause(error: &OperationError) -> Option<FailingCause> {
    if error.kind == ErrorKind::Forbidden {
        return Some(FailingCause::Refused);
    }
    error.indexer_failing
}

/// Why a search failed, as a page says it; `wait` when a limit held it back.
fn search_failure(error: &OperationError, wait: Option<&SearchWait>) -> SearchFailure {
    if let Some(wait) = wait {
        return match wait.why {
            NotSearched::QuotaSpent => SearchFailure::QuotaSpent,
            _ => SearchFailure::RateLimited,
        };
    }
    match failing_cause(error) {
        Some(FailingCause::LinkRefused | FailingCause::Refused) => SearchFailure::Refused,
        Some(FailingCause::Changed | FailingCause::MostlyDropped) => SearchFailure::Unreadable,
        None if error.unanswered() => SearchFailure::Unanswered,
        None => SearchFailure::Failed,
    }
}

/// Parts the chosen Release leaves out start one Job on the other accepted Releases, with
/// no new search. One group, unlike the replace path's one per Part, so two Jobs
/// never take the same double. `None` when `chosen` holds every Part, or nothing else
/// fits the rest.
fn let_go_starts(job_parts: &[PartId], chosen: &Judged, judged: &[Judged]) -> Option<Starts> {
    let left: Vec<PartId> = (job_parts.iter())
        .filter(|part| !chosen.held.contains(part))
        .cloned()
        .collect();
    let offered: Vec<Release> = (judged.iter())
        .filter(|other| other.outcome == StepOutcome::Accepted)
        .filter(|other| other.held.iter().any(|part| left.contains(part)))
        .filter(|other| !other.held.iter().any(|part| chosen.held.contains(part)))
        .map(|other| other.release.clone())
        .collect();
    (!offered.is_empty()).then(|| Starts {
        groups: vec![left],
        offered,
    })
}

/// Each search of a Tracker, with the Search terms it was sent.
pub(crate) fn asked_terms(steps: &[NewStepResult]) -> Vec<SearchTerms> {
    (steps.iter())
        // Not the Releases another Job found: no Tracker was asked for them.
        .filter(|step| step.step.starts_with(INDEXER_STEP))
        .filter_map(|step| match step.detail.as_deref() {
            Some(StepDetail::Searched {
                indexer_ids,
                terms,
                releases,
                feed: false,
                failed,
            }) => Some(SearchTerms {
                indexer_id: indexer_ids.first()?.clone(),
                terms: terms.clone(),
                releases: *releases,
                failed: *failed,
            }),
            _ => None,
        })
        .collect()
}

/// The Search step for Releases a Job judges without asking for them: a Feed's, or those
/// the Job `found_by` names found.
fn offered_step(offered: &[Release], found_by: Option<&JobId>) -> NewStepResult {
    let mut from: Vec<IndexerId> = offered
        .iter()
        .map(|release| release.indexer_id.clone())
        .collect();
    from.dedup();
    let (step, reason) = match found_by {
        Some(job_id) => (
            StepName::Job(job_id.clone()),
            format!("{} releases found before", offered.len()),
        ),
        None => (
            StepName::Feed(from.clone()),
            format!("{} releases from the feed", offered.len()),
        ),
    };
    let mut step = NewStepResult::new(Stage::Search, step, StepOutcome::Ok, reason);
    step.detail = Some(Box::new(StepDetail::Searched {
        indexer_ids: from,
        releases: offered.len(),
        feed: found_by.is_none(),
        terms: None,
        failed: None,
    }));
    step
}

/// A show's Part as its Numbering names it in releases: season and number, air date, or
/// the Absolute number too. Several `held` Parts are one season (`pacing::search_groups`),
/// asked for whole; a show tagged `anime` by its name alone, since its batches are named
/// `(01-12)`, not `S01`. `parts` are all the Title's. Every show is asked for as `show`:
/// the query's fields, not its Kind, say how it is numbered.
fn search_query(title: &Title, held: &[Part], parts: &[Part]) -> SearchQuery {
    let part = held.first();
    let single = part.filter(|_| held.len() == 1);
    let air = part.and_then(|part| part.release_dates.air.clone());
    let numbering = title.numbering();
    let by_year = part.is_some_and(|part| by_year(numbering, part.season));
    let daily = numbering == Numbering::AirDate && air.is_some();
    let anime_batch = numbering == Numbering::Absolute && single.is_none();
    SearchQuery {
        kind: if title.kind.is_show() {
            Kind::Show
        } else {
            Kind::Film
        },
        name: bowerbird_core::title::release_spelling(title.bare_name()),
        year: title.year,
        ids: title.ids.clone(),
        season: part
            .and_then(|part| part.season)
            .filter(|_| !daily && !anime_batch),
        number: single
            .and_then(|part| part.number)
            .filter(|_| !daily && !by_year),
        air_date: air.filter(|_| daily),
        absolute: single
            .filter(|_| numbering == Numbering::Absolute)
            .and_then(|part| decide::absolute_number(part, parts)),
    }
}

/// A Year season: its Releases are named `S1933`, never `S1933E23`, so it is
/// searched whole, even for one episode (BEHAVIORS.md 3.35).
fn by_year(numbering: Numbering, season: Option<u32>) -> bool {
    numbering == Numbering::Seasons
        && season.is_some_and(|season| bowerbird_profiles::parser::YEARS.contains(&season))
}

/// A season pack Decide took under another Episode order's season: its aired
/// seasons hold none of the Job's Parts, so only its file list may place it.
fn under_another_order(title: &Title, release: &Release, held: &[Part]) -> bool {
    if title.kind != Kind::Show {
        return false;
    }
    let parsed = bowerbird_profiles::parser::for_kind(title.kind).parse_release(release);
    let in_pack = |part: &Part| part.season.is_some_and(|s| parsed.seasons.contains(&s));
    parsed.is_season_pack()
        && held.iter().any(|part| part.season.is_some())
        && !held.iter().any(in_pack)
}

/// The Parts of `job_parts` the Release's name gives under another Episode order than the
/// aired one, with the numbers it gives them: its files carry those numbers. A season
/// pack's are those its `files` give, read as at Fetch (`Orders::read_pack`). A Job's
/// Parts settle a reading Decide, Fetch or a pick chose, should the evidence read otherwise
/// now.
fn read_as(
    title: &Title,
    release: &Release,
    job_parts: &[PartId],
    parts: &[Part],
    orders: &[EpisodeOrder],
    files: &[DownloadFile],
) -> Vec<(PartId, PartNumber)> {
    let parsed = bowerbird_profiles::parser::for_kind(title.kind).parse_release(release);
    let evidence = Evidence::of(&parsed, release.published_at.as_deref());
    let orders = Orders::new(orders, parts);
    if title.kind == Kind::Show && parsed.is_season_pack() {
        let numbers = bowerbird_library::file_numbers(files);
        // Place is passed no clock. The Job's Parts settle the list, so the day matters only
        // when the orders changed since Fetch.
        let today = date::now_seconds() / 86_400;
        let read = orders.read_pack(
            parts,
            &parsed.seasons,
            &numbers,
            title.status,
            today,
            job_parts,
        );
        return match read {
            PackRead::Other(read) => (read.into_iter())
                .filter(|(part, _)| job_parts.contains(&part.id))
                .map(|(part, at)| (part.id.clone(), at))
                .collect(),
            PackRead::Aired | PackRead::Unsure(_) | PackRead::NoPart => Vec::new(),
        };
    }
    let reads = orders.read_numbers(parts, &parsed, evidence, job_parts);
    (reads.into_iter().flatten())
        .filter_map(|(at, read)| match read {
            Read::Other(part) if job_parts.contains(&part.id) => Some((part.id.clone(), at)),
            _ => None,
        })
        .collect()
}

/// The queries a search sends a Tracker after `query`, in turn, each only while nothing found
/// holds the Parts (BEHAVIORS.md 3.4, 3.32, 4.14, 4.24): a film with an id by its name and
/// year alone, an anime episode as `SxxEyy`, an anime by its other name, then each other
/// Episode order's numbers for `held` where they differ from every earlier query, order by
/// order. A season group is searched by each season the order spreads it over. A query with
/// no season (a film, a daily show, an anime batch) has no other order's query.
fn queries_after(
    query: &SearchQuery,
    held: &[Part],
    title: &Title,
    orders: &Orders<'_>,
) -> Vec<(String, SearchQuery)> {
    let numbering = title.numbering();
    let mut queries = Vec::new();
    // A Tracker whose rows lack the id finds the film only by name.
    if query.kind == Kind::Film && !query.ids.is_empty() {
        let asked = SearchQuery {
            ids: ExternalIds::default(),
            ..query.clone()
        };
        queries.push(("name".to_owned(), asked));
    }
    if query.absolute.is_some() {
        let asked = SearchQuery {
            absolute: None,
            ..query.clone()
        };
        queries.push(("SxxEyy".to_owned(), asked));
    }
    // Sites list an anime by its English name or by its own.
    if numbering == Numbering::Absolute
        && let Some(name) = title.other_name()
    {
        let asked = SearchQuery {
            name: bowerbird_core::title::release_spelling(name),
            ids: ExternalIds::default(),
            ..query.clone()
        };
        queries.push(("name".to_owned(), asked));
    }
    let Some(aired) = query.season else {
        return queries;
    };
    // A lone episode of a year season is asked as its season, and alone by any other number.
    let single = query.number.is_some() || (held.len() == 1 && by_year(numbering, Some(aired)));
    let numbers: Vec<(EpisodeOrderName, u32, u32)> = (held.iter())
        .flat_map(|part| orders.numbers_of(&part.id))
        .collect();
    let mut names: Vec<EpisodeOrderName> = Vec::new();
    for (name, ..) in &numbers {
        if !names.contains(name) {
            names.push(*name);
        }
    }
    let mut seen = vec![(aired, query.number)];
    for name in names {
        for &(_, season, number) in numbers.iter().filter(|(of, ..)| *of == name) {
            let sought = (
                season,
                (single && !by_year(numbering, Some(season))).then_some(number),
            );
            if seen.contains(&sought) {
                continue;
            }
            seen.push(sought);
            let label = match sought.1 {
                Some(number) => format!("{name} S{season:02}E{number:02}"),
                None => format!("{name} S{season:02}"),
            };
            let asked = SearchQuery {
                season: Some(season),
                number: sought.1,
                absolute: None,
                ..query.clone()
            };
            queries.push((label, asked));
        }
    }
    queries
}

/// Why no Tracker takes a search for a Title now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Untracked {
    NoTracker,
    /// Every Tracker searched for it waits for its limits; this wait ends first.
    Waits(SearchWait),
}

/// While every one of `trackers` waits, the wait that ends first.
fn first_wait<'a>(
    waits: &BTreeMap<IndexerId, SearchWait>,
    trackers: impl IntoIterator<Item = &'a IndexerId>,
) -> Option<SearchWait> {
    let all: Option<Vec<SearchWait>> = (trackers.into_iter())
        .map(|id| waits.get(id).copied())
        .collect();
    all?.into_iter().min_by_key(|wait| wait.until)
}

/// Who runs a [`Engine::gather`]: a Job skips a season a Tracker answered lately.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Asker<'a> {
    Job,
    /// A Job that asks no Tracker whose Feed is off (`JobRecord::followed_only`).
    FollowedJob,
    /// The search a Job owes these Trackers, whose limits held it back.
    Owed(&'a [IndexerId]),
    /// Choose, which tells the open list it names of each Tracker's answer; of these Trackers
    /// alone, when given.
    PickRelease(Option<u64>, Option<&'a BTreeSet<IndexerId>>),
    /// The search of the Library after a tuning save, of these Trackers (library_search.rs).
    Preview(&'a [IndexerId]),
}

/// What [`Engine::ask_owed`] found, and what is owed still.
#[derive(Default)]
struct FoundOwed {
    releases: Vec<Release>,
    answered: BTreeSet<IndexerId>,
    again: Option<Owed>,
}

/// What an [`Engine::gather`] found.
pub(crate) struct Gathered {
    /// `Err` names an Indexer that could not be searched.
    pub found: Vec<Result<Release, IndexerId>>,
    /// The Indexers that answered.
    pub answered: BTreeSet<IndexerId>,
    /// Those whose limits held back a search.
    pub held: BTreeMap<IndexerId, SearchWait>,
    /// Those that gave their search no answer.
    pub unanswered: BTreeMap<IndexerId, SearchWait>,
}

impl Gathered {
    /// Those to ask again, and the first of their waits to end.
    fn to_ask_again(&self) -> Option<(Vec<IndexerId>, SearchWait)> {
        let waits = || self.held.iter().chain(&self.unanswered);
        let first = waits()
            .map(|(_, wait)| *wait)
            .min_by_key(|wait| wait.until)?;
        Some((waits().map(|(id, _)| id.clone()).collect(), first))
    }
}

/// What every Tracker of one search is asked from.
struct Asking<'a> {
    title: &'a Title,
    held: &'a [Part],
    parts: &'a [Part],
    episode_orders: &'a [EpisodeOrder],
    query: &'a SearchQuery,
    queries: &'a [(String, SearchQuery)],
    season: Option<&'a (String, SearchQuery)>,
    now: i64,
    /// A Job's search waits in its Trackers' lines as this Title; Choose asks at once.
    line: Option<&'a TitleId>,
}

impl Asking<'_> {
    /// One Tracker's queries, in turn, with their Search steps; `None` when the first failed.
    /// Last, the wait that held one back; a later one that got no answer is not asked again.
    async fn ask(
        &self,
        engine: &Engine,
        id: &IndexerId,
        indexer: &dyn IndexerProtocol,
        season_asked: bool,
    ) -> (Vec<NewStepResult>, Option<Vec<Release>>, Option<SearchWait>) {
        let mut steps = Vec::new();
        let first = engine
            .search_on(
                id,
                indexer,
                self.query,
                (StepName::Indexer(id.clone(), None), self.line),
                &mut steps,
                self.now,
            )
            .await;
        let first = match first {
            Ok(first) => first,
            Err(wait) => return (steps, None, wait),
        };
        let mut held_back = None;
        let terms = indexer.search_terms(self.query).await;
        // Each later query only while nothing found yet holds the Parts. A failed query
        // leaves the Tracker counted as searched: it answered. An episode it answered
        // with no Release is asked as its season last, unless it answered that season
        // lately: a season search just left this episode.
        let mut season = self.season.filter(|_| first.is_empty());
        if let Some((label, _)) = season.filter(|_| season_asked) {
            steps.push(NewStepResult::new(
                Stage::Search,
                StepName::Indexer(id.clone(), Some(label.to_string())),
                StepOutcome::Ok,
                job::SEASON_ASKED,
            ));
            season = None;
        }
        let mut releases = first;
        for (label, asked) in self.queries.iter().chain(season) {
            let (title, held, parts) = (self.title, self.held, self.parts);
            if any_held(title, held, parts, self.episode_orders, &releases).await {
                break;
            }
            // Only where the Adapter names other words: one that ignores ids would send
            // the same request again.
            let by_name = asked.ids.is_empty() && !self.query.ids.is_empty();
            if by_name && indexer.search_terms(asked).await == terms {
                continue;
            }
            let step = StepName::Indexer(id.clone(), Some(label.to_string()));
            let more = engine
                .search_on(id, indexer, asked, (step, self.line), &mut steps, self.now)
                .await;
            let mut more = more.unwrap_or_else(|wait| {
                held_back = held_back.or(wait.filter(|w| w.why != NotSearched::Unanswered));
                Vec::new()
            });
            // A Tracker that ignores the episode tag answers the same twice.
            more.retain(|release| releases.iter().all(|seen| seen.id != release.id));
            releases.extend(more);
        }
        (steps, Some(releases), held_back)
    }
}

/// The `Sxx` query after an empty `SxxEyy` answer: a Tracker may hold the episode only inside a pack.
fn season_after(query: &SearchQuery, numbering: Numbering) -> Option<(String, SearchQuery)> {
    let episode = numbering == Numbering::Seasons && query.season.is_some();
    (episode && query.number.is_some()).then(|| {
        let asked = SearchQuery {
            number: None,
            ..query.clone()
        };
        (job::SEASON_LABEL.to_owned(), asked)
    })
}

/// Whether any of `releases` holds a Part of `held` (`decide::held`), its numbers read in
/// the Title's `orders`.
async fn any_held(
    title: &Title,
    held: &[Part],
    parts: &[Part],
    orders: &[EpisodeOrder],
    releases: &[Release],
) -> bool {
    let parser = bowerbird_profiles::parser::for_kind(title.kind);
    let job_parts: Vec<PartId> = held.iter().map(|part| part.id.clone()).collect();
    let parts = parts.to_vec();
    let orders = orders.to_vec();
    // No `uncounted` and no `left_out`: a batch refused only for one costs a second search,
    // never a miss. No `holders` either: this asks only whether the first search found the
    // Parts at all. `Some(&job_parts)` reads a pack only for `held`, narrower than a Job's
    // `None`: enough to answer "holds some Part of `held`".
    let (holders, uncounted, left_out) = (HashMap::new(), HashSet::new(), HashMap::new());
    let names: Vec<(String, Option<String>)> = (releases.iter())
        .map(|release| (release.name.clone(), release.published_at.clone()))
        .collect();
    // Decide parses and judges every Release: CPU work.
    let checked = tokio::task::spawn_blocking(move || {
        let orders = Orders::new(&orders, &parts);
        names.iter().any(|(name, published_at)| {
            let parsed = parser.parse(name);
            let named = decide::named(&parsed, published_at.as_deref(), &parts, &orders, &[]);
            decide::held(
                &parsed,
                &named,
                &job_parts,
                Some(&job_parts),
                &parts,
                &holders,
                &uncounted,
                &left_out,
            )
            .is_ok()
        })
    })
    .await;
    checked.unwrap_or_else(|error| {
        tracing::error!(%error, "checking which releases hold the part");
        // Held skips the second search: no quota spent on a guess.
        true
    })
}

/// Whether a search that `asks` these Trackers reaches this one.
fn reached(indexer: &dyn IndexerProtocol, asks: Asks) -> bool {
    asks == Asks::Every || indexer.has_feed()
}

/// Due Parts as Jobs to start, in queue order, each Title's grouped by
/// `pacing::search_groups`.
fn job_starts(
    due: &[WantedPart],
    titles: &HashMap<TitleId, (Numbering, Vec<Part>)>,
) -> Vec<(TitleId, Vec<PartId>)> {
    let mut buckets: Vec<(TitleId, Vec<PartId>)> = Vec::new();
    for wanted in due {
        let title_id = &wanted.part.title_id;
        match buckets.iter_mut().find(|(id, _)| id == title_id) {
            Some((_, ids)) => ids.push(wanted.part.id.clone()),
            None => buckets.push((title_id.clone(), vec![wanted.part.id.clone()])),
        }
    }
    let grouped: Vec<(TitleId, Vec<Vec<PartId>>)> = buckets
        .into_iter()
        .map(|(title_id, ids)| {
            let groups = match titles.get(&title_id) {
                Some((numbering, parts)) => pacing::search_groups(*numbering, parts, &ids),
                None => ids.iter().map(|id| vec![id.clone()]).collect(),
            };
            (title_id, groups)
        })
        .collect();
    let mut starts: Vec<(TitleId, Vec<PartId>)> = Vec::new();
    for wanted in due {
        let Some((_, groups)) = grouped.iter().find(|(id, _)| *id == wanted.part.title_id) else {
            continue;
        };
        let group = groups.iter().find(|group| group.contains(&wanted.part.id));
        if let Some(group) = group
            && !starts.iter().any(|(_, started)| started == group)
        {
            starts.push((wanted.part.title_id.clone(), group.clone()));
        }
    }
    starts
}

/// What Decide reads besides the Releases: each `available` Part's file, the Parts a
/// multi-episode file shares, the Refusals of every Part, each Part's running time, the
/// Parts running Jobs hold.
#[derive(Clone)]
pub(crate) struct DecideInputs {
    pub on_disk: HashMap<PartId, Held>,
    /// Each Part's file that is incomplete: not in `on_disk`, as it holds nothing.
    pub incomplete: HashMap<PartId, Held>,
    pub sharing: HashMap<PartId, Vec<PartId>>,
    pub refused: HashMap<PartId, Vec<Refused>>,
    pub running: HashMap<PartId, u32>,
    pub holders: HashMap<PartId, Holder>,
    pub uncounted: HashSet<PartId>,
    pub left_out: HashMap<PartId, decide::LeftOut>,
    /// The names of the Releases the held files came from, as the Import stored them.
    pub held_from: Vec<String>,
    pub same_named: Vec<Title>,
    pub file_lists: FileLists,
    pub in_client: Vec<PlacedFrom>,
    /// The Title's other Episode orders.
    pub orders: Vec<EpisodeOrder>,
}

pub(crate) fn decide_inputs(
    connection: &rusqlite::Connection,
    parts: &[Part],
) -> Result<DecideInputs, StoreError> {
    decide_inputs_at(connection, parts, None)
}

/// [`decide_inputs`], each file the one held at `held_at`, RFC 3339, when given.
pub(crate) fn decide_inputs_at(
    connection: &rusqlite::Connection,
    parts: &[Part],
    held_at: Option<&str>,
) -> Result<DecideInputs, StoreError> {
    let every_part: Vec<PartId> = parts.iter().map(|part| part.id.clone()).collect();
    let refused = refusal::refused(connection, &every_part)?;
    let holders = job::holders(connection, &every_part)?;
    let Some(first) = parts.first() else {
        return Ok(DecideInputs {
            on_disk: HashMap::new(),
            incomplete: HashMap::new(),
            sharing: HashMap::new(),
            refused,
            running: HashMap::new(),
            holders,
            uncounted: HashSet::new(),
            left_out: HashMap::new(),
            held_from: Vec::new(),
            same_named: Vec::new(),
            file_lists: FileLists::new(),
            in_client: Vec::new(),
            orders: Vec::new(),
        });
    };
    let (title, orders) = want::title_and_orders(connection, &first.title_id)?;
    let kind = title.kind;
    let activity = want::activity(connection, &first.title_id)?;
    let uncounted = decide::uncounted(&activity);
    let by = if want::is_held_scope(connection, &first.title_id)? {
        decide::LeftOut::ByNobody
    } else {
        decide::LeftOut::ByHand
    };
    // One skipped as its file is gone is in the Scope, left out by no one.
    let left_out = (activity.into_iter())
        .filter(|(_, activity)| activity.state == PartState::Skipped && !activity.gone)
        .map(|(part_id, _)| (part_id, by))
        .collect();
    let mut running = want::running_minutes(connection, &first.title_id)?;
    let mut files = HashMap::new();
    let mut incomplete = HashMap::new();
    let mut sharing = HashMap::new();
    let mut held_from = Vec::new();
    for part in parts {
        let file = match held_at {
            Some(at) => media_file::on_disk_at(connection, &part.id, at)?,
            None => media_file::on_disk(connection, &part.id)?,
        };
        let Some(file) = file else {
            continue;
        };
        let available = part.state == PartState::Available;
        if available {
            held_from.extend(file.from_release().map(str::to_owned));
        }
        // A file too short is no copy to better: any Release that fits replaces it. A scan
        // leaves its Part missing, so any state counts.
        if media_file::part_incomplete(connection, &part.id)? {
            let others = media_file::sharing(connection, &file)?;
            let held = Held {
                placed_from: PlacedFrom::of_path(&file),
                ..held_file(&file, &part.id, &others, kind, &running)
            };
            incomplete.insert(part.id.clone(), held);
            continue;
        }
        if !available {
            continue;
        }
        let others = media_file::sharing(connection, &file)?;
        files.insert(
            part.id.clone(),
            held_file(&file, &part.id, &others, kind, &running),
        );
        // A replacement is judged over the running time the file held was measured at.
        if let (true, Some(minutes)) = (others.is_empty(), own_running(&file)) {
            running.insert(part.id.clone(), minutes);
        }
        if !others.is_empty() {
            sharing.insert(part.id.clone(), others);
        }
    }
    for part_id in want::picked(connection, &first.title_id)? {
        if let Some(held) = files.get_mut(&part_id) {
            held.picked = true;
        }
    }
    Ok(DecideInputs {
        on_disk: files,
        incomplete,
        sharing,
        refused,
        running,
        holders,
        uncounted,
        left_out,
        held_from,
        same_named: want::same_named(connection, &title)?,
        file_lists: same_file::file_lists(connection, &title.id)?,
        in_client: (job::in_client(connection, &title.id)?.into_iter())
            .chain(job::running_in_client(connection, &title.id)?)
            .map(PlacedFrom::in_client)
            .collect(),
        orders,
    })
}

/// Why a file, as Verify measured it, is refused though Decide took its Release: it meets
/// a lower Level than the Release claimed, or it does not better the file a Part holds.
/// Let in, the next like Release would replace it, and so on without end.
fn falls_short(
    profile: &CompiledProfile,
    inputs: &DecideInputs,
    parts: &[PartId],
    (claimed, claimed_measured): (Quality, Measured),
    (languages, release_in, indexer_id, order): (&Languages, Spoken, &IndexerId, &TrackerOrder),
    (quality, measured): (&Quality, Measured),
    kind: Kind,
) -> Option<Short> {
    let fit = profile.fit(quality, measured).ok()?;
    if let Ok(said) = profile.fit(&claimed, claimed_measured)
        && fit.level > said.level
    {
        let line = format!(
            "{} · claimed {} · measured {}",
            RefusalCause::BelowClaim.as_str(),
            profile.level_name(said.level),
            profile.level_name(fit.level),
        );
        return Some(Short::BelowClaim(line));
    }
    parts.iter().find_map(|part_id| {
        let held = inputs.on_disk.get(part_id)?;
        let offered = decide::Offered {
            quality,
            fit: &fit,
            spoken: release_in,
            tracker: Some(indexer_id),
            order,
            kind,
        };
        let comparison = decide::betters(profile, (held, languages), offered);
        (!comparison.better).then(|| {
            let line = bowerbird_core::words::comparison_line(&comparison);
            Short::NoBetter(format!("measured {quality}: {line}"))
        })
    })
}

/// The audio and running time checks on a read video that would be placed: why it is
/// refused.
/// Any piece with no audio refuses the whole video.
fn matching_refusal(
    matching: &MatchingSettings,
    read: &[Container],
    held: Option<Duration>,
    listed: Option<Duration>,
) -> Option<(RefusalCause, String)> {
    let silent = (read.iter()).find_map(|container| verify::no_audio(&container.tracks));
    if let Some(why) = silent {
        return Some((RefusalCause::NoAudio, why));
    }
    if !matching.refuse_replacement_of_other_length {
        return None;
    }
    let new = read.iter().map(|container| container.duration).sum();
    let other = verify::other_length(held, new, listed);
    other.map(|why| (RefusalCause::OtherLength, why))
}

/// What `matching.refuse_replacement_of_other_length` compares a new video with: each wanted Part's held file,
/// as its container gave its running time, with the other Parts it holds, and each Part's
/// listed time. Not `DecideInputs::running`, which a held file's own time overwrites.
struct Lengths {
    held: HashMap<PartId, (Duration, Vec<PartId>)>,
    listed: HashMap<PartId, u32>,
    /// Each wanted Part's held file as its headers read, for a refusal's comparison.
    facts: HashMap<PartId, FileFacts>,
}

impl Lengths {
    fn read(
        connection: &rusqlite::Connection,
        title_id: &TitleId,
        wanted: &[PartId],
    ) -> Result<Self, StoreError> {
        let mut held = HashMap::new();
        let mut facts = HashMap::new();
        for part_id in wanted {
            let Some(file) = media_file::on_disk(connection, part_id)? else {
                continue;
            };
            facts.insert(part_id.clone(), held_file_facts(&file));
            // A piece's time is not the film's.
            let Some(seconds) = file.header.running_seconds.filter(|_| file.piece.is_none()) else {
                continue;
            };
            let others = media_file::sharing(connection, &file)?;
            let running = Duration::from_secs(u64::from(seconds));
            held.insert(part_id.clone(), (running, others));
        }
        let listed = want::running_minutes(connection, title_id)?;
        Ok(Self {
            held,
            listed,
            facts,
        })
    }

    /// The file the first of `parts` holds.
    fn facts(&self, parts: &[PartId]) -> Option<FileFacts> {
        self.facts.get(parts.first()?).cloned()
    }

    /// The held time of the one file that holds exactly `parts`, and their listed time
    /// when each Part lists one.
    fn of(&self, parts: &[PartId]) -> (Option<Duration>, Option<Duration>) {
        let held = parts.split_first().and_then(|(first, rest)| {
            let (running, others) = self.held.get(first)?;
            let same = others.len() == rest.len() && rest.iter().all(|id| others.contains(id));
            same.then_some(*running)
        });
        let listed = (parts.iter())
            .map(|id| self.listed.get(id).map(|minutes| u64::from(*minutes) * 60))
            .sum::<Option<u64>>()
            .map(Duration::from_secs);
        (held, listed)
    }
}

/// Why [`falls_short`] refuses a file.
enum Short {
    /// Below the Level its Release claimed: the whole Release is refused.
    BelowClaim(String),
    /// No better than a held file: only the video's Parts are left (2.6).
    NoBetter(String),
}

/// The minutes a file runs by its container, unless it is a piece of a video.
fn own_running(file: &media_file::MediaFile) -> Option<u32> {
    let seconds = file
        .header
        .running_seconds
        .filter(|_| file.piece.is_none())?;
    Some((seconds / 60).max(1))
}

/// The running time a held file's size is measured over: its container's, else what is known of
/// every Part in `parts`, those it holds.
pub(crate) fn measured_over(
    file: &media_file::MediaFile,
    kind: Kind,
    running: &HashMap<PartId, u32>,
    parts: &[PartId],
) -> Running {
    own_running(file).map_or_else(|| decide::running_of(kind, running, parts), Running::known)
}

/// A file measured as a Release is: its bytes over the running time of every Part it holds,
/// its Quality's size per Part. A file whose container gave its running time is measured
/// over that, as Verify measured it, so it is held at the Level it was let in at.
fn measured_file(
    file: &media_file::MediaFile,
    part_id: &PartId,
    others: &[PartId],
    kind: Kind,
    running: &HashMap<PartId, u32>,
) -> (Quality, Measured) {
    let parts: Vec<PartId> = std::iter::once(part_id.clone())
        .chain(others.iter().cloned())
        .collect();
    let count = u64::try_from(parts.len()).unwrap_or(u64::MAX);
    let bytes = file.judged_bytes.unwrap_or(file.bytes);
    let measured = Measured {
        bytes: Some(bytes),
        running: measured_over(file, kind, running, &parts),
        hdr_unread: file.hdr_unread(),
    };
    (file.quality.with_size(Some(bytes / count)), measured)
}

/// [`measured_file`], with the languages it holds.
fn held_file(
    file: &media_file::MediaFile,
    part_id: &PartId,
    others: &[PartId],
    kind: Kind,
    running: &HashMap<PartId, u32>,
) -> Held {
    let (quality, measured) = measured_file(file, part_id, others, kind, running);
    // Its audio tracks over its name, where they state every language: then the name
    // is not parsed, the costliest step of judging a Library page.
    let heard =
        (file.tracks.as_ref()).and_then(|tracks| bowerbird_core::language::heard(&tracks.audio));
    let (stated, several_tracks) = match heard {
        Some(heard) => (heard, false),
        None => {
            // A placed file's own name is Bowerbird's and states no language.
            let recognized = file.recognized.as_ref();
            let name = (file.from_release())
                .unwrap_or_else(|| file.path.as_str().rsplit('/').next().unwrap_or_default());
            let parsed = bowerbird_profiles::parser::for_kind(kind)
                .parse(name)
                .listed_as(
                    (file.category_language).or_else(|| recognized?.category_language),
                    file.added_dub.or_else(|| recognized?.added_dub),
                );
            (parsed.languages, parsed.several_tracks)
        }
    };
    Held {
        picked: false,
        stated,
        several_tracks,
        indexer_id: file.from_tracker().cloned(),
        placed_from: PlacedFrom::of(file),
        recognized_as: PlacedFrom::recognized(file),
        bytes: file.bytes,
        quality,
        measured,
    }
}

/// Each Title's Numbering and Parts, for grouping a season into one search.
fn numbering_and_parts(
    connection: &rusqlite::Connection,
    wanted: &[WantedPart],
) -> Result<HashMap<TitleId, (Numbering, Vec<Part>)>, StoreError> {
    let mut titles = HashMap::new();
    for wanted in wanted {
        let title_id = &wanted.part.title_id;
        if let Entry::Vacant(entry) = titles.entry(title_id.clone()) {
            let numbering = want::title(connection, title_id)?.numbering();
            entry.insert((numbering, want::parts(connection, title_id)?));
        }
    }
    Ok(titles)
}

/// Every held file a Feed Release may replace ([`replaceable`]).
pub(crate) fn feed_replaceable(
    connection: &rusqlite::Connection,
    profiles: &Profiles,
) -> Result<Vec<WantedPart>, StoreError> {
    let mut parts = want::available(connection)?;
    parts.extend(want::available_done(connection)?);
    replaceable(connection, profiles, parts)
}

/// The one rule for what a Release may replace, however it was found (BEHAVIORS.md 3.3): those of
/// `held`, which a Want asks for and nobody settled, whose file a Profile judges. Decide then
/// compares by Level and score; wanting better is not asked. Each Title is read once: a Feed
/// judges the whole Library.
fn replaceable(
    connection: &rusqlite::Connection,
    profiles: &Profiles,
    held: Vec<WantedPart>,
) -> Result<Vec<WantedPart>, StoreError> {
    let mut compiled = HashMap::new();
    let mut titles: HashMap<TitleId, (Title, HashMap<PartId, u32>)> = HashMap::new();
    let mut kept = Vec::new();
    for part in held {
        let (title, running) = match titles.entry(part.part.title_id.clone()) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let title = want::title(connection, entry.key())?;
                let running = want::running_minutes(connection, entry.key())?;
                entry.insert((title, running))
            }
        };
        let held = media_file::on_disk(connection, &part.part.id)?
            .map(|file| held_on_disk(connection, &part.part, &file, title.kind, running))
            .transpose()?;
        let judged = judge_file(profiles, &mut compiled, &part.profile_id, held.as_ref());
        if judged.replaceable {
            kept.push(part);
        }
    }
    Ok(kept)
}

/// What a Title's Want looks for over its held files (BEHAVIORS 2.3, 3.3). The one input to
/// [`HeldJudgment::wants_better`], so a count and a file's flag never disagree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Looking {
    /// What the Profile wants better.
    Open,
    /// The same, for a fulfilled Want.
    Done,
    /// No Want, or a canceled one: nothing.
    Nothing,
}

impl Looking {
    /// What the Title's Want looks for.
    pub(crate) fn of(
        connection: &rusqlite::Connection,
        title_id: &TitleId,
    ) -> Result<Self, StoreError> {
        Ok(if want::is_open(connection, title_id)? {
            Self::Open
        } else if want::is_done(connection, title_id)? {
            Self::Done
        } else {
            Self::Nothing
        })
    }

    /// [`Looking::of`] each of the Titles, in one read.
    pub(crate) fn of_titles(
        connection: &rusqlite::Connection,
        title_ids: &[&TitleId],
    ) -> Result<HashMap<TitleId, Self>, StoreError> {
        let wants = want::open_or_done(connection, title_ids)?;
        Ok(title_ids
            .iter()
            .map(|id| {
                let looking = match wants.get(*id) {
                    Some((true, _)) => Self::Open,
                    Some((false, true)) => Self::Done,
                    _ => Self::Nothing,
                };
                ((*id).clone(), looking)
            })
            .collect())
    }
}

/// How the Part's Profile judges its file on disk.
#[derive(Debug, Clone, Default)]
pub(crate) struct HeldJudgment {
    /// The Level it has, 0 the best; `None` below every Level.
    pub level: Option<usize>,
    /// [`CompiledProfile::wants_better`].
    wants_better: bool,
    /// [`CompiledProfile::off_target`]: a fulfilled Want still searches for it, last.
    pub off_target: bool,
    /// Off target, whether it is over.
    over_target: Option<bool>,
    /// Why it is below every Level; never set for a cam, which is too.
    pub unmet: Option<String>,
    /// A Profile judges the file, so a Release may replace it by Level and score, wanting
    /// better or not.
    replaceable: bool,
}

impl HeldJudgment {
    pub(crate) fn of(profile: &CompiledProfile, file: &Held) -> Self {
        let (level, unmet) = match profile.fit_held(&file.quality, file.measured) {
            Ok(fit) => (Some(fit.level), None),
            Err(bowerbird_profiles::Unmet::PreRelease(_)) => (None, None),
            Err(unmet) => (None, Some(profile.unmet_words(unmet, file.measured))),
        };
        Self {
            level,
            wants_better: profile.wants_better(&file.quality, file.measured),
            off_target: profile.off_target(&file.quality, file.measured),
            over_target: profile.over_target(&file.quality, file.measured),
            unmet,
            replaceable: true,
        }
    }

    /// Whether the Want `looking` takes better than the file.
    pub(crate) fn wants_better(&self, looking: Looking) -> bool {
        looking != Looking::Nothing && self.wants_better
    }

    /// What the Want `looking` takes in the file's place. A higher Level wins whatever its size, so
    /// only a file at the top Level seeks a size.
    pub(crate) fn seeks(&self, looking: Looking) -> Option<Seeks> {
        self.wants_better(looking)
            .then_some(match (self.level, self.over_target) {
                (Some(0), Some(true)) => Seeks::Smaller,
                (Some(0), Some(false)) => Seeks::Larger,
                _ => Seeks::Better,
            })
    }

    /// Nothing looks for better.
    pub fn want_nothing_better(&mut self) {
        self.wants_better = false;
        self.off_target = false;
        self.replaceable = false;
    }

    /// No file or no Profile leaves it good enough: nothing to judge.
    fn judged(&self, looking: Looking) -> bowerbird_core::Judged {
        use bowerbird_core::{Judged, WantsBetterReason};
        if !self.wants_better(looking) {
            return Judged::GoodEnough;
        }
        let reason = if self.level == Some(0) {
            WantsBetterReason::OffTarget
        } else {
            WantsBetterReason::BelowTopLevel
        };
        if looking == Looking::Done && self.off_target {
            Judged::OffTarget(reason)
        } else {
            Judged::WantsBetter(reason)
        }
    }
}

/// How the Part's Profile judges its file, as `title_read` reads it. A Profile that is gone or broken only stops replacing.
/// The store's thread only.
pub(crate) fn judge_held(
    connection: &rusqlite::Connection,
    profiles: &Profiles,
    compiled: &mut HashMap<ProfileId, Option<CompiledProfile>>,
    part: &WantedPart,
) -> Result<HeldJudgment, StoreError> {
    let title = want::title(connection, &part.part.title_id)?;
    let file = on_disk(connection, &part.part, &title)?;
    let mut judged = judge_file(profiles, compiled, &part.profile_id, file.as_ref());
    // A pick, or a Locked Title, wants nothing better.
    if want::is_kept_as_is(connection, &part.part.id)? {
        judged.want_nothing_better();
    }
    Ok(judged)
}

/// [`judge_held`] for a file already read.
fn judge_file(
    profiles: &Profiles,
    compiled: &mut HashMap<ProfileId, Option<CompiledProfile>>,
    profile_id: &ProfileId,
    file: Option<&Held>,
) -> HeldJudgment {
    let profile = compiled
        .entry(profile_id.clone())
        .or_insert_with_key(|id| profiles.compiled(id).ok());
    let Some((profile, file)) = profile.as_ref().zip(file) else {
        return HeldJudgment::default();
    };
    HeldJudgment::of(profile, file)
}

/// Each held file of the Titles judged as [`judge_held`] does, by what its Want looks for,
/// for the store's Want reads.
pub fn judged_of(profiles: Profiles) -> want::JudgedOf {
    judging(profiles)(None)
}

/// A [`judged_of`] reading each Title's files through the [`PageFiles`] given, if any.
pub(crate) type JudgedThrough = Arc<dyn Fn(Option<PageFiles>) -> want::JudgedOf + Send + Sync>;

pub(crate) fn judging(profiles: Profiles) -> JudgedThrough {
    Arc::new(move |files| {
        let profiles = profiles.clone();
        Arc::new(move |connection, titles, page| {
            let judged = judge_titles(connection, &profiles, titles, (files.as_ref(), page))?;
            Ok((judged.into_iter())
                .map(|(id, title)| (id, title.served()))
                .collect())
        })
    })
}

/// A Title's held Parts judged, and what its Want looks for over them.
pub(crate) struct JudgedTitle {
    looking: Looking,
    pub parts: HashMap<PartId, HeldJudgment>,
}

impl JudgedTitle {
    /// What the Want looks for over each held file it would replace.
    pub(crate) fn seeks(&self) -> impl Iterator<Item = (PartId, Seeks)> {
        (self.parts.iter()).filter_map(|(id, part)| Some((id.clone(), part.seeks(self.looking)?)))
    }

    pub(crate) fn served(self) -> HashMap<PartId, bowerbird_core::Judged> {
        (self.parts.into_iter())
            .map(|(id, judged)| (id, judged.judged(self.looking)))
            .collect()
    }
}

/// Each `available` Part of the Titles judged as [`judge_held`] does; none of a Title whose
/// Want looks for nothing. Their files and kept Parts in one read for them all, not one a
/// Title, or from the page's.
pub(crate) fn judge_titles(
    connection: &rusqlite::Connection,
    profiles: &Profiles,
    titles: &[&Title],
    (files, page): (Option<&PageFiles>, Option<&want::StoredParts>),
) -> Result<HashMap<TitleId, JudgedTitle>, StoreError> {
    judge_titles_with(connection, profiles, titles, page, |titles| {
        TitleFiles::of_titles(files, connection, titles, page)
    })
}

/// [`judge_titles`], each Title's files as `files_of` gives them.
pub(crate) fn judge_titles_with(
    connection: &rusqlite::Connection,
    profiles: &Profiles,
    titles: &[&Title],
    page: Option<&want::StoredParts>,
    files_of: impl FnOnce(&[&Title]) -> Result<HashMap<TitleId, Arc<TitleFiles>>, StoreError>,
) -> Result<HashMap<TitleId, JudgedTitle>, StoreError> {
    let mut compiled = HashMap::new();
    let mut by_title = HashMap::new();
    let mut judging = Vec::new();
    let ids: Vec<&TitleId> = titles.iter().map(|title| &title.id).collect();
    let lookings = Looking::of_titles(connection, &ids)?;
    for title in titles {
        let Some(profile_id) = title.profile_id.as_ref().filter(|_| !title.removed) else {
            continue;
        };
        let looking = lookings.get(&title.id).copied().unwrap_or(Looking::Nothing);
        // Nothing looks for better: every file reads GoodEnough, as an absent Part does.
        if looking == Looking::Nothing {
            let parts = HashMap::new();
            by_title.insert(title.id.clone(), JudgedTitle { looking, parts });
            continue;
        }
        judging.push((*title, profile_id, looking));
    }
    let read: Vec<&Title> = judging.iter().map(|(title, ..)| *title).collect();
    let mut reads = files_of(&read)?;
    let ids: Vec<&TitleId> = read.iter().map(|title| &title.id).collect();
    let kept = match page {
        Some(page) => page.kept_as_is(&read),
        None => want::kept_as_is_of_titles(connection, &ids)?,
    };
    for (title, profile_id, looking) in judging {
        let Some(read) = reads.remove(&title.id) else {
            continue;
        };
        let mut parts = HashMap::new();
        for (part_id, state) in &read.parts {
            if *state != PartState::Available {
                continue;
            }
            let judged = if kept.contains(part_id) {
                HeldJudgment::default()
            } else {
                let file = read.held(part_id);
                judge_file(profiles, &mut compiled, profile_id, file.as_ref())
            };
            parts.insert(part_id.clone(), judged);
        }
        by_title.insert(title.id.clone(), JudgedTitle { looking, parts });
    }
    Ok(by_title)
}

/// A Title's Parts and the file each holds on disk, measured as Decide measures a Release.
pub(crate) struct TitleFiles {
    /// Each Part's state, in [`want::parts`] order.
    pub parts: Vec<(PartId, PartState)>,
    pub on_disk: media_file::OnDisk,
    kind: Kind,
    running: HashMap<PartId, u32>,
}

impl TitleFiles {
    /// The Part's file as a Release is judged; reads its name when its tracks state no language.
    fn held(&self, part_id: &PartId) -> Option<Held> {
        let PartOnDisk { file, others, .. } = self.on_disk.get(part_id)?;
        Some(held_file(file, part_id, others, self.kind, &self.running))
    }

    /// The Part's file and its measure, its name not read.
    pub(crate) fn measured(
        &self,
        part_id: &PartId,
    ) -> Option<(&media_file::MediaFile, Quality, Measured)> {
        let PartOnDisk { file, others, .. } = self.on_disk.get(part_id)?;
        let (quality, measured) = measured_file(file, part_id, others, self.kind, &self.running);
        Some((file, quality, measured))
    }

    /// Each Title's, in one read for them all; its Parts from `page` when given.
    fn read(
        connection: &rusqlite::Connection,
        titles: &[&Title],
        page: Option<&want::StoredParts>,
        on_disk: Option<&media_file::OnDisk>,
    ) -> Result<HashMap<TitleId, Self>, StoreError> {
        let ids: Vec<&TitleId> = titles.iter().map(|title| &title.id).collect();
        let parts = match page {
            Some(page) => page.title_parts(&ids),
            None => want::parts_of_titles(connection, &ids)?,
        };
        if let Some(on_disk) = on_disk {
            return Ok(Self::of(titles, parts, on_disk));
        }
        let on_disk = media_file::on_disk_of_titles(connection, &ids)?;
        Ok(Self::of(titles, parts, &on_disk))
    }

    /// Each Title's, from its Parts and the files on disk already read.
    pub(crate) fn of(
        titles: &[&Title],
        mut parts: HashMap<TitleId, want::TitleParts>,
        on_disk: &media_file::OnDisk,
    ) -> HashMap<TitleId, Self> {
        let mut read = HashMap::new();
        for title in titles {
            if read.contains_key(&title.id) {
                continue;
            }
            let want::TitleParts { states, running } = parts.remove(&title.id).unwrap_or_default();
            let on_disk = (states.iter())
                .filter_map(|(part_id, _)| Some((part_id.clone(), on_disk.get(part_id)?.clone())))
                .collect();
            read.insert(
                title.id.clone(),
                Self {
                    parts: states,
                    on_disk,
                    kind: title.kind,
                    running,
                },
            );
        }
        read
    }

    /// Each Title's, read once per `files` and anew without: those not read yet in one read.
    pub(crate) fn of_titles(
        files: Option<&PageFiles>,
        connection: &rusqlite::Connection,
        titles: &[&Title],
        page: Option<&want::StoredParts>,
    ) -> Result<HashMap<TitleId, Arc<Self>>, StoreError> {
        let Some(PageFiles { files, on_disk }) = files else {
            let read = Self::read(connection, titles, page, None)?;
            return Ok(read
                .into_iter()
                .map(|(id, read)| (id, Arc::new(read)))
                .collect());
        };
        let mut files = files.lock().unwrap_or_else(PoisonError::into_inner);
        let unread: Vec<&Title> = (titles.iter().copied())
            .filter(|title| !files.contains_key(&title.id))
            .collect();
        if !unread.is_empty() {
            for (id, read) in Self::read(connection, &unread, page, on_disk.as_deref())? {
                files.insert(id, Arc::new(read));
            }
        }
        Ok(titles
            .iter()
            .filter_map(|title| Some((title.id.clone(), Arc::clone(files.get(&title.id)?))))
            .collect())
    }
}

/// The [`TitleFiles`] one `title_list` request read: its page's files are judged and
/// measured from one read. Made per request and dropped with it, so no write can
/// leave it stale.
#[derive(Clone, Default)]
pub(crate) struct PageFiles {
    files: Arc<std::sync::Mutex<HashMap<TitleId, Arc<TitleFiles>>>>,
    /// The library's, when it is kept: no file is read again.
    on_disk: Option<Arc<media_file::OnDisk>>,
}

impl PageFiles {
    pub(crate) fn of(on_disk: Option<Arc<media_file::OnDisk>>) -> Self {
        Self {
            on_disk,
            ..Self::default()
        }
    }
}

/// Whether a new Profile on `title` asks for what it holds, as [`Engine::set_title`] gives a
/// Title with no Want one: a Title set to no Profile kept its Want canceled (1.4, 1.29), and a
/// Profile asks again on it. Not while all it holds is marked for cleanup. Otherwise the Profile
/// goes through `try_set_title`.
pub(crate) fn asks_held(
    connection: &rusqlite::Connection,
    title: &Title,
) -> Result<bool, StoreError> {
    Ok(!want::of_title(connection, &title.id)?
        .is_some_and(|want| !want.scope.is_empty() || title.profile_id.is_some())
        && !cleanup::is_all_marked(connection, &title.id)?)
}

/// [`Engine::set_title`]'s refusal of a Title [`asks_held`] finds nothing to ask for in, which
/// a Profile change's plan answers too (BEHAVIORS 8.39).
pub(crate) fn holds_nothing_asked(title: &Title) -> StoreError {
    let missing = if title.kind.is_show() {
        "no season held whole: choose its seasons"
    } else {
        "no file a want could cover: ask for it with title_create"
    };
    StoreError::Conflict(format!("{} holds {missing}", title.name))
}

/// What [`Engine::owe`] queues a search for.
pub(crate) enum Owes {
    /// The whole Title, or only the season of the ask, as [`Engine::search_within`].
    Whole(Option<SeasonAsk>),
    /// What [`search_held`] gives for these seasons, which keeps a person's picks.
    Held(Option<BTreeSet<u32>>),
}

/// One season asked for alone, and who asks.
pub(crate) struct SeasonAsk {
    pub(crate) season: u32,
    pub(crate) by: String,
}

/// Makes the season of `ask` wanted, as a pick does ([`want::ask_pick`]). Answers its Parts, none
/// with no `ask`, and the Events to publish after commit.
fn want_season(
    transaction: &rusqlite::Connection,
    title_id: &TitleId,
    ask: Option<&SeasonAsk>,
) -> Result<(Option<HashSet<PartId>>, Vec<LoggedEvent>), StoreError> {
    let Some(SeasonAsk { season, by }) = ask else {
        return Ok((None, Vec::new()));
    };
    let title = want::title(transaction, title_id)?;
    if title.removed {
        return Err(StoreError::Conflict(format!(
            "{} is removed from the library",
            title.name
        )));
    }
    if title.profile_id.is_none() {
        return Err(StoreError::Conflict(
            "no profile: title_update gives it one".into(),
        ));
    }
    let mut parts = want::parts(transaction, title_id)?;
    parts.retain(|part| part.season == Some(*season));
    if parts.is_empty() {
        return Err(StoreError::NotFound(format!(
            "{} has no season {season}",
            title.name
        )));
    }
    let (_, logged) = want::ask_pick(transaction, title_id, &parts, by)?;
    let only = parts.into_iter().map(|part| part.id).collect();
    Ok((Some(only), logged))
}

/// `groups` with only the Parts of `only`, all with none.
fn within(mut groups: Vec<Vec<PartId>>, only: Option<&HashSet<PartId>>) -> Vec<Vec<PartId>> {
    if let Some(only) = only {
        for group in &mut groups {
            group.retain(|part| only.contains(part));
        }
        groups.retain(|group| !group.is_empty());
    }
    groups
}

/// [`search_now`]'s groups started as Jobs, each waiting on its Trackers' Rate limits, so many
/// Titles changed at once never burst a Tracker. `only`: those of these Parts.
fn start_search_now(
    transaction: &rusqlite::Connection,
    profiles: &Profiles,
    title: &Title,
    only: Option<&HashSet<PartId>>,
) -> Result<Vec<Job>, StoreError> {
    let groups = within(search_now(transaction, profiles, title)?, only);
    job::ask_every(transaction, &title.id, only)?;
    job::start_in(transaction, &title.id, &groups, &[], None)
}

/// What searching the Title now starts: its missing Parts, and each held file a Release may
/// replace ([`replaceable`]), grouped a season to a search. Parts a running Job holds
/// are left out. Every search of a whole Title takes this. The store's thread only.
pub(crate) fn search_now(
    connection: &rusqlite::Connection,
    profiles: &Profiles,
    title: &Title,
) -> Result<Vec<Vec<PartId>>, StoreError> {
    let held = searched_held(connection, profiles, title)?;
    searched_with(connection, title, true, &held, job::Held::Free)
}

/// What a search of the Title covers beside [`search_now`]: the Parts whose running Job only holds
/// a Shadow choice nobody picked. Its Trackers are asked by the queue, which hands the Jobs what they answer as a
/// Feed's, so each choice waits until a better one is found (BEHAVIORS.md 5.10).
fn search_choices(
    connection: &rusqlite::Connection,
    profiles: &Profiles,
    title: &Title,
) -> Result<Vec<Vec<PartId>>, StoreError> {
    let held = searched_held(connection, profiles, title)?;
    searched_with(connection, title, true, &held, job::Held::ShadowChoice)
}

/// `choices` as searches of every Tracker used for the Title, naming them: a search naming none
/// starts a Job, and these have theirs.
fn owed_choices(
    choices: Vec<Vec<PartId>>,
    indexers: &BTreeMap<IndexerId, Arc<dyn IndexerProtocol>>,
    title: &Title,
) -> Vec<OwedSearch> {
    let used = (indexers.iter()).filter(|(_, indexer)| indexer.searched_for(title));
    let trackers: Vec<IndexerId> = used.map(|(id, _)| id.clone()).collect();
    if trackers.is_empty() {
        return Vec::new();
    }
    (choices.into_iter())
        .map(|part_ids| OwedSearch {
            trackers: trackers.clone(),
            ..OwedSearch::whole(part_ids)
        })
        .collect()
}

/// [`search_now`]'s held files alone, with `seasons` only theirs. Unlocking the Title searches
/// them, as Locked never kept what is missing from being searched for (BEHAVIORS.md 2.10), and
/// so does turning a film or season on (2.8). The store's thread only.
pub(crate) fn search_held(
    connection: &rusqlite::Connection,
    profiles: &Profiles,
    title: &Title,
    seasons: Option<&BTreeSet<u32>>,
) -> Result<Vec<Vec<PartId>>, StoreError> {
    let mut held = want::available_of(connection, &title.id)?;
    if let Some(seasons) = seasons {
        held.retain(|wanted| (wanted.part.season).is_some_and(|season| seasons.contains(&season)));
    }
    let held = replaceable_ids(connection, profiles, held)?;
    searched_with(connection, title, false, &held, job::Held::Free)
}

fn searched_held(
    connection: &rusqlite::Connection,
    profiles: &Profiles,
    title: &Title,
) -> Result<HashSet<PartId>, StoreError> {
    let held = want::available_of(connection, &title.id)?;
    replaceable_ids(connection, profiles, held)
}

fn replaceable_ids(
    connection: &rusqlite::Connection,
    profiles: &Profiles,
    held: Vec<WantedPart>,
) -> Result<HashSet<PartId>, StoreError> {
    Ok((replaceable(connection, profiles, held)?.into_iter())
        .map(|wanted| wanted.part.id)
        .collect())
}

/// What a save asks for: the missing Parts still [`want::asked`], or `all` of them, grouped as [`search_now`]
/// groups them; no held file is looked at.
pub(crate) fn search_asked_now(
    connection: &rusqlite::Connection,
    title: &Title,
    all: bool,
) -> Result<Vec<Vec<PartId>>, StoreError> {
    let mut groups = searched_with(connection, title, true, &HashSet::new(), job::Held::Free)?;
    if all {
        return Ok(groups);
    }
    let missing: Vec<PartId> = groups.iter().flatten().cloned().collect();
    let asked = want::asked(connection, &missing)?;
    for group in &mut groups {
        group.retain(|part| asked.contains(part));
    }
    groups.retain(|group| !group.is_empty());
    Ok(groups)
}

/// The Title's searched missing Parts, unless `with_missing` is off, and its available ones in
/// `held`, grouped a season to a search: those held as `by` says.
fn searched_with(
    connection: &rusqlite::Connection,
    title: &Title,
    with_missing: bool,
    held: &HashSet<PartId>,
    by: job::Held,
) -> Result<Vec<Vec<PartId>>, StoreError> {
    let parts = want::parts(connection, &title.id)?;
    let searched: HashSet<PartId> = want::missing_of(connection, &title.id)?
        .into_iter()
        .collect();
    let mut due = Vec::new();
    for part in &parts {
        if job::held(connection, &part.id)? != by {
            continue;
        }
        match part.state {
            // A choice of a missing Part leaves it searching.
            PartState::Searching if by == job::Held::ShadowChoice => due.push(part.id.clone()),
            // No Want check, unlike `want::missing`: `let_go` skips a gone
            // Want's unavailable Parts, so a Missing one always has a Want.
            PartState::Missing if with_missing && searched.contains(&part.id) => {
                due.push(part.id.clone());
            }
            PartState::Available if held.contains(&part.id) => due.push(part.id.clone()),
            _ => {}
        }
    }
    Ok(pacing::search_groups(title.numbering(), &parts, &due))
}

/// Whether the Part's Want looks for better than `file`, a file the Part held:
/// what its Profile wants better. A pick still held,
/// a Locked Title, or a Profile gone, looks for nothing. The store's thread only.
pub fn looks_for_better(
    connection: &rusqlite::Connection,
    profiles: &Profiles,
    part_id: &PartId,
    file: &media_file::MediaFile,
) -> Result<bool, StoreError> {
    let judged = held_judged(connection, profiles, part_id, file)?;
    Ok(judged.is_some_and(|(held, looking)| held.wants_better(looking)))
}

/// How the Part's Profile judges `file`, a file the Part held, and what its Want looks for.
/// none for a pick still held, a Locked or removed Title, or a Profile gone.
fn held_judged(
    connection: &rusqlite::Connection,
    profiles: &Profiles,
    part_id: &PartId,
    file: &media_file::MediaFile,
) -> Result<Option<(HeldJudgment, Looking)>, StoreError> {
    let part = want::part(connection, part_id)?;
    let title = want::title(connection, &part.title_id)?;
    let Some(profile_id) = (title.profile_id.as_ref()).filter(|_| !title.removed && !title.locked)
    else {
        return Ok(None);
    };
    let looking = Looking::of(connection, &title.id)?;
    let still_held = file.replaced_by.is_none() && file.gone_at.is_none();
    if still_held && want::is_picked(connection, part_id)? {
        return Ok(None);
    }
    let Ok(profile) = profiles.compiled(profile_id) else {
        return Ok(None);
    };
    let running = want::running_minutes(connection, &title.id)?;
    let held = held_on_disk(connection, &part, file, title.kind, &running)?;
    Ok(Some((HeldJudgment::of(&profile, &held), looking)))
}

/// `file`, a file the Part held, as a comparison's held side under its Title's Profile now,
/// measured as Decide measures it; none when the Part is gone or its Title has no Profile.
pub fn held_facts(
    connection: &rusqlite::Connection,
    profiles: &Profiles,
    (listed, order_of): (&[LanguagePoints], &want::TrackerOrderOf),
    part_id: &PartId,
    file: &media_file::MediaFile,
) -> Result<Option<bowerbird_core::Facts>, StoreError> {
    let part = match want::part(connection, part_id) {
        Err(StoreError::NotFound(_)) => return Ok(None),
        part => part?,
    };
    let title = want::title(connection, &part.title_id)?;
    let Some(profile) = (title.profile_id.as_ref()).and_then(|id| profiles.compiled(id).ok())
    else {
        return Ok(None);
    };
    let running = want::running_minutes(connection, &title.id)?;
    let held = held_on_disk(connection, &part, file, title.kind, &running)?;
    let spoken = held.spoken(&Languages::new(listed, &title));
    let provenance = Provenance {
        held_tracker: order_of(&title).points(held.indexer_id.as_ref()),
        held: held.indexer_id,
        ..Provenance::default()
    };
    let mut side = profile.facts((&held.quality, held.measured, spoken), &provenance);
    side.incomplete = live_incomplete(connection, part_id, file)?;
    Ok(Some(side))
}

/// `file` held for `part_id` as `release_explain` judges one, measured as Decide measures
/// it: [`looks_for_better`]'s file.
pub fn held_measured(
    connection: &rusqlite::Connection,
    part_id: &PartId,
    file: &media_file::MediaFile,
) -> Result<OnDisk, StoreError> {
    let part = want::part(connection, part_id)?;
    let title = want::title(connection, &part.title_id)?;
    let running = want::running_minutes(connection, &title.id)?;
    let mut held = held_on_disk(connection, &part, file, title.kind, &running)?.on_disk();
    held.incomplete = live_incomplete(connection, part_id, file)?;
    Ok(held)
}

/// `file` is the Part's live file and incomplete. Incomplete is read off the live files: one
/// replaced or gone since reads as it measured.
fn live_incomplete(
    connection: &rusqlite::Connection,
    part_id: &PartId,
    file: &media_file::MediaFile,
) -> Result<bool, StoreError> {
    Ok(file.replaced_by.is_none()
        && file.gone_at.is_none()
        && media_file::part_incomplete(connection, part_id)?)
}

/// What [`Engine::set_title`] changed besides the Profile: `locked on`.
fn settings_words(before: &Title, after: &Title) -> Option<String> {
    (before.locked != after.locked).then(|| {
        let on = if after.locked { "on" } else { "off" };
        format!("locked {on}")
    })
}

/// The Event of a changed Locked; `change` is what else unlocking did.
fn locked_event(
    before: &Title,
    after: &Title,
    by: Option<String>,
    change: Option<String>,
) -> Option<Event> {
    let title = after.clone();
    (before.locked != after.locked).then_some(if after.locked {
        Event::TitleLocked { by, title }
    } else {
        Event::TitleUnlocked { by, title, change }
    })
}

/// What `started` searches, for an Event: `parts` are the Title's as they were before.
fn searching_words(parts: &[Part], started: &[Job]) -> Option<String> {
    let started: Vec<&Part> = parts
        .iter()
        .filter(|part| started.iter().any(|job| job.part_ids.contains(&part.id)))
        .collect();
    let missing = started
        .iter()
        .filter(|part| part.state != PartState::Available)
        .count();
    let upgrades = started.len() - missing;
    let words: Vec<String> = [(missing, "missing"), (upgrades, "for better")]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, what)| format!("searching {count} {what}"))
        .collect();
    (!words.is_empty()).then(|| words.join(" · "))
}

/// The Part's newest live media file, as a Release is measured against it.
fn on_disk(
    connection: &rusqlite::Connection,
    part: &Part,
    title: &Title,
) -> Result<Option<Held>, StoreError> {
    let Some(file) = media_file::on_disk(connection, &part.id)? else {
        return Ok(None);
    };
    let running = want::running_minutes(connection, &title.id)?;
    held_on_disk(connection, part, &file, title.kind, &running).map(Some)
}

/// [`on_disk`]'s `file`, its Title's `kind` and `running` minutes already read.
pub(crate) fn held_on_disk(
    connection: &rusqlite::Connection,
    part: &Part,
    file: &media_file::MediaFile,
    kind: Kind,
    running: &HashMap<PartId, u32>,
) -> Result<Held, StoreError> {
    let others = media_file::sharing(connection, file)?;
    Ok(held_file(file, &part.id, &others, kind, running))
}

/// What of the Title's Want ends its running Jobs whatever their Parts read.
#[derive(Debug, Clone, Copy)]
struct Unwanted {
    /// [`want::is_canceled`].
    canceled: bool,
    /// [`want::is_not_matched`].
    not_matched: bool,
}

impl Unwanted {
    fn of(connection: &rusqlite::Connection, title_id: &TitleId) -> Result<Self, StoreError> {
        Ok(Self {
            canceled: want::is_canceled(connection, title_id)?,
            not_matched: want::is_not_matched(connection, title_id)?,
        })
    }
}

/// Why a running Job stops at this Step boundary, if it does: it goes on while any Part
/// it holds is still wanted ([`want::wants_none`]). A `canceled` Want wants none: it leaves a
/// Part with no file `skipped`, and a held one `available`, which an upgrade holds. A Want not
/// matched searches nothing (1.2).
fn stop_reason(
    job: &Job,
    title: &Title,
    held: &[Part],
    unwanted: Unwanted,
) -> Option<&'static str> {
    if unwanted.not_matched {
        return Some("its want is not matched");
    }
    let unwanted = unwanted.canceled || want::wants_none(title, job.picked, held.iter());
    unwanted.then_some("no part it holds is wanted any more")
}

/// [`stop_reason`] read again in the writing transaction: a person may set Locked
/// while the Job searches.
pub(crate) fn stops_now(connection: &rusqlite::Connection, job: &Job) -> Result<bool, StoreError> {
    let title = want::title(connection, &job.title_id)?;
    let mut held = want::parts(connection, &job.title_id)?;
    held.retain(|part| job.part_ids.contains(&part.id));
    let unwanted = Unwanted::of(connection, &job.title_id)?;
    Ok(stop_reason(job, &title, &held, unwanted).is_some())
}

/// What judging a choosing Job again did, for `title.profile_updated`, when it stopped choosing.
fn rejudged_words(transition: &Transition) -> String {
    match (transition.state, &transition.release) {
        (JobState::Running, Some(release)) => format!("taking {}", release.name),
        _ => "nothing collected fits".into(),
    }
}

pub(crate) fn judged_step(judged: &Judged, profile: &CompiledProfile) -> NewStepResult {
    let mut step = NewStepResult::new(
        Stage::Decide,
        JobStep::RuleChain,
        judged.outcome,
        judged.reason.clone(),
    );
    step.release_name = Some(judged.release.name.clone());
    step.detail = Some(Box::new(StepDetail::Judged {
        indexer_id: judged.release.indexer_id.clone(),
        level: judged.fit.map(|fit| fit.level + 1),
        level_name: judged.fit.map(|fit| profile.level_name(fit.level)),
        on_target: judged.fit.is_some_and(|fit| fit.on_target),
        per_hour: judged
            .measured
            .bytes_per_hour()
            .map(|bytes| profile.per_hour(judged.level(), bytes)),
        running_assumed: judged.measured.bytes.is_some() && judged.measured.running.assumed,
        parts: judged.sized_over,
        revision: judged.revision,
        seeders: judged.release.seeders,
        size: judged.quality.size,
        ruled_out: judged.ruled_out,
        rules: judged
            .decision
            .as_ref()
            .map(|decision| decision.rules.clone())
            .unwrap_or_default(),
        compared: judged.compared.clone(),
        facts: judged.facts(profile),
        unmet: judged.unmet.map(bowerbird_profiles::Unmet::short),
        category: judged.release.category.clone(),
        ruled_out_words: None,
    }));
    step
}

/// A search no Tracker took, every one held back by its limits, is no search: it ends
/// canceled, and the queue asks again for its Parts. Its refused calls lose their Searched
/// detail, so they date no search.
fn waits(mut steps: Vec<NewStepResult>, owed: Owed) -> Transition {
    let wait = owed.wait;
    for step in &mut steps {
        if matches!(step.detail.as_deref(), Some(StepDetail::Searched { .. })) {
            step.detail = None;
        }
    }
    let until = date::timestamp(wait.until);
    let (step, detail) = match wait.why {
        NotSearched::QuotaSpent => (JobStep::Quota, StepDetail::QuotaSpent { resets_at: until }),
        _ => (JobStep::RateLimit, StepDetail::RateLimited { until }),
    };
    let mut step = NewStepResult::new(Stage::Search, step, StepOutcome::Ok, wait.why.words());
    step.detail = Some(Box::new(detail));
    steps.push(step);
    Transition {
        owed: Some(owed),
        ..ended(Stage::Search, JobState::Canceled, PartState::Missing, steps)
    }
}

pub(crate) fn ended(
    stage: Stage,
    state: JobState,
    part_state: PartState,
    steps: Vec<NewStepResult>,
) -> Transition {
    Transition {
        stage,
        state,
        part_state,
        release: None,
        client_download_id: None,
        client: DownloadClientKind::default(),
        client_address: None,
        steps,
        events: Vec::new(),
        parts: None,
        media_files: Vec::new(),
        retire: false,
        placed_in: None,
        unconfirmed: BTreeMap::new(),
        judged: JudgedFiles::default(),
        refused: None,
        let_go: false,
        collect: None,
        seed_out: None,
        alternatives: Alternatives::Keep,
        starts: None,
        warning: None,
        shadowed: false,
        put_off: None,
        link_tries: None,
        no_room: None,
        listed: false,
        torrent_name: None,
        waits_with: None,
        owed: None,
    }
}

/// A video an unpack made that holds nothing on disk, whatever size the archive listed.
async fn unpacked_empty(made: &[DownloadFile]) -> Option<&DownloadFile> {
    for file in made {
        if !bowerbird_library::is_main_video(&file.path) {
            continue;
        }
        if tokio::fs::metadata(&file.path)
            .await
            .is_ok_and(|metadata| metadata.len() == 0)
        {
            return Some(file);
        }
    }
    None
}

/// An archive is needed when it may hold a wanted video: a wanted Part found none, or it is
/// at least a tenth of the smallest video found. Why: docs/architecture/process.md.
fn needed_unread<'a>(
    unread: &'a [Unread],
    wanted: &[Part],
    matches: &[FileMatch],
    files: &[DownloadFile],
) -> Option<&'a Unread> {
    let unmatched = wanted
        .iter()
        .any(|part| !matches.iter().any(|m| m.part_id == part.id));
    if unmatched {
        return unread.first();
    }
    let smallest = matches
        .iter()
        .filter_map(|m| files.iter().find(|file| file.path == m.path))
        .map(|file| file.bytes)
        .min()?;
    unread
        .iter()
        .find(|archive| archive.bytes.saturating_mul(10) >= smallest)
}

/// The file's headers over the Release's name: a video whose every audio track
/// states a language, none of them taken. Its reason holds the languages heard and taken.
fn wrong_language(languages: &Languages, read: &[Container]) -> Option<String> {
    read.iter().find_map(|container| {
        let heard = bowerbird_core::language::heard(&container.tracks.audio)?;
        languages.takes_none_of(&heard).then(|| {
            format!(
                "{} · {} audio · takes {}",
                RefusalCause::WrongLanguage.as_str(),
                bowerbird_core::languages_words(&heard),
                bowerbird_core::languages_words(&languages.taken()),
            )
        })
    })
}

/// A held file as its headers read; a piece's time and size are not the film's.
fn held_file_facts(file: &media_file::MediaFile) -> FileFacts {
    let whole = file.piece.is_none();
    let running = (file.header.running_seconds.filter(|_| whole)).map(u64::from);
    let picture = match (file.header.width, file.header.height) {
        (Some(width), Some(height)) => Some(Picture { width, height }.resolution()),
        _ => file.quality.resolution,
    };
    let audio = file.tracks.as_ref().map(|tracks| tracks.audio.clone());
    FileFacts::new(running, audio, picture, whole.then_some(file.bytes))
}

/// The refused video `read` against the held file, for a cause one of its facts decides.
/// Not `below_claim`: it is decided by the claimed Level, which neither file shows.
fn file_compared(
    cause: RefusalCause,
    read: &[Container],
    bytes: Option<u64>,
    held: impl FnOnce() -> Option<FileFacts>,
) -> Option<FileComparison> {
    let decided = match cause {
        RefusalCause::WrongLanguage | RefusalCause::NoAudio => FileFact::Audio,
        RefusalCause::OtherLength | RefusalCause::Sample => FileFact::Running,
        _ => return None,
    };
    Some(FileComparison {
        decided,
        held: held(),
        new: FileFacts::read(read, bytes),
    })
}

/// The Release cannot give its Parts what it claimed: refused for every Part still wanted.
fn refused(
    stage: Stage,
    held: &[Part],
    (cause, reason): (RefusalCause, String),
    steps: Vec<NewStepResult>,
) -> Placing {
    Placing::Refuse(refusing(stage, held, (cause, reason), steps))
}

/// A pack that placed some videos refuses itself only for the Parts whose video measured no
/// better than the held file (2.6, 4.5): the Job no longer holds them and they keep their files.
/// The Refusal keeps the Release from being taken for them again.
fn refuse_no_better(
    placing: Placing,
    no_better: Vec<(Vec<PartId>, String)>,
    held: &[PartId],
) -> Placing {
    if no_better.is_empty() {
        return placing;
    }
    let ids: Vec<PartId> = (no_better.iter())
        .flat_map(|(ids, _)| ids.iter().cloned())
        .collect();
    let kept: Vec<PartId> = (held.iter())
        .filter(|id| !ids.contains(id))
        .cloned()
        .collect();
    let narrowed = |placed: Transition| Transition {
        parts: Some(kept),
        ..placed
    };
    match placing {
        Placing::Done(placed) => {
            let reasons: Vec<String> = no_better.into_iter().map(|(_, reason)| reason).collect();
            Placing::Refuse(Refusing {
                stage: Stage::Place,
                parts: ids,
                reason: reasons.join("; "),
                cause: RefusalCause::NotBetter,
                steps: Vec::new(),
                placed: Some(narrowed(placed)),
                incomplete: None,
                compared: None,
                link: false,
                remove_now: false,
            })
        }
        Placing::Refuse(mut refusing) => {
            refusing.parts.extend(ids);
            refusing.placed = refusing.placed.map(narrowed);
            Placing::Refuse(refusing)
        }
        other => other,
    }
}

/// Why `end_seeding` removes a Download [`left_in_client`].
const REMOVAL_UNANSWERED: &str = "let go while the client did not answer";

/// A refused Download the client could not be reached to let go of. Held until the client
/// answers ([`REMOVAL_UNANSWERED`]).
fn left_in_client(stage: Stage, job: &Job, release: &Release, error: &OperationError) -> LetGo {
    LetGo {
        step: Some(NewStepResult::new(
            stage,
            JobStep::DownloadClient,
            StepOutcome::Failed,
            format!("left in the client: {}", error.message),
        )),
        seed_out: job.client_download_id.as_ref().map(|id| NewSeedingOut {
            client_download_id: id.clone(),
            indexer_id: release.indexer_id.clone(),
            release_name: release.name.clone(),
            removal_unanswered: true,
            unplaced: false,
            no_room: None,
        }),
    }
}

/// The Refusal of a Download found to hold a program. An exception to its Tracker's seeding rule: a
/// complete one is removed at once too, with its files. Seeding on would hand the program to others
/// from the person's own client, which is worse than what the Tracker makes of an early stop.
fn refusing_program(
    stage: Stage,
    held: &[Part],
    program: &str,
    steps: Vec<NewStepResult>,
) -> Refusing {
    let reason = security_settings::program_reason(program);
    Refusing {
        remove_now: true,
        ..refusing(stage, held, (RefusalCause::HoldsProgram, reason), steps)
    }
}

/// The Release refused for every Part still wanted.
fn refusing(
    stage: Stage,
    held: &[Part],
    (cause, reason): (RefusalCause, String),
    steps: Vec<NewStepResult>,
) -> Refusing {
    Refusing {
        stage,
        cause,
        parts: held
            .iter()
            .filter(|part| part.state != PartState::Skipped)
            .map(|part| part.id.clone())
            .collect(),
        reason,
        steps,
        placed: None,
        incomplete: None,
        compared: None,
        remove_now: false,
        link: false,
    }
}

/// `release` recorded as `title.shadow_matched` after `steps`; the Job stays at Fetch, waiting.
/// `judged` is the Shadow choice's `rule chain` detail, for its Level and size.
fn shadowed(
    job: &Job,
    title: &Title,
    held: &[Part],
    release: &Release,
    judged: Option<&StepDetail>,
    replaces: Option<&Release>,
    mut steps: Vec<NewStepResult>,
) -> Transition {
    let (level_name, size) = match judged {
        Some(StepDetail::Judged {
            level_name, size, ..
        }) => (level_name.clone(), *size),
        _ => (None, None),
    };
    let parts = held.len().max(1) as u64;
    let quality = bowerbird_profiles::parser::for_kind(title.kind)
        .parse_release(release)
        .quality
        .with_size(size.or(release.bytes.map(|bytes| bytes / parts)));
    let event = Event::TitleShadowMatched {
        job_id: job.id.clone(),
        title: title.clone(),
        want_id: job.want_id.clone(),
        parts: held.to_vec(),
        release_id: release.id.clone(),
        release_name: release.name.clone(),
        indexer_id: release.indexer_id.clone(),
        level_name,
        quality,
        size: release.bytes,
        replaces: replaces.map(|old| old.name.clone()),
    };
    let mut step = NewStepResult::new(
        Stage::Fetch,
        JobStep::Shadow,
        StepOutcome::Ok,
        "nothing downloaded",
    );
    step.release_name = Some(release.name.clone());
    steps.push(step);
    Transition {
        events: vec![event],
        shadowed: true,
        ..ended(Stage::Fetch, JobState::Running, PartState::Searching, steps)
    }
}

/// Started in Active after a Shadow run: nothing turns a Shadow choice into a download, so
/// its Parts are decided afresh.
fn shadow_choice_dropped() -> Transition {
    Transition {
        alternatives: Alternatives::Set(Vec::new()),
        ..ended(
            Stage::Search,
            JobState::Running,
            PartState::Searching,
            vec![NewStepResult::new(
                Stage::Fetch,
                JobStep::Shadow,
                StepOutcome::Ok,
                job::SHADOW_DROPPED,
            )],
        )
    }
}

fn ended_on(stop: Stop) -> Transition {
    ended(
        stop.step.stage,
        JobState::Failed,
        stop.part_state,
        vec![stop.step],
    )
}

/// A Download's files as its torrent file lists them.
fn as_listed(save_path: &Path, files: &[DownloadFile]) -> Vec<DownloadFile> {
    (files.iter())
        .map(|file| DownloadFile {
            path: (file.path.strip_prefix(save_path))
                .unwrap_or(&file.path)
                .to_owned(),
            bytes: file.bytes,
        })
        .collect()
}

/// Why a finished Download is not what its Release said: far smaller. Indexers round and
/// some count extras, so only a quarter or less counts.
fn short_of(release: &Release, files: &[DownloadFile]) -> Option<String> {
    let said = release.bytes?;
    let got = same_file::total(files);
    (got.saturating_mul(4) < said)
        .then(|| format!("{} of {}", Size::measured(got), Size::measured(said)))
}

/// Refuses an apply that carries no plan's `deletes_files`, or one other than `delete`, the
/// setting now.
pub(crate) fn deletes_as_planned(
    shown: Option<bool>,
    delete: bool,
    hint: &str,
) -> Result<(), OperationError> {
    let Some(shown) = shown else {
        return Err(OperationError::new(
            ErrorKind::InvalidInput,
            "to apply, carry the plan's deletes_files",
        ));
    };
    if shown == delete {
        return Ok(());
    }
    let now = if delete {
        "deleting was turned on since the plan; nothing removed"
    } else {
        "deleting was turned off since the plan; nothing removed"
    };
    Err(OperationError::new(ErrorKind::Conflict, now).with_hint(hint))
}

/// The row already says replaced or gone; a file left behind is logged, not retried.
pub(crate) fn delete_cleared(cleared: &Cleared) {
    match guard::delete(cleared) {
        Ok(true) => tracing::info!(path = %cleared.path().display(), "removed a media file"),
        Ok(false) => {}
        Err(error) => {
            tracing::warn!(path = %cleared.path().display(), %error, "removing a media file");
        }
    }
}

const UNPACK_MARK: &str = ".bowerbird-unpack-";

/// Hidden, so a scan never adopts what is in it; the Job id says whose it is.
fn unpack_folder_name(job: &JobId) -> String {
    format!("{UNPACK_MARK}{job}")
}

fn is_unpack_folder_name(name: &std::ffi::OsStr) -> bool {
    name.to_str()
        .and_then(|name| name.strip_prefix(UNPACK_MARK))
        .is_some_and(|job| job.parse::<JobId>().is_ok())
}

async fn remove_unpack_folder(media_path: PathBuf, dir: PathBuf) {
    let removed =
        tokio::task::spawn_blocking(move || confined::remove_dir_all(&media_path, &dir)).await;
    match removed {
        Ok(Ok(())) => {}
        Ok(Err(error)) => tracing::warn!(%error, "removing an unpack folder"),
        Err(error) => tracing::error!(%error, "removing an unpack folder"),
    }
}

/// A match the store refused: nothing to pick from, and no not found.
fn store_refused(reason: String) -> NoMatch {
    NoMatch {
        reason,
        candidates: Vec::new(),
        needs_pick: false,
        kind: ErrorKind::Conflict,
        hint: None,
        retry_after: None,
        ids_tried: Vec::new(),
        refused: true,
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::PartState;
    use bowerbird_core::plugin::ReleaseDates;
    use bowerbird_core::tag::Tag;

    use super::*;

    /// Each way a search fails has its one reason; a limit that held it back comes first.
    #[test]
    fn a_failed_search_gives_one_reason() {
        let error = |kind| OperationError::new(kind, "");
        let down = || error(ErrorKind::Unavailable);
        let mut asked_to_wait = down();
        asked_to_wait.retry_after = Some(Duration::from_secs(5));
        let held = |why| Some(SearchWait { why, until: 0 });
        for (error, wait, reason) in [
            (error(ErrorKind::Forbidden), None, SearchFailure::Refused),
            (
                down().indexer_failing(FailingCause::Refused),
                None,
                SearchFailure::Refused,
            ),
            (
                down().indexer_failing(FailingCause::Changed),
                None,
                SearchFailure::Unreadable,
            ),
            (
                down().indexer_failing(FailingCause::MostlyDropped),
                None,
                SearchFailure::Unreadable,
            ),
            (down(), None, SearchFailure::Unanswered),
            (error(ErrorKind::Internal), None, SearchFailure::Failed),
            (
                asked_to_wait.clone(),
                held(NotSearched::RateLimited),
                SearchFailure::RateLimited,
            ),
            (
                asked_to_wait,
                held(NotSearched::QuotaSpent),
                SearchFailure::QuotaSpent,
            ),
        ] {
            assert_eq!(search_failure(&error, wait.as_ref()), reason, "{error:?}");
        }
    }

    /// 5.49: a Download underway takes what is left of it where it is saved, and its size again
    /// where it is copied to, and nothing of another folder.
    #[test]
    fn downloads_underway_claim_room_only_in_their_own_folders() {
        let route = |placed| Route {
            media_path_id: MediaPathId::new("films"),
            path: "/media/films".into(),
            folder: "/media/downloads".into(),
            placed,
        };
        for (placed, copied) in [
            (Some(PlacedAs::HardLink), 0),
            (Some(PlacedAs::Copy), 10),
            (None, 10),
        ] {
            let mut claims = Claims::default();
            claims.add(route(placed), 10, 4);
            for (dir, takes) in [
                ("/media/downloads", 4),
                ("/media/films", copied),
                ("/media/shows", 0),
            ] {
                assert_eq!(claims.at(Path::new(dir)), takes, "{placed:?}: {dir}");
            }
            claims.add(route(placed), 10, 4);
            assert_eq!(claims.at(Path::new("/media/downloads")), 8, "{placed:?}");
        }
    }

    /// 5.49: a Release of 10 bytes needs them in the download folder, and in the Media path too
    /// for a copy. What is free where it is short.
    #[test]
    fn a_copy_needs_room_in_both_folders() {
        let (link, shared, copy) = (PlacedAs::HardLink, PlacedAs::Shared, PlacedAs::Copy);
        for (placed, downloads, library, short) in [
            (Some(link), 10, 0, None),
            (Some(link), 9, 30, Some(9)),
            (Some(shared), 10, 0, None),
            (Some(shared), 9, 30, Some(9)),
            (Some(copy), 10, 10, None),
            (Some(copy), 9, 30, Some(9)),
            (Some(copy), 30, 9, Some(9)),
            (None, 10, 10, None),
            (None, 30, 9, Some(9)),
        ] {
            assert_eq!(
                room_short(10, placed, (downloads, library)),
                short,
                "{placed:?}, {downloads} and {library}"
            );
        }
    }

    #[test]
    fn a_saved_client_setting_wakes_the_worker() {
        let saved = |key: &str| Event::ConfigUpdated {
            by: "wren".into(),
            changes: Vec::new(),
            keys: vec![key.into()],
            values: Vec::new(),
            update: None,
        };
        for key in [
            "qbittorrent.url",
            "transmission.url",
            "deluge.url",
            "rtorrent.url",
            "downloads.client",
        ] {
            assert!(wakes_worker(&saved(key)), "{key}");
        }
        assert!(!wakes_worker(&saved("engine.poll_interval_seconds")));
        assert!(wakes_worker(&Event::SecretSaved {
            by: "wren".into(),
            secret: "qbittorrent_password".into(),
        }));
    }

    #[test]
    fn a_skipped_onboarding_wakes_the_worker() {
        assert!(wakes_worker(&Event::OnboardingSkipped {
            by: "wren".into()
        }));
    }

    #[test]
    fn an_unpack_folder_is_known_by_its_name() {
        let job = JobId::generate();
        let name = unpack_folder_name(&job);
        assert!(is_unpack_folder_name(name.as_ref()));
        for other in [
            ".bowerbird-unpack-",
            ".bowerbird-unpack-film",
            "Dune (2021)",
        ] {
            assert!(!is_unpack_folder_name(other.as_ref()), "{other}");
        }
    }

    /// A Title as the store hands it: the Tags of its Kind and decade, plus `added`.
    fn title(kind: Kind, added: &[&str]) -> Title {
        let tags = (["2010s", kind.as_str()].iter().chain(added))
            .filter_map(|tag| Tag::new(tag))
            .collect();
        Title {
            id: TitleId::generate(),
            tags,
            ..Title::new(kind, "Late Night", Some(2015))
        }
    }

    /// Season 2's three episodes, all missing, each with its air date.
    fn season(title: &Title) -> Vec<Part> {
        (1..=3)
            .map(|number| Part {
                id: format!("part_{number:017}").parse().unwrap(),
                title_id: title.id.clone(),
                state: PartState::Missing,
                season: Some(2),
                number: Some(number),
                name: None,
                release_dates: ReleaseDates {
                    air: Some(format!("2024-03-0{number}")),
                    ..ReleaseDates::default()
                },
                absolute: None,
                tvdb_id: None,
            })
            .collect()
    }

    /// Each Job's query: `search_groups` over the missing Parts, then `search_query`, as the
    /// worker does.
    fn searches(title: &Title) -> Vec<SearchQuery> {
        let parts = season(title);
        let due: Vec<PartId> = parts.iter().map(|part| part.id.clone()).collect();
        pacing::search_groups(title.numbering(), &parts, &due)
            .into_iter()
            .map(|group| {
                let held: Vec<Part> = parts
                    .iter()
                    .filter(|part| group.contains(&part.id))
                    .cloned()
                    .collect();
                search_query(title, &held, &parts)
            })
            .collect()
    }

    /// `(season, number, air_date, absolute)` of each Job's query.
    type Asked = (Option<u32>, Option<u32>, Option<String>, Option<u32>);

    fn asked(title: &Title) -> Vec<Asked> {
        let queries = searches(title);
        assert!(queries.iter().all(|query| query.kind == Kind::Show));
        queries
            .into_iter()
            .map(|q| (q.season, q.number, q.air_date, q.absolute))
            .collect()
    }

    fn by_air_date() -> Vec<Asked> {
        (1..=3)
            .map(|day| (None, None, Some(format!("2024-03-0{day}")), None))
            .collect()
    }

    fn as_a_season() -> Vec<Asked> {
        vec![(Some(2), None, None, None)]
    }

    /// One Job for the season, asked by name, so a batch named `(01-12)` answers.
    fn by_name() -> Vec<Asked> {
        vec![(None, None, None, None)]
    }

    #[test]
    fn a_numbering_tag_sets_how_a_show_is_searched_and_a_film_ignores_it() {
        assert_eq!(asked(&title(Kind::Show, &["daily"])), by_air_date());
        assert_eq!(asked(&title(Kind::Show, &["anime"])), by_name());
        assert_eq!(asked(&title(Kind::Show, &[])), as_a_season());

        let anime = title(Kind::Show, &["anime"]);
        let parts = season(&anime);
        let single = search_query(&anime, &parts[1..2], &parts);
        assert_eq!(
            (single.season, single.number, single.absolute),
            (Some(2), Some(2), Some(2)),
            "one part alone carries its absolute number"
        );
        let film = title(Kind::Film, &["daily", "anime"]);
        let query = search_query(&film, &[], &[]);
        assert_eq!(
            (query.kind, query.air_date, query.absolute),
            (Kind::Film, None, None)
        );
    }

    #[test]
    fn a_show_tagged_daily_searches_by_air_date_until_the_tag_goes() {
        let mut show = title(Kind::Show, &["daily"]);
        assert_eq!(asked(&show), by_air_date(), "one job a part, by its day");
        show.tags.retain(|tag| tag.as_str() != "daily");
        assert_eq!(asked(&show), as_a_season());
        let parts = season(&show);
        let single = search_query(&show, &parts[..1], &parts);
        assert_eq!(
            (single.season, single.number, single.air_date),
            (Some(2), Some(1), None)
        );

        let both = title(Kind::Show, &["anime", "daily"]);
        assert_eq!(asked(&both), by_air_date(), "daily wins");
    }

    #[test]
    fn a_show_tagged_anime_carries_its_absolute_number_until_the_tag_goes() {
        let mut show = title(Kind::Show, &["anime"]);
        let parts = season(&show);
        let absolute = |show: &Title| search_query(show, &parts[..1], &parts).absolute;
        assert_eq!(absolute(&show), Some(1));
        assert_eq!(asked(&show), by_name(), "several missing are one job");
        show.tags.retain(|tag| tag.as_str() != "anime");
        assert_eq!(absolute(&show), None);
        assert_eq!(asked(&show), as_a_season());
    }
}
